//! Moves files and folders aside. Each one is opened first, without following a
//! link, and then that same open item is moved. So nobody can swap it for
//! something else between looking and acting.
use crate::problem::{Problem, wide};
use rules::WinPath;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;

struct Open(HANDLE);

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it only here.
        unsafe { CloseHandle(self.0) };
    }
}

fn long(path: &WinPath) -> Vec<u16> {
    wide(&format!(r"\\?\{path}"))
}

impl Open {
    /// Opens a link itself, and not what it leads to.
    fn new(path: &WinPath, access: u32) -> Result<Open, Problem> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
        // SAFETY: the path ends with zero and outlives the call.
        let handle = unsafe { CreateFileW(long(path).as_ptr(), access, share, null(), OPEN_EXISTING, flags, null_mut()) };
        if handle == INVALID_HANDLE_VALUE { Err(Problem::last()) } else { Ok(Open(handle)) }
    }

    /// False when a folder on the way was a link, so that this is another item.
    fn is_at(&self, path: &WinPath) -> bool {
        let mut buffer = vec![0u16; 1 << 15];
        // SAFETY: the length matches the buffer.
        let len = unsafe { GetFinalPathNameByHandleW(self.0, buffer.as_mut_ptr(), buffer.len() as u32, 0) } as usize;
        len > 0 && len < buffer.len() && WinPath::parse(&String::from_utf16_lossy(&buffer[..len])).is_some_and(|real| real == *path)
    }

    fn rename(&self, to: &WinPath) -> Result<(), Problem> {
        let name = long(to);
        let bytes = (name.len() - 1) * 2;
        let size = std::mem::offset_of!(FILE_RENAME_INFO, FileName) + bytes + 2;
        // Numbers of eight bytes, so that the start is where Windows expects it. All
        // zeros also means "do not replace".
        let mut buffer = vec![0u64; size.max(size_of::<FILE_RENAME_INFO>()).div_ceil(8)];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        // SAFETY: the buffer is large enough for the fixed part and the whole name.
        let worked = unsafe {
            (*info).FileNameLength = bytes as u32;
            std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*info).FileName).cast::<u16>(), name.len());
            SetFileInformationByHandle(self.0, FileRenameInfo, info.cast(), size as u32)
        };
        if worked == 0 { Err(Problem::last()) } else { Ok(()) }
    }
}

/// Moves a file, a folder with everything in it, or a link. It works on the same
/// drive only, never copies and never replaces anything.
pub fn rename(from: &WinPath, to: &WinPath) -> Result<(), Problem> {
    let open = Open::new(from, DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE)?;
    if !open.is_at(from) {
        return Err(Problem::LeadsElsewhere);
    }
    open.rename(to)?;
    if open.is_at(to) {
        return Ok(());
    }
    // The new place was behind a link.
    open.rename(from)?;
    Err(Problem::LeadsElsewhere)
}

pub fn exists(path: &WinPath) -> bool {
    // What cannot be looked at is there too.
    !matches!(std::fs::symlink_metadata(format!(r"\\?\{path}")), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// True for a folder that is really here, and not a link.
pub fn is_real_folder(path: &WinPath) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(format!(r"\\?\{path}")).is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

/// Everything directly in this folder, or nothing if that is not certain.
pub fn entries(folder: &WinPath) -> Result<Vec<WinPath>, Problem> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(format!(r"\\?\{folder}"))? {
        let path = entry?.file_name().to_str().and_then(|name| folder.join(name));
        out.push(path.ok_or(Problem::LeadsElsewhere)?);
    }
    Ok(out)
}

/// Makes a folder and those around it.
pub fn make(folder: &WinPath) -> Result<(), Problem> {
    Ok(std::fs::create_dir_all(format!(r"\\?\{folder}"))?)
}

/// Belongs to the administrators, and only they and Windows itself get in.
const ADMINS_ONLY: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
/// Lets its owner in too.
const OPENED_UP: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)";

fn with_descriptor<T>(text: &str, work: impl FnOnce(*mut core::ffi::c_void) -> T) -> Result<T, Problem> {
    let mut descriptor = null_mut();
    // SAFETY: the text ends with zero. Windows makes the descriptor, and we free it.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(text).as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) == 0 {
            return Err(Problem::last());
        }
        let out = work(descriptor);
        LocalFree(descriptor.cast());
        Ok(out)
    }
}

