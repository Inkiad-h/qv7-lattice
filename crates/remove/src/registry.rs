//! Saves registry keys exactly as they are, deletes them, and brings them back.
//! Windows' own export needs rights that normal programs do not have.
use crate::problem::{Problem, check, hex, wide};
use rules::{Hive, RegPath};
use serde::{Deserialize, Serialize};
use std::ptr::{null, null_mut};
use windows_sys::Wdk::System::Registry::{NtDeleteKey, NtSetValueKey};
use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, RtlNtStatusToDosError, UNICODE_STRING};
use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION};
use windows_sys::Win32::Storage::FileSystem::{DELETE, WRITE_DAC, WRITE_OWNER};
use windows_sys::Win32::System::Registry::*;

/// One value with its exact kind and data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Value {
    pub name: String,
    pub kind: u32,
    #[serde(with = "hex")]
    pub data: Vec<u8>,
}

/// A key with everything in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub name: String,
    pub values: Vec<Value>,
    pub below: Vec<Tree>,
    /// Who may do what with it, in Windows' own form. Empty when unreadable.
    #[serde(with = "hex")]
    pub rights: Vec<u8>,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it only here.
        unsafe { RegCloseKey(self.0) };
    }
}

const OWNER_AND_RIGHTS: u32 = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
/// No key is nested deeper than this, says Windows.
const DEEPEST: usize = 512;

