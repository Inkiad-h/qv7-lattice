//! Reads the registry. There is no function here that can change it.
use rules::{Hive, RegPath};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, FILETIME};
use windows_sys::Win32::System::Registry::*;

pub struct Key(HKEY);

// A registry handle may be used from any thread.
unsafe impl Send for Key {}
unsafe impl Sync for Key {}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it only here.
        unsafe { RegCloseKey(self.0) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Missing,
    /// It may exist, but we are not allowed to read it.
    Refused,
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text_of(units: &[u16]) -> String {
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// A value, reduced to what we need.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Text(String),
    Number(u32),
    Other(Vec<u8>),
}

impl Data {
    pub fn text(&self) -> Option<&str> {
        match self {
            Data::Text(t) => Some(t),
            _ => None,
        }
    }
}

impl Key {
    pub fn open(path: &RegPath) -> Result<Key, Problem> {
        let root = if path.hive() == Hive::Machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        Key::open_raw(root, path.as_str(), 0)
    }

    pub fn open_at(hive: Hive, path: &str) -> Result<Key, Problem> {
        RegPath::new(hive, path).ok_or(Problem::Missing).and_then(|p| Key::open(&p))
    }

    /// Also allows waiting for changes, which is still only reading.
    pub fn open_to_watch(hive: Hive, path: &str) -> Result<Key, Problem> {
        let root = if hive == Hive::Machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        Key::open_raw(root, path, KEY_NOTIFY)
    }

    pub fn sub(&self, path: &str) -> Result<Key, Problem> {
        Key::open_raw(self.0, path, 0)
    }

    pub fn handle(&self) -> HKEY {
        self.0
    }

    fn open_raw(root: HKEY, path: &str, more: u32) -> Result<Key, Problem> {
        let (path, mut key) = (wide(path), null_mut());
        // The 64-bit view shows every key under its real name.
        let access = KEY_QUERY_VALUE | KEY_ENUMERATE_SUB_KEYS | KEY_WOW64_64KEY | more;
        // SAFETY: `path` ends with zero and outlives the call.
        match unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access, &mut key) } {
            0 => Ok(Key(key)),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Err(Problem::Missing),
            _ => Err(Problem::Refused),
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.names_checked().0
    }

    /// The names of all subkeys, and whether the list is complete.
    pub fn names_checked(&self) -> (Vec<String>, bool) {
        let mut names = Vec::new();
        let mut buffer = [0u16; 260];
        for i in 0.. {
            let mut len = buffer.len() as u32;
            // SAFETY: `len` holds the buffer's size in characters.
            let result = unsafe {
                RegEnumKeyExW(self.0, i, buffer.as_mut_ptr(), &mut len, null(), null_mut(), null_mut(), null_mut())
            };
            match result {
                0 => names.push(String::from_utf16_lossy(&buffer[..len as usize])),
                ERROR_MORE_DATA => continue,
                end => return (names, end == ERROR_NO_MORE_ITEMS),
            }
        }
        (names, false)
    }

    pub fn values(&self) -> Vec<(String, Data)> {
        self.values_checked().0
    }

    /// All values, and whether the list is complete.
    pub fn values_checked(&self) -> (Vec<(String, Data)>, bool) {
        // Making and clearing these for each of 30,000 keys would take longer
        // than reading the keys.
        thread_local!(static BUFFERS: std::cell::RefCell<(Vec<u16>, Vec<u8>)> = std::cell::RefCell::new((vec![0; 16_384], vec![0; 16_384])));
        BUFFERS.with_borrow_mut(|(name, data)| self.values_with(name, data))
    }

    /// True when neither this key nor any key below it holds a value.
    pub fn is_hollow(&self) -> bool {
        fn look(key: &Key, depth: usize) -> bool {
            let (names, all) = key.names_checked();
            let is_bare = all && names.len() <= 20 && key.values_checked() == (vec![], true);
            is_bare && names.iter().all(|n| depth > 0 && key.sub(n).is_ok_and(|k| look(&k, depth - 1)))
        }
        look(self, 4)
    }

    fn values_with(&self, name: &mut [u16], data: &mut Vec<u8>) -> (Vec<(String, Data)>, bool) {
        let (mut out, mut all) = (Vec::new(), true);
        let mut i = 0;
        loop {
            let (mut name_len, mut size, mut kind) = (name.len() as u32, data.len() as u32, 0);
            // SAFETY: both lengths match their buffers.
            let result = unsafe {
                RegEnumValueW(self.0, i, name.as_mut_ptr(), &mut name_len, null(), &mut kind, data.as_mut_ptr(), &mut size)
            };
            match result {
                0 => out.push((String::from_utf16_lossy(&name[..name_len as usize]), convert(kind, &data[..size as usize]))),
                ERROR_MORE_DATA if size as usize > data.len() && size < 16 << 20 => {
                    data.resize(size as usize, 0);
                    continue;
                }
                ERROR_MORE_DATA => all = false,
                end => return (out, all && end == ERROR_NO_MORE_ITEMS),
            }
            i += 1;
        }
    }

    pub fn get(&self, sub: &str, name: &str) -> Option<Data> {
        let (sub, name) = (wide(sub), wide(name));
        let mut small = [0u8; 1024];
        let (mut size, mut kind) = (small.len() as u32, 0);
        let flags = RRF_RT_ANY | RRF_NOEXPAND | RRF_SUBKEY_WOW6464KEY;
        // SAFETY: names end with zero, `size` matches the buffer.
        let mut read = |to: *mut u8, size: &mut u32| unsafe {
            RegGetValueW(self.0, sub.as_ptr(), name.as_ptr(), flags, &mut kind, to.cast(), size)
        };
        match read(small.as_mut_ptr(), &mut size) {
            0 => Some(convert(kind, &small[..size as usize])),
            ERROR_MORE_DATA if size < 16 << 20 => {
                let mut large = vec![0; size as usize + 64];
                size = large.len() as u32;
                (read(large.as_mut_ptr(), &mut size) == 0).then(|| convert(kind, &large[..size as usize]))
            }
            _ => None,
        }
    }

    pub fn text(&self, sub: &str, name: &str) -> Option<String> {
        match self.get(sub, name)? {
            Data::Text(t) if !t.trim().is_empty() => Some(t),
            _ => None,
        }
    }

    pub fn number(&self, sub: &str, name: &str) -> Option<u32> {
        match self.get(sub, name)? {
            Data::Number(n) => Some(n),
            _ => None,
        }
    }

    /// When this key itself last changed, in Windows' own time units.
    pub fn changed(&self) -> u64 {
        let mut time = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        // SAFETY: every output we do not need is null, which the call allows.
        unsafe {
            RegQueryInfoKeyW(
                self.0, null_mut(), null_mut(), null(), null_mut(), null_mut(), null_mut(), null_mut(), null_mut(),
                null_mut(), null_mut(), &mut time,
            )
        };
        (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64
    }
}

fn convert(kind: u32, raw: &[u8]) -> Data {
    match (kind, raw) {
        (REG_SZ | REG_EXPAND_SZ, _) => {
            let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            Data::Text(text_of(&units))
        }
        (REG_DWORD, [a, b, c, d]) => Data::Number(u32::from_le_bytes([*a, *b, *c, *d])),
        _ => Data::Other(raw.to_vec()),
    }
}
