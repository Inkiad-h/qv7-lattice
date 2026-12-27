//! Two made-up PCs in a folder of their own. Nothing here touches the registry, the
//! Start menu or an app.
use super::bring::{All, Source, bring_from};
use super::make::{Load, pack, take};
use super::spots::{Place, Spots};
use super::*;
use remove::{Batch, Home, Scope, files};
use rules::{Places, WinPath};
use std::io::Write;
use std::sync::atomic::AtomicBool;
use win::Folders;

struct Room {
    base: WinPath,
}

impl Drop for Room {
    fn drop(&mut self) {
        _ = files::delete(&self.base);
    }
}

struct Pc {
    root: WinPath,
    folders: Folders,
    spots: Spots,
    home: Home,
}

impl Room {
    fn new(name: &str) -> Room {
        let temp = win::full_path(std::env::temp_dir().to_str().unwrap()).unwrap();
        let base = temp.join(&format!("ocd-backup-{name}-{}", std::process::id())).unwrap();
        files::make(&base).unwrap();
        Room { base }
    }

    fn file(&self) -> PathBuf {
        PathBuf::from(self.base.join("one.ocdbackup").unwrap().as_str())
    }

    fn pc(&self, name: &str, user: &str) -> Pc {
        let root = self.base.join(name).unwrap();
        let at = |more: &str| root.join(more).unwrap();
        let of = |more: &str| at(&format!(r"Users\{user}\{more}"));
        let folders = Folders {
            places: Places {
                windows: vec![at("Windows")],
                program_files: vec![at("Program Files")],
                program_data: vec![at("ProgramData")],
                users: vec![at("Users")],
                profile: vec![at(&format!(r"Users\{user}"))],
                app_data: vec![of(r"AppData\Roaming"), of(r"AppData\Local")],
                user_content: vec![of("Documents")],
                shortcuts: vec![of(r"AppData\Roaming\Microsoft\Windows\Start Menu")],
                ..Default::default()
            },
            roaming: Some(of(r"AppData\Roaming")),
            local: Some(of(r"AppData\Local")),
            local_low: None,
            home: Some(at(&format!(r"Users\{user}"))),
            program_data: Some(at("ProgramData")),
            program_files: Some(at("Program Files")),
            program_files_32: None,
        };
        let spots = Spots(vec![
            (Place::Home, at(&format!(r"Users\{user}"))),
            (Place::Roaming, of(r"AppData\Roaming")),
            (Place::Local, of(r"AppData\Local")),
            (Place::Documents, of("Documents")),
            (Place::StartMenu, of(r"AppData\Roaming\Microsoft\Windows\Start Menu")),
            (Place::ProgramData, at("ProgramData")),
            (Place::Programs, at("Program Files")),
        ]);
        let home = Home { user: of(r"AppData\Local\OCD"), machine: at(r"ProgramData\OCD") };
        spots.0.iter().for_each(|(_, path)| files::make(path).unwrap());
        Pc { root, folders, spots, home }
    }
}

impl Pc {
    fn path(&self, place: Place, more: &str) -> WinPath {
        self.spots.join(place, more).unwrap()
    }

    fn write(&self, place: Place, more: &str, text: impl AsRef<[u8]>) {
        let path = self.path(place, more);
        files::make(&path.parent().unwrap()).unwrap();
        std::fs::write(path.as_str(), text).unwrap();
    }

    fn read(&self, place: Place, more: &str) -> Option<String> {
        std::fs::read_to_string(self.path(place, more).as_str()).ok()
    }

