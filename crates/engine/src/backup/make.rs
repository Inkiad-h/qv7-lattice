//! Makes a backup: finds out what belongs to each app, and packs it. Nothing on the PC
//! is changed for that.
use super::spots::{Place, Spots};
use super::{ABOUT, About, ENTRIES, Entries, FORMAT, LOGO, Part, Piece, Planned, Recent, Saved, VERSION, links, user_number};
use crate::Work;
use crate::app::Origin;
use crate::list::{Again, Listed};
use crate::{details, picture, updates, when};
use remove::Problem;
use remove::registry::{self, Tree};
use rules::{Hive, Item, Kind, Places, Rating, WinPath};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use win::{Found, Installed, Known, Pc, Source};
use zip::write::{PreparedZipFile, SimpleFileOptions};
use zip::{CompressionMethod, DateTime, ZipWriter};

/// What the user wants in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choices {
    /// Settings, sign-ins and other data.
    pub data: bool,
    /// Pictures, saved games and the like, from the user's own folders.
    pub own: bool,
    /// Also the apps that OCD can install again.
    pub copies: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices { data: true, own: true, copies: false }
    }
}

/// How an app comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// OCD installs it again, in its newest version.
    Again,
    /// The app itself is in the file.
    Copied,
    /// Steam or Epic installs it.
    Launcher,
    /// The user gets it from its website.
    Yourself,
}

/// How far it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Making {
    Looking { done: usize, of: usize },
    /// The app with this place in the list, and how much of everything is packed.
    Saving { app: usize, bytes: u64, of: u64 },
}

/// A file that is not in the backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missed {
    pub app: usize,
    pub path: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub note: Recent,
    pub missed: Vec<Missed>,
}

const LINK: u32 = 0x400;
/// Cloud files that are not on this PC. Reading one would download it.
const ELSEWHERE: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
/// Smaller files are packed by several threads, each in memory.
const LARGE: u64 = 64 << 20;
/// How much of them may be in memory at the same time.
const ROOM: u64 = 256 << 20;
/// Folders that programs fill again by themselves. A name with `cache` in it is one too.
const MADE_AGAIN: &[&str] = &["blob_storage", "crash reports", "crashdumps", "crashes", "crashpad", "log", "logs", "temp", "tempstate", "tmp"];
/// These are packed already, so trying again only takes time.
const PACKED: &[&str] = &[
    "7z", "appx", "avi", "avif", "br", "bz2", "cab", "crx", "docx", "flac", "gif", "gz", "heic", "jar", "jpeg", "jpg", "m4a", "m4v", "mkv", "mov", "mp3",
    "mp4", "msix", "nupkg", "ogg", "opus", "png", "pptx", "rar", "vsix", "webm", "webp", "whl", "woff2", "xlsx", "xz", "zip", "zst",
];
const HISTORIES: &[&str] = &[".git", ".hg", ".svn"];
/// Windows makes these for every Store app. The others in there are its own.
const OF_STORE_APPS: &[&str] = &["LocalCache", "LocalState", "RoamingState", "Settings"];
const WINDOWS_VERBS: &[&str] = &["EDIT", "EXPLORE", "FIND", "OPEN", "OPENAS", "OPENNEWWINDOW", "PRINT", "PRINTTO", "RUNAS", "RUNASUSER"];

/// True for what may come back into the registry, whoever wrote the file. What starts by
/// itself, belongs to Windows, or changes how it opens files, never comes from a backup.
pub(super) fn may_come(places: &Places, item: &Item, part: Part) -> bool {
    let Some(key) = item.reg() else { return false };
    let names: Vec<&str> = key.key().split('\\').skip(1).filter(|n| *n != "WOW6432NODE").collect();
    // A file type may also be opened with this app. That takes nothing from the others.
    if let (Item::Value(..), ["SOFTWARE", "CLASSES", end, "OPENWITHPROGIDS"]) = (item, names.as_slice()) {
        return part == Part::Program && end.starts_with('.');
    }
    let is_program = part == Part::Program;
    let is_fine = match names.as_slice() {
        ["SOFTWARE", "MICROSOFT", "WINDOWS", "CURRENTVERSION", "UNINSTALL" | "APP PATHS", _] => is_program,
        ["SOFTWARE", "MICROSOFT" | "POLICIES", ..] | ["SOFTWARE", "CLASSES", "VIRTUALSTORE" | "LOCAL SETTINGS", ..] => false,
        ["SOFTWARE", "CLASSES", class, "SHELL", verb, ..] => is_program && !(Places::is_shared_class(class) && WINDOWS_VERBS.contains(verb)),
        ["SOFTWARE", "CLASSES" | "CLIENTS" | "REGISTEREDAPPLICATIONS", ..] => is_program,
        ["SOFTWARE", _, ..] => true,
        _ => false,
    };
    is_fine && places.check(item).is_none()
}

