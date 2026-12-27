//! Where apps keep things, by names that mean the same on every PC. On another one the
//! user has another name, and Documents can be on another drive.
use rules::WinPath;
use serde::{Deserialize, Serialize};
use win::Folders;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Place {
    Roaming,
    Local,
    LocalLow,
    /// The user's own folder.
    Home,
    ProgramData,
    Programs,
    Programs32,
    StartMenu,
    /// The Start menu of all users.
    SharedStartMenu,
    Desktop,
    SharedDesktop,
    Documents,
    Pictures,
    Music,
    Videos,
    Downloads,
    SavedGames,
}

impl Place {
    /// Its folder in the file.
    pub fn name(self) -> String {
        format!("{self:?}")
    }

    /// A place where people keep what they made.
    pub fn is_of_people(self) -> bool {
        matches!(self, Place::Desktop | Place::Documents | Place::Pictures | Place::Music | Place::Videos | Place::Downloads | Place::SavedGames)
    }

    pub fn is_for_links(self) -> bool {
        matches!(self, Place::StartMenu | Place::SharedStartMenu | Place::Desktop | Place::SharedDesktop)
    }
}

/// All places of one PC.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Spots(pub Vec<(Place, WinPath)>);

impl Spots {
    pub fn find(folders: &Folders) -> Spots {
        let known = [
            (Place::Roaming, folders.roaming.clone()),
            (Place::Local, folders.local.clone()),
            (Place::LocalLow, folders.local_low.clone()),
            (Place::Home, folders.home.clone()),
            (Place::ProgramData, folders.program_data.clone()),
            (Place::Programs, folders.program_files.clone()),
            (Place::Programs32, folders.program_files_32.clone()),
            (Place::StartMenu, folders.by_number(0x0B, false)),
            (Place::SharedStartMenu, folders.by_number(0x16, false)),
            (Place::Desktop, folders.by_number(0x10, false)),
            (Place::SharedDesktop, folders.by_number(0x19, false)),
            (Place::Documents, folders.by_number(0x05, false)),
            (Place::Pictures, folders.by_number(0x27, false)),
            (Place::Music, folders.by_number(0x0D, false)),
            (Place::Videos, folders.by_number(0x0E, false)),
            (Place::Downloads, win::folders::downloads()),
            (Place::SavedGames, win::folders::saved_games()),
        ];
        Spots(known.into_iter().filter_map(|(place, path)| Some((place, path?))).collect())
    }

    pub fn of(&self, place: Place) -> Option<&WinPath> {
        self.0.iter().find(|(p, _)| *p == place).map(|(_, path)| path)
    }

    /// The innermost place that this is in, and the rest of the path.
    pub fn split(&self, path: &WinPath) -> Option<(Place, String)> {
        let (place, around) = self.0.iter().filter(|(_, p)| path.is_inside(p)).max_by_key(|(_, p)| p.as_str().len())?;
        Some((*place, path.as_str().get(around.as_str().len() + 1..)?.to_string()))
    }

    /// The same on this PC. Nothing for a name that Windows gives another meaning, or
    /// that would lead out of the place.
    pub fn join(&self, place: Place, more: &str) -> Option<WinPath> {
        let is_plain = !more.is_empty() && more.split(['\\', '/']).all(|name| !name.is_empty() && !is_device(name));
        self.of(place)?.join(more).filter(|_| is_plain)
    }
}

/// Such as `CON` and `nul.txt`, which are no files.
fn is_device(name: &str) -> bool {
    let bare = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |start: &str| bare.strip_prefix(start).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&bare.as_str()) || numbered("COM") || numbered("LPT")
}

/// Paths of the old PC that are different on this one, longest first.
#[derive(Clone, Debug, Default)]
pub struct Moves(Vec<(String, String)>);

/// Larger ones are no settings that somebody wrote by hand or in one go.
const LONGEST_TEXT: usize = 4 << 20;
const TEXTS: &[&str] = &["cfg", "conf", "config", "ini", "json", "properties", "toml", "xml", "yaml", "yml"];

impl Moves {
    pub fn between(old: &Spots, new: &Spots) -> Moves {
        let pairs = old.0.iter().filter_map(|(place, from)| Some((from.as_str().to_string(), new.of(*place)?.as_str().to_string())));
        let mut all: Vec<(String, String)> = pairs.filter(|(from, to)| !from.eq_ignore_ascii_case(to)).collect();
        all.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
        all.dedup();
        Moves(all)
    }

