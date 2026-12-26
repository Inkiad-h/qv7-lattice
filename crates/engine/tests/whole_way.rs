//! Goes the whole way with real apps: list, uninstall, review, remove, undo. It
//! installs and uninstalls things, so it only runs on a machine that is thrown away
//! afterwards, and only when it is asked for by name.
use engine::details;
use engine::keep::Fate;
use engine::work::Ended;
use engine::{Again, Left, List, Listed, Origin, Work, run};
use rules::Item;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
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

#[test]
#[ignore]
fn the_whole_way() {
    assert!(is_throw_away_machine(), "this would install and remove apps");
    // The helper is looked for beside this program.
    let helper = std::env::var("OCD_ADMIN").unwrap();
    std::fs::copy(helper, std::env::current_exe().unwrap().with_file_name(engine::admin::HELPER)).unwrap();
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
    let details = details::read(&app, &list.apps).unwrap();
    println!("details in {} ms: {details:?}", start.elapsed().as_millis());
    let shared = plant(&Path::new(&std::env::var("ProgramData").unwrap()).join("Notepad++"));
    let own = plant(&Path::new(&std::env::var("APPDATA").unwrap()).join("Notepad++"));
    let start = Instant::now();
    let ended = work.uninstall(&quiet(app, "/S"), &AtomicBool::new(false), &|at| println!("  {} ms: {at:?}", start.elapsed().as_millis()));
    println!("  ended after {} ms", start.elapsed().as_millis());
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
    let ended = work.uninstall(&app, &AtomicBool::new(false), &|_| {});
    assert!(matches!(ended, Ended::NoUninstaller), "it ended with {ended:?}");
    let Ended::Left(left) = work.look_without_uninstaller(&app) else { panic!("nothing of it was found") };
    show(&left);
    let removed = work.remove(&left, &ticked(&left), None, &mut |_| true);
    println!("without its uninstaller: {removed:?}");
    assert!(!run::is_listed(&app.installed) && !Path::new(folder.as_str()).exists());
    assert_eq!(work.delete(&[removed.number.unwrap()]), Vec::<u64>::new());
    assert!(matches!(work.shelf.history()[0].fate, Fate::Deleted(_)));

    // One that is made for one user only, and one from the Store.
    for (name, words) in [("Greenshot", "/VERYSILENT"), ("EarTrumpet", "")] {
        let Some(app) = find(name) else {
            println!("{name} could not be installed here");
            continue;
        };
        println!("{name}: {:?}", app.app);
        let ended = work.uninstall(&quiet(app, words), &AtomicBool::new(false), &|_| {});
        match &ended {
            Ended::Left(left) => show(left),
            other => println!("  {other:?}"),
        }
        assert!(matches!(ended, Ended::Left(_) | Ended::NothingLeft));
    }
}
