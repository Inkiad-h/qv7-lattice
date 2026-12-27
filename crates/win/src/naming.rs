//! What an app and its maker call themselves, and what carries those names.
//! A name alone is never enough to tick something, see the `rules` crate.
use crate::folders::{Folders, full_path};
use crate::pc::{Known, list_files, list_folders, list_keys};
use crate::reg::Key;
use crate::registrations::{START_LISTS, unscramble};
use rules::{App, Claim, Evidence, Hive, Item, RegPath, WinPath, exactly_named, is_general, same_name, starts_with_name};
use std::path::{Path, PathBuf};

pub fn letters(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn add(list: &mut Vec<String>, name: &str) {
    if !is_general(name) && !list.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        list.push(name.into());
    }
}

/// Programs directly in this folder.
pub fn programs_in(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    files.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
}

/// The file names of the app's programs, under which Windows keeps notes.
pub fn programs_of(app: &App) -> Vec<String> {
    const MOST_FOLDERS: usize = 300;
    let mut folders = app.folders.clone();
    let (mut from, mut depth) = (0, 0);
    // The outer folders first, because the main programs are there.
    while from < folders.len() && folders.len() < MOST_FOLDERS && depth < 4 {
        let to = folders.len();
        let below: Vec<WinPath> = folders[from..to].iter().flat_map(list_folders).take(MOST_FOLDERS - to).collect();
        folders.extend(below);
        (from, depth) = (to, depth + 1);
    }
    let folders = folders.into_iter();
    let names = folders.flat_map(|f| programs_in(f.as_str().as_ref()).filter_map(|p| Some(p.file_name()?.to_str()?.to_string())).collect::<Vec<_>>());
    let mut out: Vec<String> = names.filter(|n| !n.to_lowercase().starts_with("unins")).take(80).collect();
    out.sort();
    out.dedup();
    out
}

/// True for `Foo-crashes` and `FooCache` of an app `Foo`: its name and words that say
/// nothing by themselves. `Football` or `Foo Helper` may be somebody else's.
pub fn begins_with(name: &str, app: &str) -> bool {
    let want = letters(&rules::name_without_version(app));
    if want.chars().count() < 5 || is_general(&want) {
        return false;
    }
    let (mut got, mut last, mut rest) = (String::new(), ' ', name.chars());
    while got.len() < want.len() {
        let Some(c) = rest.next() else { return false };
        if c.is_alphanumeric() {
            got.extend(c.to_lowercase());
            last = c;
        }
    }
    let mut words = vec![String::new()];
    let is_whole = rest.as_str().starts_with(|c: char| !c.is_alphanumeric() || (c.is_uppercase() && last.is_lowercase()));
    for c in rest {
        if !c.is_alphanumeric() || (c.is_uppercase() && last.is_lowercase()) {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c.is_alphanumeric()) {
            word.push(c);
        }
        last = c;
    }
    got == want && is_whole && words.iter().all(|w| w.is_empty() || is_general(w))
}

/// Gives the app's names and its makers' names. The app's own programs know
/// some that the list of installed apps does not: VLC media player is `vlc`.
pub fn names_of(app: &App) -> (Vec<String>, Vec<String>) {
    let (mut names, mut makers) = (vec![app.name.clone()], vec![]);
    add(&mut makers, &app.publisher);
    let app_letters = letters(&app.name);
    let places = app.folders.iter().flat_map(|f| ["", "bin", "program", "app"].map(|below| Path::new(f.as_str()).join(below)));
    for folder in places {
        for program in programs_in(&folder).take(20) {
            let stem = program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let (product, company) = crate::version::names(&program);
            // Apps bring programs of others too, such as ffmpeg.
            // "Foo 4" belongs to "Foo Studio 4".
            let begins = |name: &str| {
                let plain = letters(&rules::name_without_version(name));
                plain.chars().count() >= 5 && !is_general(&plain) && app_letters.starts_with(&plain)
            };
            let fits = |name: &str| !is_general(name) && (app_letters.contains(&letters(name)) || begins(name));
            // `foo4.exe` in the folder of "Foo Studio 4" is its program.
            let is_main = begins(stem.trim_end_matches(|c: char| c.is_ascii_digit())) && !makers.iter().any(|m| same_name(m, &stem));
            if !fits(&product) && !same_name(&stem, &app.name) && !is_main {
                continue;
            }
            add(&mut makers, &company);
            if fits(&product) {
                add(&mut names, &product);
            }
            let lower = stem.to_lowercase();
            if !["unins", "setup", "install", "update", "crash", "helper"].iter().any(|w| lower.contains(w)) {
                add(&mut names, &stem);
            }
        }
    }
    (names, makers)
}

