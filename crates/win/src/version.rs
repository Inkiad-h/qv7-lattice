//! The product and company names inside a program file.
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Storage::FileSystem::*;

/// Gives (product, company), empty when the file does not say.
pub fn names(file: &Path) -> (String, String) {
    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: sizes match the buffers. The pointers Windows returns lead into
    // `data`, which stays alive and unchanged while they are used.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), null_mut());
        if size == 0 || size > 4 << 20 {
            return Default::default();
        }
        // Numbers, not bytes, so that the texts inside start at even addresses.
        let mut data = vec![0u32; (size as usize).div_ceil(4)];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return Default::default();
        }
        let find = |name: &str| {
            let (name, mut at, mut len) = (crate::reg::wide(name), null_mut(), 0u32);
            let ok = VerQueryValueW(data.as_ptr().cast(), name.as_ptr(), &mut at, &mut len) != 0;
            (ok && !at.is_null() && len > 0).then_some((at.cast::<u16>(), len as usize))
        };
        let Some((languages, bytes)) = find(r"\VarFileInfo\Translation") else { return Default::default() };
        if bytes < 4 {
            return Default::default();
        }
        let (language, page) = (languages.read_unaligned(), languages.add(1).read_unaligned());
        let text = |field: &str| {
            let found = find(&format!(r"\StringFileInfo\{language:04x}{page:04x}\{field}"));
            let text = found.map(|(at, len)| String::from_utf16_lossy(std::slice::from_raw_parts(at, len)));
            text.unwrap_or_default().trim_end_matches('\0').trim().to_string()
        };
        (text("ProductName"), text("CompanyName"))
    }
}
