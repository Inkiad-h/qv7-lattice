//! Goes the whole way with real apps: list, uninstall, review, remove, undo. It
//! installs and uninstalls things, so it only runs on a machine that is thrown away
//! afterwards, and only when it is asked for by name.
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
    let result = run::install(&Again::Winget(id.into()));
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
}

#[test]
#[ignore]
fn the_whole_way() {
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
    println!("install again: {:?}", run::install(&Again::Winget("Notepad++.Notepad++".into())));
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
