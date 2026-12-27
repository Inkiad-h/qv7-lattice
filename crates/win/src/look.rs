//! Looks at one item: is it there, how big is it, and what does it hold?
use crate::reg::{Key, Problem};
use rules::{Facts, Item, Kind, Places, Presence, WinPath, same_name};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Storage::FileSystem::*;

/// Cloud files that are not on this PC. Opening one would download it.
pub fn is_online_only(info: &Metadata) -> bool {
    info.file_attributes() & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_OFFLINE) != 0
}

pub fn is_link(info: &Metadata) -> bool {
    info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// File types people make themselves and would miss.
const YOUR_FILES: &[&str] = &[
    "3dm", "accdb", "ai", "als", "aup3", "blend", "c4d", "cdr", "cpr", "doc", "docm", "docx", "drp", "dwg", "eml", "f3d", "fig",
    "flp", "indd", "kdbx", "key", "kra", "ma", "max", "mb", "mbox", "mdb", "msf", "numbers", "odp", "ods", "odt", "one", "ovpn",
    "pages", "pfx", "ppt", "pptm", "pptx", "prproj", "psb", "psd", "pst", "ptx", "qcow2", "rtf", "sav", "sketch", "skp",
    "sldprt", "vdi", "veg", "vhd", "vhdx", "vmdk", "xcf", "xls", "xlsm", "xlsx",
    // Databases of servers that people run on their own PC.
    "frm", "ibd", "ldf", "mdf", "myd", "wt",
];

/// Folder names that usually hold things people made.
const YOUR_FOLDERS: &[&str] = &[
    "backups", "documents", "my games", "my projects", "notes", "projects", "recordings", "save", "saved", "savedgames", "savegames",
    "saves", "screenshots", "userdata", "vault", "vaults", "wallet", "wallets", "workspaces",
];
/// Programs also keep their own old settings under these names.
const PERHAPS_THE_PROGRAMS: &[&str] = &["backups", "saved"];
const SETTINGS_FILES: &[&str] = &["cfg", "conf", "ini", "log", "tmp"];
/// Nobody needs a temporary file for longer than this.
const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub bytes: u64,
    pub files: u64,
    /// Some folders could not be read, so the size is only a lower limit.
    pub partial: bool,
}

pub fn presence(result: std::io::Result<Metadata>) -> (Presence, Option<Metadata>) {
    match result {
        Ok(info) => (Presence::Present, Some(info)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Presence::Missing, None),
        Err(_) => (Presence::Unreadable, None),
    }
}

/// Only certain when the drive itself is there. An unplugged drive is not a removed app.
pub fn file_presence(path: &WinPath) -> (Presence, Option<Metadata>) {
    let found = presence(std::fs::symlink_metadata(path.as_str()));
    if found.0 == Presence::Missing && std::fs::metadata(format!(r"{}\", &path.as_str()[..2])).is_err() {
        return (Presence::Unreadable, None);
    }
    found
}

fn guess_kind(places: &Places, path: &WinPath, is_program: bool) -> Kind {
    let name = path.name().to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if is_program || places.program_files.iter().any(|p| path.is_inside(p)) {
        Kind::Program
    } else if places.is_made_again(&Item::Folder(path.clone())) || has(&["cache", "-updater", "crashpad", "crashdumps"]) || places.temp.iter().any(|t| path.is_inside(t)) {
        Kind::Cache
    } else if name == "logs" || name == "log" || name.ends_with(".log") {
        Kind::Log
    } else {
        Kind::Settings
    }
}

/// The name of a folder around this one, or its own, that usually holds what people
/// made. Only counts inside the places for data, because `D:\Projects\Foo` says
/// nothing about `Foo`.
fn your_folder_of(places: &Places, path: &WinPath) -> Option<String> {
    let roots = places.app_data.iter().chain(&places.program_data).chain(&places.profile);
    let below = roots.filter(|root| path.is_inside(root)).max_by_key(|root| root.as_str().len()).and_then(|root| path.as_str().get(root.as_str().len()..))?;
    let names: Vec<String> = below.split('\\').map(str::to_lowercase).filter(|n| YOUR_FOLDERS.contains(&n.as_str())).collect();
    names.iter().find(|n| !PERHAPS_THE_PROGRAMS.contains(&n.as_str())).or(names.first()).cloned()
}

/// Where people keep the history of what they write.
const HISTORIES: &[&str] = &[".git", ".hg", ".svn"];

/// True outside the places where apps keep things. In those, an app may have fetched
/// such a folder itself, for example a plug-in.
fn may_hold_projects(places: &Places, path: &WinPath) -> bool {
    let of_apps = [&places.app_data, &places.program_data, &places.program_files, &places.temp];
    !of_apps.into_iter().flatten().any(|p| path.is_same_or_inside(p))
}

/// The folder with the history of a project around this place. Whoever builds an app
/// has it registered from there, and all of it is their work.
fn project_around(path: &WinPath) -> Option<PathBuf> {
    Path::new(path.as_str()).ancestors().take(20).flat_map(|p| HISTORIES.iter().map(|h| p.join(h))).find(|p| p.exists())
}

/// Names that say no more than "files", so they count only in a program folder.
const PERHAPS_YOURS: &[&str] = &["docs", "exports", "my files", "output"];

struct Walk<'a> {
    size: Size,
    user_file: Option<PathBuf>,
    /// When anything in it was last made or changed.
    newest: Option<SystemTime>,
    /// In a program folder: what is the user's, and folders made after the app.
    yours: Vec<PathBuf>,
    new_folders: Vec<PathBuf>,
    /// The app's own kinds of document, in small letters.
    own_ends: &'a BTreeSet<String>,
    /// People saved documents in the program folder of old programs. Windows may
    /// have put them into its copy of that folder.
    is_own_place: bool,
    /// Something that is not a normal file or folder, such as a link.
    odd: bool,
    /// A project of the user could be here.
    has_projects: bool,
    /// In a program folder, only files changed after this moment can be the user's.
    installed: Option<SystemTime>,
    stop: &'a dyn Fn() -> bool,
}

