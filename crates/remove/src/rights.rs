//! An administrator's program has rights for making backups, which open every
//! door, but it must switch them on first.
use crate::problem::wide;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, GetLastError};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// True when this program runs as administrator. The rights are on from then on.
pub fn use_admin_rights() -> bool {
    static RIGHTS: OnceLock<bool> = OnceLock::new();
    *RIGHTS.get_or_init(|| {
        let mut token = null_mut();
        // SAFETY: the token is closed at the end, and every size matches its data.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let (mut elevation, mut size) = (TOKEN_ELEVATION { TokenIsElevated: 0 }, 0);
            let len = size_of::<TOKEN_ELEVATION>() as u32;
            let is_admin = GetTokenInformation(token, TokenElevation, (&raw mut elevation).cast(), len, &mut size) != 0 && elevation.TokenIsElevated != 0;
            let switch_on = |name: &str| {
                let mut all = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
                all.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
                LookupPrivilegeValueW(null(), wide(name).as_ptr(), &mut all.Privileges[0].Luid) != 0
                    && AdjustTokenPrivileges(token, 0, &all, 0, null_mut(), null_mut()) != 0
                    // It also "works" when there was no such right to switch on.
                    && GetLastError() == ERROR_SUCCESS
            };
            let worked = is_admin && ["SeBackupPrivilege", "SeRestorePrivilege"].iter().all(|name| switch_on(name));
            CloseHandle(token);
            worked
        }
    })
}
