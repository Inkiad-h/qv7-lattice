//! Windows' own folders on this PC, and turning texts into full paths.
use crate::reg::wide;
use rules::{Places, WinPath};
use std::ptr::null_mut;
use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::core::GUID;

fn known(id: &GUID) -> Option<WinPath> {
    let mut raw = null_mut();
    // DONT_VERIFY: also answer for a folder on a drive that is not there now.
    // SAFETY: Windows allocates the text and we free it, also after a failure.
    let text = unsafe {
        let ok = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut raw) == 0;
        let text = (ok && !raw.is_null()).then(|| {
            let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(raw, len))
        });
        CoTaskMemFree(raw.cast());
        text
    };
    text.and_then(|t| WinPath::parse(&t))
}

/// These two came later than the old numbers.
pub fn downloads() -> Option<WinPath> {
    known(&FOLDERID_Downloads)
}

pub fn saved_games() -> Option<WinPath> {
    known(&FOLDERID_SavedGames)
}

/// This PC's folders, plus lookups for old folder numbers and variables.
pub struct Folders {
    pub places: Places,
    pub roaming: Option<WinPath>,
    pub local: Option<WinPath>,
    pub local_low: Option<WinPath>,
    pub home: Option<WinPath>,
    pub program_data: Option<WinPath>,
    pub program_files: Option<WinPath>,
    pub program_files_32: Option<WinPath>,
}

impl Folders {
    pub fn find() -> Folders {
        let all = |ids: &[&GUID]| {
            let mut list: Vec<WinPath> = ids.iter().filter_map(|id| known(id)).collect();
            list.sort();
            list.dedup();
            list
        };
        let local = known(&FOLDERID_LocalAppData);
        let roaming = known(&FOLDERID_RoamingAppData);
        let quick_launch = roaming.as_ref().and_then(|r| r.join(r"Microsoft\Internet Explorer\Quick Launch"));
        let mut shortcuts = all(&[&FOLDERID_StartMenu, &FOLDERID_CommonStartMenu]);
        shortcuts.extend(quick_launch);
        let mut temp: Vec<WinPath> = std::env::temp_dir().to_str().and_then(full_path).into_iter().collect();
        temp.extend(local.as_ref().and_then(|l| l.join("Temp")));
        let places = Places {
            windows: all(&[&FOLDERID_Windows]),
            program_files: all(&[&FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86, &FOLDERID_ProgramFilesX64]),
            common_files: all(&[&FOLDERID_ProgramFilesCommon, &FOLDERID_ProgramFilesCommonX86]),
            program_data: all(&[&FOLDERID_ProgramData]),
            users: all(&[&FOLDERID_UserProfiles]),
            profile: all(&[&FOLDERID_Profile]),
            app_data: all(&[&FOLDERID_RoamingAppData, &FOLDERID_LocalAppData, &FOLDERID_LocalAppDataLow]),
            temp,
            user_content: all(&[
                &FOLDERID_Documents, &FOLDERID_Desktop, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Music,
                &FOLDERID_Videos, &FOLDERID_SavedGames, &FOLDERID_Favorites, &FOLDERID_Contacts, &FOLDERID_Links,
                &FOLDERID_SkyDrive, &FOLDERID_Public, &FOLDERID_PublicDocuments, &FOLDERID_PublicDesktop,
                &FOLDERID_PublicDownloads, &FOLDERID_PublicPictures, &FOLDERID_PublicMusic, &FOLDERID_PublicVideos,
            ]),
            desktops: all(&[&FOLDERID_Desktop, &FOLDERID_PublicDesktop]),
            shortcuts,
        };
        Folders {
            places,
            roaming,
            local,
            local_low: known(&FOLDERID_LocalAppDataLow),
            home: known(&FOLDERID_Profile),
            program_data: known(&FOLDERID_ProgramData),
            program_files: known(&FOLDERID_ProgramFiles),
            program_files_32: known(&FOLDERID_ProgramFilesX86),
        }
    }