/// USB sticks and such have no rights on their files.
fn keeps_rights(path: &WinPath) -> bool {
    /// Windows calls this `FILE_PERSISTENT_ACLS`.
    const RIGHTS: u32 = 8;
    let (drive, mut flags) = (path.as_str().split('\\').next().unwrap_or_default(), 0);
    // SAFETY: the text ends with zero, and what we do not need may be null.
    let worked = unsafe { GetVolumeInformationW(wide(&format!(r"{drive}\")).as_ptr(), null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0) };
    worked == 0 || flags & RIGHTS != 0
}

/// Makes a folder that normal programs cannot change, nor look into. If somebody
/// made it before us, it is put aside. Only changing its rights would not be enough,
/// because whoever still has it open could change them back.
pub fn make_protected(folder: &WinPath) -> Result<(), Problem> {
    if !keeps_rights(folder) {
        return make(folder);
    }
    let create = || with_descriptor(ADMINS_ONLY, |descriptor| {
        let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
        // SAFETY: the name ends with zero, and both outlive the call.
        if unsafe { CreateDirectoryW(long(folder).as_ptr(), &attributes) } == 0 { Err(Problem::last()) } else { Ok(()) }
    });
    match create()? {
        Err(Problem::Taken) if !is_real_folder(folder) => Err(Problem::LeadsElsewhere),
        Err(Problem::Taken) if is_protected(folder)? => Ok(()),
        Err(Problem::Taken) => {
            let aside = (1..100).filter_map(|n| WinPath::parse(&format!("{folder} (not ours {n})"))).find(|p| !exists(p));
            rename(folder, &aside.ok_or(Problem::Taken)?)?;
            create()?
        }
        other => other,
    }
}

/// True for a folder made by `make_protected`. Nobody else could have made it.
pub fn is_protected(folder: &WinPath) -> Result<bool, Problem> {
    let open = Open::new(folder, READ_CONTROL | FILE_READ_ATTRIBUTES)?;
    if !open.is_at(folder) {
        return Err(Problem::LeadsElsewhere);
    }
    let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let (mut size, mut text, mut len) = (0, null_mut(), 0);
    // SAFETY: the first call asks for the size that the second one gets. Windows
    // makes the text, and we free it.
    let text = unsafe {
        GetKernelObjectSecurity(open.0, what, null_mut(), 0, &mut size);
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let descriptor: PSECURITY_DESCRIPTOR = buffer.as_mut_ptr().cast();
        if GetKernelObjectSecurity(open.0, what, descriptor, size, &mut size) == 0
            || ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, what, &mut text, &mut len) == 0
        {
            return Err(Problem::last());
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, len as usize));
        LocalFree(text.cast());
        out
    };
    // "AI" only says that Windows knows the newer kind of inheritance.
    Ok(text.trim_end_matches('\0').replace("D:PAI", "D:P") == ADMINS_ONLY)
}

fn set_rights(path: &WinPath, rights: &str, access: u32, more: u32) -> Result<(), Problem> {
    let open = Open::new(path, access | FILE_READ_ATTRIBUTES)?;
    if !open.is_at(path) {
        return Err(Problem::LeadsElsewhere);
    }
    let what = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION | more;
    // SAFETY: the handle is open and the descriptor is Windows' own.
    let worked = with_descriptor(rights, |descriptor| unsafe { SetKernelObjectSecurity(open.0, what, descriptor) != 0 })?;
    if worked { Ok(()) } else { Err(Problem::last()) }
}

/// Gives a folder and everything in it the rights of the folder around it, as if it
/// had been made there.
pub fn inherit_rights(path: &WinPath) -> Result<(), Problem> {
    if !Open::new(path, FILE_READ_ATTRIBUTES)?.is_at(path) {
        return Err(Problem::LeadsElsewhere);
    }
    let what = DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION;
    let mut empty = [0u32; 8];
    let list: *mut ACL = empty.as_mut_ptr().cast();
    // SAFETY: the list has room for itself, and an empty one means "only what comes from
    // above". The path ends with zero.
    let code = unsafe {
        if InitializeAcl(list, size_of_val(&empty) as u32, ACL_REVISION) == 0 {
            return Err(Problem::last());
        }
        TreeResetNamedSecurityInfoW(wide(path.as_str()).as_ptr(), SE_FILE_OBJECT, what, null_mut(), null_mut(), list, null(), 0, None, ProgressInvokeNever, null())
    };
    if code == 0 { Ok(()) } else { Err(Problem::from_code(code)) }
}

/// Deletes for good. Only for things that were moved aside before.
pub fn delete(path: &WinPath) -> Result<(), Problem> {
    if !Open::new(path, FILE_READ_ATTRIBUTES)?.is_at(path) {
        return Err(Problem::LeadsElsewhere);
    }
    let name = format!(r"\\?\{path}");
    if !is_real_folder(path) {
        let is_folder = std::fs::symlink_metadata(&name).is_ok_and(|m| m.is_dir());
        // `remove_dir` on a link removes the link only.
        return Ok(if is_folder { std::fs::remove_dir(&name)? } else { delete_file(&name)? });
    }
    if std::fs::remove_dir_all(&name).is_ok() {
        return Ok(());
    }
    // Something in it is locked. Protection programs lock their folders against
    // everybody. A link in there is never followed.
    let _ = set_rights(path, OPENED_UP, WRITE_DAC, 0);
    for inner in entries(path)? {
        delete(&inner)?;
    }
    Ok(std::fs::remove_dir(&name)?)
}

fn delete_file(name: &str) -> std::io::Result<()> {
    std::fs::remove_file(name).or_else(|_| {
        // Write-protected files need this first.
        let mut rights = std::fs::symlink_metadata(name)?.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        std::fs::set_permissions(name, rights)?;
        std::fs::remove_file(name)
    })
}
