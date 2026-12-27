//! Switches the background program on and off that notices uninstalls. On also means
//! that it starts with Windows.
use catcher::NAME;
use remove::Problem;
use rules::{Hive, RegPath};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use win::Key;
use win::wait::{Event, OnlyOne};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW};

const PROGRAM: &str = "ocd-catcher.exe";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const NO_CONSOLE: u32 = 0x0800_0000;
/// The catcher stops within a moment. After this long something is wrong.
const LONGEST_END: Duration = Duration::from_secs(10);

fn beside(name: &str) -> Option<PathBuf> {
    std::env::current_exe().ok().map(|p| p.with_file_name(name)).filter(|p| p.is_file())
}

fn write(list: &str, command: &str) -> Result<(), Problem> {
    let key = RegPath::new(Hive::User, list).ok_or(Problem::NotAllowed)?;
    let data: Vec<u8> = command.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    crate::details::write(&key, NAME, REG_SZ, &data)
}

fn erase(list: &str) {
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // SAFETY: both names end with zero. When the value is not there, nothing happens.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(list).as_ptr(), wide(NAME).as_ptr()) };
}

/// Starts the catcher, unless it runs already.
fn start(program: &Path) -> std::io::Result<()> {
    if !OnlyOne::is_held(&catcher::watching()) {
        std::process::Command::new(program).creation_flags(NO_CONSOLE).spawn()?;
    }
    Ok(())
}

/// Tells the holder of this name to end, and waits for it. False when it stays.
fn end(stop: &str, held: &str) -> bool {
    let start = Instant::now();
    while OnlyOne::is_held(held) {
        if start.elapsed() > LONGEST_END {
            return false;
        }
        Event::set_named(stop);
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Setting this event ends the small window, or the notification that asks.
pub fn small_stop() -> String {
    format!(r"Local\{NAME}-small-stop")
}

/// Ends what runs in the background, without changing whether it starts with Windows.
/// The small window first finishes a removal. False when the catcher does not end.
pub fn quit() -> bool {
    let is_over = end(&catcher::stop(), &catcher::watching());
    Event::set_named(&small_stop());
    is_over
}

/// Whether the catcher starts with Windows.
pub fn is_on() -> bool {
    Key::open_at(Hive::User, RUN).is_ok_and(|k| k.text("", NAME).is_some())
}

pub fn set(on: bool) -> Result<(), Problem> {
    if !on {
        erase(RUN);
        Event::set_named(&catcher::stop());
        return Ok(());
    }
    let program = beside(PROGRAM).ok_or(Problem::Gone)?;
    write(RUN, &format!("\"{}\"", program.display()))?;
    Ok(start(&program)?)
}

/// Whether the catcher starts with Windows. When it should, it also runs from now on:
/// the user may have quit it. When its folder has been moved, the entry gets the new
/// place.
pub fn mend() -> bool {
    let Some(command) = Key::open_at(Hive::User, RUN).ok().and_then(|k| k.text("", NAME)) else { return false };
    let program = Path::new(command.trim().trim_matches('"'));
    if program.is_file() {
        _ = start(program);
        return true;
    }
    set(true).is_ok()
}

/// Starts this program once more after the next restart, with these words.
pub fn after_restart(words: &str) -> Result<(), Problem> {
    let program = std::env::current_exe()?;
    write(RUN_ONCE, &format!("\"{}\" {words}", program.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ending_waits_for_the_end() {
        let (stop, held) = (r"Local\OCD-test-stop", r"Local\OCD-test-held");
        assert!(end(stop, held), "nothing runs, so there is nothing to wait for");
        let (ready, is_ready) = std::sync::mpsc::channel();
        let other = std::thread::spawn(move || {
            let (event, _one) = (Event::new(Some(stop)).unwrap(), OnlyOne::new(held).unwrap());
            ready.send(()).unwrap();
            let is_told = event.wait(Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(200));
            is_told
        });
        is_ready.recv().unwrap();
        assert!(end(stop, held));
        assert!(!OnlyOne::is_held(held));
        assert!(other.join().unwrap());
    }
}
