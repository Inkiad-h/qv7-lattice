//! Everything the window does that is not drawing. Nothing in here knows what the
//! window looks like, so all of it can be tested without one.
pub mod admin;
pub mod app;
pub mod backup;
pub mod count;
pub mod details;
mod games;
pub mod keep;
pub mod list;
mod losses;
pub mod measure;
pub mod notify;
pub mod once;
mod packages;
pub mod picture;
pub mod reset;
pub mod review;
pub mod run;
pub mod updates;
mod used;
pub mod watching;
pub mod when;
mod winget;
pub mod words;
pub mod work;

pub use app::{App, Origin};
pub use list::{Again, List, Listed};
pub use review::{Choice, Group, Line, Section, Sort};
pub use when::Day;
pub use work::{Left, Work};

pub use catcher::NAME;

/// Where people can read all of this.
pub const SOURCE_CODE: &str = "https://github.com/Inkiad-h/qv7-lattice";
pub const VERSION: &str = concat!("OCD ", env!("CARGO_PKG_VERSION"));

/// Such as `Windows 10.0.26100.3194`.
pub fn windows_version() -> String {
    let key = win::Key::open_at(rules::Hive::Machine, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let build = key.as_ref().ok().and_then(|k| k.text("", "CurrentBuildNumber")).unwrap_or_default();
    let patch = key.as_ref().ok().and_then(|k| k.number("", "UBR")).unwrap_or(0);
    format!("Windows 10.0.{build}.{patch}")
}

/// Writes crashes into the diary, because nobody sees them in a window.
pub fn note_crashes() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |crash| {
        if let Some(folder) = catcher::Store::usual_folder() {
            catcher::Store::at(folder).log(&format!("{VERSION} crashed: {crash}"));
        }
        usual(crash);
    }));
}

/// True when Windows will ask for permission before this can go.
pub fn needs_admin(item: &rules::Item) -> bool {
    use std::sync::OnceLock;
    static PLACES: OnceLock<rules::Places> = OnceLock::new();
    PLACES.get_or_init(|| win::Folders::find().places).is_machine_wide(item)
}