    fn all(&self) -> All<'_> {
        All { home: &self.home, folders: &self.folders, spots: self.spots.clone(), scope: Scope::User }
    }

    /// Everything in it, to see whether something came that should not.
    fn files(&self) -> Vec<String> {
        fn walk(folder: &WinPath, out: &mut Vec<String>) {
            for path in files::entries(folder).unwrap() {
                if files::is_real_folder(&path) { walk(&path, out) } else { out.push(path.to_string()) }
            }
        }
        let mut out = vec![];
        walk(&self.root, &mut out);
        out
    }

    fn bring(&self, file: &Path, wish: Wish) -> (Result<Brought, String>, Option<u64>) {
        let mut batch = Batch::start(&self.home, &self.folders, "Zorblax", None);
        let result = bring_from(&mut Source::open(file).unwrap(), &self.all(), &wish, 7, Some(&mut batch), &mut |_| true);
        assert!(!files::exists(&self.home.user.join(r"restoring\7").unwrap()), "nothing stays half done");
        (result, batch.finish())
    }
}

fn planned() -> Planned {
    Planned { name: "Zorblax".into(), ..Default::default() }
}

fn about(pc: &Pc, saved: Saved) -> About {
    About { format: FORMAT.into(), version: VERSION, made: 1_766_000_000, pc: "OLD".into(), user: "S-1".into(), spots: pc.spots.clone(), apps: vec![saved] }
}

fn piece(part: Part, place: Place, path: &str) -> Piece {
    Piece { part, place, path: path.into(), is_folder: true, stays: false }
}

const ALL: Wish = Wish { app: 0, program: true, data: true, own: true };

