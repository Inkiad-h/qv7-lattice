//! One app in the list.
use crate::when::Day;
use serde::{Deserialize, Serialize};

/// Where an app came from. What cannot be told for sure is `Unknown`, never a guess.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Origin {
    Store,
    Winget,
    Steam,
    Epic,
    /// Set up by hand, from a website or a file.
    Website,
    Preinstalled,
    #[default]
    Unknown,
}

impl Origin {
    pub const ALL: [Origin; 7] =
        [Origin::Store, Origin::Winget, Origin::Steam, Origin::Epic, Origin::Website, Origin::Preinstalled, Origin::Unknown];

    pub fn name(self) -> &'static str {
        match self {
            Origin::Store => "Store",
            Origin::Winget => "Winget",
            Origin::Steam => "Steam",
            Origin::Epic => "Epic",
            Origin::Website => "Website or file",
            Origin::Preinstalled => "Preinstalled",
            Origin::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct App {
    /// The same as in the core.
    pub id: String,
    pub name: String,
    pub maker: String,
    pub version: String,
    pub origin: Origin,
    pub installed: Option<Day>,
    /// An estimate from what Windows noted.
    pub used: Option<Day>,
    /// The program itself. Nothing while it is not known yet.
    pub size: Option<u64>,
    /// Settings, sign-ins, cache and other data outside of its own folder.
    pub data: Option<u64>,
    /// For a preinstalled app: what one would lose.
    pub loss: Option<String>,
}

/// "Big and unused", as decided on 27 December 2026.
const BIG: u64 = 500 << 20;
const UNUSED_MONTHS: i32 = 3;

impl App {
    pub fn is_big_and_unused(&self) -> bool {
        self.size.is_some_and(|s| s > BIG) && self.used.is_some_and(|d| d.months_ago() >= UNUSED_MONTHS)
    }

    pub fn fits(&self, text: &str) -> bool {
        let has = |t: &str| t.to_lowercase().contains(text);
        has(&self.name) || has(&self.maker)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Name,
    Source,
    Installed,
    Used,
    Size,
    Data,
}

/// The names as people sort them: capital letters do not matter.
pub fn sort(apps: &mut [&App], order: Order, backwards: bool) {
    use std::cmp::Ordering;
    // What is not known comes last, whichever way the list goes.
    fn known<T: Ord>(a: Option<T>, b: Option<T>, backwards: bool) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) => if backwards { b.cmp(&a) } else { a.cmp(&b) },
            (a, b) => b.is_some().cmp(&a.is_some()),
        }
    }
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    match order {
        Order::Name if backwards => apps.reverse(),
        Order::Name => {}
        Order::Source => apps.sort_by(|a, b| known(Some(a.origin), Some(b.origin), backwards)),
        Order::Installed => apps.sort_by(|a, b| known(a.installed, b.installed, backwards)),
        Order::Used => apps.sort_by(|a, b| known(a.used, b.used, backwards)),
        Order::Size => apps.sort_by(|a, b| known(a.size, b.size, backwards)),
        Order::Data => apps.sort_by(|a, b| known(a.data, b.data, backwards)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_sizes_come_last() {
        let app = |name: &str, size| App { name: name.into(), size, ..Default::default() };
        let all = [app("b", Some(5)), app("A", None), app("c", Some(9))];
        let names = |order, backwards| {
            let mut list: Vec<&App> = all.iter().collect();
            sort(&mut list, order, backwards);
            list.iter().map(|a| a.name.as_str()).collect::<String>()
        };
        assert_eq!(names(Order::Name, false), "Abc");
        assert_eq!(names(Order::Name, true), "cbA");
        assert_eq!(names(Order::Size, true), "cbA");
        assert_eq!(names(Order::Size, false), "bcA");
    }
}
