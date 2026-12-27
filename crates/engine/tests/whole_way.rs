//! Goes the whole way with real apps: list, uninstall, review, remove, undo. It
//! installs and uninstalls things, so it only runs on a machine that is thrown away
//! afterwards, and only when it is asked for by name.
use engine::backup::{self, Choices, Ended as Restored, Restoring, Wish};
use engine::keep::Fate;
use engine::work::Ended;
use engine::{Again, Left, List, Listed, Origin, Work, run};
use rules::Item;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use win::Source;

const APPS: [&str; 5] = ["Notepad++.Notepad++", "WinMerge.WinMerge", "Greenshot.Greenshot", "jqlang.jq", "File-New-Project.EarTrumpet"];

fn is_throw_away_machine() -> bool {
    std::env::var("OCD_LAB").is_ok_and(|v| v == "yes") && std::env::var("GITHUB_ACTIONS").is_ok()
}

fn install(id: &str) {
    let start = Instant::now();
    let result = run::install(&Again::Winget(id.into()), &AtomicBool::new(false), &|_| {});
    println!("installed {id} in {} s: {result:?}", start.elapsed().as_secs());
}

/// Where the time goes when the pane beside the list is filled. The first round is
/// the one that people feel.
#[test]
#[ignore]
fn how_fast() {
    assert!(is_throw_away_machine(), "only to keep the others company");
    for round in 0..3 {
        let start = Instant::now();
        let at = |what: &str, since: Instant| println!("  {round} {what}: {} ms", since.elapsed().as_millis());
        let pc = win::Pc::read();
        at("read", start);
        println!("    {:?}", pc.timings.iter().map(|(n, t)| format!("{n} {}", t.as_millis())).collect::<Vec<_>>());
        for known in pc.apps.iter().filter(|k| ["7-Zip", "Google Chrome", "Node.js", "Git"].iter().any(|n| k.installed.app.name.starts_with(n))) {
            let mut known = known.clone();
            let since = Instant::now();
            pc.complete(&mut known);
            at(&format!("complete {}", known.installed.app.name), since);
            let since = Instant::now();
            let found = pc.check(&known, &|| false);
            at(&format!("check, {} found", found.len()), since);
            let since = Instant::now();
            pc.related(&known);
            at("related", since);
        }
    }
}

