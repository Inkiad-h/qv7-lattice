//! Decides who owns an item and whether it may be removed.
//!
//! This crate makes no Windows calls and changes nothing, so every rule can be
//! tested with a made-up PC. The rules in short:
//!
//! 1. An item needs proof, or two strong signs of different kinds.
//! 2. A similar name never counts, no matter how many there are.
//! 3. One veto stops everything.
#![forbid(unsafe_code)]

mod evidence;
mod item;
mod judge;
mod names;
mod path;
mod places;

pub use evidence::{ALL_INSIDE_GOES, Claim, Evidence, LINK_GONE, PROGRAM_GONE, Strength};
pub use item::Item;
pub use judge::{Facts, Kind, ONE_SIGN, Presence, Rating, Uses, Verdict, Veto, World, judge};
pub use names::{exactly_named, is_general, is_makers_name, is_of_an_installer, name_without_version, same_maker, same_name, starts_with_name};
pub use path::{Hive, RegPath, WinPath};
pub use places::Places;

use serde::{Deserialize, Serialize};

/// An installed app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct App {
    /// Stable name for this installation, such as its uninstall key.
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// The folders that hold the program itself.
    pub folders: Vec<WinPath>,
}
