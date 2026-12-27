//! Switches the background program on and off that notices uninstalls. On also means
//! that it starts with Windows.
use catcher::NAME;
use remove::Problem;
use rules::{Hive, RegPath};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use win::Key;
use win::wait::{Event, OnlyOne};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW};

const PROGRAM: &str = "ocd-catcher.exe";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const NO_CONSOLE: u32 = 0x0800_0000;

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
    if !OnlyOne::is_held(&catcher::watching()) {
        std::process::Command::new(program).creation_flags(NO_CONSOLE).spawn()?;
    }
    Ok(())
}

/// Whether the catcher starts with Windows. When it should, but its folder has been
/// moved, the entry gets the new place.
pub fn mend() -> bool {
    let Some(command) = Key::open_at(Hive::User, RUN).ok().and_then(|k| k.text("", NAME)) else { return false };
    if std::path::Path::new(command.trim().trim_matches('"')).is_file() {
        return true;
    }
    set(true).is_ok()
}

/// Starts this program once more after the next restart, with these words.
pub fn after_restart(words: &str) -> Result<(), Problem> {
    let program = std::env::current_exe()?;
    write(RUN_ONCE, &format!("\"{}\" {words}", program.display()))
}
