//! The clean-up steps inside an NSIS uninstaller.
//!
//! NSIS keeps no log, but its uninstaller holds a compiled script. That script
//! names every folder and key it can delete, including optional steps such as
//! "also delete my settings". We read it as data and never run it.
//!
//! Layout, from NSIS's `fileform.h`: a small header at a multiple of 512 bytes,
//! then the packed script. The script has a table of steps (seven numbers each)
//! and a table of texts, in which special characters stand for folders and
//! variables.
use crate::bytes::Bytes;
use std::io::Read;

const MARK: &[u8] = b"\xEF\xBE\xAD\xDENullsoftInst";
const MAX_SCRIPT: usize = 32 << 20;
const MAX_TEXT: usize = 8192;

/// One part of a text. Parts we cannot know are kept as `Unknown`, so that a
/// path is either completely known or not used at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// A Windows folder, by its old CSIDL number: for one user and for everyone.
    Folder { user: u8, everyone: u8 },
    /// The folder the app is installed in.
    InstallFolder,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    Classes,
    User,
    Machine,
    /// Depends on whether the app was installed for one user or for everyone.
    Either,
}

pub type Text = Vec<Part>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    DeleteFile(Text),
    /// `whole` means with everything inside, else only when it is empty.
    DeleteFolder { path: Text, whole: bool },
    DeleteKey { root: Root, path: Text, whole: bool },
    DeleteValue { root: Root, path: Text, name: Text },
}

fn unpack_lzma(data: &[u8]) -> Option<Vec<u8>> {
    let (props, rest) = (data.first()?, data.get(5..)?);
    let dict = Bytes(data).u32(1)?;
    if dict > 64 << 20 {
        return None;
    }
    let reader = lzma_rust2::LzmaReader::new_with_props(rest, u64::MAX, *props, dict, None).ok()?;
    read_all(reader)
}

/// Reads until the end or the limit. An error after some data is normal here,
/// because the script is followed by other data.
fn read_all(mut reader: impl Read) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut part = vec![0; 1 << 16];
    while out.len() < MAX_SCRIPT {
        match reader.read(&mut part) {
            Ok(0) | Err(_) => break,
            Ok(n) => out.extend_from_slice(&part[..n]),
        }
    }
    Some(out)
}

fn unpack_deflate(data: &[u8]) -> Option<Vec<u8>> {
    use miniz_oxide::inflate::{TINFLStatus, decompress_to_vec_with_limit};
    match decompress_to_vec_with_limit(data, MAX_SCRIPT) {
        Ok(out) => Some(out),
        Err(e) if matches!(e.status, TINFLStatus::HasMoreOutput | TINFLStatus::FailedCannotMakeProgress) => Some(e.output),
        Err(_) => None,
    }
}

/// Finds and unpacks the script. `file` may be cut off after the script.
fn script(file: &[u8]) -> Option<Vec<u8>> {
    let start = (0..file.len()).step_by(512).find(|at| file[*at..].get(4..20) == Some(MARK))?;
    let b = Bytes(file);
    let want = b.u32(start + 20)? as usize;
    if !(300..=MAX_SCRIPT).contains(&want) {
        return None;
    }
    let data = file.get(start + 28..)?;
    let first = Bytes(data).u32(0)?;
    let is_script = |out: &Vec<u8>| out.len() == want;

    // Not packed at all.
    if first as usize == want {
        return Bytes(data).slice(4, want).map(<[u8]>::to_vec);
    }
    // The script was packed on its own: length first, highest bit set.
    if first & 0x8000_0000 != 0
        && let Some(own) = Bytes(data).slice(4, (first & 0x7FFF_FFFF) as usize)
    {
        let tries = [unpack_lzma(own), own.get(1..).and_then(unpack_lzma), unpack_deflate(own)];
        if let Some(out) = tries.into_iter().flatten().find(is_script) {
            return Some(out);
        }
    }
    // Everything was packed in one go: the length comes after unpacking.
    let tries: [fn(&[u8]) -> Option<Vec<u8>>; 3] = [unpack_lzma, |d| unpack_lzma(d.get(1..)?), unpack_deflate];
    tries.iter().find_map(|unpack| {
        let mut out = unpack(data)?;
        if Bytes(&out).u32(0)? as usize != want || out.len() < want + 4 {
            return None;
        }
        out.truncate(want + 4);
        out.drain(..4);
        Some(out)
    })
}

