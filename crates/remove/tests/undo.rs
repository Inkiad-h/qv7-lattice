//! Takes things away and brings them back, in a folder and a registry key of its
//! own. What touches the whole machine only runs on GitHub's own machines.
use remove::registry::{self, Tree, Value};
use remove::{Batch, Home, Options, Problem, files, forget, removals, remove, services, tasks, undo, use_admin_rights};
use rules::{Hive, Item, Places, RegPath, WinPath};
use std::collections::BTreeMap;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use win::{Folders, Pc};

struct Room {
    base: WinPath,
    home: Home,
    folders: Folders,
    key: RegPath,
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = files::delete(&self.base);
        let _ = registry::delete_tree(&self.key);
    }
}

impl Room {
    fn new(name: &str) -> Room {
        let name = format!("OcdRemoveTest-{name}-{}", std::process::id());
        // Some machines give the temporary folder in its old short form.
        let base = win::full_path(std::env::temp_dir().to_str().unwrap()).unwrap().join(&name).unwrap();
        files::make(&base).unwrap();
        let home = Home { user: base.join("OCD").unwrap(), machine: base.join("OCD for all").unwrap() };
        Room { base, home, folders: Folders::find(), key: RegPath::new(Hive::User, &format!(r"Software\{name}")).unwrap() }
    }

    fn path(&self, below: &str) -> WinPath {
        self.base.join(below).unwrap()
    }

    fn write(&self, below: &str, text: &str) {
        let path = self.path(below);
        files::make(&path.parent().unwrap()).unwrap();
        std::fs::write(path.as_str(), text).unwrap();
    }

    fn read(&self, below: &str) -> Option<String> {
        std::fs::read_to_string(self.path(below).as_str()).ok()
    }

    fn folder(&self, below: &str) -> Item {
        Item::Folder(self.path(below))
    }

    fn file(&self, below: &str) -> Item {
        Item::File(self.path(below))
    }

