//! Where a shortcut (`.lnk`) leads, read without asking Windows to follow it.
//! Windows would search for a missing target and could change the shortcut.
//! Layout: Microsoft's open specification MS-SHLLINK.
use crate::bytes::{Bytes, utf16};

fn ansi(b: Bytes, at: usize) -> Option<String> {
    let rest = b.0.get(at..)?;
    let raw = &rest[..rest.iter().position(|c| *c == 0)?];
    raw.is_ascii().then(|| String::from_utf8_lossy(raw).into_owned())
}

fn wide(b: Bytes, at: usize) -> Option<String> {
    let rest = b.0.get(at..)?;
    let len = rest.chunks_exact(2).position(|c| c == [0, 0])?;
    utf16(&rest[..len * 2])
}

/// Gives the target as written, which may hold variables such as `%ProgramFiles%`.
pub fn target(file: &[u8]) -> Option<String> {
    let b = Bytes(file);
    if b.u32(0)? != 0x4C || file.len() > 1 << 20 {
        return None;
    }
    let flags = b.u32(20)?;
    let has = |bit: u32| flags & 1 << bit != 0;
    let mut at = 76;
    if has(0) {
        at += 2 + b.u16(at)? as usize;
    }
    let mut found = None;
    if has(1) {
        let info = at;
        let size = b.u32(info)? as usize;
        let part = Bytes(b.slice(info, size)?);
        // Bit 0: the target is on a local drive.
        if part.u32(8)? & 1 != 0 {
            let (base, suffix) = if part.u32(4)? >= 0x24 {
                (wide(part, part.u32(28)? as usize), wide(part, part.u32(32)? as usize))
            } else {
                (ansi(part, part.u32(16)? as usize), ansi(part, part.u32(24)? as usize))
            };
            found = base.map(|base| base + &suffix.unwrap_or_default());
        }
        at += size;
    }
    // Name, relative path, working folder, arguments, icon.
    for bit in 2..=6 {
        if has(bit) {
            at += 2 + b.u16(at)? as usize * if has(7) { 2 } else { 1 };
        }
    }
    // Extra blocks. The one with variables is the better answer when present.
    while let Some(size) = b.u32(at).map(|s| s as usize).filter(|s| *s >= 8) {
        if b.u32(at + 4)? == 0xA000_0001 {
            let block = Bytes(b.slice(at, size)?);
            if let Some(path) = wide(block, 268).filter(|p| !p.is_empty()) {
                return Some(path);
            }
        }
        at += size;
    }
    found.filter(|f| !f.is_empty())
}

/// The identity (AppUserModelID) a shortcut gives its app. Windows files the
/// app's notifications and start history under it instead of the program's path.
/// Layout: MS-PROPSTORE, property 5 of the group {9F4C2855-...}.
pub fn app_id(file: &[u8]) -> Option<String> {
    const GROUP: &[u8] = b"1SPS\x55\x28\x4C\x9F\x79\x9F\x39\x4B\xA8\xD0\xE1\xD4\x2D\xE1\xD5\xF3";
    let b = Bytes(file);
    let mut at = file.windows(GROUP.len()).position(|w| w == GROUP)? + GROUP.len();
    while let Some(size) = b.u32(at).map(|s| s as usize).filter(|s| *s > 9) {
        // A number, one unused byte, then the type. 0x1F is text.
        if b.u32(at + 4)? == 5 && b.u16(at + 9)? == 0x1F {
            let len = b.u32(at + 13)? as usize;
            let text = utf16(b.slice(at + 17, len.checked_mul(2)?)?)?;
            return Some(text.trim_end_matches('\0').to_string()).filter(|t| !t.is_empty());
        }
        at += size;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn finds_the_identity() {
        let property = |id: u32, text: &str| {
            let units: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            let mut out = (17 + units.len() as u32).to_le_bytes().to_vec();
            out.extend(id.to_le_bytes());
            out.extend([0, 0x1F, 0, 0, 0]);
            out.extend((units.len() as u32 / 2).to_le_bytes());
            out.extend(units);
            out
        };
        let mut file = sample(false);
        file.extend(b"1SPS\x55\x28\x4C\x9F\x79\x9F\x39\x4B\xA8\xD0\xE1\xD4\x2D\xE1\xD5\xF3");
        let start = file.len();
        file.extend(property(2, "other"));
        file.extend(property(5, "Foo.App"));
        assert_eq!(app_id(&file).as_deref(), Some("Foo.App"));
        assert_eq!(app_id(&sample(false)), None);
        // Cut off anywhere, it must not fail.
        (start..file.len()).for_each(|end| assert_eq!(app_id(&file[..end]).filter(|t| t != "Foo.App"), None));
    }

    pub fn sample(with_variables: bool) -> Vec<u8> {
        let mut file = vec![0; 76];
        file[0] = 0x4C;
        file[20..24].copy_from_slice(&(0b1000_0111u32 | if with_variables { 1 << 9 } else { 0 }).to_le_bytes());
        file.extend([4, 0, 9, 9, 9, 9]);
        let path = b"C:\\Foo\\foo.exe\0";
        let info: Vec<u32> = vec![28 + path.len() as u32 + 1, 28, 1, 0, 28, 0, 28 + path.len() as u32];
        file.extend(info.iter().flat_map(|n| n.to_le_bytes()));
        file.extend(path);
        file.push(0);
        file.extend([2, 0, b'h', 0, b'i', 0]);
        if with_variables {
            let mut block = vec![0; 788];
            block[..4].copy_from_slice(&788u32.to_le_bytes());
            block[4..8].copy_from_slice(&0xA000_0001u32.to_le_bytes());
            for (i, unit) in r"%ProgramFiles%\Foo\foo.exe".encode_utf16().enumerate() {
                block[268 + i * 2..270 + i * 2].copy_from_slice(&unit.to_le_bytes());
            }
            file.extend(block);
        }
        file.extend([0; 4]);
        file
    }

    #[test]
    fn finds_the_target() {
        assert_eq!(target(&sample(false)).unwrap(), r"C:\Foo\foo.exe");
        assert_eq!(target(&sample(true)).unwrap(), r"%ProgramFiles%\Foo\foo.exe");
        assert_eq!(target(b"[InternetShortcut]"), None);
    }
}