struct Script<'a> {
    b: Bytes<'a>,
    texts: usize,
    texts_end: usize,
    is_unicode: bool,
}

impl Script<'_> {
    fn unit(&self, at: &mut usize) -> Option<u16> {
        let size = if self.is_unicode { 2 } else { 1 };
        if *at + size > self.texts_end {
            return None;
        }
        let unit = if self.is_unicode { self.b.u16(*at)? } else { self.b.slice(*at, 1)?[0] as u16 };
        *at += size;
        Some(unit)
    }

    fn text(&self, index: u32) -> Option<Text> {
        // A negative index is a translated text, which is never a path of its own.
        if index & 0x8000_0000 != 0 {
            return Some(vec![Part::Unknown]);
        }
        let size = if self.is_unicode { 2 } else { 1 };
        let mut at = self.texts.checked_add((index as usize).checked_mul(size)?)?;
        let (mut parts, mut plain) = (Vec::new(), Vec::new());
        let end_plain = |plain: &mut Vec<u16>, parts: &mut Text| {
            if plain.is_empty() {
                return;
            }
            // Old scripts use the PC's own code page. Only plain letters are certain.
            let known = self.is_unicode || plain.iter().all(|u| *u < 128);
            parts.push(String::from_utf16(plain).ok().filter(|_| known).map_or(Part::Unknown, Part::Text));
            plain.clear();
        };
        for _ in 0..MAX_TEXT {
            match self.unit(&mut at)? {
                0 => {
                    end_plain(&mut plain, &mut parts);
                    return Some(parts);
                }
                code @ 1..=3 => {
                    end_plain(&mut plain, &mut parts);
                    let (low, high) = if self.is_unicode {
                        let both = self.unit(&mut at)?;
                        (both as u8, (both >> 8) as u8)
                    } else {
                        (self.unit(&mut at)? as u8, self.unit(&mut at)? as u8)
                    };
                    let number = (low & 0x7F) as u16 | ((high & 0x7F) as u16) << 7;
                    parts.push(match code {
                        // A folder read from the registry has the highest bit set.
                        2 if low & 0x80 == 0 => Part::Folder { user: low & 0x3F, everyone: high & 0x3F },
                        3 if number == 21 => Part::InstallFolder,
                        _ => Part::Unknown,
                    });
                }
                4 => plain.push(self.unit(&mut at)?),
                unit => plain.push(unit),
            }
        }
        None
    }
}

fn root(raw: u32) -> Option<Root> {
    // Two bits can force the 32-bit or 64-bit view.
    match raw & !0x6000_0000 {
        0 => Some(Root::Either),
        0x8000_0000 => Some(Root::Classes),
        0x8000_0001 => Some(Root::User),
        0x8000_0002 => Some(Root::Machine),
        _ => None,
    }
}

