//! Apps with their settings in one file, for a new Windows or another PC.
//!
//! It is a normal zip file, so that people get at their files without OCD too. In it is
//! one folder for each app, and in that one folder for each place where the app keeps
//! something. What is written down about it is in `OCD backup.json`.
//!
//! Whoever restores a file may have it from somebody else. So nothing in it is believed:
//! see `bring`.
mod bring;
mod links;
mod make;
mod planned;
mod spots;
#[cfg(test)]
mod tests;

pub use bring::{Brought, Ended, Restoring, Wish};
pub use make::{Choices, Made, Making, Missed, Way};
pub use planned::{Planned, tidy, usual_folder};

pub(crate) use bring::{All, bring};

use crate::list::{Again, List, Listed};
use crate::picture::Picture;
use crate::when::Day;
use links::Shortcut;
use planned::same_name;
use remove::Problem;
use remove::registry::{Tree, Value};
use rules::RegPath;
use serde::{Deserialize, Serialize};
use spots::{Place, Spots};
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

/// What the file is called at the end.
pub const END: &str = "ocdbackup";
const FORMAT: &str = "OCD backup";
const VERSION: u32 = 1;
const ABOUT: &str = "OCD backup.json";
const ENTRIES: &str = "entries.json";
const LOGO: &str = "logo";
/// What is written down about a thousand apps has a tenth of this.
const LONGEST: u64 = 64 << 20;
const MOST: usize = 5000;
const LARGEST_LOGO: u64 = 5 << 20;

/// What somebody reads when it does not work.
pub const NOT_A_BACKUP: &str = "This file is not a backup of OCD, or it is damaged.";

/// What a part of a backup is for. Each can be brought back without the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Part {
    /// The app itself, with its shortcuts and entries.
    Program,
    /// Settings, sign-ins and other data.
    Data,
    /// What the user made with it, such as pictures and saved games.
    Own,
}

/// A folder or file in the backup, and where it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Piece {
    part: Part,
    place: Place,
    path: String,
    is_folder: bool,
    /// Windows made this folder and says who may use it, so only what is in it moves.
    #[serde(default)]
    stays: bool,
}

/// One app in a backup.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    #[serde(flatten)]
    pub app: Planned,
    pub version: String,
    /// Its folder in the file.
    folder: String,
    pieces: Vec<Piece>,
    /// How much there is of each part.
    pub program: u64,
    pub data: u64,
    pub own: u64,
    /// The app itself is in the file.
    pub has_program: bool,
    pub has_data: bool,
    pub has_own: bool,
}

/// What an app has in the registry and in the Start menu.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Entries {
    keys: Vec<(Part, RegPath, Tree)>,
    values: Vec<(RegPath, Value)>,
    links: Vec<Shortcut>,
}

#[derive(Debug, Serialize, Deserialize)]
struct About {
    format: String,
    version: u32,
    /// Seconds since 1970.
    made: u64,
    pc: String,
    /// The number that Windows gave the user. Windows locks passwords with it.
    user: String,
    spots: Spots,
    apps: Vec<Saved>,
}

type Zip = ZipArchive<BufReader<File>>;

/// A backup that was opened, compared with what is on this PC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub file: PathBuf,
    pub name: String,
    pub made: u64,
    pub pc: String,
    pub bytes: u64,
    /// Windows was the same one, so sign-ins still work.
    pub is_same_windows: bool,
    pub apps: Vec<Saved>,
    /// By place in the list: the app is on this PC already.
    pub here: Vec<bool>,
    pub logos: Vec<Option<Picture>>,
}

impl Opened {
    pub fn day(&self) -> Day {
        Day::of(self.made)
    }
}

/// A backup that was made or opened here not long ago.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub file: PathBuf,
    pub made: u64,
    pub pc: String,
    pub apps: usize,
    pub bytes: u64,
}

const RECENT: &str = "backups.json";
const MOST_RECENT: usize = 20;

impl crate::keep::Shelf {
    /// The newest is first. Each with whether the file is still there.
    pub fn backups(&self) -> Vec<(Recent, bool)> {
        let all: Vec<Recent> = self.read(RECENT).unwrap_or_default();
        all.into_iter().map(|r| (r.file.is_file(), r)).map(|(is_there, r)| (r, is_there)).collect()
    }

    fn change_backups(&self, change: impl FnOnce(&mut Vec<Recent>)) {
        let mut all: Vec<Recent> = self.read(RECENT).unwrap_or_default();
        change(&mut all);
        all.truncate(MOST_RECENT);
        _ = self.save(RECENT, &all);
    }

