//! Stops and deletes services and drivers, and makes them again.
use crate::problem::{Problem, wide};
use serde::{Deserialize, Serialize};
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Storage::FileSystem::DELETE;
use windows_sys::Win32::System::Services::*;

/// What Windows needs to make a service again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Service {
    pub kind: u32,
    pub start: u32,
    pub on_error: u32,
    pub command: String,
    pub group: String,
    /// Other services that it needs.
    pub needs: Vec<String>,
    pub account: String,
    pub title: String,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it only here.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn got(handle: SC_HANDLE) -> Result<Handle, Problem> {
    if handle.is_null() { Err(Problem::last()) } else { Ok(Handle(handle)) }
}

fn manager(access: u32) -> Result<Handle, Problem> {
    // SAFETY: no name means this PC and its usual list.
    got(unsafe { OpenSCManagerW(null(), null(), access) })
}

fn open(name: &str, access: u32) -> Result<Handle, Problem> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    // SAFETY: the name ends with zero.
    got(unsafe { OpenServiceW(manager.0, wide(name).as_ptr(), access) })
}

/// Reads a text that ends with zero.
///
/// # Safety
/// `at` is null or points to such a text.
unsafe fn text(at: *const u16) -> String {
    if at.is_null() {
        return String::new();
    }
    // SAFETY: the caller promises that a zero comes.
    unsafe {
        let len = (0..).take_while(|i| *at.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(at, len))
    }
}

pub fn read(name: &str) -> Result<Service, Problem> {
    let service = open(name, SERVICE_QUERY_CONFIG)?;
    // 8 KB is the most that Windows gives.
    let (mut buffer, mut needed) = (vec![0u64; 1024], 0);
    // SAFETY: the size matches the buffer, and the texts lie inside it.
    unsafe {
        let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        if QueryServiceConfigW(service.0, config, 8192, &mut needed) == 0 {
            return Err(Problem::last());
        }
        let c = &*config;
        let (mut needs, mut at) = (vec![], c.lpDependencies.cast_const());
        while !at.is_null() && *at != 0 {
            let one = text(at);
            at = at.add(one.encode_utf16().count() + 1);
            needs.push(one);
        }
        Ok(Service {
            kind: c.dwServiceType, start: c.dwStartType, on_error: c.dwErrorControl, command: text(c.lpBinaryPathName),
            group: text(c.lpLoadOrderGroup), needs, account: text(c.lpServiceStartName), title: text(c.lpDisplayName),
        })
    }
}

/// Asks it to stop and waits a little. A driver may only stop at the next start
/// of Windows, and is deleted all the same.
fn stop(service: &Handle) {
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the handle is open and `status` outlives the calls.
    unsafe {
        if ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) == 0 {
            return;
        }
        for _ in 0..75 {
            if QueryServiceStatus(service.0, &mut status) == 0 || status.dwCurrentState == SERVICE_STOPPED {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

pub fn delete(name: &str) -> Result<(), Problem> {
    let service = match open(name, DELETE | SERVICE_STOP | SERVICE_QUERY_STATUS) {
        // Some may be deleted, but not stopped.
        Err(Problem::NotAllowed) => open(name, DELETE)?,
        other => other?,
    };
    stop(&service);
    // SAFETY: the handle is open.
    let result = if unsafe { DeleteService(service.0) } == 0 { Err(Problem::last()) } else { Ok(()) };
    // Windows only lets go of it when nobody has it open, and not always at once.
    drop(service);
    let is_gone = || matches!(open(name, SERVICE_QUERY_CONFIG), Err(Problem::Gone));
    if result.is_ok() {
        (0..20).find(|_| is_gone() || { std::thread::sleep(Duration::from_millis(50)); false });
    }
    // It is on its way out already.
    if result == Err(Problem::NeedsRestart) { Ok(()) } else { result }
}

pub fn create(name: &str, s: &Service) -> Result<(), Problem> {
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    let is_driver = s.kind & SERVICE_DRIVER != 0;
    let no_password = ["localsystem", r"nt authority\", r"nt service\", r".\localsystem"].iter().any(|a| s.account.to_lowercase().starts_with(a));
    if !is_driver && !s.account.is_empty() && !no_password {
        return Err(Problem::NeedsPassword);
    }
    let needs: Vec<u16> = s.needs.iter().flat_map(|n| wide(n)).chain([0, 0]).collect();
    let (name, title, command) = (wide(name), wide(&s.title), wide(&s.command));
    let (group, account) = (wide(&s.group), wide(&s.account));
    let some = |text: &[u16]| if text[0] == 0 { null() } else { text.as_ptr() };
    // SAFETY: all texts end with zero, the list of needs with two, and all of
    // them outlive the call.
    let made = unsafe {
        CreateServiceW(
            manager.0, name.as_ptr(), some(&title), SERVICE_QUERY_CONFIG, s.kind, s.start, s.on_error, command.as_ptr(), some(&group),
            null_mut(), some(&needs), if is_driver { null() } else { some(&account) }, null(),
        )
    };
    match got(made) {
        Ok(_) | Err(Problem::Taken) => Ok(()),
        Err(problem) => Err(problem),
    }
}