/// Reads the clean-up steps. Gives `None` when the file is not an NSIS program
/// or was built in a way we do not know.
pub fn read(file: &[u8]) -> Option<Vec<Step>> {
    let script = script(file)?;
    let b = Bytes(&script);
    // Eight tables with position and count. 64-bit programs use wider positions.
    let table = |wide: bool, i: usize| -> Option<(usize, usize)> {
        let (at, count) = if wide {
            (b.u64(4 + 12 * i)?, b.u32(12 + 12 * i)?)
        } else {
            (b.u32(4 + 8 * i)? as u64, b.u32(8 + 8 * i)?)
        };
        let at = usize::try_from(at).ok().filter(|at| *at <= script.len())?;
        Some((at, count as usize))
    };
    let fits = |wide: bool| {
        let (steps, count) = table(wide, 2)?;
        let (texts, _) = table(wide, 3)?;
        let (after, _) = table(wide, 4)?;
        let steps_end = steps.checked_add(count.checked_mul(28)?)?;
        (steps > 0 && count > 0 && steps_end <= texts && texts < after).then_some((steps, count, texts, after))
    };
    let (steps, count, texts, texts_end) = fits(false).or_else(|| fits(true))?;
    let is_unicode = b.slice(texts, 2)? == [0, 0];
    let script = Script { b, texts, texts_end, is_unicode };

    let (mut out, mut odd) = (Vec::new(), 0);
    for i in 0..count {
        let number = |n: usize| b.u32(steps + i * 28 + n * 4);
        let step = match number(0)? {
            21 => script.text(number(1)?).map(Step::DeleteFile),
            23 => script.text(number(1)?).map(|path| Step::DeleteFolder { path, whole: number(2).is_some_and(|f| f & 2 != 0) }),
            50 => {
                let Some(root) = root(number(2)?) else {
                    odd += 1;
                    continue;
                };
                let how = number(5)?;
                match (script.text(number(3)?), script.text(number(4)?)) {
                    // Bit 1 means "key". The bits above it limit that to empty keys.
                    (Some(path), _) if how & 1 != 0 => Some(Step::DeleteKey { root, path, whole: how >> 1 & 3 == 0 }),
                    (Some(path), Some(name)) => Some(Step::DeleteValue { root, path, name }),
                    _ => None,
                }
            }
            _ => continue,
        };
        match step {
            Some(step) if is_plausible(&step) => out.push(step),
            _ => odd += 1,
        }
    }
    // Some programs are built with the step numbers shuffled. Then most of what
    // we read makes no sense, and nothing in it can be trusted.
    (odd <= out.len()).then_some(out)
}

fn is_plausible(step: &Step) -> bool {
    match step {
        Step::DeleteFile(path) | Step::DeleteFolder { path, .. } => match path.first() {
            Some(Part::Text(text)) => text.contains('\\') || text.contains(':'),
            other => other.is_some(),
        },
        Step::DeleteKey { path, .. } | Step::DeleteValue { path, .. } => !path.is_empty(),
    }
}