    fn batch(&self) -> Batch<'_> {
        Batch::start(&self.home, &self.folders, "Zorblax", None)
    }

    /// Takes one item. Gives the number to undo it with, and what stayed.
    fn take(&self, item: &Item, keeps: &[WinPath]) -> (Option<u64>, Vec<(Item, Problem)>) {
        let mut batch = self.batch();
        let stayed = batch.take(item, keeps);
        (batch.finish(), stayed)
    }

    fn undo(&self, id: Option<u64>) -> Vec<(Item, Problem)> {
        undo(&self.home, &self.folders, id.expect("something was removed")).unwrap()
    }

    /// Every file below this folder, with its text.
    fn all(&self, below: &str) -> BTreeMap<String, String> {
        fn walk(folder: &Path, out: &mut BTreeMap<String, String>) {
            for entry in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
                if entry.is_dir() {
                    out.insert(entry.display().to_string(), "folder".into());
                    walk(&entry, out);
                } else {
                    out.insert(entry.display().to_string(), std::fs::read_to_string(&entry).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(Path::new(self.path(below).as_str()), &mut out);
        out
    }
}

fn run(program: &str, args: &[&str]) {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(out.status.success(), "{program} {args:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn folders_come_back_and_the_users_files_never_leave() {
    let room = Room::new("folders");
    for (file, text) in [(r"App\a.txt", "one"), (r"App\sub\b.txt", "two"), (r"App\sub\deep\c.txt", "three"), (r"App\mine\diary.txt", "dear diary")] {
        room.write(file, text);
    }
    std::fs::create_dir(room.path(r"App\empty").as_str()).unwrap();
    let before = room.all("App");
    // As a whole.
    let (id, stayed) = room.take(&room.folder("App"), &[]);
    assert!(stayed.is_empty() && !files::exists(&room.path("App")), "{stayed:?}");
    let list = removals(&room.home);
    assert_eq!((list.len(), list[0].app.as_str(), list[0].things, Some(list[0].id)), (1, "Zorblax", 1, id));
    assert!(room.undo(id).is_empty());
    assert_eq!(room.all("App"), before);
    assert!(removals(&room.home).is_empty());
    assert_eq!(undo(&room.home, &room.folders, id.unwrap()), Err(Problem::Gone));
    // Without what the user made.
    let (id, stayed) = room.take(&room.folder("App"), &[room.path(r"App\mine")]);
    assert!(stayed.is_empty(), "{stayed:?}");
    assert_eq!(room.all("App").len(), 2, "only the diary and its folder");
    assert!(room.undo(id).is_empty());
    assert_eq!(room.all("App"), before);
    // Nothing there, so nothing to undo.
    assert_eq!(room.take(&room.folder("No such app"), &[]), (None, vec![(room.folder("No such app"), Problem::Gone)]));
    assert!(files::entries(&room.path(r"OCD\removed")).unwrap().is_empty());
}

#[test]
fn what_a_program_uses_stays_and_the_rest_goes() {
    let room = Room::new("use");
    [r"App\a.txt", r"App\sub\locked.bin", r"App\sub\b.txt"].iter().for_each(|f| room.write(f, "x"));
    let before = room.all("App");
    let open = std::fs::File::options().read(true).share_mode(0).open(room.path(r"App\sub\locked.bin").as_str()).unwrap();
    let (id, stayed) = room.take(&room.folder("App"), &[]);
    assert_eq!(stayed, [(room.file(r"App\sub\locked.bin"), Problem::InUse)]);
    assert!(room.read(r"App\a.txt").is_none() && room.read(r"App\sub\b.txt").is_none());
    drop(open);
    assert!(room.undo(id).is_empty());
    assert_eq!(room.all("App"), before);
}

#[test]
fn something_newer_is_never_replaced() {
    let room = Room::new("newer");
    room.write(r"App\a.txt", "old");
    room.write(r"App\b.txt", "old");
    let (id, _) = room.take(&room.folder("App"), &[]);
    room.write(r"App\a.txt", "new");
    assert_eq!(room.undo(id), [(room.folder("App"), Problem::Taken)]);
    assert_eq!((room.read(r"App\a.txt").unwrap().as_str(), room.read(r"App\b.txt").unwrap().as_str()), ("new", "old"));
    // It is still kept, and comes back when there is room.
    assert_eq!(removals(&room.home).len(), 1);
    std::fs::remove_file(room.path(r"App\a.txt").as_str()).unwrap();
    assert!(room.undo(id).is_empty());
    assert_eq!(room.read(r"App\a.txt").unwrap(), "old");
}

#[test]
fn links_are_not_followed() {
    let room = Room::new("links");
    room.write(r"Real\photo.txt", "mine");
    std::fs::create_dir(room.path("App").as_str()).unwrap();
    run("cmd", &["/C", "mklink", "/J", room.path(r"App\link").as_str(), room.path("Real").as_str()]);
    let through = room.file(r"App\link\photo.txt");
    assert_eq!(room.take(&through, &[]), (None, vec![(through, Problem::LeadsElsewhere)]));
    // The link goes and comes back, and what it leads to never moves.
    let (id, stayed) = room.take(&room.folder("App"), &[]);
    assert!(stayed.is_empty(), "{stayed:?}");
    assert_eq!(room.read(r"Real\photo.txt").unwrap(), "mine");
    assert!(room.undo(id).is_empty());
    assert_eq!(room.read(r"App\link\photo.txt").unwrap(), "mine");
    // Deleting for good does not follow it either.
    let (id, _) = room.take(&room.folder("App"), &[]);
    forget(&room.home, &room.folders, id.unwrap()).unwrap();
    assert_eq!(room.read(r"Real\photo.txt").unwrap(), "mine");
    assert!(removals(&room.home).is_empty() && !files::exists(&room.path(&format!(r"OCD\removed\{}", id.unwrap()))));
}

/// Somebody swaps a folder on the way for a link, again and again, while we work.
#[test]
fn nobody_can_swap_a_folder_under_our_hands() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let room = Room::new("swap");
    for n in 0..40 {
        room.write(&format!(r"Victim\Data\of the victim {n}.txt"), "precious");
    }
    let victim = room.all("Victim");
    let is_over = AtomicBool::new(false);
    let (way, aside, link) = (room.path("App"), room.path("App aside"), room.path("App link"));
    // Made only once, so that changing one for the other takes no time.
    let linked = Command::new("cmd").args(["/C", "mklink", "/J", link.as_str(), room.path("Victim").as_str()]).output();
    assert!(linked.is_ok_and(|o| o.status.success()));
    let rename = |from: &WinPath, to: &WinPath| std::fs::rename(from.as_str(), to.as_str()).is_ok();
    let (swaps, takes, lost) = std::thread::scope(|s| {
        let swapping = s.spawn(|| {
            let mut swaps = 0;
            while !is_over.load(Ordering::Relaxed) {
                if rename(&way, &aside) {
                    if rename(&link, &way) {
                        swaps += 1;
                        std::thread::sleep(std::time::Duration::from_micros(swaps % 7 * 300));
                        // It cannot be renamed while somebody has something open below it.
                        while !rename(&way, &link) {
                            std::thread::yield_now();
                        }
                    }
                    if !rename(&aside, &way) {
                        // The other side has made it anew.
                        let _ = std::fs::remove_dir_all(aside.as_str());
                    }
                }
                std::thread::yield_now();
            }
            swaps
        });
        let start = std::time::Instant::now();
        let (mut takes, mut lost) = (0, 0);
        while start.elapsed().as_secs() < 8 {
            let _ = std::fs::create_dir_all(room.path(r"App\Data").as_str());
            for n in 0..40 {
                let _ = std::fs::write(room.path(&format!(r"App\Data\{n}.txt")).as_str(), "of the app");
            }
            let (id, _) = room.take(&room.folder(r"App\Data"), &[]);
            lost = victim.keys().filter(|f| !Path::new(f).exists()).count();
            if lost > 0 {
                break;
            }
            if let Some(id) = id {
                takes += 1;
                let _ = undo(&room.home, &room.folders, id);
                let _ = forget(&room.home, &room.folders, id);
            }
        }
        is_over.store(true, Ordering::Relaxed);
        (swapping.join().unwrap(), takes, lost)
    });
    println!("{swaps} swaps, {takes} removals");
    assert_eq!(lost, 0, "files of somebody else were taken");
    assert!(swaps > 20 && takes > 5, "only {swaps} swaps and {takes} removals");
    let now = room.all("Victim");
    victim.iter().for_each(|(file, text)| assert_eq!(now.get(file), Some(text), "{file} must stay"));
}

#[test]
fn an_undo_works_after_a_power_cut() {
    let room = Room::new("power");
    room.write(r"App\a.txt", "one");
    room.write("b.txt", "two");
    let mut batch = room.batch();
    assert!(batch.take(&room.folder("App"), &[]).is_empty() && batch.take(&room.file("b.txt"), &[]).is_empty());
    let id = batch.finish();
    let journal = room.path(&format!(r"OCD\removed\{}\journal.jsonl", id.unwrap()));
    let text = std::fs::read_to_string(journal.as_str()).unwrap();
    // It was cut off after doing the last step and before writing that down, and
    // half a line is left of the next one.
    let kept: Vec<&str> = text.lines().filter(|line| !line.contains("Done")).collect();
    assert_eq!((text.lines().count(), kept.len()), (5, 3));
    std::fs::write(journal.as_str(), format!("{}\n{{\"Begin\":[2,{{\"Mov", kept.join("\n"))).unwrap();
    assert!(room.undo(id).is_empty());
    assert_eq!((room.read(r"App\a.txt").unwrap().as_str(), room.read("b.txt").unwrap().as_str()), ("one", "two"));
}

fn value(name: &str, kind: u32, data: &[u8]) -> Value {
    Value { name: name.into(), kind, data: data.into() }
}

fn text(name: &str, kind: u32, text: &str) -> Value {
    registry::with_text(&value(name, kind, &[]), text)
}

fn tree(name: &str, values: Vec<Value>, below: Vec<Tree>) -> Tree {
    Tree { name: name.into(), values, below, rights: vec![] }
}

#[test]
fn the_registry_comes_back() {
    let room = Room::new("registry");
    let inner = tree("Inner", vec![value("number", 4, &[1, 2, 3, 4]), value("", 1, &[0x41, 0, 0, 0])], vec![tree("Größe", vec![], vec![])]);
    // An odd kind, no data at all, and data that is no real text.
    let app = tree("App", vec![value("odd", 0x1234, &[9]), value("none", 0, &[]), value("bad text", 1, &[1, 2, 3])], vec![inner]);
    let keep = tree("Keep", vec![text("setting", 1, "x")], vec![]);
    registry::restore_tree(&room.key, &tree("", vec![], vec![app, keep])).unwrap();
    let before = registry::read_tree(&room.key).unwrap();
    assert!(!before.rights.is_empty());
    let key = Item::Key(room.key.join("App").unwrap());
    let (id, stayed) = room.take(&key, &[]);
    assert!(stayed.is_empty(), "{stayed:?}");
    assert_eq!(registry::read_tree(&room.key).unwrap().below.len(), 1, "only Keep is left");
    assert!(room.undo(id).is_empty());
    assert_eq!(registry::read_tree(&room.key).unwrap(), before);

    let place = room.key.join("Keep").unwrap();
    let (id, _) = room.take(&Item::Value(place.clone(), "SETTING".into()), &[]);
    assert_eq!(registry::read_value(&place, "setting"), Err(Problem::Gone));
    registry::write_value(&place, &text("setting", 1, "newer")).unwrap();
    assert_eq!(room.undo(id).len(), 1, "the newer one stays");
    registry::delete_value(&place, "setting").unwrap();
    assert!(room.undo(id).is_empty());
    assert_eq!(registry::read_tree(&room.key).unwrap(), before);
}

#[test]
fn one_folder_leaves_the_path_and_finds_its_place_again() {
    let room = Room::new("path");
    let old = r#"C:\One;%ProgramData%\Two\;C:\Three;"C:\ProgramData\two";"#;
    registry::restore_tree(&room.key, &tree("", vec![text("Path", 2, old)], vec![])).unwrap();
    let now = || registry::text_of(&registry::read_value(&room.key, "Path").unwrap()).unwrap();
    let (id, stayed) = room.take(&Item::PathPart(room.key.clone(), WinPath::parse(r"C:\ProgramData\Two").unwrap()), &[]);
    assert_eq!((stayed, now().as_str()), (vec![], r"C:\One;C:\Three;"));
    // Another app added itself in the meantime.
    registry::write_value(&room.key, &text("Path", 2, r"C:\One;C:\Three;C:\Four;")).unwrap();
    assert!(room.undo(id).is_empty());
    assert_eq!(now(), r#"C:\One;%ProgramData%\Two\;C:\Three;"C:\ProgramData\two";C:\Four;"#);
    assert_eq!(registry::read_value(&room.key, "Path").unwrap().kind, 2);
}

/// What the user agreed to may be true no more when it is about to happen.
#[test]
fn everything_is_checked_again_before_it_goes() {
    let room = Room::new("again");
    let list = room.key.join("Uninstall").unwrap();
    let entry = |name: &str, folder: &str| {
        let folder = room.path(folder);
        let uninstall = format!(r#""{folder}\remove.exe""#);
        let texts = vec![text("DisplayName", 1, name), text("InstallLocation", 1, folder.as_str()), text("UninstallString", 1, &uninstall)];
        registry::restore_tree(&list.join(name).unwrap(), &tree("", texts, vec![])).unwrap();
    };
    let (roaming, real) = (room.path(r"Ana\Roaming"), Folders::find());
    let folders = || Folders {
        places: Places {
            program_files: vec![room.path("Program Files")],
            users: vec![],
            profile: vec![room.path("Ana"), room.path("Program Files")],
            app_data: vec![roaming.clone()],
            temp: vec![],
            ..real.places.clone()
        },
        roaming: Some(roaming.clone()),
        local: Some(room.path(r"Ana\Local")),
        ..Folders::find()
    };
    let read = || Pc::read_from(folders(), &[(Hive::User, list.as_str())]);
    room.write(r"Program Files\Zorblax\zorblax.dat", "left behind");
    room.write(r"Ana\Roaming\Zorblax\settings.json", "{}");
    entry("Zorblax", r"Program Files\Zorblax");
    let known = read().apps.into_iter().find(|k| k.installed.app.name == "Zorblax").expect("it is listed");
    registry::delete_tree(&list.join("Zorblax").unwrap()).unwrap();

    let program = room.folder(r"Program Files\Zorblax");
    let wanted = [program.clone(), room.folder(r"Ana\Roaming\Zorblax"), room.folder(r"Ana\Roaming"), room.folder(r"Ana\Roaming\Never There")];
    let pc = read();
    let shown = pc.check(&known, &|| false);
    assert!(shown.iter().any(|f| f.item == program && f.verdict.ticked), "{shown:?}");
    // Now another app moves in.
    room.write(r"Program Files\Zorblax\Quuxify\quuxify.dat", "needed");
    entry("Quuxify", r"Program Files\Zorblax\Quuxify");
    let outcome = remove(&room.home, &read(), &known, &wanted, Options::default());
    let mut stayed: Vec<String> = outcome.stayed.iter().map(|(item, problem)| format!("{} {problem:?}", item.path().unwrap().name())).collect();
    stayed.sort();
    assert_eq!(stayed, ["Never There Gone", "Roaming NotAgreed", "Zorblax NotAgreed"]);
    assert_eq!(outcome.gone, [room.folder(r"Ana\Roaming\Zorblax")]);
    assert!(room.read(r"Program Files\Zorblax\zorblax.dat").is_some() && room.read(r"Ana\Roaming\Zorblax\settings.json").is_none());
    assert!(undo(&room.home, &folders(), outcome.id.unwrap()).unwrap().is_empty());
    assert!(room.read(r"Ana\Roaming\Zorblax\settings.json").is_some());
}

fn is_throw_away_machine() -> bool {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
    is("GITHUB_ACTIONS", "true") && is("RUNNER_ENVIRONMENT", "github-hosted")
}

/// Services, tasks and what protection programs lock against everybody.
#[test]
fn the_machines_part_comes_back_too() {
    if !is_throw_away_machine() {
        println!("skipped, because this is a real PC");
        return;
    }
    assert!(use_admin_rights(), "GitHub's machines let us do everything");
    let mut room = Room::new("machine");
    let name = room.key.name().to_string();
    let data = room.folders.program_data.clone().unwrap();
    room.home.machine = data.join(&format!("{name} home")).unwrap();
    let shared = data.join(&name).unwrap();
    files::make(&shared.join("inner").unwrap()).unwrap();
    std::fs::write(shared.join(r"inner\a.txt").unwrap().as_str(), "locked").unwrap();
    run("icacls", &[shared.as_str(), "/deny", "*S-1-1-0:(OI)(CI)F"]);
    let rights_of = |path: &WinPath| {
        let out = Command::new("powershell").args(["-NoProfile", "-Command", &format!("(Get-Item -Force '{path}').GetAccessControl('Access').Sddl")]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let locked_key = RegPath::new(Hive::Machine, &format!(r"SOFTWARE\{name}")).unwrap();
    registry::restore_tree(&locked_key, &tree("", vec![text("a", 1, "b")], vec![tree("below", vec![], vec![])])).unwrap();
    run("powershell", &["-NoProfile", "-Command", &format!(
        "$k=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SOFTWARE\\{name}','ReadWriteSubTree','ChangePermissions,ReadPermissions');\
         $a=$k.GetAccessControl();$e=New-Object System.Security.Principal.SecurityIdentifier('S-1-1-0');\
         $a.AddAccessRule((New-Object System.Security.AccessControl.RegistryAccessRule($e,'FullControl','Deny')));$k.SetAccessControl($a)"
    )]);
    assert!(win::Key::open(&locked_key).is_err(), "it is locked");
    let command = r"C:\Windows\System32\svchost.exe -k nothing";
    run("sc.exe", &["create", &name, "type=", "own", "start=", "demand", "binPath=", command, "DisplayName=", "Room for tests", "depend=", "RpcSs/EventLog"]);
    run("sc.exe", &["description", &name, "Does nothing"]);
    run("sc.exe", &["failure", &name, "reset=", "60", "actions=", "restart/1000"]);
    let task = format!(r"\{name}\Deep\Update");
    run("schtasks", &["/create", "/f", "/sc", "onlogon", "/tn", &task, "/tr", r"C:\Windows\System32\cmd.exe /C exit"]);
    // Old installers give Windows itself a right that it has anyway.
    run("powershell", &["-NoProfile", "-Command", &format!(
        "$s=New-Object -ComObject Schedule.Service;$s.Connect();$t=$s.GetFolder('\\{name}\\Deep').GetTask('Update');\
         $t.SetSecurityDescriptor('D:(A;;FX;;;SY)(A;;FA;;;BA)(A;;FR;;;AU)',16);$t.GetSecurityDescriptor(4)"
    )]);

    let service = RegPath::new(Hive::Machine, &format!(r"SYSTEM\CurrentControlSet\Services\{name}")).unwrap();
    let state = || (registry::read_tree(&locked_key), services::read(&name), registry::read_tree(&service), tasks::read(&task), rights_of(&shared));
    let before = state();
    assert!(before.0.is_ok() && before.1.is_ok() && before.2.is_ok() && before.3.is_ok() && before.4.contains("(D;"), "{before:?}");

    let items = [Item::Task(task.clone()), Item::Service(name.clone()), Item::Key(locked_key.clone()), Item::Folder(shared.clone())];
    let mut batch = room.batch();
    for item in &items {
        let stayed = batch.take(item, &[]);
        assert!(stayed.is_empty(), "{stayed:?}");
    }
    let id = batch.finish();
    let after = state();
    assert_eq!((&after.0, &after.1, &after.2, &after.3), (&Err(Problem::Gone), &Err(Problem::Gone), &Err(Problem::Gone), &Err(Problem::Gone)));
    assert!(!files::exists(&shared));
    assert!(files::is_protected(&room.home.machine).unwrap(), "normal programs must not get in");
    assert_eq!(removals(&room.home).len(), 1);
    // The folder in the task list went too, because it was empty.
    assert!(!Command::new("schtasks").args(["/query", "/tn", &format!(r"\{name}\")]).output().unwrap().status.success());

    let problems = room.undo(id);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(state(), before);

    // Somebody made our folder first and keeps it open, to change it later.
    let early = room.path("early");
    files::make(&early.join("removed").unwrap()).unwrap();
    let open = std::fs::File::options().read(true).access_mode(0x000F_0000 | 0x0012_0089).custom_flags(0x0200_0000).open(early.as_str()).unwrap();
    files::make_protected(&early).unwrap();
    assert!(files::is_protected(&early).unwrap() && files::entries(&early).unwrap().is_empty());
    assert!(files::exists(&room.path(r"early (not ours 1)\removed")), "what they have open is another folder now");
    drop(open);

    // A journal that anybody could have written is not believed.
    let planted = room.home.machine.join(r"removed\5").unwrap();
    files::make(&planted).unwrap();
    std::fs::write(planted.join("journal.jsonl").unwrap().as_str(), "{\"Start\":{\"format\":1,\"app\":\"Evil\"}}\n").unwrap();
    assert!(removals(&room.home).is_empty());
    assert_eq!(undo(&room.home, &room.folders, 5), Err(Problem::NoJournal));

    // Even what is locked can be deleted for good.
    let mut batch = room.batch();
    items.iter().for_each(|item| assert!(batch.take(item, &[]).is_empty(), "{item}"));
    forget(&room.home, &room.folders, batch.finish().unwrap()).unwrap();
    assert_eq!(files::entries(&room.home.machine.join("removed").unwrap()).unwrap(), [planted]);
    files::delete(&room.home.machine).unwrap();
}
