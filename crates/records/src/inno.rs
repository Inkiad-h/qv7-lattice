//! The uninstall log of Inno Setup (`unins000.dat`): what setup created.
//!
//! Layout, from Inno Setup's `Setup.UninstallLog.pas`: a 448-byte header, then
//! blocks of at most 4 KB with a checksum each. Joined together the blocks hold
//! the records: type, flags, length, and a list of texts.
use crate::bytes::{Bytes, crc32, utf16};

const HEADER: usize = 448;
const NEWEST_VERSION: u32 = 1055;
const MAX_LOG: usize = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    /// HKEY_CLASSES_ROOT: could be stored for everyone or for one user.
    Classes,
    User,
    Machine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// `whole` means setup asked for everything inside to be deleted too.
    /// Otherwise the folder only goes when it is empty.
    Folder { path: String, whole: bool },
    File { path: String, existed_before: bool, shared: bool, is_font: bool },
    /// `whole` means the key goes with everything in it, else only when empty.
    Key { root: Root, path: String, is_64_bit: bool, whole: bool },
    Value { root: Root, path: String, name: String, is_64_bit: bool },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InnoLog {
    pub app_id: String,
    pub app_name: String,
    pub entries: Vec<Entry>,
    /// Records with text we could not read, for example in an unknown language.
    pub skipped: usize,
}

fn header_text(raw: &[u8]) -> Option<String> {
    let raw = &raw[..raw.iter().position(|b| *b == 0).unwrap_or(raw.len())];
    // A leading 1 marks UTF-8. Older logs use the PC's own code page.
    match raw.strip_prefix(&[1]) {
        Some(utf8) => String::from_utf8(utf8.to_vec()).ok(),
        None => raw.is_ascii().then(|| String::from_utf8_lossy(raw).into_owned()),
    }
}

/// Splits a record's data into its texts.
fn texts(data: &[u8]) -> Option<Vec<String>> {
    let b = Bytes(data);
    let (mut at, mut out) = (0, Vec::new());
    loop {
        let (len, skip) = match *data.get(at)? {
            0xFF => return Some(out),
            0xFE => (b.u32(at + 1)? as i32, 5),
            0xFD => (b.u16(at + 1)? as i32, 3),
            short => (short as i32, 1),
        };
        at += skip;
        let raw = b.slice(at, len.unsigned_abs() as usize)?;
        at += raw.len();
        // A negative length marks UTF-16.
        out.push(if len < 0 {
            utf16(raw)?
        } else if raw.is_ascii() {
            String::from_utf8_lossy(raw).into_owned()
        } else {
            return None;
        });
    }
}

fn root(flags: u32) -> Option<Root> {
    match flags & 0x80FF_FFFF {
        0x8000_0000 => Some(Root::Classes),
        0x8000_0001 => Some(Root::User),
        0x8000_0002 => Some(Root::Machine),
        _ => None,
    }
}

fn entry(kind: u16, flags: u32, data: &[u8]) -> Option<Entry> {
    let mut texts = texts(data)?.into_iter();
    let first = texts.next()?;
    let is_64_bit = flags & 0x0100_0000 != 0;
    let whole = |mask: u32| flags & mask == mask;
    Some(match kind {
        // Bits: 2 = is a folder, 4 = delete files, 8 = delete subfolders too.
        0x81 if flags & 2 != 0 => Entry::Folder { path: first, whole: whole(4 | 8) },
        0x82 => Entry::File {
            path: first,
            existed_before: flags & 1 != 0,
            shared: flags & 8 != 0,
            is_font: flags & 4 != 0,
        },
        0x86 | 0x88 => Entry::Key { root: root(flags)?, path: first, is_64_bit, whole: kind == 0x86 },
        0x89 => Entry::Value { root: root(flags)?, path: first, name: texts.next()?, is_64_bit },
        _ => return None,
    })
}