/// The place of a file or folder with data, and whether it is the user's own work. This
/// is asked again when it comes back.
pub(super) fn part_of(places: &Places, spots: &Spots, item: &Item) -> Option<(Part, Place, String)> {
    let path = item.path()?;
    let (place, more) = spots.split(path)?;
    let first = more.split('\\').next().unwrap_or_default().to_lowercase();
    let part = match place {
        _ if place.is_of_people() => return Some((Part::Own, place, more)),
        Place::Programs | Place::Programs32 | Place::StartMenu | Place::SharedStartMenu | Place::SharedDesktop => return None,
        Place::Home if !first.starts_with('.') => Part::Own,
        // What installers keep for themselves.
        _ if ["package cache", "downloaded installations", "programs"].contains(&first.as_str()) => return None,
        _ => Part::Data,
    };
    places.check(item).is_none().then_some((part, place, more))
}

/// Without who may use it, because the other PC has other users.
fn plain(mut tree: Tree) -> Tree {
    tree.rights.clear();
    tree.below = tree.below.into_iter().map(plain).collect();
    tree
}

/// True when the app is whole in its own folders, so that a copy of them works. It must
/// have an uninstaller and a shortcut there, and nothing that Windows itself loads.
fn can_copy(app: &Installed, pc: &Pc, spots: &Spots) -> bool {
    let own = &app.app.folders;
    let is_in = |path: &WinPath| own.iter().any(|f| path.is_same_or_inside(f));
    let is_known = |f: &WinPath| {
        let place = spots.split(f).map(|(place, _)| place);
        matches!(place, Some(Place::Programs | Place::Programs32 | Place::Local | Place::Roaming)) && pc.folders.places.check(&Item::Folder(f.clone())).is_none()
    };
    let is_start = |item: &Item| matches!(item, Item::File(link) if link.key().ends_with(".LNK"));
    matches!(app.source, Source::Desktop { msi_product: None, .. })
        && !own.is_empty()
        && own.iter().all(is_known)
        && app.uninstaller(&pc.folders).is_some_and(|u| is_in(&u))
        && pc.registrations.iter().any(|r| is_start(&r.item) && is_in(&r.target))
        && !pc.registrations.iter().any(|r| matches!(r.item, Item::Service(_)) && is_in(&r.target))
}

fn way_of(app: &Listed, again: Option<&Again>, can_copy: bool, copies: bool) -> Way {
    match (again, app.app.origin) {
        (Some(Again::Winget(_) | Again::Store(_)), _) if !(copies && can_copy) => Way::Again,
        (Some(Again::Steam(_)), _) | (_, Origin::Steam | Origin::Epic) => Way::Launcher,
        _ if can_copy => Way::Copied,
        _ => Way::Yourself,
    }
}

/// One file or folder that goes into the backup.
pub(super) struct Entry {
    app: usize,
    name: String,
    /// Nothing for an empty folder.
    path: Option<WinPath>,
    bytes: u64,
    /// When it was changed, as Windows counts.
    time: u64,
}

/// What was found of one app.
#[derive(Default)]
pub(super) struct Load {
    pub saved: Saved,
    pub entries: Entries,
    pub files: Vec<Entry>,
    pub logo: Option<Vec<u8>>,
    pub missed: Vec<Missed>,
}

fn long(path: &WinPath) -> String {
    format!(r"\\?\{path}")
}

struct Walk<'a> {
    load: &'a mut Load,
    app: usize,
    /// The folder of the app in the file, and the piece's place in it.
    around: String,
    part: Part,
    /// Folders of the program itself, which are no data.
    leave: &'a [WinPath],
    /// Somebody's project is no data of an app that only knows it.
    finds_project: bool,
    has_driver: bool,
    bytes: u64,
    stop: &'a AtomicBool,
}