    /// The old CSIDL numbers that installers still use. `is_32_bit` installers
    /// get the 32-bit Program Files.
    pub fn by_number(&self, number: u8, is_32_bit: bool) -> Option<WinPath> {
        let id = match number {
            0x02 => &FOLDERID_Programs,
            0x05 => &FOLDERID_Documents,
            0x0D => &FOLDERID_Music,
            0x0E => &FOLDERID_Videos,
            0x07 => &FOLDERID_Startup,
            0x0B => &FOLDERID_StartMenu,
            0x10 => &FOLDERID_Desktop,
            0x16 => &FOLDERID_CommonStartMenu,
            0x17 => &FOLDERID_CommonPrograms,
            0x18 => &FOLDERID_CommonStartup,
            0x19 => &FOLDERID_PublicDesktop,
            0x1A => return self.roaming.clone(),
            0x1C => return self.local.clone(),
            0x23 => return self.program_data.clone(),
            0x26 if is_32_bit => return self.program_files_32.clone(),
            0x26 => return self.program_files.clone(),
            0x28 => return self.home.clone(),
            0x27 => &FOLDERID_Pictures,
            0x2A => return self.program_files_32.clone(),
            0x2E => &FOLDERID_PublicDocuments,
            _ => return None,
        };
        known(id)
    }

    /// The folder that one part of a PATH variable means.
    pub fn path_part(&self, part: &str) -> Option<WinPath> {
        full_path(&self.expand(part.trim().trim_matches('"'), false)?)
    }

    /// Replaces variables such as `%ProgramFiles%`. Gives `None` if one is unknown.
    pub fn expand(&self, text: &str, is_32_bit: bool) -> Option<String> {
        let (mut out, mut rest) = (String::new(), text);
        while let Some((before, after)) = rest.split_once('%') {
            out.push_str(before);
            let Some((name, tail)) = after.split_once('%') else {
                // A single percent sign is just a character.
                out.push('%');
                rest = after;
                continue;
            };
            let from_32 = is_32_bit && name.eq_ignore_ascii_case("ProgramFiles");
            let name = if from_32 { "ProgramFiles(x86)" } else { name };
            match std::env::var(name) {
                Ok(value) => out.push_str(&value),
                Err(_) if name.is_empty() || name.contains([' ', '\\']) => {
                    out.push('%');
                    rest = after;
                    continue;
                }
                Err(_) => return None,
            }
            rest = tail;
        }
        Some(out + rest)
    }
}

/// Reads a full path and spells out old short names such as `PROGRA~1`.
pub fn full_path(text: &str) -> Option<WinPath> {
    let path = WinPath::parse(text.trim())?;
    if !path.may_be_short_name() {
        return Some(path);
    }
    let short = wide(path.as_str());
    let mut long = [0u16; 1024];
    // SAFETY: the length matches the buffer. This only reads folder names.
    let len = unsafe { GetLongPathNameW(short.as_ptr(), long.as_mut_ptr(), long.len() as u32) } as usize;
    if len == 0 || len >= long.len() {
        // The file is gone, so we cannot know which folder was meant.
        return None;
    }
    WinPath::parse(&String::from_utf16_lossy(&long[..len]))
}

impl Folders {
    /// Finds the program in a command line such as `"C:\Foo\foo.exe" /run`. For
    /// `wscript.exe "C:\Foo\start.vbs"` that is the script.
    pub fn program_in(&self, command: &str, is_32_bit: bool) -> Option<WinPath> {
        let text = self.expand(command.trim(), is_32_bit)?;
        let text = text.trim_start_matches('@').trim_start();
        let (program, rest) = first_file(text)?;
        let path = full_path(&with_root(&program))?;
        if !is_runner(path.name()) {
            return Some(path);
        }
        // Switches may come first, so every full path in the rest is tried.
        let starts = rest.match_indices(':').filter_map(|(at, _)| at.checked_sub(1)).filter(|at| rest.is_char_boundary(*at));
        let mut inner = starts.filter_map(|at| {
            let file = match rest[..at].chars().next_back() {
                Some('"') => rest[at..].split('"').next()?.to_string(),
                Some(c) if c.is_alphanumeric() => return None,
                _ => first_file(&rest[at..])?.0,
            };
            full_path(&file)
        });
        let is_windows = |path: &WinPath| self.places.windows.iter().any(|w| path.is_inside(w));
        inner.find(|p| !is_windows(p)).or(Some(path))
    }
}

