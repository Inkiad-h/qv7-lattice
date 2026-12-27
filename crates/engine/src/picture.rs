//! The logos of apps.
use crate::keep::Shelf;
use crate::list::Listed;
use rules::WinPath;
use std::path::{Path, PathBuf};
use win::{Folders, Key, Source};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW};

/// Twice the size it has in the list, for screens with small points.
const SIZE: i32 = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    /// A PNG file.
    File(PathBuf),
    /// What is in a PNG file.
    Png(Vec<u8>),
    /// Blue, green, red and how solid it is, for each point.
    Points { width: u32, height: u32, data: Vec<u8> },
}

impl Picture {
    pub(crate) fn to_bytes(&self) -> Option<Vec<u8>> {
        match self {
            Picture::File(file) => std::fs::read(file).ok(),
            Picture::Png(bytes) => Some(bytes.clone()),
            Picture::Points { width, height, data } => {
                let mut out = b"OCDP".to_vec();
                out.extend(width.to_le_bytes());
                out.extend(height.to_le_bytes());
                out.extend(data);
                Some(out)
            }
        }
    }

    fn from_file(file: &Path) -> Option<Picture> {
        Picture::from_bytes(std::fs::read(file).ok()?)
    }

    /// They may come from somebody else, so a picture that is too large is none.
    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Option<Picture> {
        const LARGEST: u32 = 1024;
        let Some(rest) = bytes.strip_prefix(b"OCDP") else {
            let side = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
            let is_fine = bytes.starts_with(b"\x89PNG") && side(16)? <= LARGEST && side(20)? <= LARGEST;
            return is_fine.then_some(Picture::Png(bytes));
        };
        let number = |at: usize| Some(u32::from_le_bytes(rest.get(at..at + 4)?.try_into().ok()?));
        let (width, height, data) = (number(0)?, number(4)?, rest.get(8..)?.to_vec());
        (width <= LARGEST && height <= LARGEST && data.len() == (width * height * 4) as usize).then_some(Picture::Points { width, height, data })
    }
}

/// The picture with this number in a program, or the only one of an icon file.
fn from_program(file: &WinPath, number: i32) -> Option<Picture> {
    let path = file.as_str().encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (mut sign, mut id): (HICON, u32) = (std::ptr::null_mut(), 0);
    // This function takes no longer paths.
    if path.len() > 260 {
        return None;
    }
    // SAFETY: the path ends with zero, and one picture is asked for and given back.
    unsafe {
        let count = PrivateExtractIconsW(path.as_ptr(), number, SIZE, SIZE, &mut sign, &mut id, 1, 0);
        if count == 0 || count == u32::MAX || sign.is_null() {
            return None;
        }
        let out = points_of(sign);
        DestroyIcon(sign);
        out
    }
}

/// # Safety
/// `sign` must be a picture that nobody else frees in the meantime.
unsafe fn points_of(sign: HICON) -> Option<Picture> {
    // SAFETY: Windows makes two bitmaps for us, which are deleted at the end. Each
    // buffer has room for all points of a bitmap.
    unsafe {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(sign, &mut info) == 0 {
            return None;
        }
        let read = |bitmap: HBITMAP| {
            let mut about: BITMAP = std::mem::zeroed();
            if bitmap.is_null() || GetObjectW(bitmap, size_of::<BITMAP>() as i32, (&raw mut about).cast()) == 0 {
                return None;
            }
            let (width, height) = (about.bmWidth, about.bmHeight);
            if !(1..=1024).contains(&width) || !(1..=2048).contains(&height) {
                return None;
            }
            let mut form: BITMAPINFO = std::mem::zeroed();
            form.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut data = vec![0u8; (width * height * 4) as usize];
            let screen = GetDC(std::ptr::null_mut());
            let lines = GetDIBits(screen, bitmap, 0, height as u32, data.as_mut_ptr().cast(), &mut form, DIB_RGB_COLORS);
            ReleaseDC(std::ptr::null_mut(), screen);
            (lines == height).then_some((width as u32, height as u32, data))
        };
        let (color, mask) = (read(info.hbmColor), read(info.hbmMask));
        [info.hbmColor, info.hbmMask].into_iter().filter(|b| !b.is_null()).for_each(|b| _ = DeleteObject(b));
        let (width, height, mut data) = color?;
        // Old pictures say with a second one where they are solid.
        if data.chunks_exact(4).all(|p| p[3] == 0) {
            let mask = mask.map(|(_, _, m)| m).unwrap_or_default();
            for (i, point) in data.chunks_exact_mut(4).enumerate() {
                point[3] = if mask.get(i * 4).is_some_and(|m| *m != 0) { 0 } else { 255 };
            }
        }
        Some(Picture::Points { width, height, data })
    }
}

/// `C:\Foo\foo.exe,-101` names a file and a number in it.
fn file_and_number(text: &str) -> (&str, i32) {
    let text = text.trim();
    match text.rsplit_once(',') {
        Some((file, number)) => number.trim().parse().map_or((text, 0), |n| (file, n)),
        None => (text, 0),
    }
}