/// Reads a log. Gives `None` for a damaged or unknown one, never a partial result.
pub fn read(file: &[u8]) -> Option<InnoLog> {
    let b = Bytes(file);
    let header = b.slice(0, HEADER)?;
    if file.len() > MAX_LOG || !header.starts_with(b"Inno Setup Uninstall Log (b)") {
        return None;
    }
    if b.u32(444)? != crc32(&header[..444]) || b.u32(320)? > NEWEST_VERSION {
        return None;
    }
    let count = b.u32(324)? as usize;
    let end = (b.u32(328)? as usize).min(file.len());

    let mut joined = Vec::with_capacity(end.saturating_sub(HEADER));
    let mut at = HEADER;
    while at < end {
        let size = b.u32(at)?;
        let block = b.slice(at + 12, size as usize)?;
        if size != !b.u32(at + 4)? || size > 4096 || b.u32(at + 8)? != crc32(block) {
            return None;
        }
        joined.extend_from_slice(block);
        at += 12 + block.len();
    }

    let mut log = InnoLog { app_id: header_text(&header[64..192])?, app_name: header_text(&header[192..320])?, ..Default::default() };
    let b = Bytes(&joined);
    let mut at = 0;
    for _ in 0..count {
        let (kind, flags, size) = (b.u16(at)?, b.u32(at + 2)?, b.u32(at + 6)? as usize);
        let data = b.slice(at + 10, size)?;
        at += 10 + size;
        if matches!(kind, 0x81 | 0x82 | 0x86 | 0x88 | 0x89) {
            match entry(kind, flags, data) {
                Some(entry) => log.entries.push(entry),
                None => log.skipped += 1,
            }
        }
    }
    Some(log)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn text(s: &str) -> Vec<u8> {
        let raw: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        [&[0xFE][..], &(-(raw.len() as i32)).to_le_bytes(), &raw].concat()
    }

    fn record(kind: u16, flags: u32, texts: &[&str]) -> Vec<u8> {
        let mut data: Vec<u8> = texts.iter().flat_map(|t| text(t)).collect();
        data.push(0xFF);
        [&kind.to_le_bytes()[..], &flags.to_le_bytes(), &(data.len() as u32).to_le_bytes(), &data].concat()
    }

    pub fn sample() -> Vec<u8> {
        let records = [
            record(0x10, 0, &["PC", "User"]),
            record(0x81, 2, &[r"C:\Program Files\Foo"]),
            record(0x81, 2 | 4 | 8, &[r"C:\Users\Ana\AppData\Roaming\Foo"]),
            record(0x82, 0, &[r"C:\Program Files\Foo\été.exe", "", "", "", ""]),
            record(0x82, 1 | 8, &[r"C:\Program Files\Common Files\x.dll", "", "", "", ""]),
            record(0x86, 0x8000_0002 | 0x0100_0000, &[r"Software\Foo"]),
            record(0x88, 0x8000_0001, &[r"Software\Bar"]),
            record(0x89, 0x8000_0000, &[r".foo\OpenWithProgids", "Foo.Document"]),
        ];
        let body = records.concat();
        let mut file = vec![0; HEADER];
        file[..36].copy_from_slice(b"Inno Setup Uninstall Log (b) 64-bit\0");
        file[64..67].copy_from_slice(b"{1}");
        file[192..196].copy_from_slice("\u{1}é!".as_bytes());
        file[320..324].copy_from_slice(&NEWEST_VERSION.to_le_bytes());
        file[324..328].copy_from_slice(&(records.len() as u32).to_le_bytes());
        // Small blocks, so that records cross from one block to the next.
        for block in body.chunks(100) {
            let size = block.len() as u32;
            file.extend(size.to_le_bytes());
            file.extend((!size).to_le_bytes());
            file.extend(crc32(block).to_le_bytes());
            file.extend(block);
        }
        let end = file.len() as u32;
        file[328..332].copy_from_slice(&end.to_le_bytes());
        let crc = crc32(&file[..444]);
        file[444..448].copy_from_slice(&crc.to_le_bytes());
        file
    }

    #[test]
    fn reads_what_setup_created() {
        let log = read(&sample()).unwrap();
        assert_eq!((log.app_id.as_str(), log.app_name.as_str(), log.skipped), ("{1}", "é!", 0));
        let key = |root, path: &str, is_64_bit, whole| Entry::Key { root, path: path.into(), is_64_bit, whole };
        assert_eq!(log.entries, [
            Entry::Folder { path: r"C:\Program Files\Foo".into(), whole: false },
            Entry::Folder { path: r"C:\Users\Ana\AppData\Roaming\Foo".into(), whole: true },
            Entry::File { path: r"C:\Program Files\Foo\été.exe".into(), existed_before: false, shared: false, is_font: false },
            Entry::File { path: r"C:\Program Files\Common Files\x.dll".into(), existed_before: true, shared: true, is_font: false },
            key(Root::Machine, r"Software\Foo", true, true),
            key(Root::User, r"Software\Bar", false, false),
            Entry::Value { root: Root::Classes, path: r".foo\OpenWithProgids".into(), name: "Foo.Document".into(), is_64_bit: false },
        ]);
    }

    #[test]
    fn a_changed_or_cut_log_is_refused() {
        let good = sample();
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x20;
            assert_eq!(read(&bad), None, "changed byte {at}");
        }
        for len in 0..good.len() {
            assert_eq!(read(&good[..len]), None, "cut to {len}");
        }
    }
}
