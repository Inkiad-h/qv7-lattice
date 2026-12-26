//! Everything the window knows. It is only changed by what the user does and by
//! what the engine tells.
use crate::look::Logo;
use engine::app::Order;
use engine::{App, Choice, Day, Origin, Section, Sort};
use gpui::SharedString;
use gpui_winui::ListViewScrollHandle;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Route {
    #[default]
    Apps,
    Leftovers,
    History,
    Settings,
    Welcome,
    /// An uninstall or a review, from any of the pages.
    Flow,
    /// Apps from a saved list.
    FromList,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    All,
    Unused,
    Preinstalled,
    Updates,
}

pub const VIEWS: [View; 4] = [View::All, View::Unused, View::Preinstalled, View::Updates];

/// The Apps page.
#[derive(Default)]
pub struct Apps {
    pub all: Rc<Vec<App>>,
    /// False until the first list is there.
    pub is_read: bool,
    /// What went wrong with the last reading.
    pub problem: Option<SharedString>,
    pub logos: HashMap<String, Logo>,
    pub view: View,
    pub needle: SharedString,
    pub sources: BTreeSet<Origin>,
    /// The order in "All". The other views have their own.
    pub order: Order,
    pub backwards: bool,
    /// Check boxes are shown.
    pub is_choosing: bool,
    pub picked: HashSet<String>,
    pub open: Option<Details>,
    pub scroll: ListViewScrollHandle,
}

/// What the pane beside the list knows more.
#[derive(Clone, Default)]
pub struct Details {
    pub id: String,
    /// Settings, sign-ins and other data. Nothing while it is being measured.
    pub data: Option<u64>,
    /// What starts the app with Windows, and whether it is on.
    pub starts: Vec<(String, bool)>,
    pub services: Vec<(String, bool)>,
    pub came_along: Vec<(String, u64)>,
    pub is_well_known: bool,
    pub can_change: bool,
    pub can_install_again: bool,
}

/// An app that waits on the Leftovers page.
#[derive(Clone)]
pub struct Waiting {
    pub app: SharedString,
    pub logo: Option<Logo>,
    pub items: usize,
    pub bytes: u64,
    pub since: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Until this day.
    CanUndo(Day),
    BroughtBack(Day),
    Deleted(Day),
}

#[derive(Clone)]
pub struct Entry {
    pub number: u64,
    pub app: SharedString,
    pub logo: Option<Logo>,
    pub items: usize,
    pub bytes: u64,
    pub stayed: usize,
    pub day: Day,
    pub fate: Fate,
    pub can_install_again: bool,
}

/// Where an uninstall or a review is.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Noting what belongs to the app: files and entries, when it is done.
    Saving,
    Uninstalling { files: usize, entries: usize },
    Looking { files: usize, entries: usize },
    /// Several apps, one after the other.
    Queue,
    Review,
    Removing { done: usize, of: usize },
    Done { items: usize, bytes: u64, until: Day },
    SomeStayed { gone: usize, of: usize, until: Day },
    NeedsPermission { gone: usize, left: usize },
    NothingLeft,
    StillInstalled,
    NoUninstaller,
    NeedsRestart,
    Failed(SharedString),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Turn {
    Next,
    AtWork,
    Done { found: usize },
    Failed(SharedString),
}

/// One app in a row of several.
#[derive(Clone)]
pub struct Queued {
    pub id: String,
    pub name: SharedString,
    pub turn: Turn,
}

/// Something that stayed, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Stayed {
    pub name: SharedString,
    pub why: SharedString,
    pub bytes: u64,
}

pub struct Flow {
    /// Where the way back leads.
    pub from: Route,
    /// The name of the app, or something like "3 apps".
    pub name: SharedString,
    pub ids: Vec<String>,
    pub stage: Stage,
    pub queue: Vec<Queued>,
    pub sections: Vec<Section>,
    pub choice: Choice,
    pub keeps_settings: bool,
    /// Groups that are open, by app and kind.
    pub open: HashSet<(usize, Sort)>,
    pub shows_unknown: bool,
    /// Sections whose leftovers are gone already: how many and how much.
    pub gone: HashMap<usize, (usize, u64)>,
    pub stayed: Vec<Stayed>,
    /// Looking for remains of apps that are long gone.
    pub is_older: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Windows,
    Light,
    Dark,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub notices: bool,
    pub asks_in_window: bool,
    pub looks_for_updates: bool,
    pub keeps_settings: bool,
    pub days: u32,
    /// Nothing means no limit.
    pub gigabytes: Option<u32>,
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { notices: true, asks_in_window: true, looks_for_updates: false, keeps_settings: false, days: 30, gigabytes: Some(5), theme: Theme::Windows }
    }
}

/// What lies over the page. Only one at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    ConfirmUninstall,
    ConfirmReset,
    AppMenu,
    Sources,
    ConfirmSeveral,
    FreeSpace,
    /// "Why is this here?", for this app and leftover.
    Why(usize, rules::Item),
}