/// Where to look for names: folders and files in the data places, and keys
/// below `Software`.
#[derive(Default)]
pub struct DataPlaces {
    pub folders: Vec<WinPath>,
    pub files: Vec<WinPath>,
    pub keys: Vec<RegPath>,
    /// What lies in the folders for temporary files.
    pub temporary: Vec<Item>,
}

impl DataPlaces {
    pub fn read(folders: &Folders) -> DataPlaces {
        let places = &folders.places;
        let shared = places.app_data.iter().chain(&places.program_data).chain(&places.program_files);
        let mut out = DataPlaces { folders: shared.flat_map(list_folders).collect(), ..Default::default() };
        // In the user's own folder, apps use names such as `.foo`. The others are the user's.
        out.folders.extend(places.profile.iter().flat_map(list_folders).filter(|f| f.name().starts_with('.')));
        // Programs that come from Linux share these.
        let shared = [".config", ".cache", r".local\share", r".local\state"];
        out.folders.extend(places.profile.iter().flat_map(|home| shared.iter().filter_map(|s| home.join(s))).flat_map(|f| list_folders(&f)));
        for root in &places.temp {
            out.temporary.extend(list_folders(root).into_iter().map(Item::Folder));
            out.temporary.extend(list_files(root).into_iter().map(Item::File));
        }
        // Shown as the user's own files, and never ticked.
        out.folders.extend(places.user_content.iter().filter(|f| ["Documents", "Saved Games", "Pictures", "Videos", "Music"].contains(&f.name())).flat_map(list_folders));
        out.files.extend(places.app_data.iter().flat_map(list_files));
        // Where programs kept their settings before there was a registry.
        out.files.extend(places.windows.iter().flat_map(list_files).filter(|f| f.key().ends_with(".INI")));
        // The last one is for programs that Windows gives few rights.
        let keys = [(Hive::Machine, "SOFTWARE"), (Hive::Machine, r"SOFTWARE\WOW6432Node"), (Hive::User, "SOFTWARE"), (Hive::User, r"SOFTWARE\AppDataLow\Software")];
        out.keys = keys.into_iter().flat_map(|(hive, path)| list_keys(hive, path)).collect();
        out
    }
}

enum Fit {
    Exact,
    Similar,
    /// It has the maker's name, so the app may have something inside.
    Maker,
    Starts,
    No,
}

fn fit(known: &Known, name: &str) -> Fit {
    let app = &known.installed.app.name;
    // Electron's usual updater keeps its downloads in `foo-updater`.
    let name = name.strip_suffix("-updater").unwrap_or(name);
    if known.names.iter().any(|n| exactly_named(name, n)) {
        Fit::Exact
    } else if !is_general(name) && same_name(name, app) {
        Fit::Similar
    } else if known.makers.iter().any(|m| same_name(m, name) || starts_with_name(m, name)) || starts_with_name(app, name) {
        Fit::Maker
    } else if known.names.iter().any(|n| begins_with(name, n)) {
        Fit::Starts
    } else {
        Fit::No
    }
}

/// The names of what appeared together with the app, wherever that is.
pub fn of_arrived(known: &Known) -> Vec<Claim> {
    let arrived = known.claims.iter().filter(|c| c.evidence == Evidence::SeenArriving);
    // A program's file, or the address of its website.
    let ends = ["exe", "lnk", "url", "app", "com", "io", "net", "org"];
    let sign = |c: &Claim| {
        let name = crate::photo::own_name(&c.item);
        let name = name.rsplit_once('.').filter(|(_, end)| ends.iter().any(|e| end.eq_ignore_ascii_case(e))).map_or(name, |(stem, _)| stem);
        match fit(known, name) {
            Fit::Exact => Some(Claim::new(c.item.clone(), Evidence::SameName)),
            Fit::Starts => Some(Claim::new(c.item.clone(), Evidence::NameStart)),
            _ => None,
        }
    };
    arrived.filter_map(sign).collect()
}

fn fit_inside(known: &Known, outer: &str, inner: &str) -> Fit {
    // .NET names a settings folder after the program: `Foo.exe_Url_abc123`.
    let program = inner.split_once(".exe_").map(|(name, _)| name);
    let exact = |n: &String| exactly_named(inner, n) || exactly_named(&format!("{outer} {inner}"), n) || program.is_some_and(|p| exactly_named(p, n));
    if known.names.iter().any(exact) {
        Fit::Exact
    } else if !is_general(inner) && same_name(inner, &known.installed.app.name) {
        Fit::Similar
    } else if known.names.iter().any(|n| begins_with(inner, n)) {
        Fit::Starts
    } else {
        Fit::No
    }
}

/// For files directly in AppData: `foo.log`, `foorc`, `foo-crash.log`.
fn file_fits(known: &Known, file: &str) -> bool {
    let (stem, end) = file.rsplit_once('.').unwrap_or((file, ""));
    let is_log = end.eq_ignore_ascii_case("log");
    let first = stem.split(['-', '_']).next().filter(|_| is_log);
    let settings = if end.is_empty() { stem.strip_suffix("rc") } else { None };
    let is = |name: &str| known.names.iter().any(|n| exactly_named(name, n));
    is(stem) || first.is_some_and(is) || settings.is_some_and(is)
}