    pub fn note_backup(&self, new: Recent) {
        self.change_backups(|all| {
            all.retain(|r| r.file != new.file);
            all.insert(0, new);
            all.sort_by_key(|r| std::cmp::Reverse(r.made));
        });
    }

    /// Only the line. The file itself stays.
    pub fn drop_backup(&self, file: &Path) {
        self.change_backups(|all| all.retain(|r| r.file != file));
    }
}

/// Such as "Paper, 27 December" or "8 apps, 27 December".
pub fn usual_name(apps: &[&str]) -> String {
    let what = match apps {
        [one] => one.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c) && !c.is_control()).take(60).collect::<String>().trim().to_string(),
        many => crate::words::count(many.len(), "app"),
    };
    format!("{what}, {}.{END}", Day::today().in_year())
}

/// The number that Windows gave this user.
fn user_number() -> String {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    let mut buffer = [0u64; 64];
    let mut text = windows::core::PWSTR::null();
    // SAFETY: the buffer is large enough for any number, and Windows' text is freed.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return String::new();
        }
        let mut len = 0;
        let is_read = GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut len).is_ok();
        _ = CloseHandle(token);
        let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        if !is_read || ConvertSidToStringSidW(sid, &mut text).is_err() {
            return String::new();
        }
        let out = text.to_string().unwrap_or_default();
        LocalFree(Some(HLOCAL(text.0.cast())));
        out
    }
}

fn is_same(app: &Planned, other: &Listed) -> bool {
    (app.again.is_some() && other.again == app.again) || same_name(&other.app.name) == same_name(&app.name)
}

fn open_zip(file: &Path) -> Result<Zip, String> {
    let opened = File::open(file).map_err(|e| Problem::from(e).sentence())?;
    ZipArchive::new(BufReader::with_capacity(1 << 18, opened)).map_err(|_| NOT_A_BACKUP.into())
}

fn read_text<T: for<'a> Deserialize<'a>>(zip: &mut Zip, name: &str) -> Option<T> {
    serde_json::from_slice(&read_bytes(zip, name, LONGEST)?).ok()
}

/// Nothing when it is longer.
fn read_bytes(zip: &mut Zip, name: &str, longest: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    zip.by_name(name).ok()?.take(longest + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= longest).then_some(bytes)
}

/// Reads what the file says about itself. What does not fit any rule is left out.
fn read_about(zip: &mut Zip) -> Result<About, String> {
    let mut about: About = read_text(zip, ABOUT).ok_or(NOT_A_BACKUP)?;
    if about.format != FORMAT || about.apps.len() > MOST {
        return Err(NOT_A_BACKUP.into());
    }
    if about.version > VERSION {
        return Err("This backup was made by a newer OCD. Get the newest one first.".into());
    }
    let mut folders = HashSet::new();
    for app in &mut about.apps {
        app.app = std::mem::take(&mut app.app).checked().ok_or(NOT_A_BACKUP)?;
        app.version = tidy(&app.version);
        // Two apps in one folder would get each other's files.
        if app.folder.is_empty() || app.folder.contains(['/', '\\']) || !folders.insert(app.folder.to_lowercase()) {
            return Err(NOT_A_BACKUP.into());
        }
    }
    about.pc = tidy(&about.pc);
    Ok(about)
}

/// Opens a backup and compares it with this PC. The error is a sentence.
pub fn open(file: &Path) -> Result<Opened, String> {
    let mut zip = open_zip(file)?;
    let about = read_about(&mut zip)?;
    let logos = about.apps.iter().map(|a| Picture::from_bytes(read_bytes(&mut zip, &format!("{}/{LOGO}", a.folder), LARGEST_LOGO)?)).collect();
    let all = List::read().apps;
    let user = user_number();
    Ok(Opened {
        file: file.into(),
        name: tidy(&file.file_stem().unwrap_or_default().to_string_lossy()),
        made: about.made,
        pc: about.pc,
        bytes: std::fs::metadata(file).map_or(0, |m| m.len()),
        is_same_windows: !user.is_empty() && user == about.user,
        here: about.apps.iter().map(|a| all.iter().any(|l| is_same(&a.app, l))).collect(),
        apps: about.apps,
        logos,
    })
}

impl Saved {
    /// What is needed when OCD cannot bring the app itself back.
    pub fn is_easy(&self) -> bool {
        self.has_program || self.app.is_easy()
    }

    /// The app itself comes from the internet, with this.
    pub fn again(&self) -> Option<&Again> {
        self.app.again.as_ref().filter(|_| self.app.is_easy())
    }
}