impl Walk<'_> {
    fn miss(&mut self, path: &str, why: String) {
        self.load.missed.push(Missed { app: self.app, path: path.into(), why });
    }

    fn is_made_again(&self, name: &str) -> bool {
        // A Store app has its data in one of these too.
        self.part == Part::Data && ((name.contains("cache") && name != "localcache") || MADE_AGAIN.contains(&name))
    }

    fn file(&mut self, path: WinPath, more: &str, info: &std::fs::Metadata) {
        if info.file_attributes() & ELSEWHERE != 0 {
            return self.miss(path.as_str(), "It is only in the cloud.".into());
        }
        self.bytes += info.len();
        let name = format!("{}/{}", self.around, more.replace('\\', "/"));
        self.load.files.push(Entry { app: self.app, name, path: Some(path), bytes: info.len(), time: info.last_write_time() });
    }

    fn folder(&mut self, folder: &WinPath, more: &str) {
        let entries = match std::fs::read_dir(long(folder)) {
            Ok(entries) => entries,
            Err(problem) => return self.miss(folder.as_str(), Problem::from(problem).sentence()),
        };
        let mut is_empty = true;
        for entry in entries.flatten() {
            is_empty = false;
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let name = entry.file_name();
            let Some((path, inner)) = name.to_str().and_then(|n| Some((folder.join(n)?, format!(r"{more}\{n}")))) else {
                self.miss(&format!(r"{folder}\{}", name.to_string_lossy()), "Its name is not allowed.".into());
                continue;
            };
            let Ok(info) = entry.metadata() else { continue };
            let small = path.name().to_lowercase();
            self.finds_project |= HISTORIES.contains(&small.as_str());
            match info.file_attributes() {
                // It leads to something that is not the app's.
                a if a & LINK != 0 && a & ELSEWHERE == 0 => {}
                _ if info.is_dir() => {
                    if !self.leave.contains(&path) && !self.is_made_again(&small) {
                        self.folder(&path, &inner);
                    }
                }
                _ => {
                    self.has_driver |= [".sys", ".inf", ".cat"].iter().any(|end| small.ends_with(end));
                    self.file(path, &inner, &info);
                }
            }
        }
        if is_empty {
            let name = format!("{}/{}/", self.around, more.replace('\\', "/"));
            self.load.files.push(Entry { app: self.app, name, path: None, bytes: 0, time: 0 });
        }
    }
}

/// Packs one piece, or leaves all of it out.
pub(super) fn take(load: &mut Load, app: usize, piece: Piece, path: &WinPath, leave: &[WinPath], stop: &AtomicBool) -> u64 {
    let (files, missed) = (load.files.len(), load.missed.len());
    let around = format!("{}/{}", load.saved.folder, piece.place.name());
    let is_of_apps = !matches!(piece.place, Place::Home) && !piece.place.is_of_people();
    let mut walk = Walk { load, app, around, part: piece.part, leave, finds_project: false, has_driver: false, bytes: 0, stop };
    match std::fs::symlink_metadata(long(path)) {
        Ok(info) if info.file_attributes() & LINK != 0 && info.file_attributes() & ELSEWHERE == 0 => return 0,
        Ok(info) if info.is_dir() => walk.folder(path, &piece.path),
        Ok(info) => walk.file(path.clone(), &piece.path, &info),
        Err(_) => return 0,
    }
    let bytes = walk.bytes;
    let is_wrong = (walk.finds_project && !is_of_apps) || (walk.has_driver && piece.part == Part::Program);
    if is_wrong || load.files.len() == files {
        load.files.truncate(files);
        load.missed.truncate(missed);
        return 0;
    }
    load.saved.pieces.push(piece);
    // An empty folder counts too.
    bytes.max(1)
}

