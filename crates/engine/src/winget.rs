//! Winget's own note of what it installed. It is a small SQLite file of this
//! user, and Windows brings a reader for it.
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::OnceLock;
use win::Folders;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

/// One app that winget installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noted {
    /// The name of the package, to install it again.
    pub package: String,
    /// The app's key in the list of installed apps, or its family name, in small letters.
    pub key: String,
    pub is_from_store: bool,
}

type Open = unsafe extern "system" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type Close = unsafe extern "system" fn(*mut c_void) -> c_int;
type Prepare = unsafe extern "system" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type Step = unsafe extern "system" fn(*mut c_void) -> c_int;
type Text = unsafe extern "system" fn(*mut c_void, c_int) -> *const u8;

struct Sqlite {
    open: Open,
    close: Close,
    prepare: Prepare,
    step: Step,
    text: Text,
    finalize: Close,
}

const READ_ONLY_BY_ADDRESS: c_int = 0x1 | 0x40;
const ROW: c_int = 100;
const MOST: usize = 10_000;

impl Sqlite {
    fn get() -> Option<&'static Sqlite> {
        static SQLITE: OnceLock<Option<Sqlite>> = OnceLock::new();
        SQLITE.get_or_init(Sqlite::load).as_ref()
    }

    fn load() -> Option<Sqlite> {
        let name: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
        // SAFETY: the library is Windows' own, is never unloaded, and its
        // functions have had these forms since the first version.
        unsafe {
            let library = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if library.is_null() {
                return None;
            }
            let find = |name: &std::ffi::CStr| GetProcAddress(library, name.as_ptr().cast());
            Some(Sqlite {
                open: std::mem::transmute::<unsafe extern "system" fn() -> isize, Open>(find(c"sqlite3_open_v2")?),
                close: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(find(c"sqlite3_close")?),
                prepare: std::mem::transmute::<unsafe extern "system" fn() -> isize, Prepare>(find(c"sqlite3_prepare_v2")?),
                step: std::mem::transmute::<unsafe extern "system" fn() -> isize, Step>(find(c"sqlite3_step")?),
                text: std::mem::transmute::<unsafe extern "system" fn() -> isize, Text>(find(c"sqlite3_column_text")?),
                finalize: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(find(c"sqlite3_finalize")?),
            })
        }
    }

    /// Asks for two columns of text. Nothing if the file or the question does not fit.
    fn ask(&self, file: &Path, question: &str) -> Option<Vec<(String, String)>> {
        let address: String = file.to_str()?.replace('\\', "/").chars().fold(String::from("file:///"), |mut out, c| {
            match c {
                '%' | '?' | '#' => out.push_str(&format!("%{:02X}", c as u32)),
                _ => out.push(c),
            }
            out
        });
        let (address, question) = (CString::new(address + "?mode=ro").ok()?, CString::new(question).ok()?);
        let mut out = Vec::new();
        // SAFETY: both texts end with zero and outlive the calls. What was opened
        // is closed again, and a column's text is copied before the next step.
        unsafe {
            let (mut base, mut rows) = (null_mut(), null_mut());
            let is_open = (self.open)(address.as_ptr(), &mut base, READ_ONLY_BY_ADDRESS, std::ptr::null()) == 0;
            let is_ready = is_open && (self.prepare)(base, question.as_ptr(), -1, &mut rows, null_mut()) == 0;
            let column = |i| {
                let text = (self.text)(rows, i);
                if text.is_null() { String::new() } else { std::ffi::CStr::from_ptr(text.cast()).to_string_lossy().into_owned() }
            };
            while is_ready && out.len() < MOST && (self.step)(rows) == ROW {
                out.push((column(0), column(1)));
            }
            if !rows.is_null() {
                (self.finalize)(rows);
            }
            if !base.is_null() {
                (self.close)(base);
            }
            is_ready.then_some(out)
        }
    }
}

const HOME: &str = r"Packages\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe\LocalState";
const COMMUNITY: &str = "Microsoft.Winget.Source_8wekyb3d8bbwe";
const STORE: &str = "StoreEdgeFD";

fn question(list: &str, column: &str) -> String {
    format!(
        "SELECT i.id, c.{column} FROM {list}_map m JOIN {list} c ON c.rowid = m.{column} \
         JOIN manifest f ON f.rowid = m.manifest JOIN ids i ON i.rowid = f.id"
    )
}

/// Everything winget noted, or nothing at all when it is not there or its notes
/// have a form we do not know.
pub fn noted(folders: &Folders) -> Vec<Noted> {
    let Some(home) = folders.local.as_ref().map(|l| Path::new(l.as_str()).join(HOME)) else { return vec![] };
    let mut out = Vec::new();
    for (source, is_from_store) in [(COMMUNITY, false), (STORE, true)] {
        let file: PathBuf = home.join(source).join("installed.db");
        if !file.is_file() {
            continue;
        }
        let Some(sqlite) = Sqlite::get() else { return vec![] };
        for (list, column) in [("productcodes", "productcode"), ("pfns", "pfn")] {
            let rows = sqlite.ask(&file, &question(list, column)).unwrap_or_default();
            out.extend(rows.into_iter().map(|(package, key)| Noted { package, key: key.to_lowercase(), is_from_store }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_no_database_gives_nothing() {
        let file = std::env::temp_dir().join(format!("ocd not a database #{}.db", std::process::id()));
        std::fs::write(&file, "something else").unwrap();
        let sqlite = Sqlite::get().expect("Windows has had this since 2016");
        assert_eq!(sqlite.ask(&file, "SELECT name, sql FROM sqlite_master"), None);
        assert_eq!(sqlite.ask(Path::new(r"C:\there is\no such.db"), "SELECT 1, 2"), None);
        // An empty file is an empty database.
        std::fs::write(&file, "").unwrap();
        assert_eq!(sqlite.ask(&file, "SELECT 'a', 'b'"), Some(vec![("a".into(), "b".into())]));
        std::fs::remove_file(file).unwrap();
    }
}
