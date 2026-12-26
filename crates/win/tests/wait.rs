//! Watching must go on when the watched key does not exist yet, as for a new
//! Windows user, and when it is deleted and made again. Uses a key of its own.
use rules::{Hive, WinPath};
use std::process::Command;
use std::time::{Duration, Instant};
use win::wait::{Changes, Event, Spot, Woke};

fn reg(args: &[&str]) {
    assert!(Command::new("reg").args(args).output().unwrap().status.success(), "{args:?}");
}

#[test]
fn watching_survives_missing_and_deleted_keys() {
    let path = format!(r"Software\OcdWaitTest-{}", std::process::id());
    let (list, app) = (format!(r"{path}\Uninstall"), format!(r"HKCU\{path}\Uninstall\Foo"));
    let stop = format!(r"Local\OcdWaitTest-{}", std::process::id());
    let mut changes = Changes::new(Event::new(Some(&stop)).unwrap(), vec![Spot { hive: Hive::User, path: list, deep: true }]).unwrap();
    assert!(changes.is_complete());
    // Others may change `Software` too, so empty the queue before each step.
    let quiet = |changes: &mut Changes| while changes.wait(Duration::from_millis(300)) == Woke::Change {};
    let step = |changes: &mut Changes, what: &str, args: &[&str]| {
        quiet(changes);
        reg(args);
        assert_eq!(changes.wait(Duration::from_secs(5)), Woke::Change, "{what}");
    };
    step(&mut changes, "key appears", &["add", &app, "/v", "DisplayName", "/d", "Foo", "/f"]);
    step(&mut changes, "value changes", &["add", &app, "/v", "DisplayName", "/d", "Foo 2", "/f"]);
    step(&mut changes, "app is removed", &["delete", &app, "/f"]);
    step(&mut changes, "list is deleted", &["delete", &format!(r"HKCU\{path}"), "/f"]);
    step(&mut changes, "list comes back", &["add", &app, "/v", "DisplayName", "/d", "Foo", "/f"]);
    step(&mut changes, "value changes again", &["add", &app, "/v", "DisplayName", "/d", "Foo 3", "/f"]);
    reg(&["delete", &format!(r"HKCU\{path}"), "/f"]);
    while changes.wait(Duration::from_millis(300)) == Woke::Change {}
    let start = Instant::now();
    assert_eq!(changes.wait(Duration::from_millis(400)), Woke::Time);
    assert!(start.elapsed() >= Duration::from_millis(350));
    assert!(Event::set_named(&stop));
    assert_eq!(changes.wait(Duration::from_secs(5)), Woke::Stop);
}

#[test]
fn a_new_folder_or_key_shows_that_something_begins() {
    let name = format!("OcdBeginTest-{}", std::process::id());
    let (folder, key) = (std::env::temp_dir().join(&name), format!(r"Software\{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    reg(&["add", &format!(r"HKCU\{key}\Sessions"), "/f"]);
    let spot = |path: String| vec![Spot { hive: Hive::User, path, deep: false }];
    let place = WinPath::parse(folder.to_str().unwrap()).unwrap();
    let mut changes = Changes::new(Event::new(None).unwrap(), spot(format!(r"{key}\Uninstall"))).unwrap().and_begins(spot(format!(r"{key}\Sessions")), &[place]);
    let quiet = |changes: &mut Changes| while changes.wait(Duration::from_millis(300)) != Woke::Time {};
    // Twice each, because it must be armed again.
    for i in 0..2 {
        quiet(&mut changes);
        std::fs::create_dir(folder.join(format!("Foo {i}"))).unwrap();
        assert_eq!(changes.wait(Duration::from_secs(5)), Woke::Begin, "folder {i}");
        quiet(&mut changes);
        reg(&["add", &format!(r"HKCU\{key}\Sessions\{i}"), "/f"]);
        assert_eq!(changes.wait(Duration::from_secs(5)), Woke::Begin, "key {i}");
    }
    // Files, and what happens deeper inside, are not worth waking up for.
    quiet(&mut changes);
    std::fs::write(folder.join("notes.txt"), "x").unwrap();
    std::fs::create_dir(folder.join(r"Foo 0\below")).unwrap();
    assert_eq!(changes.wait(Duration::from_millis(500)), Woke::Time);
    drop(changes);
    reg(&["delete", &format!(r"HKCU\{key}"), "/f"]);
    std::fs::remove_dir_all(folder).unwrap();
}
