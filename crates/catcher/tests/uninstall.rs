//! Plays an update, an installation and uninstalls of made-up apps, in a registry
//! key and folders of its own. Nothing real is touched, and no window is opened.
use catcher::{Action, Review, Setup, Store, signs, spots, watch};
use rules::{Evidence, Hive, Item, Places, Rating, WinPath};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use win::wait::{Changes, Event};
use win::{Folders, Pc};

struct Stage {
    base: PathBuf,
    key: String,
}

impl Drop for Stage {
    fn drop(&mut self) {
        reg(&["delete", &format!(r"HKCU\{}", self.key), "/f"]);
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn reg(args: &[&str]) {
    assert!(Command::new("reg").args(args).output().unwrap().status.success(), "{args:?}");
}

impl Stage {
    fn new() -> Stage {
        let name = format!("OcdTest-{}", std::process::id());
        // Some machines give the temporary folder in its old short form.
        let temp = win::full_path(std::env::temp_dir().to_str().unwrap()).unwrap();
        Stage { base: Path::new(temp.as_str()).join(&name), key: format!(r"Software\{name}") }
    }

    fn path(&self, below: &str) -> WinPath {
        WinPath::parse(self.base.join(below).to_str().unwrap()).unwrap()
    }

    fn file(&self, below: &str, text: &str) {
        let path = self.base.join(below);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn list(&self, id: &str, name: &str, version: &str) {
        let key = format!(r"HKCU\{}\Uninstall\{id}", self.key);
        let folder = self.path(&format!(r"Program Files\{id}"));
        let uninstall = format!(r#""{folder}\remove.exe""#);
        for (value, data) in [("DisplayName", name), ("DisplayVersion", version), ("InstallLocation", folder.as_str()), ("UninstallString", &uninstall)] {
            reg(&["add", &key, "/v", value, "/d", data, "/f"]);
        }
    }

    fn unlist(&self, id: &str) {
        reg(&["delete", &format!(r"HKCU\{}\Uninstall\{id}", self.key), "/f"]);
    }

    /// This PC's folders, but all in the test folder.
    fn folders(&self) -> Folders {
        let one = |below: &str| vec![self.path(below)];
        let (roaming, local) = (self.path(r"Ana\Roaming"), self.path(r"Ana\Local"));
        let real = Folders::find();
        Folders {
            places: Places {
                program_files: one("Program Files"),
                program_data: one("ProgramData"),
                users: vec![],
                profile: one("Ana"),
                app_data: vec![roaming.clone(), local.clone()],
                temp: vec![],
                ..real.places.clone()
            },
            roaming: Some(roaming),
            local: Some(local),
            ..real
        }
    }
}

fn wait_for<T>(what: &str, longest: u64, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(longest), "no {what} after {longest} s");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn exists(path: &WinPath) -> bool {
    Path::new(path.as_str()).exists()
}

#[test]
fn an_update_is_ignored_and_an_installation_and_uninstalls_are_caught() {
    let stage = Stage::new();
    let program = stage.path(r"Program Files\Zorblax");
    // Older than the app, so its name is the only sign.
    stage.file(r"Ana\Local\Zorblax Studio\notes.txt", "one sign only");
    std::thread::sleep(Duration::from_millis(100));
    stage.file(r"Program Files\Zorblax\zorblax.exe", "not a real program");
    stage.file(r"Program Files\Quuxify\quuxify.exe", "not a real program");
    stage.file(r"Ana\Roaming\Zorblax Studio\config.json", &format!(r#"{{"home": "{}"}}"#, program.as_str().replace('\\', r"\\")));
    stage.file(r"Ana\Local\Quuxify\data.json", "{}");
    stage.file(r"Ana\Local\Zorblax Studio Helper\data.json", "{}");
    stage.file(r"Ana\Local\jfq20\data.json", "nobody knows whose this is");
    stage.list("Zorblax", "Zorblax Studio", "1.0");
    stage.list("Quuxify", "Quuxify", "7");

    let list = format!(r"{}\Uninstall", stage.key);
    let keys = [(Hive::User, list.as_str())];
    let store = Store::at(stage.base.join("store"));
    let stop_name = format!(r"Local\{}", stage.key.replace('\\', "-"));
    let (begin_keys, begin_folders) = signs(&stage.folders());
    let mut changes = Changes::new(Event::new(Some(&stop_name)).unwrap(), spots(&keys)).unwrap().and_begins(begin_keys, &begin_folders);
    assert!(changes.is_complete());
    let actions: Mutex<Vec<Action>> = Mutex::default();
    let begun = Instant::now();
    let run = |action: &Action| {
        let at = begun.elapsed();
        let pc = || Pc::read_from(stage.folders(), &keys);
        let worked = match action {
            Action::Save { replaced } => store.save(&pc(), replaced).is_ok(),
            Action::Check(ids) => store.check(&pc(), ids).is_ok(),
            Action::Photo => store.begin(&stage.folders()).is_ok(),
            Action::Links => store.note_links(&win::links(&stage.folders())).is_ok(),
            Action::Wait(_) => true,
        };
        println!("{:.1} s: {action:?} took {:.1} s, worked: {worked}", at.as_secs_f64(), (begun.elapsed() - at).as_secs_f64());
        actions.lock().unwrap().push(action.clone());
        worked
    };
    let busy = AtomicBool::new(false);
    std::thread::scope(|s| {
        let folders = stage.folders();
        let watcher = s.spawn(|| {
            let folders = folders;
            // The test must not depend on what else this PC is installing.
            let at_work = |own: &[WinPath]| busy.load(Relaxed) && !own.is_empty();
            watch(&store, &mut changes, &Setup { folders: &folders, keys: &keys, at_work: &at_work, run: &run })
        });
        // Whatever fails below, the watcher must end, or the test never would.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_for("saved records", 30, || store.index().iter().any(|i| i.app.name == "Zorblax Studio").then_some(()));

            // An update: gone for a moment, then back with a new version.
            stage.unlist("Zorblax");
            std::thread::sleep(Duration::from_secs(3));
            stage.list("Zorblax", "Zorblax Studio", "1.1");
            std::thread::sleep(Duration::from_secs(10));
            assert!(store.reviews().is_empty(), "an update was taken for an uninstall");
            assert!(!actions.lock().unwrap().iter().any(|a| matches!(a, Action::Check(_))));

            // An uninstall that leaves the settings behind.
            busy.store(true, Relaxed);
            stage.unlist("Zorblax");
            std::thread::sleep(Duration::from_secs(9));
            assert!(store.reviews().is_empty(), "did not wait for the uninstaller");
            std::fs::remove_dir_all(program.as_str()).unwrap();
            busy.store(false, Relaxed);
            let gone_at = Instant::now();
            let (_, review): (PathBuf, Review) = wait_for("review", 60, || store.reviews().pop());
            println!("checked {:.1} s after the uninstaller ended", gone_at.elapsed().as_secs_f64());
            assert_eq!(review.apps.len(), 1);
            assert_eq!(review.apps[0].known.installed.app.name, "Zorblax Studio");
            let rating = |path: &str| review.apps[0].found.iter().find(|f| f.item == Item::Folder(stage.path(path))).map(|f| (f.verdict.rating, f.verdict.ticked));
            assert_eq!(rating(r"Ana\Roaming\Zorblax Studio"), Some((Rating::Safe, true)));
            assert_eq!(rating(r"Ana\Local\Zorblax Studio"), Some((Rating::CheckFirst, false)));
            assert_eq!(rating(r"Ana\Local\Zorblax Studio Helper"), None);
            assert_eq!(rating(r"Ana\Local\Quuxify"), None);
            assert!(!review.is_minor());
            // It looked, but it removed nothing.
            assert!(exists(&stage.path(r"Ana\Roaming\Zorblax Studio\config.json")));
            // It keeps nothing about the app except the review.
            wait_for("forgotten app", 10, || store.index().iter().all(|i| i.app.name != "Zorblax Studio").then_some(()));
            assert!(store.known(&review.apps[0].known.installed.app.id).is_none());

            // An installation. Something with an odd name appears together with it,
            // and another app is busy at the same time.
            let photos = || actions.lock().unwrap().iter().filter(|a| **a == Action::Photo).count();
            let photos_before = photos();
            stage.file(r"Program Files\Wibblet\wibblet.exe", "not a real program");
            wait_for("photo", 30, || (photos() > photos_before).then_some(()));
            stage.file(r"Ana\Roaming\qzv83\state.bin", "x");
            stage.file(r"Ana\Roaming\Quuxify\more.json", "{}");
            stage.list("Wibblet", "Wibblet", "1.0");
            let id = format!(r"HKCU\{}\Uninstall\Wibblet", stage.key);
            let known = wait_for("record of the new app", 60, || store.known(&id));
            let arrived = |path: &str| known.claims.iter().any(|c| c.evidence == Evidence::SeenArriving && c.item == Item::Folder(stage.path(path)));
            assert!(arrived(r"Ana\Roaming\qzv83"), "{:?}", known.claims);
            for other in [r"Ana\Roaming\Quuxify", r"Ana\Local\jfq20", r"Ana\Local\Zorblax Studio", r"Program Files\Wibblet"] {
                assert!(!arrived(other), "{other}");
            }
            // Let the watcher finish saving before the app goes.
            wait_for("list of apps", 30, || store.index().iter().any(|i| i.app.id == id).then_some(()));
            // The uninstaller makes a note of its own.
            stage.file(r"Ana\Local\kx7wq\last.log", "x");
            stage.unlist("Wibblet");
            std::fs::remove_dir_all(stage.path(r"Program Files\Wibblet").as_str()).unwrap();
            let all = || store.reviews().into_iter().flat_map(|(_, r)| r.apps).find(|a| a.known.installed.app.name == "Wibblet");
            let left = wait_for("second review", 60, all);
            for path in [r"Ana\Roaming\qzv83", r"Ana\Local\kx7wq"] {
                let odd = left.found.iter().find(|f| f.item == Item::Folder(stage.path(path))).unwrap_or_else(|| panic!("{path} is missing"));
                assert_eq!((odd.verdict.rating, odd.verdict.ticked), (Rating::CheckFirst, false), "{:?}", odd.verdict.reasons);
            }
            assert!(!left.found.iter().any(|f| f.item == Item::Folder(stage.path(r"Ana\Roaming\Quuxify"))));
        }));
        assert!(Event::set_named(&stop_name));
        watcher.join().unwrap();
        if let Err(problem) = result {
            std::panic::resume_unwind(problem);
        }
    });
    let checks = actions.lock().unwrap().iter().filter(|a| matches!(a, Action::Check(_))).count();
    assert_eq!(checks, 2, "checked more than once");
}