impl Folders {
    /// Splits a command line into the program that Windows starts and what it is
    /// told. For `rundll32.exe foo.dll,Start` that is `rundll32.exe` itself.
    pub fn split_command(&self, command: &str, is_32_bit: bool) -> Option<(WinPath, String)> {
        let text = self.expand(command.trim(), is_32_bit)?;
        let (program, rest) = first_file(&text)?;
        let program = if program.eq_ignore_ascii_case("msiexec.exe") { format!(r"System32\{program}") } else { program };
        Some((full_path(&with_root(&program))?, rest.trim().into()))
    }
}

/// Programs of Windows that only run the file named after them.
fn is_runner(name: &str) -> bool {
    const RUNNERS: &[&str] = &[
        "cmd.exe", "conhost.exe", "cscript.exe", "explorer.exe", "hh.exe", "java.exe", "javaw.exe", "mshta.exe", "powershell.exe",
        "pwsh.exe", "python.exe", "pythonw.exe", "regsvr32.exe", "rundll32.exe", "wscript.exe",
    ];
    RUNNERS.iter().any(|r| r.eq_ignore_ascii_case(name))
}

/// Services may be written as `\SystemRoot\...` or `System32\...`.
fn with_root(path: &str) -> String {
    let windows = || std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let lower = path.to_ascii_lowercase();
    if lower.starts_with(r"\systemroot\") {
        format!("{}{}", windows(), &path[11..])
    } else if lower.starts_with(r"system32\") || lower.starts_with(r"syswow64\") {
        format!(r"{}\{path}", windows())
    } else if is_runner(path) {
        format!(r"{}\System32\{path}", windows())
    } else {
        path.into()
    }
}

/// Splits a command into its first file and the rest. Without quotes, the file
/// ends at the first known file type, because its folder may hold spaces.
fn first_file(text: &str) -> Option<(String, &str)> {
    if let Some(inner) = text.strip_prefix('"') {
        let (file, rest) = inner.split_once('"')?;
        return Some((file.into(), rest));
    }
    let lower = text.to_ascii_lowercase();
    let types = [
        ".exe", ".dll", ".sys", ".ocx", ".tlb", ".olb", ".cpl", ".ax", ".ico", ".cmd", ".bat", ".scr", ".com", ".msc", ".vbs", ".vbe",
        ".js", ".jse", ".wsf", ".hta", ".ps1", ".py", ".pyw", ".jar", ".lnk", ".chm",
    ];
    let end = types
        .iter()
        .flat_map(|t| lower.match_indices(t).map(|(at, t)| at + t.len()))
        .filter(|end| lower[*end..].chars().next().is_none_or(|c| c.is_whitespace() || matches!(c, ',' | '"' | '\\')))
        .filter(|end| !lower[*end..].starts_with('\\'))
        .min()?;
    Some((text[..end].into(), &text[end..]))
}

/// Files and folders that an uninstaller could not delete yet, and that Windows
/// deletes when the PC starts again.
pub fn going_away() -> Vec<WinPath> {
    let key = crate::Key::open_at(rules::Hive::Machine, r"SYSTEM\CurrentControlSet\Control\Session Manager");
    match key.ok().and_then(|k| k.get("", "PendingFileRenameOperations")) {
        Some(crate::Data::Other(raw)) => deletes_in(&raw),
        _ => vec![],
    }
}

