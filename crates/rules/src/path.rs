use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::hash::{Hash, Hasher};

/// Windows compares names one character at a time, ignoring case. Letters whose
/// capital form is longer, such as "ß", stay as they are.
fn fold(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii() {
                return c.to_ascii_uppercase();
            }
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

/// True when `outer` is a whole-segment prefix of `inner`, so that `C:\Foo`
/// never matches `C:\Foo Bar`. Both must already be folded.
fn is_inside(inner: &str, outer: &str) -> bool {
    inner.len() > outer.len() && inner.starts_with(outer) && inner.as_bytes()[outer.len()] == b'\\'
}

macro_rules! compare_by_key {
    ($t:ty) => {
        impl PartialEq for $t {
            fn eq(&self, other: &Self) -> bool {
                self.key == other.key
            }
        }
        impl Eq for $t {}
        impl Hash for $t {
            fn hash<H: Hasher>(&self, h: &mut H) {
                self.key.hash(h)
            }
        }
        impl PartialOrd for $t {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for $t {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                self.key.cmp(&other.key)
            }
        }
    };
}

/// A full path on a local drive. Anything we cannot compare safely, such as a
/// relative path, a network path or `..`, is refused when it is read.
#[derive(Clone, Debug)]
pub struct WinPath {
    text: String,
    key: String,
}
compare_by_key!(WinPath);

impl WinPath {
    pub fn parse(text: &str) -> Option<WinPath> {
        let text = text.strip_prefix(r"\\?\").or_else(|| text.strip_prefix(r"\??\")).unwrap_or(text);
        let text = text.replace('/', r"\");
        let mut parts = text.split('\\');
        let drive = parts.next()?;
        if drive.len() != 2 || !drive.as_bytes()[0].is_ascii_alphabetic() || drive.as_bytes()[1] != b':' {
            return None;
        }
        // "C:" alone means the current folder on that drive, not the drive itself.
        if !text[2..].starts_with('\\') {
            return None;
        }
        let mut tidy = drive.to_ascii_uppercase();
        for part in parts.filter(|p| !p.is_empty()) {
            let odd = |c: char| c < ' ' || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|');
            // Windows drops trailing dots and spaces, so two texts could mean one file.
            if part.ends_with('.') || part.ends_with(' ') || part.contains(odd) {
                return None;
            }
            tidy.push('\\');
            tidy.push_str(part);
        }
        let key = fold(&tidy);
        Some(WinPath { text: tidy, key })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The form used for comparing and sorting.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn is_inside(&self, outer: &WinPath) -> bool {
        is_inside(&self.key, &outer.key)
    }

    pub fn is_same_or_inside(&self, outer: &WinPath) -> bool {
        self == outer || self.is_inside(outer)
    }

    pub fn is_drive(&self) -> bool {
        self.key.len() == 2
    }

    pub fn name(&self) -> &str {
        self.text.rsplit('\\').next().unwrap_or_default()
    }

    pub fn parent(&self) -> Option<WinPath> {
        let at = self.text.rfind('\\')?;
        // Folding keeps the number of characters but not always of bytes.
        let key_at = self.key.rfind('\\')?;
        Some(WinPath { text: self.text[..at].into(), key: self.key[..key_at].into() })
    }

    /// Adds one or more names. Returns nothing if that would leave this folder.
    pub fn join(&self, more: &str) -> Option<WinPath> {
        let path = WinPath::parse(&format!(r"{}\{more}", self.text))?;
        path.is_inside(self).then_some(path)
    }

    /// The first name below `outer`: for `C:\A\B\C` inside `C:\A` that is `C:\A\B`.
    pub fn first_step_inside(&self, outer: &WinPath) -> Option<WinPath> {
        if !self.is_inside(outer) {
            return None;
        }
        let mut path = self.clone();
        loop {
            let parent = path.parent()?;
            if parent == *outer {
                return Some(path);
            }
            path = parent;
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.text.split('\\').skip(1)
    }

    /// Old-style names such as `PROGRA~1` can stand for any folder.
    pub fn may_be_short_name(&self) -> bool {
        self.names().any(|n| {
            n.split_once('~').is_some_and(|(_, rest)| rest.starts_with(|c: char| c.is_ascii_digit()))
        })
    }
}

impl std::fmt::Display for WinPath {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text)?;
        if self.is_drive() { f.write_str("\\") } else { Ok(()) }
    }
}

impl Serialize for WinPath {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for WinPath {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        WinPath::parse(&text).ok_or_else(|| serde::de::Error::custom("not a full local path"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Hive {
    /// HKEY_LOCAL_MACHINE
    Machine,
    /// HKEY_CURRENT_USER
    User,
}

/// These parts of the 32-bit view are links to the usual ones, so both kinds of
/// programs share them. Below `SOFTWARE\WOW6432Node`, as read from Windows 11 and Server 2025.
/// A test in the crate `win` compares this list with the PC it runs on.
const ONE_FOR_BOTH: &[&str] = &[
    "CLIENTS",
    "POLICIES",
    "REGISTEREDAPPLICATIONS",
    r"MICROSOFT\CELLULAR",
    r"MICROSOFT\COM3",
    r"MICROSOFT\CRYPTOGRAPHY\CALAIS\CURRENT",
    r"MICROSOFT\CRYPTOGRAPHY\CALAIS\READERS",
    r"MICROSOFT\CRYPTOGRAPHY\SERVICES",
    r"MICROSOFT\CTF\SYSTEMSHARED",
    r"MICROSOFT\CTF\TIP",
    r"MICROSOFT\DEVICEREG",
    r"MICROSOFT\DFS",
    r"MICROSOFT\DRIVER SIGNING",
    r"MICROSOFT\ENTERPRISECERTIFICATES",
    r"MICROSOFT\EVENTSYSTEM",
    r"MICROSOFT\FINGERKB",
    r"MICROSOFT\FUZZYDS",
    r"MICROSOFT\INPUT",
    r"MICROSOFT\LANGUAGEOVERLAY",
    r"MICROSOFT\MESSAGING",
    r"MICROSOFT\MSMQ",
    r"MICROSOFT\MTF",
    r"MICROSOFT\MTFFUZZYFACTORS",
    r"MICROSOFT\MTFINPUTTYPE",
    r"MICROSOFT\MTFKEYBOARDMAPPINGS",
    r"MICROSOFT\NON-DRIVER SIGNING",
    r"MICROSOFT\NOTEPAD\DEFAULTFONTS",
    r"MICROSOFT\OLE",
    r"MICROSOFT\PHONE",
    r"MICROSOFT\PIM",
    r"MICROSOFT\POOM",
    r"MICROSOFT\RAS",
    r"MICROSOFT\RPC",
    r"MICROSOFT\SECURITYMANAGER",
    r"MICROSOFT\SEMGR",
    r"MICROSOFT\SHELL",
    r"MICROSOFT\SOFTWARE\MICROSOFT\SHARED TOOLS\MSINFO",
    r"MICROSOFT\SYSTEMCERTIFICATES",
    r"MICROSOFT\TERMSERVLICENSING",
    r"MICROSOFT\TRANSACTION SERVER",
    r"MICROSOFT\UNIFIED STORE",
    r"MICROSOFT\USERDATA",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\CONSOLE",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\CONTAINERS",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\FONTDPI",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\FONTLINK",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\FONTMAPPER",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\FONTS",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\FONTSUBSTITUTES",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\GRE_INITIALIZE",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\IMAGE FILE EXECUTION OPTIONS",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\LANGUAGEPACK",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\NETWORKCARDS",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\PERFLIB",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\PORTS",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\PRINT",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\PROFILELIST",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\TIME ZONES",
    r"MICROSOFT\WINDOWS NT\CURRENTVERSION\VIRTUALIZATION\HVSOCKET",
    r"MICROSOFT\WINDOWS SEARCH",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\APP PATHS",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\CONTROL PANEL\THEME",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\CONTROL PANEL\THEMEVOLATILE",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\AUTOPLAYHANDLERS",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\DRIVEICONS",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\KINDMAP",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\GROUP POLICY",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\PARENTAL CONTROLS",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\POLICIES",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\PREVIEWHANDLERS",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\SETUP",
    r"MICROSOFT\WINDOWS\CURRENTVERSION\TELEPHONY\LOCATIONS",
    r"MICROSOFT\XAML",
];

fn is(part: Option<&&str>, name: &str) -> bool {
    part.is_some_and(|p| p.eq_ignore_ascii_case(name))
}

/// Turns the parts of a machine-wide key into those of its real name.
fn use_real_name(parts: &mut Vec<&str>) {
    if !is(parts.first(), "SOFTWARE") {
        return;
    }
    if is(parts.get(1), "WOW6432Node") {
        let rest = &parts[2..];
        let is_shared = |known: &&str| known.split('\\').enumerate().all(|(i, name)| is(rest.get(i), name));
        if is(rest.first(), "Classes") {
            parts.swap(1, 2);
        } else if ONE_FOR_BOTH.iter().any(is_shared) {
            parts.remove(1);
        }
    }
    if is(parts.get(1), "Classes") && is(parts.get(2), "WOW6432Node") && ["AppID", "PROTOCOLS", "TypeLib"].iter().any(|n| is(parts.get(3), n)) {
        parts.remove(2);
    }
}

/// A registry key, always written the way it is really stored. The 32-bit view
/// is spelled out with `WOW6432Node`, so one key never has two names.
#[derive(Clone, Debug)]
pub struct RegPath {
    hive: Hive,
    text: String,
    key: String,
}
compare_by_key!(RegPath);

impl RegPath {
    pub fn new(hive: Hive, path: &str) -> Option<RegPath> {
        let mut parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() || parts.iter().any(|p| p.contains(|c: char| c < ' ')) {
            return None;
        }
        if hive == Hive::Machine {
            use_real_name(&mut parts);
        }
        let text = parts.join("\\");
        let prefix = if hive == Hive::Machine { "HKLM" } else { "HKCU" };
        let key = format!(r"{prefix}\{}", fold(&text));
        Some(RegPath { hive, text, key })
    }

    /// True for a path in the 32-bit view that leads to a key outside of it.
    /// Whoever reads both views would read that key twice.
    pub fn is_second_name(hive: Hive, path: &str) -> bool {
        let has_view = |path: &str| path.split('\\').any(|p| p.eq_ignore_ascii_case("WOW6432Node"));
        has_view(path) && RegPath::new(hive, path).is_some_and(|real| !has_view(&real.text))
    }

    /// Turns a path as a 32-bit program sees it into the real one.
    pub fn from_32_bit(hive: Hive, path: &str) -> Option<RegPath> {
        let plain = RegPath::new(hive, path)?;
        let names: Vec<&str> = plain.text.split('\\').collect();
        if names.iter().any(|n| n.eq_ignore_ascii_case("WOW6432Node")) {
            return Some(plain);
        }
        let is = |i: usize, name: &str| is(names.get(i), name);
        let split = if is(0, "Software") && is(1, "Classes") {
            // Only these parts of Classes exist twice.
            let twice = ["CLSID", "Interface", "DirectShow", "Media Type", "MediaFoundation"];
            twice.iter().any(|n| is(2, n)).then_some(2)
        } else if is(0, "Software") && hive == Hive::Machine && names.len() > 1 {
            Some(1)
        } else {
            None
        };
        let Some(at) = split else { return Some(plain) };
        let mut real = names[..at].to_vec();
        real.push("WOW6432Node");
        real.extend(&names[at..]);
        RegPath::new(hive, &real.join("\\"))
    }

    pub fn hive(&self) -> Hive {
        self.hive
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn name(&self) -> &str {
        self.text.rsplit('\\').next().unwrap_or_default()
    }

    pub fn is_inside(&self, outer: &RegPath) -> bool {
        is_inside(&self.key, &outer.key)
    }

    pub fn is_same_or_inside(&self, outer: &RegPath) -> bool {
        self == outer || self.is_inside(outer)
    }

    pub fn parent(&self) -> Option<RegPath> {
        RegPath::new(self.hive, &self.text[..self.text.rfind('\\')?])
    }

    /// Nothing if that is only a second name for a key elsewhere.
    pub fn join(&self, more: &str) -> Option<RegPath> {
        RegPath::new(self.hive, &format!(r"{}\{more}", self.text)).filter(|p| p.is_inside(self))
    }

    /// The names below the hive, without `WOW6432Node`, in folded form.
    pub(crate) fn plain_names(&self) -> Vec<&str> {
        self.key.split('\\').skip(1).filter(|n| *n != "WOW6432NODE").collect()
    }
}

impl std::fmt::Display for RegPath {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let hive = if self.hive == Hive::Machine { "HKLM" } else { "HKCU" };
        write!(f, r"{hive}\{}", self.text)
    }
}

impl Serialize for RegPath {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for RegPath {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        let bad = || serde::de::Error::custom("not a registry key");
        let (hive, rest) = text.split_once('\\').ok_or_else(bad)?;
        let hive = match hive {
            "HKLM" => Hive::Machine,
            "HKCU" => Hive::User,
            _ => return Err(bad()),
        };
        RegPath::new(hive, rest).ok_or_else(bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> WinPath {
        WinPath::parse(s).unwrap()
    }

    #[test]
    fn compares_whole_names_only() {
        assert!(p(r"C:\Foo\a.txt").is_inside(&p(r"c:\foo\")));
        assert!(!p(r"C:\Foo Bar").is_inside(&p(r"C:\Foo")));
        assert!(!p(r"C:\Foo").is_inside(&p(r"C:\Foo")));
        assert!(p(r"C:\Foo").is_inside(&p(r"C:\")));
    }

    #[test]
    fn one_folder_has_one_form() {
        for same in [r"C:\Foo", r"c:/FOO/", r"\\?\C:\Foo", r"\??\C:\foo", r"C:\\Foo\\"] {
            assert_eq!(p(same), p(r"C:\Foo"), "{same}");
        }
        assert_eq!(p(r"C:\ÉTÉ"), p(r"c:\été"));
        assert_eq!(p(r"C:\straße\x").parent().unwrap(), p(r"C:\Straße"));
    }

    #[test]
    fn refuses_what_it_cannot_compare() {
        for bad in [
            "", "C:", "C:foo", r"\Foo", r"\\server\share\x", r"Foo\Bar", r"C:\a\..\b", r"C:\a\.\b", r"C:\a. \b",
            r"C:\a:stream", r"C:\*", "C:\\a\0b", r"\\?\Volume{1}\x", r"\\.\C:\x", "%APPDATA%\\x",
        ] {
            assert_eq!(WinPath::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn join_cannot_leave_the_folder() {
        let base = p(r"C:\Data");
        assert_eq!(base.join("App").unwrap(), p(r"C:\Data\App"));
        for bad in ["", ".", "..", r"..\Other", r"a\..\..\b", "D:"] {
            assert_eq!(base.join(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn finds_the_first_step() {
        let inner = p(r"C:\A\B\C\D");
        assert_eq!(inner.first_step_inside(&p(r"C:\A")).unwrap(), p(r"C:\A\B"));
        assert_eq!(p(r"C:\A").first_step_inside(&p(r"C:\A")), None);
    }

    #[test]
    fn the_32_bit_view_has_one_real_name() {
        let at = |h, s| RegPath::from_32_bit(h, s).unwrap().to_string();
        assert_eq!(at(Hive::Machine, r"Software\Foo"), r"HKLM\Software\WOW6432Node\Foo");
        assert_eq!(at(Hive::User, r"Software\Foo"), r"HKCU\Software\Foo");
        assert_eq!(at(Hive::Machine, r"Software\Classes\.txt"), r"HKLM\Software\Classes\.txt");
        assert_eq!(at(Hive::Machine, r"Software\Classes\CLSID\{1}"), r"HKLM\Software\Classes\WOW6432Node\CLSID\{1}");
        assert_eq!(at(Hive::Machine, r"Software\WOW6432Node\Foo"), r"HKLM\Software\WOW6432Node\Foo");
        assert_eq!(at(Hive::Machine, r"SYSTEM\X"), r"HKLM\SYSTEM\X");
        // Both kinds of programs share this one.
        assert_eq!(at(Hive::Machine, r"Software\Clients\Foo"), r"HKLM\Software\Clients\Foo");
    }

    #[test]
    fn a_link_is_only_a_second_name() {
        let at = |h, s: &str| RegPath::new(h, s).unwrap().to_string();
        let now = r"Microsoft\Windows\CurrentVersion";
        assert_eq!(at(Hive::Machine, &format!(r"Software\WOW6432Node\{now}\App Paths\foo.exe")), format!(r"HKLM\Software\{now}\App Paths\foo.exe"));
        assert_eq!(at(Hive::Machine, &format!(r"Software\WOW6432Node\{now}\Run")), format!(r"HKLM\Software\WOW6432Node\{now}\Run"));
        // Only whole names count.
        assert_eq!(at(Hive::Machine, r"Software\WOW6432Node\Clients2"), r"HKLM\Software\WOW6432Node\Clients2");
        assert_eq!(at(Hive::Machine, r"SOFTWARE\wow6432node\Classes\CLSID\{1}"), r"HKLM\SOFTWARE\Classes\wow6432node\CLSID\{1}");
        assert_eq!(at(Hive::Machine, r"SOFTWARE\WOW6432Node\Classes\TypeLib\{1}"), r"HKLM\SOFTWARE\Classes\TypeLib\{1}");
        assert_eq!(at(Hive::User, r"Software\WOW6432Node\Clients"), r"HKCU\Software\WOW6432Node\Clients");
        let view = RegPath::new(Hive::Machine, r"Software\WOW6432Node").unwrap();
        assert!(view.join("Clients").is_none() && view.join("Foo").is_some(), "it is listed under its real name");
        let is_second = |path: &str| RegPath::is_second_name(Hive::Machine, path);
        assert!(is_second(r"SOFTWARE\WOW6432Node\Clients\Mail") && is_second(r"SOFTWARE\Classes\WOW6432Node\TypeLib"));
        assert!(!is_second(r"SOFTWARE\Clients\Mail") && !is_second(r"SOFTWARE\WOW6432Node\Foo") && !is_second(r"SOFTWARE\WOW6432Node\Classes\CLSID"));
    }

    #[test]
    fn hives_are_different_places() {
        assert_ne!(RegPath::new(Hive::Machine, "Software\\A"), RegPath::new(Hive::User, "Software\\A"));
    }
}
