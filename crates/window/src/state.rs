//! Everything the window knows. It is only changed by what the user does and by
//! what the engine tells.
use crate::look::Logo;
use engine::app::Order;
pub use engine::keep::{Fate, Past, Settings, Theme};
use engine::details::Start;
use engine::{App, Choice, Day, Left, Origin, Section, Sort};
use gpui::SharedString;
use gpui_winui::ListViewScrollHandle;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Route {
    #[default]
    Apps,
    Leftovers,
    History,
    Settings,
    About,
    Welcome,
    /// An uninstall or a review, from any of the pages.
    Flow,
    Backup,
    /// Choosing apps for a backup, and making it.
    BackUp,
    /// What is in a backup.
    Restore,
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
    /// All sizes are known that can be known.
    pub is_measured: bool,
    /// The same for what the apps keep elsewhere.
    pub is_data_measured: bool,
    /// What went wrong with the last reading.
    pub problem: Option<SharedString>,
    /// By the app's id, also for apps that are gone.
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
    pub starts: Vec<Start>,
    pub services: Vec<(String, bool)>,
    pub came_along: Vec<(String, u64)>,
    pub is_well_known: bool,
    pub can_change: bool,
    pub can_install_again: bool,
    pub can_reset: bool,
}

/// How far one app is that is installed or updated.
#[derive(Clone, Debug, PartialEq)]
pub enum Doing {
    At(engine::updates::Step),
    Failed(SharedString),
}

/// The view "Updates".
#[derive(Default)]
pub struct News {
    pub known: engine::updates::Updates,
    pub is_looking: bool,
    /// Why the last look did not work.
    pub problem: Option<SharedString>,
    /// When this window has looked last, whether it worked or not.
    pub tried: Option<std::time::Instant>,
    /// By the app's id.
    pub doing: HashMap<String, Doing>,
    pub queue: VecDeque<engine::updates::Update>,
    /// The app that is updated now, and how to stop it.
    pub now: Option<(String, Arc<AtomicBool>)>,
    pub is_at_work: bool,
    pub done: usize,
    pub needs_restart: bool,
}

/// An app that waits on the Leftovers page.
#[derive(Clone)]
pub struct Waiting {
    pub id: String,
    pub app: SharedString,
    pub items: usize,
    pub bytes: u64,
    pub since: u64,
    /// Nothing in the made-up ones.
    pub left: Option<Box<Left>>,
}

/// Something to tell above a page, until the user closes it or goes on.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub is_good: bool,
    pub title: SharedString,
    pub text: SharedString,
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
    /// Without a day, it is gone and cannot be undone.
    Done { items: usize, bytes: u64, until: Option<Day> },
    SomeStayed { gone: usize, of: usize, until: Option<Day> },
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
    /// Where each section comes from. Made-up ones come from nowhere.
    pub lefts: Vec<Left>,
    pub choice: Choice,
    pub keeps_settings: bool,
    /// Groups that are open, by app and kind.
    pub open: HashSet<(usize, Sort)>,
    pub shows_unknown: bool,
    /// Sections whose leftovers are gone already: how many and how much.
    pub gone: HashMap<usize, (usize, u64)>,
    /// Sections that were removed and then brought back.
    pub back: HashSet<usize>,
    pub sum: crate::act::Sum,
    /// Only one of several sections is being removed.
    pub is_part: bool,
    /// The row of apps has ended, and not all of them could be uninstalled.
    pub is_over: bool,
    pub stayed: Vec<Stayed>,
    /// What could not go, by section, for another try.
    pub rest: Vec<(usize, Vec<rules::Item>)>,
    /// The numbers to undo each section with.
    pub undo: HashMap<usize, Vec<u64>>,
    pub stop: Arc<AtomicBool>,
    /// News for another flow than this one is ignored.
    pub number: u64,
    /// Looking for remains of apps that are long gone.
    pub is_older: bool,
}

/// What lies over the page. Only one at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    ConfirmUninstall,
    ConfirmReset,
    AppMenu,
    /// Of the app with this id, in the updates.
    UpdateMenu(String),
    ConfirmSeveral,
    FreeSpace,
    /// "Why is this here?", for this app and leftover.
    Why(usize, rules::Item),
}
