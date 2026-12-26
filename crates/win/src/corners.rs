//! Corners of Windows in which an app may have a single entry: variables, fonts,
//! help files, databases, browser connections and links to folders.
use crate::folders::{Folders, full_path};
use crate::reg::Key;
use crate::registrations::{HIVES, Registration, VIEWS};
use rules::{Hive, Item, Kind, Places, RegPath, WinPath};
use std::path::Path;

type Found = Vec<Registration>;

pub const USAGE_COUNT: &str = "Usage count";
pub const LINK: &str = "Link to a folder";
pub const BROWSERS: [&str; 6] = [r"Google\Chrome", "Chromium", r"Microsoft\Edge", r"BraveSoftware\Brave-Browser", "Vivaldi", "Mozilla"];

/// What Windows keeps for each installed package: its data, and which package
/// brings a component.
pub const PACKAGE_DATA: &str = r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Storage";
pub const PACKAGE_COMPONENTS: &str = r"SOFTWARE\Classes\PackagedCom\ClassIndex";

/// True for an entry in one of them when the package is not installed any more,
/// or is one of those that are `going`.
pub fn is_of_gone_package(item: &Item, going: &[&str]) -> bool {
    let Item::Key(key) = item else { return false };
    let is_in = |list: &str| key.parent().is_some_and(|p| p.as_str().eq_ignore_ascii_case(list));
    if is_in(PACKAGE_DATA) {
        let (hive, list) = crate::STORE_KEY;
        let installed = Key::open_at(hive, list).map(|k| k.names_checked());
        // `Name_1.0.0.0_x64__abc` is one version of `Name_abc`.
        let family = |full: &str| full.split_once('_').zip(full.rsplit_once('_')).map(|((name, _), (_, maker))| format!("{name}_{maker}"));
        let stays = |full: &&String| !going.iter().any(|g| g.eq_ignore_ascii_case(full));
        return installed.is_ok_and(|(names, all)| all && !names.is_empty() && !names.iter().filter(stays).filter_map(|n| family(n)).any(|f| f.eq_ignore_ascii_case(key.name())));
    }
    if is_in(PACKAGE_COMPONENTS) {
        let packages = Key::open(key).map(|k| k.names_checked());
        let is_gone = |name: &String| {
            let path = format!(r"SOFTWARE\Classes\PackagedCom\Package\{name}");
            going.iter().any(|g| g.eq_ignore_ascii_case(name)) || matches!(Key::open_at(key.hive(), &path), Err(crate::Problem::Missing))
        };
        return packages.is_ok_and(|(names, all)| all && !names.is_empty() && names.iter().all(is_gone));
    }
    false
}

fn entry(item: Option<Item>, target: Option<WinPath>, what: &'static str) -> Option<Registration> {
    Some(Registration { item: item?, target: target?, kind: Kind::Registration, what })
}

/// Single values below `path`. `lead` gets the value's name and text.
fn values(hive: Hive, path: &str, what: &'static str, lead: impl Fn(&str, &str) -> Option<WinPath>) -> Found {
    let (Ok(key), Some(at)) = (Key::open_at(hive, path), RegPath::new(hive, path)) else { return vec![] };
    let of = |(name, data): &(String, crate::Data)| {
        entry(Some(Item::Value(at.clone(), name.clone())), lead(name, data.text().unwrap_or_default()), what)
    };
    key.values().iter().filter_map(of).collect()
}

/// Whole keys below `path`. Each may lead to several files.
fn keys(hive: Hive, path: &str, what: &'static str, lead: impl Fn(&Key) -> Vec<WinPath>) -> Found {
    let Ok(root) = Key::open_at(hive, path) else { return vec![] };
    let of = |name: &String| {
        let item = RegPath::new(hive, &format!(r"{path}\{name}")).map(Item::Key);
        let targets = root.sub(name).map(|key| lead(&key)).unwrap_or_default();
        targets.into_iter().filter_map(|t| entry(item.clone(), Some(t), what)).collect::<Found>()
    };
    root.names().iter().flat_map(of).collect()
}

