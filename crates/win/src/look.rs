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
    } else if has(&["cache", "-updater", "crashpad", "crashdumps"]) || places.temp.iter().any(|t| path.is_inside(t)) {
        Kind::Cache
    } else if name == "logs" || name == "log" || name.ends_with(".log") {
        Kind::Log
    } else {
        Kind::Settings
    }
}

/// Names that say no more than "files", so they count only in a program folder.
const PERHAPS_YOURS: &[&str] = &["docs", "exports", "my files", "output"];

struct Walk<'a> {
    size: Size,
    user_file: Option<String>,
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
    /// In a program folder, only files changed after this moment can be the user's.
    installed: Option<SystemTime>,
    stop: &'a dyn Fn() -> bool,
}

impl Walk<'_> {
    fn folder(&mut self, path: &Path, in_your_folder: bool) {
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
            if info.is_dir() && !is_link(&info) {
                let is_yours = |list: &[&str]| list.contains(&name.as_str());
                self.folder(&entry.path(), in_your_folder || is_yours(YOUR_FOLDERS) || (self.installed.is_some() && is_yours(PERHAPS_YOURS)));
            } else if info.is_file() {
                self.size.files += 1;
                self.size.bytes += if is_online_only(&info) { 0 } else { info.len() };
                has_old |= !self.is_new(&info);
                if self.looks_like_yours(&name, &info, in_your_folder) {
                    self.user_file.get_or_insert_with(|| entry.file_name().to_string_lossy().into_owned());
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

    fn looks_like_yours(&self, name: &str, info: &Metadata, in_your_folder: bool) -> bool {
        if info.len() == 0 || !self.is_new(info) {
            return false;
        }
        let is_database = ["pg_version", "ibdata1"].contains(&name);
        let end = name.rsplit_once('.').map_or("", |(_, end)| end);
        in_your_folder || is_database || YOUR_FILES.contains(&end) || (self.is_own_place && self.own_ends.contains(end))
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
    pub stop: &'a dyn Fn() -> bool,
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
            facts.running = c.running.iter().find(|r| r.is_same_or_inside(path)).map(|r| r.name().to_string());
            if info.is_dir() {
                let (yours, new_folders) = Default::default();
                let is_own_place = c.program_folder.is_some() || path.key().contains(r"\VIRTUALSTORE\");
                let mut walk = Walk { size, user_file: None, yours, new_folders, own_ends: c.own_ends, is_own_place, odd: false, installed: c.program_folder, stop: c.stop };
                walk.folder(path.as_str().as_ref(), false);
                (size, facts.user_file) = (walk.size.clone(), walk.user_file.take());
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
            }
        }
        Item::Key(key) => {
            let (presence, key) = from_key(Key::open(key));
            facts.presence = presence;
            // In other places the names of the keys below may mean something.
            let is_entry = Places::is_entry(item);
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
        // Both were read from Windows moments ago.
        Item::Task(_) | Item::PathPart(..) => facts.presence = Presence::Present,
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
            places: &places, running: &[], program_folder, own_ends: &ends, app_name: "Foo", publisher: "", stop: &|| false,
        };
        let (facts, _) = look(&Item::Folder(place.clone()), None, &context(Some(old + Duration::from_secs(1))));
        let names: Vec<&str> = facts.keeps.iter().map(WinPath::name).collect();
        assert_eq!((names, facts.user_file), (vec!["mine.foo", "letters"], None));
        // In a data folder, the app's own kind of file is nothing special.
        assert_eq!(look(&Item::Folder(place), None, &context(None)).0.user_file, None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