    /// The text with the paths of this PC, or nothing when there is none to change.
    /// `slash` is how the text writes the sign between two names.
    fn change(&self, text: &str, slash: &str) -> Option<String> {
        let all: Vec<(String, String)> = self.0.iter().map(|(from, to)| (from.replace('\\', slash), to.replace('\\', slash))).collect();
        let (mut out, mut rest, mut is_changed) = (String::new(), text, false);
        // Every place of the text is changed once at most. The new path of one may look
        // like the old path of another.
        while let Some(at) = rest.find(":") {
            // Every path begins with a letter and this sign.
            let Some(start) = at.checked_sub(1).filter(|s| rest.is_char_boundary(*s)) else {
                out.push_str(&rest[..=at]);
                rest = &rest[at + 1..];
                continue;
            };
            let found = all.iter().find(|(from, _)| {
                let is_here = rest.as_bytes().get(start..start + from.len()).is_some_and(|w| w.eq_ignore_ascii_case(from.as_bytes()));
                // `C:\Users\Ana` is not a part of `C:\Users\Anabel`.
                is_here && rest.get(start + from.len()..).is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric() || "._-".contains(c)))
            });
            let end = match found {
                Some((from, to)) => {
                    out.push_str(&rest[..start]);
                    out.push_str(to);
                    is_changed = true;
                    start + from.len()
                }
                None => {
                    out.push_str(&rest[..=at]);
                    at + 1
                }
            };
            rest = &rest[end..];
        }
        out.push_str(rest);
        is_changed.then_some(out)
    }

    pub fn in_registry(&self, text: &str) -> Option<String> {
        self.change(text, "\\")
    }

    /// The same for a file with settings, which may be written in any of three ways.
    pub fn in_file(&self, name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        let end = name.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase())?;
        if self.0.is_empty() || bytes.len() > LONGEST_TEXT || !TEXTS.contains(&end.as_str()) {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        let mut out: Option<String> = None;
        // In JSON the sign is written twice. That way goes first, because the simple one
        // would find only its half.
        for slash in ["\\\\", "\\", "/"] {
            out = self.change(out.as_deref().unwrap_or(text), slash).or(out);
        }
        out.map(String::into_bytes)
    }

    pub fn could_change(&self, name: &str, len: u64) -> bool {
        !self.0.is_empty() && len <= LONGEST_TEXT as u64 && name.rsplit_once('.').is_some_and(|(_, end)| TEXTS.contains(&end.to_ascii_lowercase().as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spots(home: &str, documents: &str) -> Spots {
        let at = |text: &str| WinPath::parse(text).unwrap();
        Spots(vec![(Place::Home, at(home)), (Place::Roaming, at(&format!(r"{home}\AppData\Roaming"))), (Place::Documents, at(documents))])
    }

    #[test]
    fn a_place_is_the_same_on_another_pc() {
        let (old, new) = (spots(r"C:\Users\Ana", r"C:\Users\Ana\Documents"), spots(r"C:\Users\Ben", r"D:\Papers"));
        let (place, rest) = old.split(&WinPath::parse(r"C:\Users\Ana\appdata\roaming\Lamp\light.ini").unwrap()).unwrap();
        assert_eq!((place, rest.as_str()), (Place::Roaming, r"Lamp\light.ini"));
        assert_eq!(new.join(place, &rest).unwrap().as_str(), r"C:\Users\Ben\AppData\Roaming\Lamp\light.ini");
        assert!(old.split(&WinPath::parse(r"C:\Users\Ana").unwrap()).is_none());
        for bad in ["", r"..\x", r"a\..\..\b", r"a\\b", "a:b", "nul", r"a\COM1.txt", r"a\con .x", "a. ", r"\a", "C:/x"] {
            assert_eq!(new.join(Place::Roaming, bad), None, "{bad}");
        }
        assert!(new.join(Place::Roaming, "console/com10").is_some());
    }

    #[test]
    fn paths_in_settings_follow_the_user() {
        let moves = Moves::between(&spots(r"C:\Users\Ana", r"C:\Users\Ana\Documents"), &spots(r"C:\Users\Ben", r"D:\Papers"));
        assert_eq!(moves.in_registry(r#""C:\users\ana\x.exe" "%1""#).as_deref(), Some(r#""C:\Users\Ben\x.exe" "%1""#));
        assert_eq!(moves.in_registry(r"C:\Users\Anabel\x;C:\Users\Ana").as_deref(), Some(r"C:\Users\Anabel\x;C:\Users\Ben"));
        assert_eq!(moves.in_registry(r"C:\Users\Anabel"), None);
        let longer = Moves::between(&spots(r"C:\Users\Ana", r"C:\Users\Ana\Documents"), &spots(r"C:\Users\Ana B", r"C:\Users\Ana B\Documents"));
        assert_eq!(longer.in_registry(r"é:C:\Users\Ana\Documents\x").as_deref(), Some(r"é:C:\Users\Ana B\Documents\x"), "only once");
        let file = |text: &str| moves.in_file("a.json", text.as_bytes()).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(file(r#"{"last":"C:\\Users\\Ana\\Documents\\ä.txt","web":"file:///c:/Users/Ana/b"}"#).as_deref(), Some(r#"{"last":"D:\\Papers\\ä.txt","web":"file:///C:/Users/Ben/b"}"#));
        assert_eq!(file("nothing"), None);
        assert_eq!(moves.in_file("a.exe", br"C:\Users\Ana"), None);
        assert_eq!(moves.in_file("a.ini", &[0xFF, 0xFE, b'C', 0]), None);
        let same = spots(r"C:\Users\Ana", r"C:\Users\Ana\Documents");
        assert!(!Moves::between(&same, &same).could_change("a.json", 5));
    }
}