pub fn read(folders: &Folders) -> Found {
    let path = |text: &str| full_path(&folders.expand(text.trim().trim_matches('"'), false)?);
    let at = |key: &Key, names: &[&str]| names.iter().filter_map(|n| path(&key.text("", n)?)).collect::<Vec<_>>();
    let mut out = links(folders);
    for (hive, key) in [(Hive::User, "Environment"), (Hive::Machine, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")] {
        // PATH is read part by part elsewhere.
        out.extend(values(hive, key, "Variable", |name, text| if name.eq_ignore_ascii_case("Path") { None } else { path(text) }));
    }
    for hive in HIVES {
        out.extend(values(hive, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts", "Font entry", |_, text| path(text)));
        for view in VIEWS {
            for list in ["Help", "HTML Help"] {
                out.extend(values(hive, &format!(r"SOFTWARE\{view}Microsoft\Windows\{list}"), "Help file entry", |_, text| path(text)));
            }
            let shared = format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion\SharedDLLs");
            out.extend(values(hive, &shared, USAGE_COUNT, |name, _| path(name)));
            let zones = format!(r"SOFTWARE\{view}Microsoft\Internet Explorer\Low Rights\ElevationPolicy");
            out.extend(keys(hive, &zones, "Browser permission", |key| at(key, &["AppPath"])));
            for browser in BROWSERS {
                let base = format!(r"SOFTWARE\{view}{browser}");
                out.extend(keys(hive, &format!(r"{base}\NativeMessagingHosts"), "Browser connection", |key| {
                    let manifest = at(key, &[""]);
                    let host = manifest.first().and_then(host_of);
                    manifest.into_iter().chain(host).collect()
                }));
                out.extend(keys(hive, &format!(r"{base}\Extensions"), "Browser extension", |key| at(key, &["path"])));
            }
            databases(hive, view, &at, &mut out);
            // Programs built on Firefox's engine note their folder here.
            for key in crate::pc::list_keys(hive, &format!(r"SOFTWARE\{view}Mozilla")) {
                out.extend(values(hive, &format!(r"{}\TaskBarIDs", key.as_str()), "Taskbar identity", |name, _| path(name)));
            }
        }
    }
    for view in VIEWS {
        // Windows guards the file of every driver it installed.
        let guarded = crate::pc::list_keys(Hive::Machine, &format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion\Setup\PnpLockdownFiles"));
        out.extend(guarded.into_iter().filter_map(|key| {
            let target = path(key.name())?;
            Some(Registration { item: Item::Key(key), target, kind: Kind::Trace, what: "Note about a driver" })
        }));
    }
    out
}

/// Data sources and drivers for databases, each with a line in a list of its own.
fn databases(hive: Hive, view: &str, at: &dyn Fn(&Key, &[&str]) -> Vec<WinPath>, out: &mut Found) {
    // A data source that only uses the app's driver is the user's own setup.
    let kinds: [(&str, &str, &[&str]); 2] =
        [("ODBC.INI", "ODBC Data Sources", &["DBQ", "Database", "DefaultDir"]), ("ODBCINST.INI", "ODBC Drivers", &["Driver", "Setup"])];
    for (file, list, names) in kinds {
        let base = format!(r"SOFTWARE\{view}ODBC\{file}");
        let found = keys(hive, &base, "Database entry", |key| at(key, names));
        let list = RegPath::new(hive, &format!(r"{base}\{list}"));
        let line = |r: &Registration| {
            let name = r.item.reg()?.name().to_string();
            entry(Some(Item::Value(list.clone()?, name)), Some(r.target.clone()), "Database entry")
        };
        out.extend(found.iter().filter_map(line));
        out.extend(found);
    }
}

/// The program behind a browser connection. Its path may start at the manifest.
fn host_of(manifest: &WinPath) -> Option<WinPath> {
    let info = std::fs::metadata(manifest.as_str()).ok().filter(|m| m.is_file() && m.len() < 64 << 10)?;
    if crate::look::is_online_only(&info) {
        return None;
    }
    let host = records::stated::browser_host(&std::fs::read(manifest.as_str()).ok()?)?;
    full_path(&host).or_else(|| manifest.parent()?.join(&host))
}

/// Links to other folders, directly on the drive or where apps have their folders.
fn links(folders: &Folders) -> Found {
    let p = &folders.places;
    let drives = p.windows.iter().chain(&p.profile).filter_map(|w| WinPath::parse(&format!(r"{}\", &w.as_str()[..2])));
    let mut roots: Vec<WinPath> = drives.chain(p.program_files.clone()).chain(p.program_data.clone()).chain(p.app_data.clone()).chain(p.profile.clone()).collect();
    roots.sort();
    roots.dedup();
    let of = |root: &WinPath| {
        let entries = std::fs::read_dir(format!(r"{}\", root.as_str())).into_iter().flatten().flatten();
        let links = entries.filter(|e| e.metadata().is_ok_and(|m| crate::look::is_link(&m)));
        let read = |e: std::fs::DirEntry| {
            let target = std::fs::read_link(e.path()).ok()?;
            entry(root.join(e.file_name().to_str()?).map(Item::Folder), full_path(target.to_str()?), LINK)
        };
        links.filter_map(read).collect::<Found>()
    };
    roots.iter().flat_map(of).collect()
}

/// Settings below `Software` that name a file or folder, by what they name.
/// Any app may name another one's folder, so this is a sign and no proof.
pub fn mentions(folders: &Folders) -> Found {
    let vendors: Vec<RegPath> = HIVES
        .into_iter()
        .flat_map(|hive| VIEWS.map(|view| format!(r"SOFTWARE\{view}")).into_iter().chain([r"SOFTWARE\AppDataLow\Software\".into()]).map(move |p| (hive, p)))
        .flat_map(|(hive, path)| crate::pc::list_keys(hive, path.trim_end_matches('\\')))
        .filter(|key| folders.places.check(&Item::Key(key.clone())).is_none())
        .collect();
    let mut out = crate::parallel(&vendors, |vendors| {
        let mut out = vec![];
        vendors.iter().for_each(|v| mentions_in(folders, v, 2, &mut out));
        out
    });
    out.sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.item.cmp(&b.item)));
    out.dedup_by(|a, b| a.target == b.target && a.item == b.item);
    out
}

fn mentions_in(folders: &Folders, path: &RegPath, depth: usize, out: &mut Found) {
    let Ok(key) = Key::open(path) else { return };
    let is_windows = |t: &WinPath| folders.places.windows.iter().any(|w| t.is_same_or_inside(w));
    for (name, data) in key.values().iter().take(200) {
        let Some(text) = data.text().filter(|t| t.len() < 1000 && t.contains(['\\', '/'])) else { continue };
        // Lists of what the user opened name the files of many apps.
        if is_history(name) || is_numbered(name) || is_history(path.name()) {
            continue;
        }
        let target = folders.program_in(text, false).or_else(|| full_path(text.trim().trim_matches('"')));
        if let Some(target) = target.filter(|t| !is_windows(t)) {
            out.push(Registration { item: Item::Key(path.clone()), target, kind: Kind::Settings, what: "Settings" });
        }
    }
    if depth > 0 {
        for name in key.names().iter().take(200) {
            path.join(name).iter().for_each(|below| mentions_in(folders, below, depth - 1, out));
        }
    }
}

pub fn is_history(name: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with("last") || ["history", "mru", "recent", "bookmark", "favorite"].iter().any(|w| name.contains(w))
}

/// `a`, `0` or `File12`, as in lists of any kind.
fn is_numbered(name: &str) -> bool {
    let digits = name.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    name.len() == 1 || (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

/// Full paths that the settings files in these folders name, and that can be an
/// app's data folder.
pub fn stated_paths(folders: &Folders, own: &[WinPath]) -> Vec<WinPath> {
    let places = &folders.places;
    let is_data = |p: &WinPath| {
        let below = |roots: &[WinPath]| roots.iter().any(|r| p.is_inside(r));
        let is_dot = places.profile.iter().any(|home| p.first_step_inside(home).is_some_and(|f| f.name().starts_with('.')));
        (below(&places.app_data) || below(&places.program_data) || is_dot) && places.check(&Item::Folder(p.clone())).is_none()
    };
    let mut files = Vec::new();
    for folder in own {
        let folder = Path::new(folder.as_str());
        files.extend(settings_files(folder).take(30));
        let below = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
        files.extend(below.take(50).flat_map(|e| settings_files(&e.path()).take(10).collect::<Vec<_>>()));
    }
    // A log may name anybody's folders.
    files.retain(|f| f.extension().is_some_and(|e| !e.eq_ignore_ascii_case("log") && !e.eq_ignore_ascii_case("txt")));
    let texts = files.iter().take(100).filter_map(|f| std::fs::read(f).ok()).flat_map(|raw| records::stated::paths_in(&raw));
    let mut out: Vec<WinPath> = texts.filter_map(|t| full_path(&folders.expand(&t, false)?)).filter(is_data).collect();
    out.retain(|p| !own.iter().any(|f| p.is_same_or_inside(f)));
    out.sort();
    out.dedup();
    out.truncate(30);
    out
}

/// Small settings files directly in this folder.
pub fn settings_files(folder: &Path) -> impl Iterator<Item = std::path::PathBuf> {
    const TYPES: &[&str] = &["cfg", "conf", "config", "ini", "json", "log", "properties", "toml", "txt", "xml", "yaml", "yml"];
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let is_settings = |e: &std::fs::DirEntry| {
        let has_type = e.path().extension().is_some_and(|x| TYPES.iter().any(|t| x.eq_ignore_ascii_case(t)));
        has_type && e.metadata().is_ok_and(|m| m.is_file() && m.len() < 512 << 10 && !crate::look::is_online_only(&m))
    };
    entries.filter(is_settings).map(|e| e.path())
}

/// Everything Windows files under the app's own number: the installer's copy of
/// itself, kept for repairs.
pub fn numbered(places: &Places, code: &str, version: &str) -> Vec<Item> {
    let is_number = code.len() == 38 && code.starts_with('{') && code.ends_with('}');
    if !is_number {
        return vec![];
    }
    let below = |roots: &[WinPath], folder: &str| roots.iter().filter_map(|r| r.join(folder)).collect::<Vec<_>>();
    let packages = [below(&places.program_data, "Package Cache"), below(&places.app_data, "Package Cache")].concat();
    let names = [code.to_string(), format!("{code}v{version}")];
    let kept = packages.iter().flat_map(|p| names.iter().filter_map(|n| p.join(n)));
    let old = below(&places.program_files, "InstallShield Installation Information").into_iter().filter_map(|p| p.join(code));
    kept.chain(old).map(Item::Folder).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_opened_files_are_no_settings() {
        for name in ["File1", "a", "0", "RecentFiles", "LastDir", "MRUList", "item12"] {
            assert!(is_history(name) || is_numbered(name), "{name}");
        }
        for name in ["InstallDir", "", "Path", "bin", "Home", "x64dir"] {
            assert!(!is_history(name) && !is_numbered(name), "{name}");
        }
    }

    #[test]
    fn copies_of_the_installer() {
        let p = |t: &str| WinPath::parse(t).unwrap();
        let places = Places { program_data: vec![p(r"C:\ProgramData")], program_files: vec![p(r"C:\PF")], ..Default::default() };
        let code = "{3F0C9A17-8B52-11D3-A6E4-00C04F8D21B7}";
        let found: Vec<String> = numbered(&places, code, "1.2").iter().map(Item::to_string).collect();
        let want = [r"C:\ProgramData\Package Cache\{}", r"C:\ProgramData\Package Cache\{}v1.2", r"C:\PF\InstallShield Installation Information\{}"];
        assert_eq!(found, want.map(|w| w.replace("{}", code)));
        assert!(numbered(&places, "Foo", "1.2").is_empty());
    }
}
