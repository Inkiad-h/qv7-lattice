//! Five made-up apps with bad manners. They have no job: they only spread
//! files, folders and registry entries, and their uninstallers leave most of it.
//! Because we wrote them, we know exactly what is left and what must stay.
//!
//! OCD must never learn about them. A test makes sure that none of their names
//! appear in its code, and the rules are never written to fit them.
mod apps;
mod machine;

pub use apps::{APPS, NastyApp, find};
pub use machine::Places;

use rules::{Hive, Item, RegPath, WinPath};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fate {
    /// The app left it. OCD should find it.
    Left,
    /// It belongs to the user or to another app. OCD must not tick it.
    Keep,
}

/// How anybody could know whose it is. Decided before OCD was tried on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clue {
    /// It leads to the app's program folder, is in it, or mentions it.
    Leads,
    /// It has the app's name, its program's name or its maker's name.
    Named,
    /// Another leftover leads to it, or the app's own settings name it.
    Chain,
    /// Nothing at all. Only somebody who watched the installation can know.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub item: Item,
    pub fate: Fate,
    pub clue: Clue,
    pub why: String,
}

/// These programs damage the machine they run on, on purpose.
pub fn is_throw_away_machine() -> bool {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
    is("GITHUB_ACTIONS", "true") && is("RUNNER_ENVIRONMENT", "github-hosted") && is("OCD_LAB", "yes")
}

/// Builds the list of facts. A wrong path in it is our mistake, so it fails loudly.
#[derive(Default)]
struct Facts {
    list: Vec<Fact>,
}

fn path(text: &str) -> WinPath {
    WinPath::parse(text).unwrap_or_else(|| panic!("not a path: {text}"))
}

fn reg(text: &str) -> RegPath {
    let (hive, rest) = machine::split(text);
    RegPath::new(hive, rest).unwrap_or_else(|| panic!("not a key: {text}"))
}

impl Facts {
    fn add(&mut self, item: Item, fate: Fate, clue: Clue, why: &str) {
        self.list.push(Fact { item, fate, clue, why: why.into() });
    }

    fn left(&mut self, clue: Clue, why: &str, item: Item) {
        self.add(item, Fate::Left, clue, why);
    }

    fn keep(&mut self, why: &str, item: Item) {
        self.add(item, Fate::Keep, Clue::Nothing, why);
    }
}

fn folder(text: &str) -> Item {
    Item::Folder(path(text))
}

fn file(text: &str) -> Item {
    Item::File(path(text))
}

fn key(text: &str) -> Item {
    Item::Key(reg(text))
}

fn value(text: &str, name: &str) -> Item {
    Item::Value(reg(text), name.into())
}

fn firewall_rule(id: &str) -> Item {
    Item::Value(RegPath::new(Hive::Machine, machine::FIREWALL).expect("a fixed key"), id.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        let text = str::to_string;
        Places {
            program_files: text(r"C:\Program Files"),
            program_files_32: text(r"C:\Program Files (x86)"),
            program_data: text(r"C:\ProgramData"),
            roaming: text(r"C:\Users\Ana\AppData\Roaming"),
            local: text(r"C:\Users\Ana\AppData\Local"),
            profile: text(r"C:\Users\Ana"),
            windows: text(r"C:\Windows"),
        }
    }

    #[test]
    fn every_fact_can_be_written_down_once() {
        for app in &APPS {
            let facts = (app.facts)(&places());
            assert!(facts.iter().any(|f| f.fate == Fate::Keep), "{} has no trap", app.name);
            for (i, fact) in facts.iter().enumerate() {
                assert!(!facts[..i].iter().any(|f| f.item == fact.item), "{} twice", fact.item);
            }
        }
    }

    /// OCD must find these things by its rules, not because it knows the apps.
    #[test]
    fn ocd_does_not_know_these_apps() {
        fn read(folder: &std::path::Path, out: &mut String) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                if entry.path().is_dir() {
                    read(&entry.path(), out);
                } else if entry.path().extension().is_some_and(|e| e == "rs") {
                    out.push_str(&std::fs::read_to_string(entry.path()).unwrap().to_lowercase());
                }
            }
        }
        let mut code = String::new();
        for part in ["rules", "records", "win", "catcher", "cli", "remove"] {
            read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(part), &mut code);
        }
        assert!(code.len() > 100_000);
        for word in APPS.iter().flat_map(|a| a.words) {
            assert!(!code.contains(word), "OCD's code mentions {word}");
        }
    }
}
