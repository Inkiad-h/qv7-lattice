//! What is kept about installed apps, because installers delete their own
//! records when the app goes. All of it stays on this PC.
//!
//! These files belong to the user, so any program of theirs could change them.
//! Whatever is read from here only suggests what to look at. The rules are
//! applied again before anything is offered, and again before it is removed.
use crate::decide::is_replaced_by;
use rules::{Evidence, Item, Kind, Rating, WinPath};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};
use win::{Before, Folders, Found, Installed, Known, Pc, Photo, Related, Shot};

const FORMAT: u32 = 1;
const LONGEST_LOG: u64 = 64 << 10;
/// What there was in the last quiet moment, and when an installer or uninstaller
/// started.
const CALM: &str = "calm.photo";
const BEGIN: &str = "begin.photo";
/// The identities that shortcuts carried at any time, for apps that are still here.
const LINKS: &str = "links.json";

const NOT_COMPLETE: &str = "the list of installed apps could not be read completely";

/// An identity, and the program that its shortcut starts.
type Link = (String, WinPath);

#[derive(Serialize, Deserialize)]
struct Saved<T> {
    format: u32,
    content: T,
}

/// What uninstalled apps left behind, waiting for the user's decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Review {
    /// Seconds since 1970.
    pub made: u64,
    pub apps: Vec<Remains>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Remains {
    /// The app as it was before. Needed to apply the rules again.
    pub known: Known,
    pub found: Vec<Found>,
    /// Apps that are still installed and belong together with this one.
    #[serde(default)]
    pub related: Vec<Related>,
    /// Its own uninstaller does not work, so all of it is in here.
    #[serde(default)]
    pub is_installed: bool,
    /// Remains of several apps that are gone for a long time, found by looking for them.
    #[serde(default)]
    pub is_older: bool,
}

impl Review {
    /// Only small notes that Windows itself made, such as "last started at".
    /// Not worth interrupting anybody for.
    pub fn is_minor(&self) -> bool {
        self.apps.iter().flat_map(|a| &a.found).all(|f| f.kind == Kind::Trace)
    }
}

pub struct Store {
    folder: PathBuf,
}

/// Our own notes and what we keep for Undo. They change while others are removed, so
/// they would look like something new.
fn is_ours(folders: &Folders, item: &Item) -> bool {
    let Some(path) = item.path() else { return false };
    let own = folders.local.iter().chain(&folders.program_data).filter_map(|f| f.join(crate::NAME));
    let elsewhere = WinPath::parse(&format!(r"{}\{} removed", &path.as_str()[..2], crate::NAME));
    own.chain(elsewhere).any(|o| path.is_same_or_inside(&o))
}

/// What was read from the program files of an app stays true while it is not changed.
fn take_over(app: &mut Known, old: &Known) {
    if old.installed == app.installed {
        (app.names, app.makers, app.engine) = (old.names.clone(), old.makers.clone(), old.engine);
        (app.programs, app.stated) = (old.programs.clone(), old.stated.clone());
    }
}

/// A short file name for an app's id, which is the same in every version.
fn short(id: &str) -> String {
    let hash = id.to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}")
}

fn write<T: Serialize>(path: &Path, content: T) -> io::Result<()> {
    let bytes = serde_json::to_vec(&Saved { format: FORMAT, content })?;
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    write_bytes(path, &bytes)
}

fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Written beside it and then renamed, so that a power cut leaves the old file.
    let new = path.with_extension("new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(new, path)
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let saved: Saved<T> = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (saved.format == FORMAT).then_some(saved.content)
}

impl Store {
    pub fn at(folder: PathBuf) -> Store {
        Store { folder }
    }

    pub fn usual_folder() -> Option<PathBuf> {
        Some(Path::new(win::Folders::find().local?.as_str()).join(crate::NAME))
    }

    fn index_file(&self) -> PathBuf {
        self.folder.join("index.json")
    }

    fn app_file(&self, id: &str) -> PathBuf {
        self.folder.join("apps").join(short(id)).with_extension("json")
    }

    /// The apps there are records of, installed or not.
    pub fn index(&self) -> Vec<Installed> {
        read(&self.index_file()).unwrap_or_default()
    }

    pub fn known(&self, id: &str) -> Option<Known> {
        read(&self.app_file(id)).filter(|k: &Known| k.installed.app.id == id)
    }

    fn photo(&self, name: &str) -> Option<Photo> {
        Photo::from_bytes(&std::fs::read(self.folder.join(name)).ok()?)
    }

