//! What OCD itself keeps between two starts: settings, history, sizes, logos.
//! All of it is in OCD's own folder of this user.
use crate::list::Again;
use crate::when::Day;
use rules::Item;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Saved<T> {
    format: u32,
    content: T,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Windows,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Notice uninstalls, which also means to start with Windows.
    pub notices: bool,
    pub asks_in_window: bool,
    pub looks_for_updates: bool,
    pub keeps_settings: bool,
    /// Removed items do not go to the leftover trash: they are gone at once.
    pub deletes: bool,
    /// How long removed items are kept.
    pub days: u32,
    /// Nothing means no limit.
    pub gigabytes: Option<u32>,
    pub theme: Theme,
    /// The first page was answered.
    pub is_begun: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { notices: true, asks_in_window: true, looks_for_updates: false, keeps_settings: false, deletes: false, days: 30, gigabytes: Some(5), theme: Theme::Windows, is_begun: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fate {
    /// Can be undone until its time is over.
    Kept,
    BroughtBack(Day),
    Deleted(Day),
}

/// One removal in the history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Past {
    /// Seconds since 1970, and the number to undo it with.
    pub number: u64,
    pub app: String,
    pub app_id: String,
    pub items: usize,
    pub bytes: u64,
    pub stayed: usize,
    pub fate: Fate,
    pub again: Option<Again>,
    /// A part of it is kept where only administrators get in.
    pub needs_admin: bool,
    /// The app is still there, and only its settings were moved away.
    #[serde(default)]
    pub is_reset: bool,
    /// The settings that were there before a backup was restored.
    #[serde(default)]
    pub is_restore: bool,
}

impl Past {
    pub fn until(&self, days: u32) -> Day {
        Day(Day::of(self.number).0 + days as i32)
    }
}

/// The size of an app or of its data, as long as it is the same version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    pub version: String,
    pub changed: u64,
    pub bytes: u64,
    /// When it was counted, in seconds since 1970.
    #[serde(default)]
    pub at: u64,
}

impl Measured {
    /// Apps grow without an update too, such as a game with new mods.
    pub fn is_old(&self, now: u64) -> bool {
        now.checked_sub(self.at).is_none_or(|age| age > 3 * 86_400)
    }
}

/// Where the large window was. All of it in points, not in real pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub is_maximized: bool,
}

/// Leftovers of one app that are removed after the next restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Later {
    pub review: PathBuf,
    pub app_id: String,
    pub items: Vec<Item>,
}

/// OCD's folder of this user.
#[derive(Clone, Debug)]
pub struct Shelf {
    folder: PathBuf,
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Written beside it and then renamed, so that a power cut leaves the old one.
    let new = path.with_extension("new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(new, path)
}

impl Shelf {
    pub fn at(folder: PathBuf) -> Shelf {
        Shelf { folder }
    }

    pub fn usual() -> Option<Shelf> {
        catcher::Store::usual_folder().map(Shelf::at)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub(crate) fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let saved: Saved<T> = serde_json::from_slice(&std::fs::read(self.folder.join(name)).ok()?).ok()?;
        (saved.format == FORMAT).then_some(saved.content)
    }

    pub(crate) fn save<T: Serialize>(&self, name: &str, content: T) -> io::Result<()> {
        write(&self.folder.join(name), &serde_json::to_vec(&Saved { format: FORMAT, content })?)
    }

    pub fn settings(&self) -> Settings {
        self.read("settings.json").unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        self.save("settings.json", settings)
    }

    /// Newest first.
    pub fn history(&self) -> Vec<Past> {
        let mut all: Vec<Past> = self.read("history.json").unwrap_or_default();
        all.sort_by_key(|p| std::cmp::Reverse(p.number));
        all
    }

    /// Changes the history as it is on the disk now. Another window may have
    /// written to it in the meantime.
    pub fn change_history(&self, change: impl FnOnce(&mut Vec<Past>)) -> io::Result<Vec<Past>> {
        let mut all = self.history();
        change(&mut all);
        all.sort_by_key(|p| std::cmp::Reverse(p.number));
        self.save("history.json", &all)?;
        Ok(all)
    }

    pub fn save_later(&self, later: &[Later]) -> io::Result<()> {
        self.save("restart.json", later)
    }

    /// Takes the list away, so that it is tried only once.
    pub fn take_later(&self) -> Vec<Later> {
        let later = self.read("restart.json").unwrap_or_default();
        _ = std::fs::remove_file(self.folder.join("restart.json"));
        later
    }

