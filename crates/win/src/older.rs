//! What apps left that went away long ago, or while nobody was watching. There is
//! no record of them any more, so this begins with links that lead nowhere, and is
//! stricter than a look after an uninstall: only such links are ever ticked.
use crate::apps::{Installed, Source};
use crate::chain::made_or_written;
use crate::look::{file_presence, is_link};
use crate::naming::{self, letters};
use crate::pc::{Found, Known, Pc, list_folders};
use crate::registrations::Registration;
use rules::{App, Claim, Evidence, Item, Kind, Presence, Rating, WinPath, is_general};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The id under which all of them together are kept.
pub const ID: &str = "older apps";
const DAY: u64 = 24 * 60 * 60 * 1000;
/// Data of an app that nobody misses has not changed for this long.
const QUIET_DAYS: u64 = 90;
/// When it takes longer than this to see how old a folder is, it is not offered.
const MOST_ENTRIES: usize = 50_000;

/// Remains of apps that are gone, as if they were all one app.
pub struct Older {
    pub known: Known,
    pub found: Vec<Found>,
    /// When the data was last changed, in thousandths of a second since 1970.
    pub changed: HashMap<Item, u64>,
}

/// A program that is gone, with what is known about it.
#[derive(Debug, Default, PartialEq)]
struct Gone {
    names: BTreeSet<String>,
    maker: Option<String>,
    /// The folder is still there, but no program is in it.
    is_hollow: bool,
}

/// The outermost folder around this file that is gone. Places for many apps count as
/// there, also when no app is in them any more.
fn outermost_gone(file: &WinPath, is_there: &dyn Fn(&WinPath) -> bool) -> Option<WinPath> {
    let above = std::iter::successors(file.parent(), WinPath::parent).take_while(|p| !p.is_drive() && !is_there(p));
    above.last()
}

/// Windows notes many places that only exist once some part of it is switched on.
fn is_of_windows(path: &WinPath) -> bool {
    path.names().any(|n| {
        let n = n.to_lowercase();
        n.starts_with("windows") || n.starts_with("microsoft") || n == "common files" || n == "internet explorer"
    })
}

/// Names of a program's file that may also be the names of its data.
fn name_of_program(file: &WinPath) -> Option<String> {
    let (stem, end) = file.name().rsplit_once('.')?;
    let lower = stem.to_lowercase();
    let is_helper = ["unins", "setup", "install", "update", "crash", "helper"].iter().any(|w| lower.contains(w));
    (end.eq_ignore_ascii_case("exe") && !is_helper && !is_general(stem) && letters(stem).chars().count() >= 4).then(|| stem.into())
}

/// True when a program or a part of one is in here, or when that is uncertain.
fn holds_programs(folder: &WinPath, depth: usize) -> bool {
    let Ok(entries) = std::fs::read_dir(folder.as_str()) else { return true };
    let is_program = |name: &str| [".exe", ".dll", ".jar", ".bat", ".cmd", ".ps1", ".msi"].iter().any(|end| name.ends_with(end));
    for entry in entries {
        let Ok(entry) = entry else { return true };
        if is_program(&entry.file_name().to_string_lossy().to_lowercase()) {
            return true;
        }
    }
    let below = list_folders(folder);
    !below.is_empty() && (depth == 0 || below.len() > 200 || below.iter().any(|f| holds_programs(f, depth - 1)))
}

/// When something in this folder was last made or changed. Nothing when that
/// cannot be said for all of it.
fn last_change(folder: &Path, left: &mut usize) -> Option<SystemTime> {
    let info = std::fs::symlink_metadata(folder).ok()?;
    let mut last = info.modified().ok()?;
    if !info.is_dir() || is_link(&info) {
        return Some(last.max(info.created().ok()?));
    }
    for entry in std::fs::read_dir(folder).ok()? {
        *left = left.checked_sub(1)?;
        let entry = entry.ok()?;
        let info = entry.metadata().ok()?;
        last = last.max(info.modified().ok()?).max(info.created().ok()?);
        if info.is_dir() && !is_link(&info) {
            last = last.max(last_change(&entry.path(), left)?);
        }
    }
    Some(last)
}

