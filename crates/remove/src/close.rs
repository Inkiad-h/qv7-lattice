//! Closes programs that still run, and tells Windows about changes.
use rules::WinPath;
use std::time::{Duration, Instant};
use win::processes;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;

/// How long a program may take to save its things.
const PATIENCE: Duration = Duration::from_secs(5);

fn running(is_ours: &dyn Fn(&WinPath) -> bool) -> Vec<u32> {
    let own = std::process::id();
    let all = processes::list().into_iter().map(|p| p.id).filter(|id| *id != own);
    all.filter(|id| processes::file_of(*id).is_some_and(|file| is_ours(&file))).collect()
}

/// All windows on the screen, with the program each belongs to.
fn windows() -> Vec<(HWND, u32)> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        let mut id = 0;
        // SAFETY: `list` is the vector below, which outlives the whole call.
        unsafe {
            GetWindowThreadProcessId(window, &mut id);
            (*(list as *mut Vec<(HWND, u32)>)).push((window, id));
        }
        1
    }
    let mut out: Vec<(HWND, u32)> = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), &raw mut out as LPARAM) };
    out
}

/// Asks these programs to close, and ends those that do not.
pub fn close(is_ours: &dyn Fn(&WinPath) -> bool) {
    let ids = running(is_ours);
    if ids.is_empty() {
        return;
    }
    let mut asked = false;
    for (window, _) in windows().into_iter().filter(|(_, id)| ids.contains(id)) {
        // SAFETY: a window that is gone by now is an error that we may ignore.
        asked |= unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0;
    }
    let start = Instant::now();
    while asked && start.elapsed() < PATIENCE && !running(is_ours).is_empty() {
        std::thread::sleep(Duration::from_millis(100));
    }
    for id in running(is_ours) {
        // SAFETY: as long as we hold the process open, no other one gets its
        // number. So what we look at is what we end.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, id);
            if process.is_null() {
                continue;
            }
            if processes::file_of(id).is_some_and(|file| is_ours(&file)) && TerminateProcess(process, 1) != 0 {
                WaitForSingleObject(process, PATIENCE.as_millis() as u32);
            }
            CloseHandle(process);
        }
    }
}

/// New programs get the changed PATH, without signing out first.
pub fn variables_changed() {
    let what = crate::problem::wide("Environment");
    let mut answer = 0;
    // SAFETY: the text outlives the call, which waits at most a second for each window.
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as LPARAM, SMTO_ABORTIFHUNG, 1000, &mut answer) };
}

/// Explorer forgets icons and menu entries of file types that are gone.
pub fn file_types_changed() {
    // SAFETY: this kind of message has no further data.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}