    pub fn place(&self) -> Option<Place> {
        self.read("window.json")
    }

    pub fn save_place(&self, place: Place) {
        _ = self.save("window.json", place);
    }

    pub fn measured(&self, file: &str) -> HashMap<String, Measured> {
        self.read(file).unwrap_or_default()
    }

    /// Only what makes the next start faster, so a failure does not matter.
    pub fn save_measured(&self, file: &str, sizes: &HashMap<String, Measured>) {
        _ = self.save(file, sizes);
    }

    /// Where apps came from, by their id. Winget forgets them together with the app,
    /// but the user may want them back.
    pub fn sources(&self) -> HashMap<String, Again> {
        self.read("sources.json").unwrap_or_default()
    }

    /// Adds what is known now.
    pub fn note_sources(&self, new: impl Iterator<Item = (String, Again)>) -> HashMap<String, Again> {
        let old = self.sources();
        let mut all = old.clone();
        all.extend(new);
        if all != old {
            _ = self.save("sources.json", &all);
        }
        all
    }

    /// Where the logo of this app is kept, for when the app is gone.
    pub fn logo_file(&self, id: &str) -> PathBuf {
        let hash = id.to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        self.folder.join("logos").join(format!("{hash:016x}"))
    }
}

/// Which removals must go for good now: those whose time is over, and the oldest
/// when all together take too much space.
pub fn too_old(history: &[Past], settings: &Settings, today: Day) -> Vec<u64> {
    let mut kept: Vec<&Past> = history.iter().filter(|p| p.fate == Fate::Kept).collect();
    kept.sort_by_key(|p| std::cmp::Reverse(p.number));
    let most = settings.gigabytes.map_or(u64::MAX, |gb| u64::from(gb) << 30);
    let mut sum = 0u64;
    let mut out = Vec::new();
    for (i, past) in kept.iter().enumerate() {
        sum = sum.saturating_add(past.bytes);
        // What was just removed can be undone in any case.
        if past.until(settings.days) < today || (sum > most && i > 0) {
            out.push(past.number);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(number: u64, bytes: u64) -> Past {
        Past { number, app: "Foo".into(), app_id: "foo".into(), items: 1, bytes, stayed: 0, fate: Fate::Kept, again: None, needs_admin: false, is_reset: false, is_restore: false }
    }

    #[test]
    fn old_things_go_and_the_newest_stays() {
        let day = 86_400;
        let now = 1_798_000_000;
        let today = Day::of(now);
        let settings = Settings::default();
        let gb = 1 << 30;
        assert!(too_old(&[past(now, 9 * gb)], &settings, today).is_empty(), "the newest one stays even when it is too big");
        assert_eq!(too_old(&[past(now, gb), past(now - 5 * day, 3 * gb), past(now - 9 * day, 2 * gb)], &settings, today), [now - 9 * day]);
        assert_eq!(too_old(&[past(now - 29 * day, 1), past(now - 31 * day, 1)], &settings, today), [now - 31 * day]);
        let mut back = past(now - 90 * day, 1);
        back.fate = Fate::BroughtBack(today);
        assert!(too_old(&[back], &settings, today).is_empty());
        let endless = Settings { gigabytes: None, ..settings };
        assert!(too_old(&[past(now, 9 * gb), past(now - 1, 900 * gb)], &endless, today).is_empty());
    }

    #[test]
    fn everything_comes_back_from_the_disk() {
        let shelf = Shelf::at(std::env::temp_dir().join(format!("ocd-shelf-{}", std::process::id())));
        assert_eq!(shelf.settings(), Settings::default());
        let changed = Settings { days: 7, theme: Theme::Dark, is_begun: true, ..Settings::default() };
        shelf.save_settings(&changed).unwrap();
        assert_eq!(shelf.settings(), changed);
        shelf.change_history(|all| all.push(past(1, 2))).unwrap();
        let all = shelf.change_history(|all| all.push(past(3, 4))).unwrap();
        assert_eq!(all.iter().map(|p| p.number).collect::<Vec<_>>(), [3, 1]);
        assert_eq!(shelf.history(), all);
        std::fs::write(shelf.folder().join("settings.json"), r#"{"format":1,"content":{"days":90}}"#).unwrap();
        assert_eq!(shelf.settings(), Settings { days: 90, ..Settings::default() }, "what an older version did not know has its first value");
        std::fs::write(shelf.folder().join("settings.json"), "broken").unwrap();
        assert_eq!(shelf.settings(), Settings::default());
        std::fs::remove_dir_all(shelf.folder()).unwrap();
    }
}