impl Walk<'_> {
    /// `yours` is the name of the folder around this one that usually holds what
    /// people made.
    fn folder(&mut self, path: &Path, your_folder: Option<&str>) {
        let (mut yours, mut has_old) = (vec![], false);
        if (self.stop)() {
            self.size.partial = true;
            return;
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            self.size.partial = true;
            return;
        };
        for entry in entries {
            let Ok((entry, info)) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
                self.size.partial = true;
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_lowercase();
            self.newest = self.newest.into_iter().chain(info.modified()).chain(info.created()).max();
            if self.has_projects && HISTORIES.contains(&name.as_str()) {
                self.user_file.get_or_insert_with(|| entry.path());
            }
            if info.is_dir() && !is_link(&info) {
                let is_yours = |list: &[&str]| list.contains(&name.as_str());
                let is_yours = is_yours(YOUR_FOLDERS) || (self.installed.is_some() && is_yours(PERHAPS_YOURS));
                // A folder such as `saves` counts more than `saved` around it.
                let weak = your_folder.is_none_or(|f| PERHAPS_THE_PROGRAMS.contains(&f));
                // Apps that show web pages keep the browser's own files in `UserData\EBWebView`.
                let around = your_folder.filter(|f| !(*f == "userdata" && name == "ebwebview"));
                self.folder(&entry.path(), if is_yours && weak { Some(&name) } else { around });
            } else if info.is_file() {
                self.size.files += 1;
                self.size.bytes += if is_online_only(&info) { 0 } else { info.len() };
                has_old |= !self.is_new(&info);
                if self.looks_like_yours(&name, &info, your_folder) {
                    self.user_file.get_or_insert_with(|| entry.path());
                    if self.installed.is_some() {
                        yours.push(entry.path());
                    }
                }
            } else {
                self.odd = true;
            }
        }
        if self.installed.is_some() && !has_old {
            self.new_folders.push(path.into());
        }
        self.yours.extend(yours);
    }

    /// Written after the app was installed. The clock of a copied file starts anew.
    fn is_new(&self, info: &Metadata) -> bool {
        let after = |time: std::io::Result<SystemTime>, limit: SystemTime| time.is_ok_and(|t| t > limit);
        self.installed.is_none_or(|installed| after(info.modified(), installed) || after(info.created(), installed + Duration::from_secs(120)))
    }

    fn looks_like_yours(&self, name: &str, info: &Metadata, your_folder: Option<&str>) -> bool {
        if info.len() == 0 || !self.is_new(info) {
            return false;
        }
        let is_database = ["pg_version", "ibdata1"].contains(&name);
        let end = name.rsplit_once('.').map_or("", |(_, end)| end);
        let is_old_settings = |folder: &str| PERHAPS_THE_PROGRAMS.contains(&folder) && SETTINGS_FILES.contains(&end);
        your_folder.is_some_and(|f| !is_old_settings(f)) || is_database || YOUR_FILES.contains(&end) || (self.is_own_place && self.own_ends.contains(end))
    }

    /// What must stay when the program folder goes, or nothing if that is unclear.
    /// Somebody who saves one file here may have made whole folders here.
    fn keeps(mut self, program: &WinPath) -> Option<Vec<WinPath>> {
        if self.yours.is_empty() {
            return Some(vec![]);
        }
        let is_junk = |p: &Path| p.file_name().is_some_and(|n| ["cache", "log", "temp"].iter().any(|w| n.to_string_lossy().to_lowercase().contains(w)));
        self.yours.extend(self.new_folders.into_iter().filter(|f| !is_junk(f)));
        let mut all: Vec<WinPath> = self.yours.iter().map(|p| WinPath::parse(p.to_str()?)).collect::<Option<_>>()?;
        all.sort();
        all.dedup();
        let outer: Vec<WinPath> = all.iter().filter(|p| !all.iter().any(|o| p.is_inside(o))).cloned().collect();
        (outer.len() <= 200 && !outer.contains(program)).then_some(outer)
    }
}