    /// Notes what there is, because an installer seems to start. Gives the number
    /// of things. An uninstaller shows the same signs, and it takes the shortcuts
    /// away, so their identities are noted as well.
    pub fn begin(&self, folders: &Folders) -> io::Result<usize> {
        std::thread::scope(|s| {
            let links = s.spawn(|| self.note_links(&win::links(folders)));
            let photo = Shot::take(folders).photo();
            write_bytes(&self.folder.join(BEGIN), &photo.to_bytes())?;
            // Without them, only fewer traces of the app are found.
            if !links.join().is_ok_and(|result| result.is_ok()) {
                self.log("the identities of the shortcuts could not be noted");
            }
            Ok(photo.count())
        })
    }

    fn links(&self) -> Vec<Link> {
        read(&self.folder.join(LINKS)).unwrap_or_default()
    }

    /// Adds these identities to the known ones. Only those of apps that we have
    /// records of are kept. Gives their number.
    pub fn note_links(&self, now: &[Link]) -> io::Result<usize> {
        let index = self.index();
        let is_known = |file: &WinPath| index.iter().flat_map(|i| &i.app.folders).any(|f| file.is_inside(f));
        let mut all = self.links();
        all.extend(now.iter().cloned());
        all.retain(|(_, file)| is_known(file));
        all.sort();
        all.dedup();
        write(&self.folder.join(LINKS), &all)?;
        Ok(all.len())
    }

    /// Adds what only the program files of the app tell, if they were read before.
    /// Reading them takes time.
    pub fn fill(&self, app: &mut Known) {
        if let Some(old) = self.known(&app.installed.app.id) {
            take_over(app, &old);
        }
    }

    /// Writes down what is known about this app. Gives true when it is new, or another
    /// version than before.
    fn record(&self, pc: &Pc, app: &Known, replaced: &[String], now: &dyn Fn() -> Rc<Shot>, before: &Before) -> io::Result<bool> {
        let mut app = app.clone();
        let same = self.known(&app.installed.app.id);
        let is_as_before = |old: &Known| {
            let (old, new) = (&old.installed.app, &app.installed.app);
            old.version == new.version && old.folders == new.folders
        };
        let is_new = !same.as_ref().is_some_and(is_as_before);
        // A new version may have another id. It goes on where the old one stopped.
        let of_old_version = || replaced.iter().filter_map(|id| self.known(id)).find(|old| is_replaced_by(&old.installed, &app.installed));
        if let Some(old) = same.or_else(of_old_version) {
            take_over(&mut app, &old);
            // An update may make the program folder anew.
            app.since = old.since.into_iter().chain(app.since).min();
            // What an app used while it ran is only seen now and then, and what
            // arrived with it only once.
            let is_there = |item: &Item| item.path().is_none_or(|p| Path::new(p.as_str()).exists());
            for (evidence, most) in [(Evidence::UsedByRunningApp, 50), (Evidence::SeenArriving, 500)] {
                let seen = old.claims.iter().filter(|c| c.evidence == evidence && !app.claims.contains(c) && is_there(&c.item));
                let more: Vec<_> = seen.take(most).cloned().collect();
                app.claims.extend(more);
            }
        }
        pc.complete(&mut app);
        if is_new {
            let mut arrived = pc.arrived(&app, &now(), before);
            arrived.retain(|c| !app.claims.contains(c));
            if !arrived.is_empty() {
                self.log(&format!("{} things arrived with {}", arrived.len(), app.installed.app.name));
            }
            app.claims.extend(arrived);
        }
        write(&self.app_file(&app.installed.app.id), &app)?;
        Ok(is_new)
    }

    /// Saves what is known about every installed app. Records of apps that are
    /// gone stay until `forget`.
    pub fn save(&self, pc: &Pc, replaced: &[String]) -> io::Result<()> {
        self.save_while(pc, replaced, &|| true)
    }

    /// The same, but it stops when something more important comes.
    pub fn save_while(&self, pc: &Pc, replaced: &[String], go_on: &dyn Fn() -> bool) -> io::Result<()> {
        if !pc.complete {
            return Err(io::Error::other(NOT_COMPLETE));
        }
        let now = Rc::new(Shot::take(&pc.folders));
        let before = Before { calm: self.photo(CALM), begin: self.photo(BEGIN) };
        let stopped = || io::Error::from(io::ErrorKind::Interrupted);
        let mut has_new = false;
        for app in pc.apps.iter().filter(|k| !k.installed.hidden) {
            if !go_on() {
                return Err(stopped());
            }
            has_new |= self.record(pc, app, replaced, &|| now.clone(), &before)?;
        }
        if !go_on() {
            return Err(stopped());
        }
        let mut index: Vec<Installed> = pc.listed.iter().filter(|i| !i.hidden).cloned().collect();
        index.extend(self.index().into_iter().filter(|i| !pc.is_installed(&i.app.id) && !replaced.contains(&i.app.id)));
        write(&self.index_file(), &index)?;
        self.note_links(&pc.links)?;
        let now = now.photo();
        // While something is still being installed, the older photos are needed.
        if has_new || !before.begin.is_some_and(|b| b.is_fresh_at(now.taken)) {
            write_bytes(&self.folder.join(CALM), &now.to_bytes())?;
            let _ = std::fs::remove_file(self.folder.join(BEGIN));
        }
        self.delete_records(replaced.iter().filter(|id| !pc.is_installed(id)));
        Ok(())
    }