fn millis(time: SystemTime) -> Option<u64> {
    u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

/// When it was last changed, if that is long ago.
fn quiet_since(item: &Item, now: u64) -> Option<u64> {
    let last = match item {
        Item::Folder(path) | Item::File(path) => millis(last_change(path.as_str().as_ref(), &mut MOST_ENTRIES.clone())?)?,
        Item::Key(_) => made_or_written(item)?,
        _ => return None,
    };
    (last + QUIET_DAYS * DAY < now).then_some(last)
}

/// Only a pretended app, which lies in all these folders.
fn as_one_app(id: &str, name: &str, maker: &str, folders: Vec<WinPath>, names: Vec<String>, claims: Vec<Claim>) -> Known {
    let app = App { id: id.into(), name: name.into(), publisher: maker.into(), version: String::new(), folders };
    let installed = Installed { app, source: Source::Store { family: String::new() }, hidden: false, changed: 0, helper: false };
    let makers = if maker.is_empty() { vec![] } else { vec![maker.into()] };
    Known { installed, claims, names, makers, engine: None, ids: vec![], since: None, programs: vec![], stated: vec![] }
}

impl Pc {
    /// Programs that something still leads to, but that are gone, by their folder.
    fn gone_programs(&self) -> BTreeMap<WinPath, Gone> {
        let places = &self.folders.places;
        let is_in = |roots: &[WinPath], path: &WinPath| roots.iter().any(|r| path.is_same_or_inside(r));
        let may_be_an_app = |r: &&Registration| {
            let elsewhere = [&places.windows, &places.common_files, &places.temp, &places.user_content];
            // Windows brings some of these for programs that it does not have.
            r.what != "Browser permission" && !is_of_windows(&r.target) && !elsewhere.iter().any(|roots| is_in(roots, &r.target)) && !is_in(&places.shortcuts, &r.target)
        };
        let mut targets: Vec<&WinPath> = self.registrations.iter().filter(may_be_an_app).map(|r| &r.target).collect();
        targets.dedup();
        let missing = crate::parallel(&targets, |files| files.iter().filter(|f| file_presence(f).0 == Presence::Missing).map(|f| (*f).clone()).collect());
        let mut homes: Vec<&WinPath> = self.apps.iter().flat_map(|k| &k.installed.app.folders).chain(self.listed.iter().flat_map(|i| &i.app.folders)).collect();
        homes.sort();
        homes.dedup();
        let nobody = App::default();
        let is_living = |folder: &WinPath| homes.iter().any(|h| folder.is_same_or_inside(h) || h.is_inside(folder)) || self.is_named_after_another(&nobody, folder.name());
        let roots: Vec<WinPath> = places.app_data.iter().filter_map(|a| a.join("Programs")).chain([&places.program_files, &places.program_data, &places.app_data].into_iter().flatten().cloned()).collect();
        let root_of = |path: &WinPath| roots.iter().filter(|r| path.is_inside(r)).max_by_key(|r| r.as_str().len());
        let is_there = |p: &WinPath| roots.contains(p) || file_presence(p).0 != Presence::Missing;
        let mut out: BTreeMap<WinPath, Gone> = BTreeMap::new();
        for file in missing {
            let (folder, is_hollow) = match outermost_gone(&file, &is_there) {
                Some(folder) => (folder, false),
                // The program is gone, and only its folder is left.
                None => match root_of(&file).and_then(|r| file.first_step_inside(r)) {
                    Some(folder) if folder != file && !holds_programs(&folder, 3) => (folder, true),
                    _ => continue,
                },
            };
            if is_living(&folder) || places.check(&Item::Folder(folder.clone())).is_some() {
                continue;
            }
            let gone = out.entry(folder.clone()).or_default();
            gone.is_hollow = is_hollow;
            gone.names.extend(name_of_program(&file));
            let above = folder.parent().filter(|p| root_of(p).is_some());
            gone.maker = above.map(|p| p.name().to_string());
            if !is_general(folder.name()) {
                gone.names.insert(folder.name().into());
            }
        }
        // `Foo\bin` says nothing new beside `Foo`.
        let all: Vec<WinPath> = out.keys().cloned().collect();
        out.retain(|folder, _| !all.iter().any(|o| folder.is_inside(o)));
        out
    }

    /// Looks for what apps left that are gone for a long time.
    pub fn older(&self, stop: &(dyn Fn() -> bool + Sync)) -> Option<Older> {
        // An app that could not be read would look like one that is gone.
        if !self.complete {
            return None;
        }
        let now = millis(SystemTime::now()).unwrap_or(0);
        let mut changed: HashMap<Item, u64> = HashMap::new();
        let (mut folders, mut claims): (Vec<WinPath>, Vec<Claim>) = Default::default();
        for (folder, gone) in self.gone_programs() {
            if stop() {
                return None;
            }
            let item = Item::Folder(folder.clone());
            if gone.is_hollow {
                // Whoever writes in it is not gone.
                let Some(last) = quiet_since(&item, now) else { continue };
                changed.insert(item.clone(), last);
                claims.push(Claim::new(item, Evidence::ProgramFolder));
            }
            let names: Vec<String> = gone.names.into_iter().filter(|n| !self.is_named_after_another(&App::default(), n)).collect();
            if let Some(first) = names.first().cloned() {
                let one = as_one_app(ID, &first, &gone.maker.unwrap_or_default(), vec![folder.clone()], names, vec![]);
                let mut signs = naming::by_name(&one, &self.folders, &self.data);
                let exact: BTreeSet<Item> = signs.iter().filter(|c| c.evidence == Evidence::SameName).map(|c| c.item.clone()).collect();
                let mut quiet: BTreeSet<Item> = BTreeSet::new();
                for item in exact.into_iter().filter(|i| self.not_anothers(&one.installed.app, i)) {
                    if let Some(last) = quiet_since(&item, now) {
                        changed.insert(item.clone(), last);
                        quiet.insert(item);
                    }
                }
                signs.retain(|c| quiet.contains(&c.item));
                claims.extend(signs);
            }
            folders.push(folder);
        }
        if folders.is_empty() {
            return None;
        }
        let known = as_one_app(ID, "Older apps", "", folders, vec!["Older apps".into()], claims);
        let mut found = self.check(&known, stop);
        found.retain(|f| f.kind != Kind::Trace && f.verdict.rating < Rating::Unknown);
        let leads: HashMap<&Item, &WinPath> = self.registrations.iter().filter(|r| r.kind != Kind::Trace).map(|r| (&r.item, &r.target)).collect();
        // Another drive may only be unplugged, with one of the same letter in its place.
        let is_near = |path: &WinPath| self.folders.places.windows.iter().any(|w| w.as_str()[..2].eq_ignore_ascii_case(&path.as_str()[..2]));
        for f in &mut found {
            let is_dead = leads.get(&f.item).is_some_and(|to| file_presence(to).0 == Presence::Missing && is_near(to));
            if f.verdict.rating == Rating::Safe && !is_dead {
                f.verdict.rating = Rating::CheckFirst;
            }
            f.verdict.ticked &= is_dead;
        }
        Some(Older { known, found, changed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> WinPath {
        WinPath::parse(path).unwrap()
    }

    #[test]
    fn the_outermost_folder_that_is_gone() {
        let there = [at(r"C:\PF"), at(r"C:\PF\Maker")];
        let gone = |file: &str| outermost_gone(&at(file), &|p| there.contains(p)).map(|p| p.to_string());
        assert_eq!(gone(r"C:\PF\Maker\Foo\bin\foo.exe").as_deref(), Some(r"C:\PF\Maker\Foo"));
        assert_eq!(gone(r"C:\PF\Bar\bar.exe").as_deref(), Some(r"C:\PF\Bar"));
        assert_eq!(gone(r"C:\PF\Maker\foo.exe"), None);
        assert_eq!(gone(r"C:\foo.exe"), None);
    }

    #[test]
    fn names_that_say_something() {
        let name = |file: &str| name_of_program(&at(file));
        assert_eq!(name(r"C:\PF\Foo\PaperLamp.exe").as_deref(), Some("PaperLamp"));
        for file in ["update.exe", "unins000.exe", "app.exe", "paperlamp.dll", "LampHelper.exe", "abc.exe"] {
            assert_eq!(name(&format!(r"C:\PF\Foo\{file}")), None, "{file}");
        }
        assert!(is_of_windows(&at(r"C:\Program Files\Windows Mail\wab.exe")) && is_of_windows(&at(r"C:\Program Files (x86)\Microsoft\Edge\a.exe")));
        assert!(!is_of_windows(&at(r"C:\Program Files\Paper Lamp\lamp.exe")));
    }

    #[test]
    fn an_empty_shell_and_its_age() {
        let folder = std::env::temp_dir().join(format!("older-{}", std::process::id()));
        std::fs::create_dir_all(folder.join(r"logs\2024")).unwrap();
        std::fs::write(folder.join(r"logs\2024\a.log"), "x").unwrap();
        let path = at(folder.to_str().unwrap());
        assert!(!holds_programs(&path, 3));
        let now = millis(SystemTime::now()).unwrap();
        assert_eq!(quiet_since(&Item::Folder(path.clone()), now), None);
        assert!(quiet_since(&Item::Folder(path.clone()), now + 91 * DAY).is_some());
        std::fs::write(folder.join(r"logs\Foo.EXE"), "x").unwrap();
        assert!(holds_programs(&path, 3));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