impl Load {
    fn program(&mut self, app: usize, known: &Known, found: &[Found], pc: &Pc, spots: &Spots, stop: &AtomicBool) {
        let own = &known.installed.app.folders;
        let outer = own.iter().enumerate().filter(|(i, f)| !own.iter().enumerate().any(|(j, o)| f.is_inside(o) || (*f == o && j < *i)));
        for (_, folder) in outer {
            let Some((place, path)) = spots.split(folder) else { return };
            let bytes = take(self, app, Piece { part: Part::Program, place, path, is_folder: true, stays: false }, folder, &[], stop);
            if bytes == 0 {
                // Half an app is of no use.
                self.saved.pieces.clear();
                self.files.clear();
                return self.saved.program = 0;
            }
            self.saved.program += bytes;
        }
        self.saved.has_program = true;
        let is_in = |path: &WinPath| own.iter().any(|f| path.is_same_or_inside(f));
        let link = |r: &win::Registration| match &r.item {
            Item::File(file) if file.key().ends_with(".LNK") && is_in(&r.target) => links::read(file, spots).filter(|l| l.at.as_ref().is_some_and(|(p, _)| p.is_for_links())),
            _ => None,
        };
        self.entries.links = pc.registrations.iter().filter_map(link).collect();
        for item in found.iter().filter(|f| f.verdict.rating == Rating::Safe && matches!(f.kind, Kind::Registration | Kind::Settings)).map(|f| &f.item) {
            // Everybody's settings, or an entry with Windows.
            if !may_come(&pc.folders.places, item, Part::Program) || (may_come(&pc.folders.places, item, Part::Data) && item.reg().is_some_and(|k| k.hive() == Hive::User)) {
                continue;
            }
            match item {
                Item::Key(key) => self.entries.keys.extend(registry::read_tree(key).map(|t| (Part::Program, key.clone(), plain(t)))),
                Item::Value(key, name) => self.entries.values.extend(registry::read_value(key, name).map(|v| (key.clone(), v))),
                _ => {}
            }
        }
    }

    fn data(&mut self, app: usize, known: &Known, found: &[Found], places: &Places, spots: &Spots, choices: Choices, stop: &AtomicBool) {
        let own = &known.installed.app.folders;
        let is_data = |f: &&Found| f.kind == Kind::Settings && matches!(f.verdict.rating, Rating::Safe | Rating::CheckFirst | Rating::YourFiles);
        let all: Vec<&Item> = found.iter().filter(is_data).map(|f| &f.item).filter(|i| i.path().is_some_and(|p| !own.iter().any(|o| p.is_same_or_inside(o)))).collect();
        let outer = all.iter().filter(|i| !all.iter().any(|o| o != *i && o.covers(i)));
        for item in outer {
            let (Some(path), Some((part, place, more))) = (item.path(), part_of(places, spots, item)) else { continue };
            if !(if part == Part::Own { choices.own } else { choices.data }) {
                continue;
            }
            let is_folder = matches!(item, Item::Folder(_));
            let is_of_store = place == Place::Local && more.to_lowercase().starts_with(r"packages\") && more.matches('\\').count() == 1;
            let pieces: Vec<(WinPath, Piece)> = if is_of_store {
                OF_STORE_APPS.iter().filter_map(|name| Some((path.join(name)?, Piece { part, place, path: format!(r"{more}\{name}"), is_folder, stays: true }))).collect()
            } else {
                vec![(path.clone(), Piece { part, place, path: more, is_folder, stays: false })]
            };
            let bytes: u64 = pieces.into_iter().map(|(path, piece)| take(self, app, piece, &path, own, stop)).sum();
            *(if part == Part::Own { &mut self.saved.own } else { &mut self.saved.data }) += bytes;
        }
        if choices.data {
            let keys = found.iter().filter(|f| f.verdict.rating <= Rating::CheckFirst && matches!(f.kind, Kind::Registration | Kind::Settings));
            for key in keys.filter(|f| may_come(places, &f.item, Part::Data)).filter_map(|f| if let Item::Key(key) = &f.item { Some(key) } else { None }) {
                if key.hive() == Hive::User {
                    self.entries.keys.extend(registry::read_tree(key).map(|t| (Part::Data, key.clone(), plain(t))));
                }
            }
        }
        self.saved.has_own = self.saved.own > 0;
        self.saved.has_data = self.saved.data > 0 || self.entries.keys.iter().any(|(part, ..)| *part == Part::Data);
    }
}

/// A name for the app's folder that Windows allows, and no other app has.
fn folder_names(apps: &[Listed]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for app in apps {
        let plain: String = app.app.name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { ' ' } else { c }).take(60).collect();
        let plain = plain.trim().trim_end_matches(['.', ' ']);
        let plain = if plain.is_empty() { "App" } else { plain };
        let is_free = |name: &String| !out.iter().any(|o| o.to_lowercase() == name.to_lowercase());
        let name = std::iter::once(plain.to_string()).chain((2..).map(|n| format!("{plain} {n}"))).find(is_free);
        out.extend(name);
    }
    out
}