#[test]
fn an_app_moves_to_another_pc() {
    let room = Room::new("move");
    let (old, new) = (room.pc("old", "Ana"), room.pc("new", "Ben"));
    let large: Vec<u8> = (0..5_000_000u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    old.write(Place::Local, r"Programs\Zorblax\zorblax.exe", &large);
    old.write(Place::Local, r"Programs\Zorblax\lib\cache\a.dll", "code");
    let settings = format!(r#"{{"last":"{}"}}"#, old.path(Place::Documents, r"Zorblax\ä.txt").as_str().replace('\\', r"\\"));
    old.write(Place::Roaming, r"Zorblax\settings.json", &settings);
    old.write(Place::Roaming, r"Zorblax\Code Cache\x", "made again");
    files::make(&old.path(Place::Roaming, r"Zorblax\empty")).unwrap();
    old.write(Place::Documents, r"Zorblax\ä.txt", "from Ana");
    old.write(Place::Documents, r"Zorblax\two.txt", "two");
    old.write(Place::Local, r"Packages\Zorb_1\LocalState\a", "store");
    let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    std::fs::File::options().write(true).open(old.path(Place::Documents, r"Zorblax\two.txt").as_str()).unwrap().set_modified(long_ago).unwrap();

    let stop = AtomicBool::new(false);
    let mut load = Load { saved: Saved { app: planned(), folder: "Zorblax".into(), has_program: true, has_data: true, has_own: true, ..Default::default() }, ..Default::default() };
    let pieces = [
        piece(Part::Program, Place::Local, r"Programs\Zorblax"),
        piece(Part::Data, Place::Roaming, "Zorblax"),
        piece(Part::Own, Place::Documents, "Zorblax"),
        Piece { stays: true, ..piece(Part::Data, Place::Local, r"Packages\Zorb_1\LocalState") },
        piece(Part::Data, Place::Roaming, "Nothing"),
    ];
    let bytes: Vec<u64> = pieces.map(|p| { let path = old.path(p.place, &p.path); take(&mut load, 0, p, &path, &[], &stop) }).into();
    assert_eq!((bytes[0], bytes[4], load.saved.pieces.len()), (5_000_004, 0, 4));
    let missed = pack(&room.file(), about(&old, std::mem::take(&mut load.saved)), vec![load], &stop, &|_| {}).unwrap();
    assert_eq!(missed, []);

    let opened = Source::open(&room.file()).unwrap();
    assert_eq!((opened.about.pc.as_str(), opened.about.apps[0].app.name.as_str()), ("OLD", "Zorblax"));
    new.write(Place::Roaming, r"Zorblax\settings.json", "the old one of Ben");
    new.write(Place::Documents, r"Zorblax\ä.txt", "from Ben");
    new.write(Place::Local, r"Packages\Zorb_1\LocalState\b", "from Windows");

    let (brought, id) = new.bring(&room.file(), ALL);
    let brought = brought.unwrap();
    assert_eq!((brought.files, brought.there, brought.stayed.as_slice()), (5, 1, &[][..]));
    assert_eq!(std::fs::read(new.path(Place::Local, r"Programs\Zorblax\zorblax.exe").as_str()).unwrap(), large);
    assert_eq!(new.read(Place::Local, r"Programs\Zorblax\lib\cache\a.dll").as_deref(), Some("code"), "a program is whole");
    let follows = settings.replace(&old.root.as_str().replace('\\', r"\\"), &new.root.as_str().replace('\\', r"\\")).replace("Ana", "Ben");
    assert_eq!(new.read(Place::Roaming, r"Zorblax\settings.json"), Some(follows));
    assert_eq!(new.read(Place::Roaming, r"Zorblax\Code Cache\x"), None);
    assert!(files::is_real_folder(&new.path(Place::Roaming, r"Zorblax\empty")));
    assert_eq!(new.read(Place::Documents, r"Zorblax\ä.txt").as_deref(), Some("from Ben"), "the user's own files are never replaced");
    assert_eq!(new.read(Place::Local, r"Packages\Zorb_1\LocalState\a").as_deref(), Some("store"));
    assert_eq!(new.read(Place::Local, r"Packages\Zorb_1\LocalState\b"), None);
    let time = std::fs::metadata(new.path(Place::Documents, r"Zorblax\two.txt").as_str()).unwrap().modified().unwrap();
    assert!(time.duration_since(long_ago).map_or_else(|e| e.duration(), |d| d).as_secs() <= 2, "{time:?}");

    // What was there before is in the leftover trash.
    let things = remove::things(&new.home, id.unwrap());
    assert_eq!(things.len(), 2, "{things:?}");
    let trash = new.files().into_iter().filter(|f| f.contains(r"\OCD\")).filter_map(|f| std::fs::read_to_string(f).ok()).collect::<Vec<_>>();
    assert!(trash.iter().any(|t| t == "the old one of Ben") && trash.iter().any(|t| t == "from Windows"));
}

#[test]
fn only_what_was_asked_for_comes_back() {
    let room = Room::new("some");
    let (old, new) = (room.pc("old", "Ana"), room.pc("new", "Ana"));
    old.write(Place::Roaming, r"Zorblax\a", "a");
    old.write(Place::Documents, r"Zorblax\b", "b");
    let stop = AtomicBool::new(false);
    let mut load = Load { saved: Saved { app: planned(), folder: "Zorblax".into(), ..Default::default() }, ..Default::default() };
    for p in [piece(Part::Data, Place::Roaming, "Zorblax"), piece(Part::Own, Place::Documents, "Zorblax")] {
        let path = old.path(p.place, &p.path);
        take(&mut load, 0, p, &path, &[], &stop);
    }
    pack(&room.file(), about(&old, std::mem::take(&mut load.saved)), vec![load], &stop, &|_| {}).unwrap();
    let (brought, id) = new.bring(&room.file(), Wish { own: true, ..Wish::default() });
    assert_eq!((brought.unwrap().files, id), (1, None));
    assert_eq!((new.read(Place::Roaming, r"Zorblax\a"), new.read(Place::Documents, r"Zorblax\b").as_deref()), (None, Some("b")));

    // Stopped in the middle: nothing is there, and what was there still is.
    new.write(Place::Roaming, r"Zorblax\a", "mine");
    let mut batch = Batch::start(&new.home, &new.folders, "Zorblax", None);
    let result = bring_from(&mut Source::open(&room.file()).unwrap(), &new.all(), &ALL, 8, Some(&mut batch), &mut |_| false);
    assert_eq!((result.unwrap_err().as_str(), batch.finish()), (crate::updates::STOPPED, None));
    assert_eq!(new.read(Place::Roaming, r"Zorblax\a").as_deref(), Some("mine"));
}

/// Somebody else may have made the file.
#[test]
fn a_bad_file_gets_nowhere() {
    let room = Room::new("bad");
    let new = room.pc("new", "Ben");
    new.write(Place::Roaming, r"Other\settings", "of another app");
    let bad = [
        piece(Part::Data, Place::Roaming, r"Microsoft\Windows\Start Menu\Programs\Startup"),
        piece(Part::Program, Place::StartMenu, r"Programs\Startup"),
        piece(Part::Program, Place::Roaming, r"Microsoft\Windows\Start Menu\Programs\Startup"),
        piece(Part::Program, Place::Documents, "Zorblax"),
        piece(Part::Data, Place::Local, r"Programs\Zorblax"),
        piece(Part::Data, Place::Local, r"..\Roaming\Zorblax"),
        piece(Part::Data, Place::Local, "Microsoft"),
        piece(Part::Data, Place::Home, "AppData"),
        piece(Part::Own, Place::Roaming, "Zorblax"),
        piece(Part::Data, Place::ProgramData, "Zorblax"),
        piece(Part::Program, Place::Programs, "Zorblax"),
        piece(Part::Data, Place::Roaming, ""),
        piece(Part::Data, Place::Roaming, "Good"),
    ];
    let mut zip = zip::ZipWriter::new(File::create(room.file()).unwrap());
    let plain = zip::write::SimpleFileOptions::default();
    let inside = bad.iter().map(|p| format!("Zorblax/{}/{}/evil.exe", p.place.name(), p.path.replace('\\', "/")));
    let others = [
        "Zorblax/Roaming/Good/../../evil.exe", "Zorblax/Roaming/Good/..\\evil.exe", "Zorblax/Roaming/Good/a:b", "Zorblax/Roaming/Good/nul.txt",
        "Zorblax/Roaming/Goodies/evil.exe", "Zorblax/Roaming/Good//evil.exe", "/evil.exe", "C:/evil.exe", "Zorblax/evil.exe",
        "Zorblax/Nowhere/evil.exe", "Zorblax/Roaming/Other/evil.exe", "Zorblax/Roaming/Good", "Zorblax/Roaming/Good/fine.txt",
    ];
    for name in inside.chain(others.map(String::from)) {
        // The crate itself does not want to write some of these.
        if zip.start_file(name, plain).is_ok() {
            zip.write_all(b"x").unwrap();
        }
    }
    let about = about(&room.pc("old", "Ana"), Saved { app: planned(), folder: "Zorblax".into(), pieces: bad.to_vec(), ..Default::default() });
    zip.start_file(ABOUT, plain).unwrap();
    zip.write_all(&serde_json::to_vec(&about).unwrap()).unwrap();
    zip.finish().unwrap();

    let (brought, _) = new.bring(&room.file(), ALL);
    assert_eq!(brought.unwrap().stayed, []);
    let mut there: Vec<String> = new.files().iter().map(|f| f.trim_start_matches(new.root.as_str()).to_string()).collect();
    there.sort();
    assert_eq!(there, [r"\Users\Ben\AppData\Roaming\Good\evil.exe", r"\Users\Ben\AppData\Roaming\Good\fine.txt", r"\Users\Ben\AppData\Roaming\Other\settings"]);
}

#[test]
fn other_files_are_no_backup() {
    let room = Room::new("other");
    std::fs::write(room.file(), "a letter").unwrap();
    assert_eq!(open(&room.file()).unwrap_err(), NOT_A_BACKUP);
    let mut zip = zip::ZipWriter::new(File::create(room.file()).unwrap());
    zip.start_file("a.txt", zip::write::SimpleFileOptions::default()).unwrap();
    zip.finish().unwrap();
    assert_eq!(open(&room.file()).unwrap_err(), NOT_A_BACKUP);
}

#[test]
fn a_backup_has_a_name() {
    assert!(usual_name(&["Lamp: 2/3"]).starts_with("Lamp 23, "));
    assert!(usual_name(&["a", "b"]).starts_with("2 apps, ") && usual_name(&["a"]).ends_with(".ocdbackup"));
}