/// When this was made, in thousandths of a second since 1970.
pub fn made_at(path: &Path) -> Option<u64> {
    let made = std::fs::symlink_metadata(path).ok()?.created().ok()?;
    u64::try_from(made.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok()
}

/// True for identities such as `Maker.App`, `Maker.App.Client`, `App` and `App64`.
fn names_app(known: &Known, id: &str) -> bool {
    let is_path = id.contains(['\\', '!', '/']);
    let is = |part: &str| known.names.iter().any(|n| exactly_named(part, n));
    let without_bits = |part: &str| ["64", "32"].iter().any(|bits| part.strip_suffix(bits).is_some_and(is));
    !is_path && id.split('.').any(|part| is(part) || without_bits(part))
}

/// Start history under an identity such as `Maker.App`, which the program chose
/// itself. That says no more than a name does.
pub fn identities(known: &Known) -> Vec<Item> {
    let now = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
    let mut out = Vec::new();
    let mut names = |path: String, is_scrambled: bool| {
        let (Ok(key), Some(at)) = (Key::open_at(Hive::User, &path), RegPath::new(Hive::User, &path)) else { return };
        for (name, _) in key.values() {
            let plain = if is_scrambled { unscramble(&name) } else { name.clone() };
            if names_app(known, &plain) {
                out.push(Item::Value(at.clone(), name));
            }
        }
    };
    names(format!(r"{now}\Search\JumplistData"), false);
    START_LISTS.iter().for_each(|list| names(format!(r"{now}\Explorer\UserAssist\{list}\Count"), true));
    out
}

/// Finds what carries the app's name, and further signs that it is really the app's.
pub fn by_name(known: &Known, folders: &Folders, data: &DataPlaces) -> Vec<Claim> {
    use Evidence::*;
    let own = &known.installed.app.folders;
    let mut out: Vec<Claim> = Vec::new();
    let mut keep = |item: Item, fit: Fit, under_maker: bool| {
        let is_exact = matches!(fit, Fit::Exact);
        let mentions = match &item {
            _ if !is_exact && !matches!(fit, Fit::Similar) => false,
            Item::Key(key) => key_mentions(key, own, folders),
            Item::Folder(folder) => is_exact && crate::corners::settings_files(folder.as_str().as_ref()).take(30).any(|f| file_mentions(&f, own)),
            Item::File(file) => is_exact && file.key().ends_with(".INI") && file_mentions(file.as_str().as_ref(), own),
            _ => false,
        };
        let fits = matches!(&item, Item::Folder(f) if is_exact && known.engine.is_some_and(|e| e.made(f.as_str().as_ref())));
        let signs = [
            (is_exact, SameName), (is_exact && under_maker, UnderMaker), (mentions, MentionsApp), (fits, ContentsFit),
            (is_exact || matches!(fit, Fit::Similar), SimilarName), (matches!(fit, Fit::Starts), NameStart),
        ];
        out.extend(signs.into_iter().filter(|s| s.0).map(|s| Claim::new(item.clone(), s.1)));
    };
    // The maker's full name, and not a word that also begins the app's name.
    let is_maker = |name: &str| known.makers.iter().any(|m| same_name(m, name)) && !known.names.iter().any(|n| same_name(n, name));
    for folder in &data.folders {
        match fit(known, folder.name()) {
            Fit::Maker => list_folders(folder).into_iter().for_each(|f| {
                let fit = fit_inside(known, folder.name(), f.name());
                keep(Item::Folder(f), fit, is_maker(folder.name()));
            }),
            fit => keep(Item::Folder(folder.clone()), fit, false),
        }
    }
    for key in &data.keys {
        match fit(known, key.name()) {
            Fit::Maker => list_keys(key.hive(), key.as_str()).into_iter().for_each(|k| {
                let fit = fit_inside(known, key.name(), k.name());
                keep(Item::Key(k), fit, is_maker(key.name()));
            }),
            fit => keep(Item::Key(key.clone()), fit, false),
        }
    }
    data.files.iter().filter(|f| file_fits(known, f.name())).for_each(|f| keep(Item::File(f.clone()), Fit::Exact, false));
    identities(known).into_iter().for_each(|item| keep(item, Fit::Exact, false));
    for item in &data.temporary {
        let name = item.path().map_or("", WinPath::name);
        keep(item.clone(), fit(known, name.rsplit_once('.').map_or(name, |(stem, _)| stem)), false);
    }
    out
}

fn key_mentions(key: &RegPath, own: &[WinPath], folders: &Folders) -> bool {
    let Ok(key) = Key::open(key) else { return false };
    let leads_in = |key: &Key| {
        key.values().iter().filter_map(|(_, data)| folders.program_in(data.text()?, false).or_else(|| full_path(data.text()?)))
            .any(|p| own.iter().any(|f| p.is_same_or_inside(f)))
    };
    leads_in(&key) || key.names().iter().take(50).any(|n| key.sub(n).is_ok_and(|k| leads_in(&k)))
}

/// True when a small settings file names the app's program folder.
fn file_mentions(file: &Path, own: &[WinPath]) -> bool {
    let is_small = std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() < 512 << 10);
    is_small && std::fs::read(file).is_ok_and(|raw| own.iter().any(|f| mentions(&raw, f)))
}