/// In a zip file, times are in the time of the place where the PC is.
fn time_of(time: u64) -> DateTime {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows_sys::Win32::System::Time::FileTimeToSystemTime;
    let there = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    // SAFETY: all of these are plain numbers.
    let at = unsafe {
        let (mut here, mut at) = (std::mem::zeroed(), std::mem::zeroed());
        FileTimeToLocalFileTime(&there, &mut here);
        FileTimeToSystemTime(&here, &mut at);
        at
    };
    DateTime::from_date_and_time(at.wYear, at.wMonth as u8, at.wDay as u8, at.wHour as u8, at.wMinute as u8, at.wSecond as u8).unwrap_or_default()
}

fn options(entry: &Entry) -> SimpleFileOptions {
    let end = entry.name.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase()).unwrap_or_default();
    let is_packed = PACKED.contains(&end.as_str());
    let options = SimpleFileOptions::default().last_modified_time(time_of(entry.time)).large_file(entry.bytes >= LARGE);
    if is_packed { options.compression_method(CompressionMethod::Stored) } else { options.compression_method(CompressionMethod::Deflated).compression_level(Some(1)) }
}

fn read(path: &WinPath) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    File::open(long(path))?.read_to_end(&mut out)?;
    Ok(out)
}

/// True when packing takes time and saves nothing, as with a film. Then every byte is
/// about as frequent as any other.
fn is_dense(sample: &[u8]) -> bool {
    let mut count = [0u32; 256];
    sample.iter().for_each(|b| count[usize::from(*b)] += 1);
    let all = sample.len() as f64;
    let bits: f64 = count.iter().filter(|n| **n > 0).map(|n| f64::from(*n) / all).map(|p| -p * p.log2()).sum();
    sample.len() >= 1 << 16 && bits > 7.95
}

fn options_for(entry: &Entry, start: &[u8]) -> SimpleFileOptions {
    let options = options(entry);
    if is_dense(start) { options.compression_method(CompressionMethod::Stored).compression_level(None) } else { options }
}

/// Room in memory that several threads share.
struct Room {
    free: Mutex<u64>,
    changed: Condvar,
}

impl Room {
    fn take(&self, bytes: u64) {
        let mut free = crate::work::lock(&self.free);
        while *free < bytes {
            free = self.changed.wait(free).unwrap_or_else(|broken| broken.into_inner());
        }
        *free -= bytes;
    }

    fn give(&self, bytes: u64) {
        *crate::work::lock(&self.free) += bytes;
        self.changed.notify_all();
    }
}

/// Nobody waits for room any more when this ends, however it ends.
struct Open<'a>(&'a Room);

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.give(u64::MAX / 2);
    }
}

struct Packer<'a> {
    zip: ZipWriter<BufWriter<File>>,
    done: u64,
    of: u64,
    missed: Vec<Missed>,
    stop: &'a AtomicBool,
    tell: &'a (dyn Fn(Making) + Sync),
}

fn sentence(problem: impl std::fmt::Display) -> String {
    format!("The backup could not be written. {problem}")
}

const STOPPED: &str = updates::STOPPED;

