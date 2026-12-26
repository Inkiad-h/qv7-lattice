//! When an app was last opened. Windows notes this for its Start menu, and only
//! for what was opened by hand, so it stays an estimate.
use rules::{Hive, WinPath};
use win::{Data, Folders, Key};

const NOTES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";

/// What was opened, and when, in seconds since 1970.
#[derive(Clone, Debug, Default)]
pub struct Used {
    files: Vec<(WinPath, u64)>,
    /// Apps by their identity, in small letters.
    ids: Vec<(String, u64)>,
}

/// Windows writes these names with the letters moved by 13 places.
fn turned(name: &str) -> String {
    let turn = |c: char, first: u8| ((c as u8 - first + 13) % 26 + first) as char;
    name.chars().map(|c| if c.is_ascii_uppercase() { turn(c, b'A') } else if c.is_ascii_lowercase() { turn(c, b'a') } else { c }).collect()
}

/// Tenths of microseconds since 1601, as seconds since 1970.
pub fn seconds(ticks: u64) -> Option<u64> {
    (ticks / 10_000_000).checked_sub(11_644_473_600)
}

fn time_in(data: &[u8]) -> Option<u64> {
    seconds(u64::from_le_bytes(data.get(60..68)?.try_into().ok()?))
}

/// The folder that Windows writes as a number in braces.
fn known_folder(number: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    let id = windows::core::GUID::try_from(number).ok()?;
    // SAFETY: the text is copied before its memory is given back.
    unsafe {
        let raw = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let text = raw.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(raw.0 as _));
        text
    }
}

fn full(name: &str) -> Option<WinPath> {
    if let Some((number, rest)) = name.strip_prefix('{').and_then(|n| n.split_once(r"}\")) {
        return WinPath::parse(&format!(r"{}\{rest}", known_folder(number)?));
    }
    WinPath::parse(name)
}

/// Opening its uninstaller does not mean that somebody uses the app.
fn is_uninstaller(file: &WinPath) -> bool {
    let name = file.name().to_lowercase();
    ["unins", "setup", "install"].iter().any(|w| name.contains(w))
}

impl Used {
    pub fn read(folders: &Folders) -> Used {
        let mut used = Used::default();
        let Ok(root) = Key::open_at(Hive::User, NOTES) else { return used };
        for list in root.names() {
            let Ok(notes) = root.sub(&format!(r"{list}\Count")) else { continue };
            for (name, data) in notes.values() {
                let Data::Other(data) = data else { continue };
                let Some(time) = time_in(&data).filter(|t| *t > 0) else { continue };
                let name = turned(&name);
                match full(&name) {
                    Some(file) => used.files.push((file, time)),
                    None => used.ids.push((name.to_lowercase(), time)),
                }
            }
        }
        // Many apps carry an identity of their own. Their shortcuts tell whose it is.
        for (id, file) in win::links(folders) {
            let id = id.to_lowercase();
            let times: Vec<u64> = used.ids.iter().filter(|(other, _)| *other == id).map(|(_, time)| *time).collect();
            used.files.extend(times.into_iter().map(|time| (file.clone(), time)));
        }
        // What runs is in use.
        let now = crate::when::now();
        let running = win::processes::list().into_iter().filter_map(|p| win::processes::file_of(p.id));
        used.files.extend(running.map(|file| (file, now)));
        used
    }

    /// The last time that something in these folders was opened.
    pub fn in_folders(&self, folders: &[WinPath]) -> Option<u64> {
        let is_in = |file: &WinPath| folders.iter().any(|f| file.is_inside(f)) && !is_uninstaller(file);
        self.files.iter().filter(|(file, _)| is_in(file)).map(|(_, time)| *time).max()
    }

    pub fn of_family(&self, family: &str) -> Option<u64> {
        let start = format!("{}!", family.to_lowercase());
        self.ids.iter().filter(|(id, _)| id.starts_with(&start)).map(|(_, time)| *time).max()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_notes() {
        assert_eq!(turned(r"P:\Cebtenz Svyrf\Sbb\sbb.rkr"), r"C:\Program Files\Foo\foo.exe");
        let mut data = vec![0u8; 72];
        assert_eq!(time_in(&data), None, "it was never opened");
        data[60..68].copy_from_slice(&((1_700_000_000u64 + 11_644_473_600) * 10_000_000).to_le_bytes());
        assert_eq!(time_in(&data), Some(1_700_000_000));
        assert_eq!(time_in(&data[..20]), None);
        let programs = full(r"{6D809377-6AF0-444B-8957-A3773F02200E}\Foo\foo.exe").unwrap();
        assert!(programs.as_str().ends_with(r"\Foo\foo.exe") && programs.as_str().contains(":\\"), "{programs}");
        assert_eq!(full("Acme.App_abc!App"), None);
    }

    #[test]
    fn only_the_app_itself_counts() {
        let file = |p: &str| WinPath::parse(p).unwrap();
        let used = Used { files: vec![(file(r"C:\Foo\foo.exe"), 5), (file(r"C:\Foo\unins000.exe"), 9), (file(r"C:\Foobar\a.exe"), 7)], ids: vec![("acme.app_x!main".into(), 3)] };
        assert_eq!(used.in_folders(&[file(r"C:\Foo")]), Some(5));
        assert_eq!(used.in_folders(&[]), None);
        assert_eq!(used.of_family("Acme.App_x"), Some(3));
        assert_eq!(used.of_family("Acme.App_xy"), None);
    }
}