fn mentions(raw: &[u8], folder: &WinPath) -> bool {
    // Zeros are dropped so that UTF-16 reads like plain text.
    let text: Vec<u8> = raw.iter().filter(|b| **b != 0).map(|b| if *b == b'/' { b'\\' } else { b.to_ascii_lowercase() }).collect();
    let text = String::from_utf8_lossy(&text).replace(r"\\", r"\");
    let folder = folder.as_str().to_ascii_lowercase();
    let ends = |rest: &str| !rest.starts_with(|c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    text.match_indices(&folder).any(|(at, _)| ends(&text[at + folder.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_named_after_the_app() {
        let app = App { name: "Krita (x64) 5.3 (git bd6e8d0)".into(), ..Default::default() };
        let installed = crate::Installed { app, source: crate::Source::Store { family: String::new() }, hidden: false, changed: 0, helper: false };
        let known = Known { installed, claims: vec![], names: vec!["krita".into()], makers: vec![], engine: None, ids: vec![], since: None, programs: vec![], stated: vec![] };
        assert!(["Kde.Krita", "krita.KritaApplication", "KDE.Krita.Client", "Krita", "Krita64"].iter().all(|id| names_app(&known, id)));
        assert!(!["Krita Tools", "KritaTools", r"C:\Krita.exe", "Kde.KritaTools", "Foo.Client", "krita!App", "64", "Krita2"].iter().any(|id| names_app(&known, id)));
        for name in ["krita.log", "kritarc", "krita-sysinfo.log", "krita.ini"] {
            assert!(file_fits(&known, name), "{name}");
        }
        for name in ["kritadisplayrc", "krita-notes.txt", "recently-used.xbel", "kr.log", ""] {
            assert!(!file_fits(&known, name), "{name}");
        }
    }

    #[test]
    fn what_arrived_with_the_apps_name() {
        let app = App { name: "Krita".into(), ..Default::default() };
        let installed = crate::Installed { app, source: crate::Source::Store { family: String::new() }, hidden: false, changed: 0, helper: false };
        let sign_of = |name: &str| {
            let item = Item::Key(RegPath::new(Hive::Machine, &format!(r"SOFTWARE\{name}")).unwrap());
            let claims = vec![Claim::new(item, Evidence::SeenArriving)];
            let known = Known { installed: installed.clone(), claims, names: vec!["Krita".into()], makers: vec![], engine: None, ids: vec![], since: None, programs: vec![], stated: vec![] };
            of_arrived(&known).first().map(|c| c.evidence)
        };
        for name in ["krita", "krita.org", "Krita.exe"] {
            assert_eq!(sign_of(name), Some(Evidence::SameName), "{name}");
        }
        for name in ["org", "Kritarium.org", "other.org"] {
            assert_eq!(sign_of(name), None, "{name}");
        }
    }

    #[test]
    fn beginnings_of_names() {
        for name in ["Krita-crashes", "KritaCache", "krita_tmp", "Krita 5 backup", "krita_screenshots"] {
            assert!(begins_with(name, "Krita (x64) 5.3"), "{name}");
        }
        for name in ["Krita", "kritadisplay", "KRITAX", "My Krita", "Kri", "", "Krita Helper", "KritaBrushes", "krita-cache-foo"] {
            assert!(!begins_with(name, "Krita (x64) 5.3"), "{name}");
        }
        assert!(!begins_with("git-tools", "Git") && !begins_with("Browser-data", "Browser"));
    }

    #[test]
    fn a_mention_must_be_the_whole_folder_name() {
        let folder = WinPath::parse(r"C:\Program Files\Foo").unwrap();
        assert!(mentions(br#"{"path": "C:\\Program Files\\Foo\\foo.exe"}"#, &folder));
        assert!(mentions(b"home=c:/program files/foo", &folder));
        let wide: Vec<u8> = r"X=C:\Program Files\Foo\a".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(mentions(&wide, &folder));
        assert!(!mentions(br"C:\Program Files\Foo Bar\foo.exe", &folder));
        assert!(!mentions(br"C:\Program Files\Foobar", &folder));
    }
}