/// Runs the uninstaller, but for no more than three minutes. Then it tells what it
/// was still waiting for.
fn uninstall(work: &Work, app: &Listed) -> Ended {
    let (stop, is_done) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|s| {
        s.spawn(|| {
            let start = Instant::now();
            while !is_done.load(Ordering::Relaxed) {
                if start.elapsed().as_secs() > 180 && !stop.swap(true, Ordering::Relaxed) {
                    let all = win::processes::list();
                    all.iter().for_each(|p| println!("    {} from {}: {} {}", p.id, p.parent, p.name, win::processes::file_of(p.id).map(|f| f.to_string()).unwrap_or_default()));
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        let start = Instant::now();
        let ended = work.uninstall(app, &stop, &|at| println!("  {} ms: {at:?}", start.elapsed().as_millis()));
        println!("  ended after {} ms", start.elapsed().as_millis());
        is_done.store(true, Ordering::Relaxed);
        ended
    })
}

fn find(name: &str) -> Option<Listed> {
    List::read().apps.into_iter().find(|l| l.app.name.to_lowercase().contains(&name.to_lowercase()))
}

/// Nobody is here to press "Next".
fn quiet(mut app: Listed, words: &str) -> Listed {
    if let Source::Desktop { uninstall, .. } = &mut app.installed.source {
        *uninstall = format!("{uninstall} {words}");
    }
    app
}

fn show(left: &Left) {
    println!("  {} left {} things, {} bytes", left.section.app, left.count(), left.bytes());
    for group in &left.section.safe {
        println!("    {}: {}", group.sort.name(), group.about(false));
        group.lines.iter().for_each(|l| println!("      {} | {} | {}", l.name, l.why, l.item));
    }
    left.section.check.iter().for_each(|l| println!("    check first: {} | {}", l.item, l.why));
    left.section.yours.iter().for_each(|l| println!("    yours: {}", l.item));
}

fn ticked(left: &Left) -> Vec<Item> {
    left.section.offered().filter(|l| l.ticked).map(|l| l.item.clone()).collect()
}

fn plant(path: &Path) -> PathBuf {
    std::fs::create_dir_all(path).unwrap();
    std::fs::write(path.join("left.dat"), vec![7u8; 100_000]).unwrap();
    path.join("left.dat")
}

/// Winget answers only a program that has this beside it.
fn bring_description() {
    const FILE: &str = "Microsoft.Management.Deployment.winmd";
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../winget/describes").join(FILE);
    std::fs::copy(from, std::env::current_exe().unwrap().with_file_name(FILE)).unwrap();
}

/// The helper is looked for beside this program.
fn bring_helper() {
    let helper = std::env::var("OCD_ADMIN").unwrap();
    std::fs::copy(helper, std::env::current_exe().unwrap().with_file_name(engine::admin::HELPER)).unwrap();
}

fn run_program(words: &[&str]) -> bool {
    std::process::Command::new(words[0]).args(&words[1..]).output().unwrap().status.success()
}

fn is_in_registry(key: &str, value: &str) -> bool {
    run_program(&["reg", "query", key, "/v", value])
}

/// Makes the folder and everything in it look 200 days old.
fn make_old(path: &Path) {
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    if path.is_dir() {
        std::fs::read_dir(path).unwrap().flatten().for_each(|e| make_old(&e.path()));
    }
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(200 * 86_400);
    // The flag lets a folder be opened like a file.
    let file = std::fs::File::options().write(true).custom_flags(0x0200_0000).open(path).unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(old).set_created(old)).unwrap();
}

/// Two made-up apps that went away long ago. One of them left its data half a year
/// ago, the other one yesterday.
#[test]
#[ignore]
fn older_apps() {
    assert!(is_throw_away_machine(), "this writes into the registry");
    bring_helper();
    let mut work = Work::new().unwrap();
    work.always_asks = true;
    let show_all = |what: &str| {
        let start = Instant::now();
        let left = work.look_for_older(&AtomicBool::new(false)).unwrap();
        println!("{what}, after {} ms", start.elapsed().as_millis());
        left.iter().for_each(show);
        left
    };
    let before = show_all("what was here before");
    let (roaming, local) = (std::env::var("APPDATA").unwrap(), std::env::var("LOCALAPPDATA").unwrap());
    let (old, new, like) = (Path::new(&roaming).join("Paper Lamp"), Path::new(&roaming).join("Lantern Box"), Path::new(&roaming).join("Paper Lampshade"));
    [&old, &new, &like].into_iter().for_each(|f| drop(plant(f)));
    make_old(&old);
    make_old(&like);
    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let lamp = format!(r"{local}\Programs\Paper Lamp\LampHelper.exe");
    assert!(run_program(&["reg", "add", RUN, "/v", "Lamp Helper", "/d", &format!("\"{lamp}\" /quiet"), "/f"]));
    assert!(run_program(&["reg", "add", r"HKCU\Software\Classes\Applications\paperlamp.exe\shell\open\command", "/ve", "/d", &format!("\"{lamp}\" \"%1\""), "/f"]));
    assert!(run_program(&["reg", "add", RUN, "/v", "Lantern", "/d", &format!(r"{local}\Programs\Lantern Box\lantern.exe"), "/f"]));
    assert!(run_program(&["sc", "create", "PaperLampService", "binPath=", r"C:\Program Files\Paper Lamp\service.exe"]));
    // It leads nowhere either, but Windows is in that folder.
    assert!(run_program(&["reg", "add", RUN, "/v", "Of Windows", "/d", r"C:\Windows\System32\not-here.exe", "/f"]));

    let left = show_all("with what was planted").expect("something was planted");
    let known: Vec<Item> = before.iter().flat_map(|l| l.section.offered()).map(|l| l.item.clone()).collect();
    let new_ones: Vec<_> = left.section.offered().filter(|l| !known.contains(&l.item)).collect();
    let named = |text: &str| new_ones.iter().filter(|l| l.item.to_string().ends_with(text)).map(|l| l.ticked).collect::<Vec<_>>();
    assert_eq!(named("Lamp Helper"), [true]);
    assert_eq!(named("Lantern"), [true]);
    assert_eq!(named("PaperLampService"), [true]);
    assert_eq!(named("Paper Lamp"), [false], "a folder is never ticked");
    assert!(named("Lantern Box").is_empty(), "somebody used it yesterday");
    assert!(named("Paper Lampshade").is_empty() && named("Of Windows").is_empty());
    let wanted: Vec<Item> = new_ones.iter().map(|l| l.item.clone()).collect();
    let removed = work.remove(&left, &wanted, None, &mut |_| true);
    println!("{removed:?}");
    assert_eq!((removed.gone, removed.refused), (wanted.len(), 0));
    assert!(!old.exists() && new.exists() && like.exists());
    assert!(!is_in_registry(RUN, "Lamp Helper") && is_in_registry(RUN, "Of Windows") && !run_program(&["sc", "query", "PaperLampService"]));
    println!("undo: {:?}", work.undo(removed.number.unwrap()));
    assert!(old.exists() && is_in_registry(RUN, "Lamp Helper") && run_program(&["sc", "query", "PaperLampService"]));

    // The same without the leftover trash. What was in it before stays.
    let kept = |work: &Work| work.shelf.history().iter().filter(|p| p.fate == Fate::Kept).count();
    let before = kept(&work);
    work.shelf.save_settings(&engine::keep::Settings { deletes: true, ..work.shelf.settings() }).unwrap();
    let left = show_all("once more").expect("it is all back");
    let out = work.remove_many(std::slice::from_ref(&left), vec![(0, wanted.clone())], &Default::default(), &AtomicBool::new(false), &|_| {});
    println!("{out:?}");
    assert_eq!((out[0].1.gone, out[0].1.number), (wanted.len(), None));
    assert!(!old.exists() && !is_in_registry(RUN, "Lamp Helper"));
    let last = work.shelf.history().remove(0);
    assert!(matches!(last.fate, Fate::Deleted(_)) && kept(&work) == before);
    assert!(work.undo(last.number).is_err(), "nothing of it is left");
}

#[test]
#[ignore]
fn the_whole_way() {
    bring_description();
    assert!(is_throw_away_machine(), "this would install and remove apps");
    bring_helper();
    APPS.iter().for_each(|id| install(id));
    let start = Instant::now();
    let list = List::read();
    println!("{} apps in {} ms", list.apps.len(), start.elapsed().as_millis());
    for l in list.apps.iter().filter(|l| l.app.origin != Origin::Unknown) {
        println!("  {:?} | {} | {} | {:?} | {:?}", l.app.origin, l.app.name, l.app.version, l.app.installed.map(|d| d.short()), l.again);
    }
    let mut work = Work::new().unwrap();
    work.always_asks = true;

    // Through its own uninstaller, with things in both kinds of places.
    let app = find("Notepad++").expect("it was installed just now");
    assert_eq!(app.app.origin, Origin::Winget, "winget knows it");
    let start = Instant::now();
    work.prepare();
    println!("noted everything in {} ms", start.elapsed().as_millis());
    for round in ["at first", "again"] {
        let start = Instant::now();
        let details = work.details(&app, &list.apps).unwrap();
        println!("details {round} in {} ms: {details:?}", start.elapsed().as_millis());
    }
    let shared = plant(&Path::new(&std::env::var("ProgramData").unwrap()).join("Notepad++"));
    let own = plant(&Path::new(&std::env::var("APPDATA").unwrap()).join("Notepad++"));
    let ended = uninstall(&work, &quiet(app, "/S"));
    let Ended::Left(left) = ended else { panic!("it ended with {ended:?}") };
    show(&left);
    assert_eq!(work.waiting().len(), 1, "it waits until the user has decided");
    let wanted = ticked(&left);
    let start = Instant::now();
    let mut last = 0;
    let removed = work.remove(&left, &wanted, None, &mut |n| {
        last = n;
        println!("    {n} after {} ms", start.elapsed().as_millis());
        true
    });
    println!("removed in {} ms, told up to {last}: {removed:?}", start.elapsed().as_millis());
    assert!(!shared.exists() && !own.exists(), "both must be gone");
    assert!(removed.refused == 0 && removed.gone == wanted.len());
    assert!(work.waiting().is_empty());
    let number = removed.number.unwrap();
    let past = work.shelf.history().remove(0);
    assert!(past.number == number && past.needs_admin && past.fate == Fate::Kept);
    println!("undo: {:?}", work.undo(number));
    assert!(shared.exists() && own.exists(), "both must be back");
    assert!(matches!(work.shelf.history()[0].fate, Fate::BroughtBack(_)));
    println!("install again: {:?}", run::install(&Again::Winget("Notepad++.Notepad++".into()), &AtomicBool::new(false), &|_| {}));
    assert!(find("Notepad++").is_some());

    // Its uninstaller is missing.
    let app = find("WinMerge").unwrap();
    let folder = app.installed.app.folders[0].clone();
    for entry in std::fs::read_dir(folder.as_str()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("unins")) {
        std::fs::remove_file(entry.path()).unwrap();
    }
    let ended = uninstall(&work, &app);
    assert!(matches!(ended, Ended::NoUninstaller), "it ended with {ended:?}");
    let Ended::Left(left) = work.look_without_uninstaller(&app) else { panic!("nothing of it was found") };
    show(&left);
    let removed = work.remove(&left, &ticked(&left), None, &mut |_| true);
    println!("without its uninstaller: {removed:?}");
    assert!(!run::is_listed(&app.installed) && !Path::new(folder.as_str()).exists());
    assert_eq!(work.delete(&[removed.number.unwrap()]), Vec::<u64>::new());
    assert!(matches!(work.shelf.history()[0].fate, Fate::Deleted(_)));

    // One that is made for one user only, and one from the Store.
    for (name, words) in [("Greenshot", "/VERYSILENT /SUPPRESSMSGBOXES"), ("EarTrumpet", "")] {
        let Some(app) = find(name) else {
            println!("{name} could not be installed here");
            continue;
        };
        println!("{name}: {:?}", app.app);
        // Its installer started it, and its uninstaller would ask to close it.
        run_program(&["taskkill", "/f", "/im", &format!("{name}.exe")]);
        let ended = uninstall(&work, &quiet(app, words));
        match &ended {
            Ended::Left(left) => show(left),
            other => println!("  {other:?}"),
        }
        assert!(matches!(ended, Ended::Left(_) | Ended::NothingLeft));
    }
}

/// An old version becomes a new one, and an app starts like new.
#[test]
#[ignore]
fn newer_and_like_new() {
    // SAFETY: no other thread runs yet.
    unsafe { std::env::set_var("OCD_TIMES", "1") };
    bring_description();
    assert!(is_throw_away_machine(), "this installs apps");
    let never = AtomicBool::new(false);
    let work = Work::new().expect("a user");
    let ask = |words: &str| std::process::Command::new("winget.exe").args(words.split(' ')).output().expect("winget is here");
    // Winget keeps the last few versions, so the oldest one has no fixed number.
    let versions = ask("show --exact --id Notepad++.Notepad++ --versions --source winget --accept-source-agreements --disable-interactivity");
    let versions = String::from_utf8_lossy(&versions.stdout).into_owned();
    let old = versions.lines().map(str::trim).rfind(|l| l.starts_with(|c: char| c.is_ascii_digit()) && l.contains('.') && !l.contains(' ')).expect("it has versions");
    let ran = ask(&format!("install --exact --id Notepad++.Notepad++ --version {old} --source winget --silent --accept-source-agreements --accept-package-agreements --disable-interactivity"));
    println!("the old version, {old}: {}", ran.status);

    let start = Instant::now();
    let all = List::read().apps;
    let updates = work.look_for_updates(&all, &never).expect("winget answers");
    let apps: Vec<_> = all.iter().map(|l| l.app.clone()).collect();
    println!("{} updates in {} ms", updates.shown(&apps).count(), start.elapsed().as_millis());
    updates.shown(&apps).for_each(|(u, a)| println!("  {} {}: {} to {}", a.name, u.package, u.from, u.to));
    let (update, app) = updates.shown(&apps).find(|(u, _)| u.package == "Notepad++.Notepad++").map(|(u, a)| (u.clone(), a.clone())).expect("it is old");
    println!("what is new: {:?}", winget::Winget::open().and_then(|w| w.news(&update.package)));
    let start = Instant::now();
    let ended = work.update(&update, &never, &|step| println!("  {} ms: {step:?}", start.elapsed().as_millis()));
    println!("updated: {ended:?}");
    let now = find("Notepad++").expect("it is still there");
    println!("from {} to {}", app.version, now.app.version);
    assert_ne!(app.version, now.app.version);
    assert!(work.shelf.updates().shown(&List::read().apps.into_iter().map(|l| l.app).collect::<Vec<_>>()).all(|(u, _)| u.package != update.package));

    // Its settings, and a file of the user's.
    let roaming = PathBuf::from(std::env::var_os("APPDATA").unwrap());
    let (settings, mine) = (roaming.join("Notepad++"), PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join(r"Documents\Notepad++ notes.txt"));
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
    std::fs::write(settings.join("config.xml"), "old").unwrap();
    std::fs::write(&mine, "mine").unwrap();
    let start = Instant::now();
    let done = work.reset(&now, now.again.clone()).expect("it is closed");
    println!("reset in {} ms: {} gone, {} stayed", start.elapsed().as_millis(), done.gone, done.stayed.len());
    assert!(!settings.join("config.xml").exists() && mine.exists() && find("Notepad++").is_some());
    let program = now.installed.app.folders.first().map(|f| Path::new(f.as_str()).join("notepad++.exe"));
    assert!(program.is_some_and(|p| p.exists()));
    assert!(work.shelf.history().first().is_some_and(|p| p.is_reset));
    // It was started again in the meantime, so there are newer settings in the way.
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("config.xml"), "new").unwrap();
    let stayed = work.undo(done.number.unwrap()).expect("it can be undone");
    println!("undone, {} stayed: {stayed:?}", stayed.len());
    assert_eq!(std::fs::read_to_string(settings.join("config.xml")).unwrap(), "old");
    assert_eq!(work.shelf.history().iter().filter(|p| p.is_reset && p.fate == Fate::Kept).count(), 1, "the newer ones are kept as well");

    // A Store app without the window of the Store. A server may not have the Store at all.
    let start = Instant::now();
    let ended = run::install_quietly(&Again::Store("Microsoft.WindowsCalculator_8wekyb3d8bbwe".into()), &never, &|step| println!("  {} ms: {step:?}", start.elapsed().as_millis()));
    println!("a Store app after {} s: {ended:?}", start.elapsed().as_secs());
}

/// Two apps go into a backup, are uninstalled, and come back out of it: once as copies,
/// and once from the internet.
#[test]
#[ignore]
fn apps_come_back() {
    bring_description();
    assert!(is_throw_away_machine(), "this installs and uninstalls apps");
    bring_helper();
    ["Notepad++.Notepad++", "WinMerge.WinMerge"].iter().for_each(|id| install(id));
    let mut work = Work::new().unwrap();
    work.always_asks = true;
    let never = AtomicBool::new(false);
    let start = Instant::now();
    let folder = |name: &str| PathBuf::from(std::env::var_os(name).unwrap());
    let (settings, mine) = (folder("APPDATA").join(r"Notepad++\config.xml"), folder("USERPROFILE").join(r"Documents\Notepad++\notes.txt"));
    let write = |file: &Path, text: &str| {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    let read = |file: &Path| std::fs::read_to_string(file).unwrap_or_default();
    write(&settings, "from the backup");
    write(&mine, "mine");
    let both = || ["Notepad++", "WinMerge"].map(|name| find(name).unwrap_or_else(|| panic!("{name} is not there")));
    let apps = both();
    println!("ways back: {:?}", [false, true].map(|copies| work.ways_back(&apps, copies)));
    let make = |copies: bool| {
        let file = std::env::temp_dir().join(format!("copies {copies}.{}", backup::END));
        let made = work.back_up(&apps, Choices { copies, ..Choices::default() }, &file, &never, &|_| {}).expect("a backup");
        println!("{} ms: copies {copies}: {made:?}", start.elapsed().as_millis());
        let opened = backup::open(&file).expect("it can be read");
        opened.apps.iter().for_each(|a| println!("  {a:?}"));
        assert!(opened.is_same_windows && opened.here == [true, true] && opened.apps.iter().all(|a| a.has_program == copies));
        assert!(opened.apps[0].has_data);
        file
    };
    let (whole, light) = (make(true), make(false));
    let restore = |file: &Path, wishes: &[Wish]| {
        let ended = std::sync::Mutex::new(Vec::new());
        work.restore(file, wishes, &never, &|i, step| {
            if let Restoring::Ended(how) = step {
                println!("{} ms: {i} ended: {how:?}", start.elapsed().as_millis());
                ended.lock().unwrap().push(how);
            }
        })
        .expect("it can be opened");
        ended.into_inner().unwrap()
    };
    let all = |app| Wish { app, program: true, data: true, own: true };

    // The app is there, so only its settings change. That can be undone.
    write(&settings, "newer");
    assert!(matches!(restore(&whole, &[all(0)])[..], [Restored::Done { .. }]));
    assert_eq!(read(&settings), "from the backup");
    let past = work.shelf.history().remove(0);
    assert!(past.is_restore && past.fate == Fate::Kept, "{past:?}");
    println!("undo: {:?}", work.undo(past.number));
    assert_eq!(read(&settings), "newer");

    for file in [&whole, &light] {
        for app in both() {
            let words = if app.app.name.starts_with("WinMerge") { "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART" } else { "/S" };
            println!("uninstalled: {}", matches!(uninstall(&work, &quiet(app, words)), Ended::Left(_) | Ended::NothingLeft));
        }
        assert!(find("Notepad++").is_none() && find("WinMerge").is_none());
        // Its own uninstaller may have taken the settings along already.
        _ = std::fs::remove_dir_all(settings.parent().unwrap());
        _ = std::fs::remove_file(&mine);
        assert!(!settings.exists() && !mine.exists());
        for app in &apps {
            _ = std::fs::remove_dir_all(app.installed.app.folders[0].as_str());
        }
        assert!(restore(file, &[all(0), all(1)]).iter().all(|e| matches!(e, Restored::Done { .. })));
        let back = both();
        for (app, before) in back.iter().zip(&apps) {
            println!("  {} {} in {:?}, before {} in {:?}", app.app.name, app.app.version, app.installed.app.folders, before.app.version, before.installed.app.folders);
            assert_eq!(app.installed.app.folders, before.installed.app.folders);
        }
        assert_eq!((read(&settings).as_str(), read(&mine).as_str()), ("from the backup", "mine"));
        let program = Path::new(back[0].installed.app.folders[0].as_str()).join("notepad++.exe");
        assert!(program.exists());
        let link = folder("ProgramData").join(r"Microsoft\Windows\Start Menu\Programs\Notepad++.lnk");
        println!("  link: {}", link.exists());
        assert!(!remove::files::is_protected(&back[0].installed.app.folders[0]).unwrap_or(true) || file == &light, "its rights come from Program Files");
        // Nobody but an administrator may change a program for all users.
        let rights = std::process::Command::new("icacls").arg(&program).output().unwrap();
        println!("{}", String::from_utf8_lossy(&rights.stdout));
    }
}

/// Several apps in one go: their uninstallers run one after the other, and then all of
/// their leftovers go with a single question of Windows.
#[test]
#[ignore]
fn several_apps() {
    // SAFETY: no other thread runs yet.
    unsafe { std::env::set_var("OCD_TIMES", "1") };
    bring_description();
    assert!(is_throw_away_machine(), "this installs and uninstalls apps");
    const SEVERAL: [(&str, &str); 9] = [
        ("Notepad++.Notepad++", "Notepad++"),
        ("WinMerge.WinMerge", "WinMerge"),
        ("WinSCP.WinSCP", "WinSCP"),
        ("SumatraPDF.SumatraPDF", "SumatraPDF"),
        ("Greenshot.Greenshot", "Greenshot"),
        ("AntibodySoftware.WizTree", "WizTree"),
        ("VideoLAN.VLC", "VLC"),
        ("CrystalDewWorld.CrystalDiskInfo", "CrystalDiskInfo"),
        ("qBittorrent.qBittorrent", "qBittorrent"),
    ];
    bring_helper();
    let mut work = Work::new().expect("a user");
    work.always_asks = true;
    SEVERAL.iter().for_each(|(id, _)| install(id));
    work.prepare();
    let shared = PathBuf::from(std::env::var_os("ProgramData").unwrap());
    let own = PathBuf::from(std::env::var_os("APPDATA").unwrap());
    let (mut lefts, mut planted) = (Vec::new(), Vec::new());
    for (_, name) in SEVERAL {
        let Some(app) = find(name) else {
            println!("{name} could not be installed here");
            continue;
        };
        planted.extend([plant(&shared.join(name)), plant(&own.join(name))]);
        run_program(&["taskkill", "/f", "/im", &format!("{name}.exe")]);
        let of = |sign: &str| matches!(&app.installed.source, Source::Desktop { uninstall, .. } if uninstall.to_lowercase().contains(sign));
        // Windows Installer always shows its own window, so none of these comes with it.
        let words = if of("unins0") { "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART" } else { "/S" };
        println!("{name}");
        match uninstall(&work, &quiet(app, words)) {
            Ended::Left(left) => lefts.push(*left),
            other => println!("  {other:?}"),
        }
    }
    assert!(lefts.len() > 5, "too few to learn from");
    let wanted: Vec<_> = lefts.iter().enumerate().map(|(i, l)| (i, ticked(l))).collect();
    let count: usize = wanted.iter().map(|(_, items)| items.len()).sum();
    let start = Instant::now();
    let out = work.remove_many(&lefts, wanted, &Default::default(), &AtomicBool::new(false), &|n| println!("  {n} after {} ms", start.elapsed().as_millis()));
    println!("{count} leftovers of {} apps in {} ms", lefts.len(), start.elapsed().as_millis());
    for (i, one) in &out {
        println!("  {}: {} of {} gone, {} refused, {:?}", lefts[*i].section.app, one.gone, one.wanted, one.refused, one.stayed);
        assert_eq!(one.refused, 0);
        if !one.stayed.is_empty() {
            let (pc, known) = (win::Pc::read(), &lefts[*i].remains.known);
            let now = pc.check(known, &|| false);
            for (item, _) in &one.stayed {
                println!("    {item}: there {:?}, deleted at the next start {:?}", item.path().map(|p| Path::new(p.as_str()).exists()), item.path().map(|p| pc.going_away.contains(p)));
                println!("      signs {:?}", known.claims.iter().filter(|c| c.item == *item).map(|c| c.evidence).collect::<Vec<_>>());
                println!("      now {:?}", now.iter().find(|f| f.item == *item).map(|f| &f.verdict));
            }
            println!("    all that is deleted at the next start: {:?}", pc.going_away);
        }
    }
    planted.iter().for_each(|p| println!("  {}: {}", p.display(), if p.exists() { "STILL THERE" } else { "gone" }));
    let numbers: Vec<u64> = out.iter().filter_map(|(_, one)| one.number).collect();
    let start = Instant::now();
    let stayed: usize = numbers.iter().rev().map(|n| work.undo(*n).expect("it can be undone").len()).sum();
    println!("undone in {} ms, {stayed} did not come back", start.elapsed().as_millis());
    assert!(planted.iter().all(|p| p.exists()));
}