impl Packer<'_> {
    fn tell(&mut self, entry: &Entry, bytes: u64) {
        self.done += bytes;
        (self.tell)(Making::Saving { app: entry.app, bytes: self.done.min(self.of), of: self.of });
    }

    fn miss(&mut self, entry: &Entry, problem: std::io::Error) {
        let path = entry.path.as_ref().map(|p| p.to_string()).unwrap_or_default();
        self.missed.push(Missed { app: entry.app, path, why: Problem::from(problem).sentence() });
    }

    /// Too large for the memory, so it goes through piece by piece.
    fn large(&mut self, entry: &Entry) -> Result<(), String> {
        let Some(path) = &entry.path else { return Ok(()) };
        let mut file = match File::open(long(path)) {
            Ok(file) => file,
            Err(problem) => {
                self.miss(entry, problem);
                return Ok(());
            }
        };
        let mut buffer = vec![0; 1 << 20];
        let mut is_begun = false;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            match file.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    if !std::mem::replace(&mut is_begun, true) {
                        self.zip.start_file(&entry.name, options_for(entry, &buffer[..n])).map_err(sentence)?;
                    }
                    self.zip.write_all(&buffer[..n]).map_err(|e| sentence(Problem::from(e).sentence()))?;
                }
                Err(problem) if !is_begun => {
                    self.miss(entry, problem);
                    return Ok(());
                }
                Err(problem) => {
                    self.miss(entry, problem);
                    // Half a file is worse than none.
                    return self.zip.abort_file().map_err(sentence);
                }
            }
            self.tell(entry, 1 << 20);
        }
    }

    fn all(&mut self, files: &[Entry]) -> Result<(), String> {
        let (large, small): (Vec<&Entry>, Vec<&Entry>) = files.iter().partition(|f| f.bytes >= LARGE);
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(2)).clamp(2, 8);
        let next = AtomicUsize::new(0);
        let room = Room { free: Mutex::new(ROOM), changed: Condvar::new() };
        let (send, packed) = channel();
        std::thread::scope(|s| {
            let _open = Open(&room);
            for _ in 0..threads {
                let (send, next, small, stop, room) = (send.clone(), &next, &small, self.stop, &room);
                s.spawn(move || {
                    while let Some(entry) = small.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| !stop.load(Ordering::Relaxed)) {
                        room.take(entry.bytes);
                        let bytes = entry.path.as_ref().map_or_else(|| Ok(vec![]), read);
                        let ready = bytes.map(|bytes| {
                            let options = options_for(entry, &bytes[..bytes.len().min(1 << 20)]);
                            PreparedZipFile::from_data(&entry.name, options, &bytes)
                        });
                        if send.send((*entry, ready)).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(send);
            // The threads must not wait for a line that nobody reads any more.
            let packed = packed;
            for entry in large {
                self.large(entry)?;
            }
            for (entry, ready) in packed {
                match ready {
                    Ok(ready) => ready.and_then(|r| self.zip.add_prepared_file(r)).map_err(sentence)?,
                    Err(problem) => self.miss(entry, problem),
                }
                room.give(entry.bytes);
                self.tell(entry, entry.bytes);
            }
            if self.stop.load(Ordering::Relaxed) { Err(STOPPED.into()) } else { Ok(()) }
        })
    }

    fn text(&mut self, name: &str, what: &impl serde::Serialize) -> Result<(), String> {
        self.bytes(name, &serde_json::to_vec(what).map_err(sentence)?)
    }

    fn bytes(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.zip.start_file(name, SimpleFileOptions::default()).map_err(sentence)?;
        self.zip.write_all(bytes).map_err(|e| sentence(Problem::from(e).sentence()))
    }
}

/// Finds everything of one app.
fn load_of(app: usize, listed: &Listed, folder: &str, known: Option<Known>, name: Option<&String>, pc: &Pc, spots: &Spots, choices: Choices, stop: &AtomicBool) -> Load {
    let planned = Planned::of(listed, name);
    let mut load = Load { saved: Saved { version: listed.app.version.clone(), folder: folder.into(), app: planned, ..Default::default() }, ..Default::default() };
    let Some(mut known) = known else { return load };
    pc.complete(&mut known);
    let found = pc.check(&known, &|| stop.load(Ordering::Relaxed));
    let way = way_of(listed, load.saved.app.again.as_ref(), can_copy(&known.installed, pc, spots), choices.copies);
    if way == Way::Copied {
        load.program(app, &known, &found, pc, spots, stop);
    }
    load.data(app, &known, &found, &pc.folders.places, spots, choices, stop);
    load
}

pub(super) fn pack(file: &Path, about: About, loads: Vec<Load>, stop: &AtomicBool, tell: &(dyn Fn(Making) + Sync)) -> Result<Vec<Missed>, String> {
    // It has its real name only when it is whole.
    let new = file.with_added_extension("part");
    let problem = |e: std::io::Error| Problem::from(e).sentence();
    let out = File::create(&new).map_err(problem)?;
    let (mut rest, mut files) = (vec![], vec![]);
    for load in loads {
        rest.push((load.entries, load.logo));
        files.extend(load.files);
    }
    let of = files.iter().map(|f| f.bytes).sum();
    let mut packer = Packer { zip: ZipWriter::new(BufWriter::with_capacity(1 << 20, out)), done: 0, of, missed: vec![], stop, tell };
    let mut work = || {
        packer.all(&files)?;
        for (app, (entries, logo)) in about.apps.iter().zip(&rest) {
            packer.text(&format!("{}/{ENTRIES}", app.folder), entries)?;
            if let Some(logo) = logo {
                packer.bytes(&format!("{}/{LOGO}", app.folder), logo)?;
            }
        }
        packer.text(ABOUT, &about)
    };
    let result = work().and_then(|()| {
        let out = packer.zip.finish().map_err(sentence)?.into_inner().map_err(|e| problem(e.into_error()))?;
        out.sync_all().map_err(problem)?;
        drop(out);
        std::fs::rename(&new, file).map_err(problem)
    });
    if result.is_err() {
        _ = std::fs::remove_file(&new);
    }
    result.map(|()| packer.missed)
}

impl Work {
    /// How each of these apps would come back, by its id.
    pub fn ways_back(&self, apps: &[Listed], copies: bool) -> HashMap<String, Way> {
        let names = updates::winget_names(apps);
        let pc = self.recent_pc();
        let spots = Spots::find(&pc.folders);
        let way = |app: &Listed| {
            let again = app.again.clone().or_else(|| names.get(&app.app.id).cloned().map(Again::Winget));
            way_of(app, again.as_ref(), can_copy(&app.installed, &pc, &spots), copies)
        };
        apps.iter().map(|app| (app.app.id.clone(), way(app))).collect()
    }

    /// Puts these apps into one file. The error is a sentence.
    pub fn back_up(&self, apps: &[Listed], choices: Choices, file: &Path, stop: &AtomicBool, tell: &(dyn Fn(Making) + Sync)) -> Result<Made, String> {
        let (names, pc) = std::thread::scope(|s| {
            let names = s.spawn(|| updates::winget_names(apps));
            self.read_anew();
            let pc = self.recent_pc();
            pc.warm();
            (names.join().unwrap_or_default(), pc)
        });
        let spots = Spots::find(&pc.folders);
        let folders = folder_names(apps);
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let loads: Mutex<Vec<(usize, Load)>> = Mutex::default();
        tell(Making::Looking { done: 0, of: apps.len() });
        std::thread::scope(|s| {
            for _ in 0..3.min(apps.len()) {
                s.spawn(|| {
                    while let Some((i, app)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, apps.get(i)?))).filter(|_| !stop.load(Ordering::Relaxed)) {
                        let mut known = details::known_of(&pc, &app.app.id).cloned();
                        known.iter_mut().for_each(|k| self.fill(k));
                        let mut load = load_of(i, app, &folders[i], known, names.get(&app.app.id), &pc, &spots, choices, stop);
                        load.logo = picture::kept(&app.app.id, &self.shelf).and_then(|p| p.to_bytes());
                        crate::work::lock(&loads).push((i, load));
                        tell(Making::Looking { done: done.fetch_add(1, Ordering::Relaxed) + 1, of: apps.len() });
                    }
                });
            }
        });
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let mut loads = loads.into_inner().unwrap_or_else(|broken| broken.into_inner());
        loads.sort_by_key(|(i, _)| *i);
        let mut loads: Vec<Load> = loads.into_iter().map(|(_, load)| load).collect();
        let saved = loads.iter_mut().map(|l| std::mem::take(&mut l.saved)).collect();
        let mut missed: Vec<Missed> = loads.iter_mut().flat_map(|l| std::mem::take(&mut l.missed)).collect();
        let pc_name = std::env::var("COMPUTERNAME").unwrap_or_default();
        let made = when::now();
        let about = About { format: FORMAT.into(), version: VERSION, made, pc: pc_name.clone(), user: user_number(), spots, apps: saved };
        missed.extend(pack(file, about, loads, stop, tell)?);
        let note = Recent { file: file.into(), made, pc: pc_name, apps: apps.len(), bytes: std::fs::metadata(file).map_or(0, |m| m.len()) };
        self.shelf.note_backup(note.clone());
        Ok(Made { note, missed })
    }
}