/// What the caller already knows, so that it is not looked up for every item.
pub struct Context<'a> {
    pub places: &'a Places,
    /// Programs running now, by file.
    pub running: &'a [WinPath],
    /// The item is the app's own program folder, installed at this time.
    pub program_folder: Option<SystemTime>,
    pub own_ends: &'a BTreeSet<String>,
    pub app_name: &'a str,
    pub publisher: &'a str,
    /// The item was not there before the app was installed or removed.
    pub arrived: bool,
    pub stop: &'a dyn Fn() -> bool,
}

fn is_long_ago(time: Option<SystemTime>) -> bool {
    time.is_some_and(|t| t.elapsed().is_ok_and(|age| age > A_DAY))
}

pub fn look(item: &Item, kind: Option<Kind>, c: &Context) -> (Facts, Size) {
    let mut facts = Facts { kind: kind.unwrap_or(Kind::Registration), ..Default::default() };
    let mut size = Size::default();
    let from_key = |result: Result<Key, Problem>| match result {
        Ok(key) => (Presence::Present, Some(key)),
        Err(Problem::Missing) => (Presence::Missing, None),
        Err(Problem::Refused) => (Presence::Unreadable, None),
    };
    match item {
        Item::Folder(path) | Item::File(path) => {
            let (presence, info) = file_presence(path);
            facts.presence = presence;
            let Some(info) = info else { return (facts, size) };
            facts.is_link = is_link(&info);
            facts.kind = kind.unwrap_or_else(|| guess_kind(c.places, path, c.program_folder.is_some()));
            if facts.is_link {
                return (facts, size);
            }
            let has_projects = c.program_folder.is_none() && may_hold_projects(c.places, path);
            if has_projects && let Some(history) = project_around(path) {
                facts.user_file = Some(history.to_string_lossy().into_owned());
            }
            facts.running = c.running.iter().find(|r| r.is_same_or_inside(path)).map(|r| r.name().to_string());
            if info.is_dir() {
                let (yours, new_folders) = Default::default();
                let is_own_place = c.program_folder.is_some() || path.key().contains(r"\VIRTUALSTORE\");
                let mut walk = Walk { size, user_file: None, newest: info.modified().ok(), yours, new_folders, own_ends: c.own_ends, is_own_place, odd: false, has_projects, installed: c.program_folder, stop: c.stop };
                let outer = your_folder_of(c.places, path).filter(|_| c.program_folder.is_none());
                walk.folder(path.as_str().as_ref(), outer.as_deref());
                size = walk.size.clone();
                facts.user_file = walk.user_file.take().map(|file| file.strip_prefix(path.as_str()).unwrap_or(&file).to_string_lossy().into_owned()).or(facts.user_file);
                facts.rests = !size.partial && is_long_ago(walk.newest);
                facts.is_empty = !walk.odd && size.files == 0 && !size.partial;
                if c.program_folder.is_some()
                    && let Some(keeps) = walk.keeps(path)
                {
                    (facts.keeps, facts.user_file) = (keeps, None);
                }
                if c.program_folder.is_some() {
                    facts.other_program = other_program(path, c);
                }
            } else {
                size = Size { bytes: info.len(), files: 1, partial: false };
                facts.rests = is_long_ago(info.modified().ok().max(info.created().ok()));
                let end = path.name().rsplit_once('.').map_or("", |(_, end)| end).to_lowercase();
                if c.places.is_temporary(item) && YOUR_FILES.contains(&end.as_str()) {
                    facts.user_file = Some(path.name().into());
                }
            }
        }
        Item::Key(key) => {
            let (presence, key) = from_key(Key::open(key));
            facts.presence = presence;
            // In other places the names of the keys below may mean something, unless
            // they came with the app as well.
            let is_entry = Places::is_entry(item) || c.arrived;
            facts.is_empty = key.is_some_and(|k| (is_entry || k.names_checked() == (vec![], true)) && k.is_hollow());
        }
        Item::Value(key, name) => {
            let (presence, key) = from_key(Key::open(key));
            facts.presence = match key {
                Some(key) if key.get("", name).is_none() => Presence::Missing,
                _ => presence,
            };
        }
        Item::Service(name) => {
            let path = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
            facts.presence = from_key(Key::open_at(rules::Hive::Machine, &path)).0;
        }
        // These were read from Windows moments ago.
        Item::Task(_) | Item::PathPart(..) | Item::Package(_) => facts.presence = Presence::Present,
    }
    (facts, size)
}

/// In a folder the user picked, such as `D:\Tools`, several programs may live
/// side by side. Finds one that is not this app's, by its name and publisher.
fn other_program(folder: &WinPath, c: &Context) -> Option<String> {
    let usual = c.places.program_files.iter().chain(&c.places.app_data).any(|p| folder.is_inside(p));
    if usual {
        return None;
    }
    let below = std::fs::read_dir(folder.as_str()).ok()?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
    for inner in below.take(200) {
        let Ok(files) = std::fs::read_dir(inner.path()) else { continue };
        let program = files.flatten().map(|f| f.path()).find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")));
        let Some(program) = program else { continue };
        let (product, company) = crate::version::names(&program);
        let ours = same_name(&product, c.app_name) || (!company.is_empty() && same_name(&company, c.publisher));
        if !ours && !(product.is_empty() && company.is_empty()) {
            return Some(program.file_name()?.to_string_lossy().into_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_that_hold_what_people_made() {
        let at = |path: &str| WinPath::parse(path).unwrap();
        let places = Places { app_data: vec![at(r"C:\Users\Ana\AppData\Roaming")], profile: vec![at(r"C:\Users\Ana")], ..Default::default() };
        let name = |path: &str| your_folder_of(&places, &at(path));
        assert_eq!(name(r"C:\Users\Ana\AppData\Roaming\Foo\Backups").as_deref(), Some("backups"));
        assert_eq!(name(r"C:\Users\Ana\AppData\Roaming\Foo\Saved\saves\1").as_deref(), Some("saves"));
        assert_eq!(name(r"C:\Users\Ana\.foo\vault").as_deref(), Some("vault"));
        assert_eq!((name(r"C:\Users\Ana\AppData\Roaming\Foo\Cache"), name(r"D:\Projects\Foo\data")), (None, None));
    }

    #[test]
    fn old_settings_are_no_work_of_the_user() {
        let folder = std::env::temp_dir().join(format!("look-settings-{}", std::process::id()));
        let (places, ends) = (Places::default(), BTreeSet::new());
        let context = Context {
            places: &places, running: &[], program_folder: None, own_ends: &ends, app_name: "Foo", publisher: "", arrived: false, stop: &|| false,
        };
        let finds = |file: &str| {
            let _ = std::fs::remove_dir_all(&folder);
            let file = folder.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
            let (facts, _) = look(&Item::Folder(WinPath::parse(folder.to_str().unwrap()).unwrap()), None, &context);
            assert!(!facts.rests && !facts.is_empty);
            facts.user_file
        };
        for file in [r"Backups\user.123.cfg", r"Saved\Config\Windows\Manifest.ini", r"config\foo.json"] {
            assert_eq!(finds(file), None, "{file}");
        }
        for file in [r"Backups\letter.txt", r"Saved\SaveGames\slot1.ini", r"Saved\saves\1.cfg", r"vault\foo.cfg", r"foo\plan.docx"] {
            assert_eq!(finds(file).as_deref(), Some(file));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Found in the test lab: a built-in browser calls its own folder `UserData`.
    #[test]
    fn a_built_in_browser_holds_no_files_of_the_user() {
        let folder = std::env::temp_dir().join(format!("web-{}", std::process::id()));
        let write = |name: &str| {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        };
        let (places, ends) = (Places::default(), BTreeSet::new());
        let context = Context { places: &places, running: &[], program_folder: None, own_ends: &ends, app_name: "Foo", publisher: "", arrived: true, stop: &|| false };
        let place = WinPath::parse(folder.to_str().unwrap()).unwrap();
        let finds = || look(&Item::Folder(place.clone()), None, &context).0.user_file;
        write(r"WebView2\UserData\EBWebView\component_crx_cache\metadata.json");
        assert_eq!(finds(), None);
        write(r"WebView2\UserData\EBWebView\letter.docx");
        assert!(finds().is_some_and(|f| f.ends_with("letter.docx")));
        std::fs::remove_file(folder.join(r"WebView2\UserData\EBWebView\letter.docx")).unwrap();
        write(r"saves\EBWebView\1.json");
        assert!(finds().is_some(), "only the browser's own folder is meant");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Found on a PC where the app itself is written: its source code was safe to remove.
    #[test]
    fn a_project_is_the_users() {
        let folder = std::env::temp_dir().join(format!("look-project-{}", std::process::id()));
        std::fs::create_dir_all(folder.join(r"app\src")).unwrap();
        std::fs::create_dir_all(folder.join(r"app\.git")).unwrap();
        for file in [r"app\src\main.rs", r"app\.git\HEAD"] {
            std::fs::write(folder.join(file), "x").unwrap();
        }
        let at = |path: &str| WinPath::parse(folder.join(path).to_str().unwrap()).unwrap();
        let (places, ends) = (Places::default(), BTreeSet::new());
        let finds = |places: &Places, item: Item| {
            let context = Context { places, running: &[], program_folder: None, own_ends: &ends, app_name: "Foo", publisher: "", arrived: false, stop: &|| false };
            look(&item, None, &context).0.user_file
        };
        assert_eq!(finds(&places, Item::Folder(at("app"))).as_deref(), Some(".git"));
        for inside in [Item::Folder(at(r"app\src")), Item::File(at(r"app\src\main.rs"))] {
            assert!(finds(&places, inside).is_some_and(|f| f.ends_with(r"app\.git")));
        }
        // An app fetched it itself.
        let fetched = Places { app_data: vec![at("")], ..Default::default() };
        assert_eq!(finds(&fetched, Item::Folder(at("app"))), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Letters saved in the program folder, beside samples that came with the app.
    #[test]
    fn finds_the_users_files_in_a_program_folder() {
        let folder = std::env::temp_dir().join(format!("look-{}", std::process::id()));
        let write = |name: &str| {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        };
        let old_files = ["foo.exe", r"samples\letter.foo", r"docs\help.txt"];
        old_files.iter().for_each(|f| write(f));
        // The entry in the list of installed apps is written at the end.
        let installed = SystemTime::now();
        let old = installed - Duration::from_secs(60);
        let age = |name: &str| std::fs::File::options().write(true).open(folder.join(name)).unwrap().set_modified(old).unwrap();
        old_files.iter().for_each(|f| age(f));
        ["foo.log", r"letters\mum.foo", r"letters\old\aunt.xyz", r"docs\mine.foo", r"cache\1.bin"].iter().for_each(|f| write(f));
        // Only the clock of the old files is older than the installation.
        let place = WinPath::parse(folder.to_str().unwrap()).unwrap();
        let (places, ends) = (Places::default(), BTreeSet::from(["foo".to_string()]));
        let context = |program_folder| Context {
            places: &places, running: &[], program_folder, own_ends: &ends, app_name: "Foo", publisher: "", arrived: false, stop: &|| false,
        };
        let (facts, _) = look(&Item::Folder(place.clone()), None, &context(Some(old + Duration::from_secs(1))));
        let names: Vec<&str> = facts.keeps.iter().map(WinPath::name).collect();
        assert_eq!((names, facts.user_file), (vec!["mine.foo", "letters"], None));
        // In a data folder, the app's own kind of file is nothing special.
        assert_eq!(look(&Item::Folder(place), None, &context(None)).0.user_file, None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