fn is_uninstaller(name: &str) -> bool {
    let name = name.to_lowercase();
    ["unins", "setup", "install", "update", "crash", "helper"].iter().any(|w| name.contains(w))
}

/// The largest program directly in the app's folder is most likely its main one.
fn main_program(folder: &WinPath) -> Option<WinPath> {
    let files = std::fs::read_dir(folder.as_str()).ok()?.flatten();
    let programs = files.filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")));
    let best = programs.filter_map(|e| Some((!is_uninstaller(e.file_name().to_str()?), e.metadata().ok()?.len(), e.path()))).max()?;
    WinPath::parse(best.2.to_str()?)
}

/// The logo as the installed app has it.
fn look(app: &Listed, folders: &Folders) -> Option<Picture> {
    if let Some(file) = &app.logo {
        return Some(Picture::File(file.clone()));
    }
    let Source::Desktop { key, msi_product, .. } = &app.installed.source else { return None };
    let is_32_bit = app.installed.is_32_bit();
    let stated = Key::open(key).ok().and_then(|k| k.text("", "DisplayIcon"));
    let of_msi = msi_product.as_ref().and_then(|code| msi_picture(code));
    let from_text = |text: String| {
        let (file, number) = file_and_number(&text);
        let file = folders.program_in(file, is_32_bit).or_else(|| win::full_path(&folders.expand(file.trim().trim_matches('"'), is_32_bit)?))?;
        from_program(&file, number)
    };
    let own = || {
        let folders = &app.installed.app.folders;
        folders.iter().filter_map(main_program).find_map(|f| from_program(&f, 0))
    };
    stated.and_then(from_text).or_else(|| of_msi.and_then(from_text)).or_else(own)
}

/// Windows Installer keeps the picture of an app in its own list.
fn msi_picture(code: &str) -> Option<String> {
    let digits: String = code.chars().filter(char::is_ascii_hexdigit).collect();
    if digits.len() != 32 {
        return None;
    }
    let turn = |from: usize, to: usize| digits[from..to].chars().rev().collect::<String>();
    let pairs: String = (16..32).step_by(2).map(|i| turn(i, i + 2)).collect();
    let packed = format!("{}{}{}{pairs}", turn(0, 8), turn(8, 12), turn(12, 16));
    let key = Key::open_at(rules::Hive::Machine, &format!(r"SOFTWARE\Classes\Installer\Products\{packed}")).ok()?;
    key.text("", "ProductIcon")
}

/// The logo of an installed app. It is also put aside for later, when the app is gone.
pub fn of(app: &Listed, folders: &Folders, shelf: Option<&Shelf>) -> Option<Picture> {
    let file = shelf.map(|s| s.logo_file(&app.app.id));
    let picture = look(app, folders);
    if let (Some(file), Some(bytes)) = (&file, picture.as_ref().and_then(Picture::to_bytes))
        && std::fs::metadata(file).map_or(true, |m| m.len() != bytes.len() as u64)
    {
        // Without it, a history entry only has a plain sign.
        _ = file.parent().map(std::fs::create_dir_all);
        _ = std::fs::write(file, bytes);
    }
    picture.or_else(|| Picture::from_file(&file?))
}

/// The logo of an app that is gone.
pub fn kept(id: &str, shelf: &Shelf) -> Option<Picture> {
    Picture::from_file(&shelf.logo_file(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_has_a_picture() {
        let explorer = WinPath::parse(&format!(r"{}\explorer.exe", std::env::var("SystemRoot").unwrap())).unwrap();
        let picture = from_program(&explorer, 0).expect("Explorer has a picture");
        let Picture::Points { width, data, .. } = &picture else { panic!("{picture:?}") };
        assert!(*width == 64 && data.chunks_exact(4).any(|p| p[3] > 200) && data.chunks_exact(4).any(|p| p[3] == 0));
        let file = std::env::temp_dir().join(format!("ocd-picture-{}", std::process::id()));
        std::fs::write(&file, picture.to_bytes().unwrap()).unwrap();
        assert_eq!(Picture::from_file(&file), Some(picture));
        std::fs::write(&file, b"OCDP\x01\0\0\0\xff\0\0\0abc").unwrap();
        assert_eq!(Picture::from_file(&file), None);
        std::fs::remove_file(file).unwrap();
        assert_eq!(from_program(&WinPath::parse(r"C:\no\such.exe").unwrap(), 0), None);
    }

    #[test]
    fn files_and_numbers() {
        assert_eq!(file_and_number(r"C:\Foo\foo.exe,-101"), (r"C:\Foo\foo.exe", -101));
        assert_eq!(file_and_number(r"C:\Foo, Bar\foo.exe"), (r"C:\Foo, Bar\foo.exe", 0));
        assert_eq!(file_and_number(r#""C:\Foo\foo.exe",0"#), (r#""C:\Foo\foo.exe""#, 0));
    }
}
