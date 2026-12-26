//! What Steam and Epic note about the games they installed.
use rules::WinPath;
use std::path::Path;
use win::Folders;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    pub bytes: Option<u64>,
    /// Seconds since 1970.
    pub played: Option<u64>,
    pub updated: Option<u64>,
}

/// The number in `Steam App 123`.
pub fn steam_number(key: &str, uninstall: &str) -> Option<u64> {
    let after = |text: &str, start: &str| text.to_lowercase().split(start).nth(1).map(|t| t.chars().take_while(char::is_ascii_digit).collect::<String>());
    let from_key = key.to_lowercase().strip_prefix("steam app ").map(String::from);
    from_key.or_else(|| after(uninstall, "steam://uninstall/"))?.parse().ok()
}

/// A line like `"name"  "text"`.
fn line_of<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let mut parts = line.split('"');
        parts.next()?;
        if !parts.next()?.eq_ignore_ascii_case(name) {
            return None;
        }
        parts.nth(1)
    })
}

fn steam_note(text: &str) -> Game {
    let number = |name: &str| line_of(text, name)?.parse::<u64>().ok().filter(|n| *n > 0);
    Game { bytes: number("SizeOnDisk"), played: number("LastPlayed"), updated: number("LastUpdated") }
}

/// `folder` is the game's own, inside `steamapps\common`.
pub fn steam_game(folder: &WinPath, number: u64) -> Option<Game> {
    let library = folder.parent()?.parent()?;
    let note = Path::new(library.as_str()).join(format!("appmanifest_{number}.acf"));
    Some(steam_note(&std::fs::read_to_string(note).ok()?))
}

/// The folders of all games from Epic, and how large each one is.
pub fn epic_games(folders: &Folders) -> Vec<(WinPath, u64)> {
    let Some(data) = &folders.program_data else { return vec![] };
    let notes = Path::new(data.as_str()).join(r"Epic\EpicGamesLauncher\Data\Manifests");
    let read = |entry: std::fs::DirEntry| {
        let path = entry.path();
        if !path.extension()?.eq_ignore_ascii_case("item") {
            return None;
        }
        epic_note(&std::fs::read_to_string(path).ok()?)
    };
    std::fs::read_dir(notes).into_iter().flatten().flatten().filter_map(read).collect()
}

fn epic_note(text: &str) -> Option<(WinPath, u64)> {
    let note: serde_json::Value = serde_json::from_str(text).ok()?;
    let folder = WinPath::parse(&note.get("InstallLocation")?.as_str()?.replace('/', "\\"))?;
    Some((folder, note.get("InstallSize").and_then(|s| s.as_u64()).unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steams_notes() {
        let text = "\"AppState\"\n{\n\t\"appid\"\t\t\"42\"\n\t\"name\"\t\t\"A \\\"B\\\"\"\n\t\"LastUpdated\"\t\t\"1700000000\"\n\t\"LastPlayed\"\t\t\"0\"\n\t\"SizeOnDisk\"\t\t\"1234\"\n}";
        assert_eq!(steam_note(text), Game { bytes: Some(1234), played: None, updated: Some(1_700_000_000) });
        assert_eq!(steam_note(""), Game::default());
        assert_eq!(steam_number("Steam App 42", ""), Some(42));
        assert_eq!(steam_number("x", r#""C:\Steam\steam.exe" steam://uninstall/42"#), Some(42));
        assert_eq!(steam_number("Steam", r"C:\Steam\uninstall.exe"), None);
    }

    #[test]
    fn epics_notes() {
        let (folder, size) = epic_note(r#"{"InstallLocation":"C:/Games/Foo","InstallSize":9}"#).unwrap();
        assert_eq!((folder.as_str(), size), (r"C:\Games\Foo", 9));
        assert_eq!(epic_note("{}"), None);
    }
}