/// Fills in a text. `folder` gives a Windows folder by its CSIDL number. The
/// result is `None` if any part is unknown.
pub fn fill_in(text: &[Part], install_folder: Option<&str>, everyone: bool, folder: &dyn Fn(u8) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    for part in text {
        match part {
            Part::Text(t) => out.push_str(t),
            Part::InstallFolder => out.push_str(install_folder?.trim_end_matches('\\')),
            Part::Folder { user, everyone: all } => out.push_str(folder(if everyone { *all } else { *user })?.trim_end_matches('\\')),
            Part::Unknown => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a small uninstaller the way NSIS lays one out.
    fn build(wide: bool) -> (Vec<u8>, Vec<u8>) {
        let mut texts: Vec<u16> = vec![0];
        let mut add = |units: Vec<u16>| {
            let at = texts.len() as u32;
            texts.extend(units);
            texts.push(0);
            at
        };
        let plain = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let roaming = add([vec![2, 0x231A], plain(r"\Foo")].concat());
        let install = add([vec![3, 0x8095], plain(r"\bin")].concat());
        let unknown = add([vec![3, 0x8081], plain(r"\x")].concat());
        let key = add(plain(r"Software\Foo"));
        let name = add(plain("Path"));
        let steps: Vec<[u32; 7]> = vec![
            [23, roaming, 3, 0, 0, 0, 0],
            [23, install, 1, 0, 0, 0, 0],
            [21, unknown, 0, 0, 0, 0, 0],
            [50, 0, 0, key, 0, 1, 0],
            [50, 0, 0x8000_0001, key, 0, 3, 0],
            [50, 0, 0x8000_0002, key, name, 0, 0],
            [5, 1, 2, 3, 4, 5, 6],
        ];
        let size = if wide { 12 } else { 8 };
        let head = 4 + 8 * size + 200;
        let texts_at = head + steps.len() * 28;
        let after = texts_at + texts.len() * 2;
        let tables = [(0, 0), (0, 0), (head, steps.len()), (texts_at, 0), (after, 0), (after, 0), (after, 0), (after, 0)];
        let mut script = vec![0; 4];
        for (at, count) in tables {
            if wide { script.extend((at as u64).to_le_bytes()) } else { script.extend((at as u32).to_le_bytes()) }
            script.extend((count as u32).to_le_bytes());
        }
        script.resize(head, 0);
        script.extend(steps.iter().flatten().flat_map(|n| n.to_le_bytes()));
        script.extend(texts.iter().flat_map(|n| n.to_le_bytes()));
        script.extend([0; 16]);
        let mut file = vec![0x4D; 1024];
        file.extend(0u32.to_le_bytes());
        file.extend(MARK);
        file.extend((script.len() as u32).to_le_bytes());
        file.extend(0u32.to_le_bytes());
        (file, script)
    }

    fn pack_lzma(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let options = lzma_rust2::LzmaOptions::with_preset(6);
        let mut out = vec![options.get_props()];
        out.extend(options.dict_size.to_le_bytes());
        let mut writer = lzma_rust2::LzmaWriter::new_no_header(&mut out, &options, true).unwrap();
        writer.write_all(data).unwrap();
        writer.finish().unwrap();
        out
    }

    /// Every way NSIS can pack the script.
    pub fn samples() -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for wide in [false, true] {
            let (head, script) = build(wide);
            let with_length = [&(script.len() as u32).to_le_bytes()[..], &script].concat();
            out.push([&head[..], &with_length].concat());
            out.push([&head[..], &pack_lzma(&with_length), b"other data"].concat());
            for packed in [pack_lzma(&script), miniz_oxide::deflate::compress_to_vec(&script, 6)] {
                let length = 0x8000_0000 | packed.len() as u32;
                out.push([&head[..], &length.to_le_bytes(), &packed, b"other data"].concat());
            }
            out.push([&head[..], &miniz_oxide::deflate::compress_to_vec(&with_length, 6), b"other data"].concat());
        }
        out
    }

    #[test]
    fn reads_every_way_of_packing() {
        let text = |s: &str| Part::Text(s.into());
        let key = || vec![text(r"Software\Foo")];
        let roaming = vec![Part::Folder { user: 0x1A, everyone: 0x23 }, text(r"\Foo")];
        let want = vec![
            Step::DeleteFolder { path: roaming.clone(), whole: true },
            Step::DeleteFolder { path: vec![Part::InstallFolder, text(r"\bin")], whole: false },
            Step::DeleteFile(vec![Part::Unknown, text(r"\x")]),
            Step::DeleteKey { root: Root::Either, path: key(), whole: true },
            Step::DeleteKey { root: Root::User, path: key(), whole: false },
            Step::DeleteValue { root: Root::Machine, path: key(), name: vec![text("Path")] },
        ];
        for (i, sample) in samples().iter().enumerate() {
            assert_eq!(read(sample).as_ref(), Some(&want), "sample {i}");
        }
        let folder = |id: u8| (id == 0x1A).then(|| r"C:\Roaming\".to_string());
        assert_eq!(fill_in(&roaming, None, false, &folder).unwrap(), r"C:\Roaming\Foo");
        assert_eq!(fill_in(&roaming, None, true, &folder), None);
        assert_eq!(fill_in(&[Part::InstallFolder, text(r"\bin")], Some(r"D:\Foo\"), false, &folder).unwrap(), r"D:\Foo\bin");
        assert_eq!(fill_in(&[text(r"C:\"), Part::Unknown], None, false, &folder), None);
    }

    #[test]
    fn other_files_are_refused() {
        assert_eq!(read(b""), None);
        assert_eq!(read(&vec![0x4D; 100_000]), None);
    }
}