fn root(hive: Hive) -> HKEY {
    if hive == Hive::Machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

impl Key {
    /// Opens a key that exists. A link is opened itself, and not what it leads to.
    fn open(root: HKEY, path: &str, access: u32) -> Result<Key, Problem> {
        let (path, mut key) = (wide(path), null_mut());
        // SAFETY: the path ends with zero and outlives the call.
        let mut open = |options: u32| check(unsafe { RegOpenKeyExW(root, path.as_ptr(), REG_OPTION_OPEN_LINK | options, access | KEY_WOW64_64KEY, &mut key) });
        match open(0) {
            // It is locked. An administrator's program that switched on its rights
            // for backups gets in all the same.
            Err(Problem::NotAllowed) => open(REG_OPTION_BACKUP_RESTORE).map_err(|_| Problem::NotAllowed)?,
            other => other?,
        }
        Ok(Key(key))
    }

    fn names(&self) -> Result<Vec<String>, Problem> {
        let mut names = Vec::new();
        let mut buffer = [0u16; 260];
        loop {
            let mut len = buffer.len() as u32;
            // SAFETY: `len` holds the buffer's size in characters.
            let result = unsafe {
                RegEnumKeyExW(self.0, names.len() as u32, buffer.as_mut_ptr(), &mut len, null(), null_mut(), null_mut(), null_mut())
            };
            match result {
                0 => names.push(String::from_utf16(&buffer[..len as usize]).map_err(|_| Problem::NotAllowed)?),
                ERROR_NO_MORE_ITEMS => return Ok(names),
                other => return Err(Problem::from_code(other)),
            }
        }
    }

    fn values(&self) -> Result<Vec<Value>, Problem> {
        let mut out: Vec<Value> = Vec::new();
        let (mut name, mut data) = (vec![0u16; 16_384], vec![0u8; 4_096]);
        loop {
            let (mut name_len, mut size, mut kind) = (name.len() as u32, data.len() as u32, 0);
            // SAFETY: both lengths match their buffers.
            let result = unsafe {
                RegEnumValueW(self.0, out.len() as u32, name.as_mut_ptr(), &mut name_len, null(), &mut kind, data.as_mut_ptr(), &mut size)
            };
            match result {
                0 => out.push(Value {
                    name: String::from_utf16(&name[..name_len as usize]).map_err(|_| Problem::NotAllowed)?,
                    kind,
                    data: data[..size as usize].to_vec(),
                }),
                ERROR_MORE_DATA if size as usize > data.len() => data.resize(size as usize, 0),
                ERROR_NO_MORE_ITEMS => return Ok(out),
                other => return Err(Problem::from_code(other)),
            }
        }
    }

    fn rights(&self) -> Vec<u8> {
        let mut size = 0;
        // SAFETY: the first call only asks for the size, which the second one gets.
        unsafe {
            RegGetKeySecurity(self.0, OWNER_AND_RIGHTS, null_mut(), &mut size);
            let mut out = vec![0u8; size as usize];
            let worked = size > 0 && RegGetKeySecurity(self.0, OWNER_AND_RIGHTS, out.as_mut_ptr().cast(), &mut size) == 0;
            if worked { out } else { vec![] }
        }
    }

    fn set_rights(&self, rights: &[u8]) {
        if rights.is_empty() || self.rights() == rights {
            return;
        }
        let mut rights = rights.to_vec();
        // Windows only keeps the mark that says "inherited" when asked to.
        if rights.get(3).is_some_and(|flags| flags & 0x04 != 0) {
            rights[3] |= 0x01;
        }
        // SAFETY: this came from Windows' own call for the same purpose. A normal
        // program may not change the owner, so the rest is set by itself then.
        unsafe {
            if RegSetKeySecurity(self.0, OWNER_AND_RIGHTS, rights.as_ptr() as _) != 0 {
                RegSetKeySecurity(self.0, DACL_SECURITY_INFORMATION, rights.as_ptr() as _);
            }
        }
    }

    /// The usual call may add a zero to the end of a text, and this one never does.
    fn set(&self, value: &Value) -> Result<(), Problem> {
        let mut name: Vec<u16> = value.name.encode_utf16().collect();
        let bytes = (name.len() * 2) as u16;
        let name = UNICODE_STRING { Length: bytes, MaximumLength: bytes, Buffer: name.as_mut_ptr() };
        // SAFETY: both lengths match, and both texts outlive the call.
        unsafe { check(RtlNtStatusToDosError(NtSetValueKey(self.0, &name, 0, value.kind, value.data.as_ptr().cast(), value.data.len() as u32))) }
    }

    fn tree(&self, name: &str, depth: usize) -> Result<Tree, Problem> {
        let values = self.values()?;
        if depth > DEEPEST || values.iter().any(|v| v.kind == REG_LINK) {
            return Err(Problem::LeadsElsewhere);
        }
        let below = self.names()?.iter().map(|n| Key::open(self.0, n, KEY_READ)?.tree(n, depth + 1)).collect::<Result<_, _>>()?;
        Ok(Tree { name: name.into(), values, below, rights: self.rights() })
    }

    /// Only this key itself, by its open handle. It must have nothing below it.
    fn delete(self) -> Result<(), Problem> {
        // SAFETY: the handle is open. Windows turns its own numbers around.
        unsafe { check(RtlNtStatusToDosError(NtDeleteKey(self.0))) }
    }

    fn delete_all(self) -> Result<(), Problem> {
        for name in self.names()? {
            Key::open(self.0, &name, KEY_READ | DELETE)?.delete_all()?;
        }
        self.delete()
    }

    /// Adds what is missing. What is there by now is newer, and stays.
    fn add(&self, tree: &Tree) -> Result<(), Problem> {
        let there: Vec<String> = self.values()?.into_iter().map(|v| v.name.to_lowercase()).collect();
        for value in tree.values.iter().filter(|v| !there.contains(&v.name.to_lowercase())) {
            self.set(value)?;
        }
        for below in &tree.below {
            make(self.0, &below.name, below)?;
        }
        Ok(())
    }
}

/// Makes the key if it is missing, with all that was in it.
fn make(root: HKEY, path: &str, tree: &Tree) -> Result<(), Problem> {
    let (path, mut key, mut made) = (wide(path), null_mut(), 0);
    let some = KEY_READ | KEY_WRITE | WRITE_DAC | KEY_WOW64_64KEY;
    // A normal program may not change owners, and an administrator's program may
    // need its rights for backups.
    let ways = [(some | WRITE_OWNER, 0), (some, 0), (some, REG_OPTION_BACKUP_RESTORE)];
    let mut result = Err(Problem::NotAllowed);
    for (access, options) in ways {
        // SAFETY: the path ends with zero and outlives the call.
        result = check(unsafe { RegCreateKeyExW(root, path.as_ptr(), 0, null(), options, access, null(), &mut key, &mut made) });
        if result != Err(Problem::NotAllowed) {
            break;
        }
    }
    result?;
    let key = Key(key);
    key.add(tree)?;
    // Last, because it may lock out everybody.
    if made == REG_CREATED_NEW_KEY {
        key.set_rights(&tree.rights);
    }
    Ok(())
}

pub fn read_tree(path: &RegPath) -> Result<Tree, Problem> {
    Key::open(root(path.hive()), path.as_str(), KEY_READ)?.tree(path.name(), 0)
}

pub fn delete_tree(path: &RegPath) -> Result<(), Problem> {
    Key::open(root(path.hive()), path.as_str(), KEY_READ | DELETE)?.delete_all()
}

pub fn restore_tree(path: &RegPath, tree: &Tree) -> Result<(), Problem> {
    make(root(path.hive()), path.as_str(), tree)
}

pub fn read_value(path: &RegPath, name: &str) -> Result<Value, Problem> {
    let values = Key::open(root(path.hive()), path.as_str(), KEY_READ)?.values()?;
    values.into_iter().find(|v| v.name.eq_ignore_ascii_case(name)).ok_or(Problem::Gone)
}

pub fn delete_value(path: &RegPath, name: &str) -> Result<(), Problem> {
    let key = Key::open(root(path.hive()), path.as_str(), KEY_SET_VALUE)?;
    // SAFETY: the name ends with zero.
    check(unsafe { RegDeleteValueW(key.0, wide(name).as_ptr()) })
}

/// Changes a value that is there, whatever it holds.
pub fn write_value(path: &RegPath, value: &Value) -> Result<(), Problem> {
    Key::open(root(path.hive()), path.as_str(), KEY_SET_VALUE)?.set(value)
}

/// Brings a value back, but never over a newer one.
pub fn restore_value(path: &RegPath, value: &Value) -> Result<(), Problem> {
    match read_value(path, &value.name) {
        Ok(now) if now == *value => Ok(()),
        Ok(_) => Err(Problem::Taken),
        Err(Problem::Gone) => {
            // The list itself may be gone too.
            let empty = Tree { name: String::new(), values: vec![], below: vec![], rights: vec![] };
            restore_tree(path, &empty)?;
            write_value(path, value)
        }
        Err(problem) => Err(problem),
    }
}

/// The text in a value, if it is one.
pub fn text_of(value: &Value) -> Option<String> {
    let units: Vec<u16> = value.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    matches!(value.kind, REG_SZ | REG_EXPAND_SZ).then(|| String::from_utf16(&units[..end]).ok())?
}

/// The same value with another text.
pub fn with_text(value: &Value, text: &str) -> Value {
    Value { data: wide(text).iter().flat_map(|u| u.to_le_bytes()).collect(), ..value.clone() }
}