/// Pairs of old and new name. An empty new name means: delete.
fn deletes_in(raw: &[u8]) -> Vec<WinPath> {
    let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let texts: Vec<String> = units.split(|u| *u == 0).map(String::from_utf16_lossy).collect();
    texts.chunks_exact(2).filter(|pair| pair[1].is_empty()).filter_map(|pair| WinPath::parse(pair[0].strip_prefix(r"\??\")?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_program_in_a_command() {
        let folders = Folders::find();
        let find = |s: &str| folders.program_in(s, false).map(|p| p.to_string());
        let foo = Some(r"C:\Foo Bar\foo.exe".to_string());
        for text in [
            r#""C:\Foo Bar\foo.exe" "%1""#, r"C:\Foo Bar\foo.exe /x", r"C:\Foo Bar\foo.exe,0", r"@C:\Foo Bar\foo.exe,-101",
            r"\??\C:\Foo Bar\foo.exe", r"C:\Foo Bar\foo.exe", r#""C:\Foo Bar\foo.exe""#,
        ] {
            assert_eq!(find(text), foo, "{text}");
        }
        for text in [
            r#"rundll32.exe "C:\Foo Bar\foo.exe",Start"#, r#"cmd.exe /c start "" "C:\Foo Bar\foo.exe" -x"#, r"regsvr32.exe /s C:\Foo Bar\foo.exe",
            r#"C:\Windows\System32\cmd.exe /c "C:\Windows\System32\timeout.exe" 5 & "C:\Foo Bar\foo.exe""#,
        ] {
            assert_eq!(find(text), foo, "{text}");
        }
        assert_eq!(find(r#"wscript.exe //B "C:\Foo\start.vbs""#).as_deref(), Some(r"C:\Foo\start.vbs"));
        assert!(find("cmd.exe /c echo a:b").unwrap().ends_with(r"\System32\cmd.exe"));
        assert_eq!(find(r"C:\my.exe.files\foo.exe").as_deref(), Some(r"C:\my.exe.files\foo.exe"));
        assert!(find(r"\SystemRoot\System32\drivers\x.sys").unwrap().ends_with(r"\System32\drivers\x.sys"));
        for text in ["", "foo.exe", "%NoSuchVariable%\\foo.exe", r"\\server\x\foo.exe", "C:\\Foo\\readme", "\""] {
            assert_eq!(find(text), None, "{text}");
        }
    }

    #[test]
    fn a_command_has_two_parts() {
        let folders = Folders::find();
        let split = |s: &str| folders.split_command(s, false).map(|(p, rest)| (p.to_string(), rest));
        assert_eq!(split(r#""C:\Foo Bar\unins000.exe" /x "a b""#), Some((r"C:\Foo Bar\unins000.exe".into(), r#"/x "a b""#.into())));
        assert_eq!(split(r"C:\Foo Bar\unins.exe _?=C:\Foo Bar"), Some((r"C:\Foo Bar\unins.exe".into(), r"_?=C:\Foo Bar".into())));
        let (program, rest) = split("MsiExec.exe /X{1}").unwrap();
        assert!(program.to_lowercase().ends_with(r"\system32\msiexec.exe") && rest == "/X{1}");
        assert_eq!(split(r#"rundll32.exe "C:\Foo\a.dll",Go now"#).unwrap().1, r#""C:\Foo\a.dll",Go now"#);
        assert_eq!(split("uninstall me"), None);
    }

    #[test]
    fn this_pc_has_its_basic_folders() {
        let f = Folders::find();
        assert!(!f.places.windows.is_empty() && f.places.app_data.len() == 3 && !f.places.user_content.is_empty());
        assert_eq!(f.by_number(0x1A, false), f.roaming);
        assert_ne!(f.by_number(0x26, true), f.by_number(0x26, false));
    }

    #[test]
    fn deletes_at_the_next_start() {
        let text = "\\??\\C:\\Foo\\a.dll\0\0\\??\\C:\\Foo\\new.dll\0!\\??\\C:\\Foo\\b.dll\0\\??\\C:\\Foo\0\0\0";
        let raw: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(deletes_in(&raw), [r"C:\Foo\a.dll", r"C:\Foo"].map(|p| WinPath::parse(p).unwrap()));
        assert!(deletes_in(&raw[..5]).is_empty());
    }
}