    /// Saves what is known about this one app, because somebody waits for its uninstaller.
    pub fn save_app(&self, pc: &Pc, id: &str) -> io::Result<()> {
        let is_it = |i: &&Installed| i.app.id == id;
        let Some(installed) = pc.listed.iter().find(is_it).cloned() else { return Err(io::ErrorKind::NotFound.into()) };
        if let Some(app) = pc.apps.iter().find(|k| k.installed.app.id == id) {
            let before = Before { calm: self.photo(CALM), begin: self.photo(BEGIN) };
            self.record(pc, app, &[], &|| Rc::new(Shot::take(&pc.folders)), &before)?;
        }
        let mut index = self.index();
        index.retain(|i| !is_it(&i));
        index.push(installed);
        write(&self.index_file(), &index)?;
        self.note_links(&pc.links).map(drop)
    }

    fn delete_records<'a>(&self, ids: impl Iterator<Item = &'a String>) {
        // A record that stays by accident does no harm, because the index decides.
        ids.for_each(|id| drop(std::fs::remove_file(self.app_file(id))));
    }

    /// Deletes the records of these apps, so that nobody looks for them again.
    pub fn forget(&self, ids: &[String]) -> io::Result<()> {
        let mut index = self.index();
        index.retain(|i| !ids.contains(&i.app.id));
        write(&self.index_file(), &index)?;
        self.delete_records(ids.iter());
        Ok(())
    }

    /// Looks for what these uninstalled apps left. Gives the review's file, or
    /// nothing when they left nothing.
    pub fn check(&self, pc: &Pc, ids: &[String]) -> io::Result<Option<PathBuf>> {
        if !pc.complete {
            return Err(io::Error::other(NOT_COMPLETE));
        }
        let now = Shot::take(&pc.folders);
        let before = Before { calm: self.photo(CALM), begin: self.photo(BEGIN) };
        // It may have come back since we were asked.
        let gone: Vec<String> = ids.iter().filter(|id| !pc.is_installed(id)).cloned().collect();
        let mut apps: Vec<Remains> = Vec::new();
        let links: Vec<Link> = self.links().into_iter().chain(pc.links.iter().cloned()).collect();
        for mut known in gone.iter().filter_map(|id| self.known(id)) {
            let last = pc.arrived_at_the_end(&known, &now, &before);
            if !last.is_empty() {
                self.log(&format!("{} things arrived while {} was being removed", last.len(), known.installed.app.name));
            }
            known.claims.extend(last);
            known.add_links(&links);
            let mut found = pc.check(&known, &|| false);
            found.retain(|f| f.verdict.rating < Rating::Unknown && !is_ours(&pc.folders, &f.item));
            found.retain(|f| !apps.iter().flat_map(|a| &a.found).any(|other| other.item == f.item));
            if !found.is_empty() {
                let related = pc.related(&known);
                apps.push(Remains { known, found, related, is_installed: false, is_older: false });
            }
        }
        let file = if apps.is_empty() { None } else { Some(self.write_review(apps, &gone.concat())?) };
        // Only now, so that a crash above means trying again.
        self.forget(&gone)?;
        Ok(file)
    }

    fn write_review(&self, apps: Vec<Remains>, name: &str) -> io::Result<PathBuf> {
        let made = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let path = self.folder.join("reviews").join(format!("{made}-{}.json", short(name)));
        write(&path, &Review { made, apps })?;
        Ok(path)
    }

    /// Everything of an app that is still installed, because its own uninstaller is
    /// missing or broken.
    pub fn look_at_installed(&self, pc: Pc, id: &str) -> io::Result<Option<PathBuf>> {
        let own = pc.apps.iter().find(|k| k.installed.app.id == id).cloned();
        let Some(mut known) = self.known(id).or(own) else { return Ok(None) };
        pc.complete(&mut known);
        let pc = pc.without(id);
        known.add_links(&pc.links);
        let mut found = pc.check(&known, &|| false);
        found.retain(|f| f.verdict.rating < Rating::Unknown && !is_ours(&pc.folders, &f.item));
        if found.is_empty() {
            return Ok(None);
        }
        let related = pc.related(&known);
        self.write_review(vec![Remains { known, found, related, is_installed: true, is_older: false }], id).map(Some)
    }

    /// Keeps what a search for remains of older apps found. Only the last one is
    /// kept, and it does not wait for an answer like the others.
    pub fn keep_older(&self, known: Known, found: Vec<Found>) -> io::Result<PathBuf> {
        let made = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let path = self.folder.join("older.json");
        write(&path, &Review { made, apps: vec![Remains { known, found, related: vec![], is_installed: false, is_older: true }] })?;
        Ok(path)
    }

    pub fn review(path: &Path) -> Option<Review> {
        read(path)
    }

    /// Reviews the user has not decided on yet, oldest first.
    pub fn reviews(&self) -> Vec<(PathBuf, Review)> {
        let files = std::fs::read_dir(self.folder.join("reviews")).into_iter().flatten().flatten().map(|e| e.path());
        let mut out: Vec<_> = files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| Some((p.clone(), Self::review(&p)?))).collect();
        out.sort_by_key(|(_, review)| review.made);
        out
    }

    /// The user decided about this review. What could not go stays in it, for
    /// another try.
    pub fn settle(&self, path: &Path, mut review: Review, stayed: &[Item]) -> io::Result<()> {
        for app in &mut review.apps {
            app.found.retain(|f| stayed.iter().any(|item| f.item.covers(item)));
        }
        review.apps.retain(|app| !app.found.is_empty());
        if review.apps.is_empty() { std::fs::remove_file(path) } else { write(path, &review) }
    }

    /// The same for only one app of a review, as the review is on the disk now.
    pub fn settle_app(&self, path: &Path, id: &str, stayed: &[Item]) -> io::Result<()> {
        // Somebody else has dealt with it.
        let Some(mut review) = Self::review(path) else { return Ok(()) };
        for app in review.apps.iter_mut().filter(|a| a.known.installed.app.id == id) {
            app.found.retain(|f| stayed.iter().any(|item| f.item.covers(item)));
        }
        review.apps.retain(|app| !app.found.is_empty());
        if review.apps.is_empty() { std::fs::remove_file(path) } else { write(path, &review) }
    }

    /// A short diary, to find out why something was or was not noticed.
    pub fn log(&self, text: &str) {
        let path = self.folder.join("catcher.log");
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > LONGEST_LOG) {
            let _ = std::fs::rename(&path, path.with_extension("old.log"));
        }
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let file = std::fs::create_dir_all(&self.folder).and_then(|_| std::fs::File::options().create(true).append(true).open(path));
        // Without a diary everything still works.
        let _ = file.and_then(|mut f| writeln!(f, "{time} {text}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities_are_kept_as_long_as_their_app() {
        let folder = std::env::temp_dir().join(format!("catcher-links-{}", std::process::id()));
        let store = Store::at(folder.clone());
        let file = |path: &str| WinPath::parse(path).unwrap();
        let app = r#"{"format":1,"content":[{"app":{"id":"x","name":"Foo","publisher":"","version":"","folders":["C:\\Foo"]},"source":{"Store":{"family":"x"}},"hidden":false,"helper":false,"changed":0}]}"#;
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(store.index_file(), app).unwrap();
        assert_eq!(store.index().len(), 1, "the test's own record must be readable");
        let link = |id: &str, path: &str| (id.to_string(), file(path));
        assert_eq!(store.note_links(&[link("Foo.App", r"C:\Foo\foo.exe"), link("Bar.App", r"C:\Bar\bar.exe")]).unwrap(), 1);
        // The shortcut is gone, but not the app.
        assert_eq!(store.note_links(&[link("Foo.Tool", r"C:\Foo\tool.exe")]).unwrap(), 2);
        std::fs::remove_file(store.index_file()).unwrap();
        assert_eq!(store.note_links(&[]).unwrap(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn damaged_or_foreign_files_are_ignored() {
        let folder = std::env::temp_dir().join(format!("catcher-store-{}", std::process::id()));
        let store = Store::at(folder.clone());
        assert!(store.index().is_empty());
        std::fs::create_dir_all(&folder).unwrap();
        for text in ["", "{", r#"{"format":2,"content":[]}"#, r#"{"format":1,"content":[{"app":{"id":"x","folders":["C:\\Foo\\..\\Windows"]}}]}"#] {
            std::fs::write(store.index_file(), text).unwrap();
            assert!(store.index().is_empty(), "{text}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
