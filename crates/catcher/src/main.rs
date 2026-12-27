//! The background program. It has no window and stays tiny: the heavy work is
//! done by a second copy of itself, which ends when it is ready and gives all
//! its memory back.
#![windows_subsystem = "windows"]
use catcher::{Action, Setup, Store, signs, spots, watch};
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use win::wait::{Changes, Event, OnlyOne};
use win::{Pc, UNINSTALL_KEYS};

/// The window that shows the leftovers and asks.
const WINDOW: &str = "ocd-window.exe";
const NO_CONSOLE: u32 = 0x0800_0000;
const LOW_PRIORITY: u32 = 0x0000_4000;
const LONGEST_WORK: Duration = Duration::from_secs(5 * 60);

/// Starts a copy of this program for one task and waits for it.
fn run(folder: &std::path::Path, action: &Action) -> bool {
    let none = vec![];
    let (task, ids, flags) = match action {
        Action::Save { replaced } => ("--save", replaced, NO_CONSOLE | LOW_PRIORITY),
        // Somebody may be waiting for this one.
        Action::Check(ids) => ("--check", ids, NO_CONSOLE),
        // The installer does not wait for us.
        Action::Photo => ("--photo", &none, NO_CONSOLE),
        Action::Links => ("--links", &none, NO_CONSOLE | LOW_PRIORITY),
        Action::Wait(_) => return true,
    };
    let Ok(program) = std::env::current_exe() else { return false };
    let Ok(mut copy) = Command::new(program).arg("--in").arg(folder).arg(task).args(ids).creation_flags(flags).spawn() else { return false };
    let start = Instant::now();
    let stop = Event::new(Some(&catcher::stop()));
    loop {
        match copy.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < LONGEST_WORK => match &stop {
                // Somebody wants us to end, so the copy ends too. The one who waits for
                // the next change hears of it as well.
                Some(stop) if stop.wait(Duration::from_millis(100)) => {
                    let _ = copy.kill();
                    let _ = copy.wait();
                    Event::set_named(&catcher::stop());
                    return false;
                }
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(100)),
            },
            _ => {
                let _ = copy.kill();
                let _ = copy.wait();
                return false;
            }
        }
    }
}

fn save(store: &Store, replaced: &[String]) -> bool {
    let start = Instant::now();
    let result = store.save(&Pc::read(), replaced);
    store.log(&format!("saved records of {} apps in {} ms: {result:?}", store.index().len(), start.elapsed().as_millis()));
    result.is_ok()
}

fn photo(store: &Store) -> bool {
    let start = Instant::now();
    let result = store.begin(&win::Folders::find());
    store.log(&format!("an installer may have started, noted what there is in {} ms: {result:?}", start.elapsed().as_millis()));
    result.is_ok()
}

fn links(store: &Store) -> bool {
    let start = Instant::now();
    let result = store.note_links(&win::links(&win::Folders::find()));
    store.log(&format!("read the shortcuts again in {} ms: {result:?} identities", start.elapsed().as_millis()));
    result.is_ok()
}

fn check(store: &Store, ids: &[String]) -> bool {
    let start = Instant::now();
    let result = store.check(&Pc::read(), ids);
    store.log(&format!("checked {} in {} ms: {result:?}", ids.join(", "), start.elapsed().as_millis()));
    if let Ok(Some(review)) = &result {
        let window = std::env::current_exe().ok().map(|p| p.with_file_name(WINDOW)).filter(|p| p.exists());
        if let Some(window) = window
            && !Store::review(review).is_some_and(|r| r.is_minor())
        {
            let started = Command::new(window).arg("--review").arg(review).spawn();
            store.log(&format!("opened the window: {}", started.is_ok()));
        }
    }
    result.is_ok()
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut folder = Store::usual_folder();
    if args.len() >= 2 && args[0] == "--in" {
        folder = Some(args[1].clone().into());
        args.drain(..2);
    }
    let Some(folder) = folder else { return ExitCode::FAILURE };
    let store = Store::at(folder.clone());
    let stop = catcher::stop();
    let ok = match args.split_first() {
        None => {
            let Some(_only) = OnlyOne::new(&catcher::watching()) else { return ExitCode::SUCCESS };
            let changes = Event::new(Some(&stop)).and_then(|stop| Changes::new(stop, spots(&UNINSTALL_KEYS)));
            let Some(mut changes) = changes else { return ExitCode::FAILURE };
            let folders = win::Folders::find();
            let (keys, new_folders) = signs(&folders);
            changes = changes.and_begins(keys, &new_folders);
            store.log(&format!("started, watching everything: {}", changes.is_complete()));
            let itself = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
            let setup = Setup {
                folders: &folders,
                keys: &UNINSTALL_KEYS,
                at_work: &|folders| OnlyOne::is_held(&catcher::busy()) || win::processes::installer_at_work(folders, &itself),
                run: &|action| run(&folder, action),
            };
            watch(&store, &mut changes, &setup);
            store.log("stopped");
            true
        }
        Some((task, ids)) => match task.as_str() {
            "--save" => save(&store, ids),
            "--check" => check(&store, ids),
            "--photo" => photo(&store),
            "--links" => links(&store),
            "--stop" => {
                let is_told = Event::set_named(&stop);
                let start = Instant::now();
                while is_told && OnlyOne::is_held(&catcher::watching()) && start.elapsed() < Duration::from_secs(10) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                is_told
            }
            _ => false,
        },
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
