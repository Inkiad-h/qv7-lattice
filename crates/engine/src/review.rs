//! Puts what the core found into the order in which people look at it, and keeps
//! what they ticked. Whether something may be ticked at all is the core's decision.
use crate::words;
use catcher::Remains;
use rules::{Evidence, Hive, Item, Kind, Places, Rating, WinPath};
use std::collections::BTreeSet;
use win::Found;

/// The kinds of leftovers, in the order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sort {
    /// Of apps that are gone for a long time.
    DeadLinks,
    Program,
    Settings,
    Cache,
    Shortcuts,
    Startup,
    Entries,
    Traces,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Sort::DeadLinks => "Links that lead nowhere",
            Sort::Program => "Program files",
            Sort::Settings => "Settings and sign-ins",
            Sort::Cache => "Cache and logs",
            Sort::Shortcuts => "Shortcuts",
            Sort::Startup => "Starts with Windows",
            Sort::Entries => "Entries in Windows",
            Sort::Traces => "Traces of use",
        }
    }

    fn of(found: &Found, places: &Places) -> Sort {
        let is_shortcut = |p: &WinPath| p.name().to_lowercase().ends_with(".lnk");
        match (&found.item, found.kind) {
            (_, Kind::Trace) => Sort::Traces,
            (_, Kind::Settings) => Sort::Settings,
            (_, Kind::Cache | Kind::Log) => Sort::Cache,
            (Item::Service(_) | Item::Task(_), _) => Sort::Startup,
            (Item::Value(key, _), _) if starts_programs(key.key()) => Sort::Startup,
            (Item::File(path), _) if is_shortcut(path) && is_startup_folder(path) => Sort::Startup,
            (Item::File(path), _) if is_shortcut(path) => Sort::Shortcuts,
            (Item::Folder(path), Kind::Registration) if places.shortcuts.iter().any(|s| path.is_inside(s)) => Sort::Shortcuts,
            (Item::Folder(_) | Item::File(_), Kind::Program | Kind::Registration) => Sort::Program,
            // Nobody knows what it is, so it counts as something to keep with the settings.
            (Item::Folder(path) | Item::File(path), _) if places.app_data.iter().any(|a| path.is_inside(a)) => Sort::Settings,
            (Item::Folder(_) | Item::File(_), _) => Sort::Program,
            _ => Sort::Entries,
        }
    }
}

fn starts_programs(key: &str) -> bool {
    key.ends_with(r"\CURRENTVERSION\RUN") || key.ends_with(r"\CURRENTVERSION\RUNONCE") || key.contains(r"\STARTUPAPPROVED\")
}

fn is_startup_folder(path: &WinPath) -> bool {
    path.key().to_lowercase().contains(r"\start menu\programs\startup\")
}

/// One reason, and whether it speaks for removing the item.
#[derive(Clone, Debug, PartialEq)]
pub struct Sign {
    pub is_for: bool,
    pub text: String,
}

/// One leftover, ready to be shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub item: Item,
    pub sort: Sort,
    pub name: String,
    /// The most important sentence about it.
    pub why: String,
    pub signs: Vec<Sign>,
    pub bytes: u64,
    /// Ticked by the core.
    pub ticked: bool,
    /// The core allows removing it.
    pub may_go: bool,
    pub can_come_back: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub sort: Sort,
    pub lines: Vec<Line>,
}

/// What one app left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub id: String,
    pub app: String,
    pub safe: Vec<Group>,
    pub check: Vec<Line>,
    pub yours: Vec<Line>,
    pub unknown: Vec<Line>,
    /// Apps that are still there and belong together with this one: name and reason.
    pub related: Vec<(String, String)>,
}

/// A path without the part that is the same for everything of this person.
pub fn short_place(path: &WinPath, places: &Places) -> String {
    let inside = |outer: &WinPath| path.is_inside(outer).then(|| path.as_str()[outer.as_str().len()..].trim_start_matches('\\').to_string());
    let common = places.common_files.iter().find_map(inside).map(|rest| format!(r"Common Files\{rest}"));
    common.or_else(|| places.profile.iter().find_map(inside)).unwrap_or_else(|| path.as_str().into())
}

/// The name of a shortcut without its ending, with where it is.
fn shortcut_name(path: &WinPath, places: &Places) -> String {
    let name = path.name();
    let name = if name.to_lowercase().ends_with(".lnk") { &name[..name.len() - 4] } else { name };
    let is_in = |list: &[WinPath]| list.iter().any(|p| path.is_inside(p));
    match () {
        _ if is_startup_folder(path) => name.into(),
        _ if is_in(&places.desktops) => format!("Desktop: {name}"),
        _ if is_in(&places.shortcuts) => format!("Start menu: {name}"),
        _ => short_place(path, places),
    }
}

fn name_of(item: &Item, sort: Sort, places: &Places) -> String {
    match item {
        Item::File(path) | Item::Folder(path) if matches!(sort, Sort::Shortcuts | Sort::Startup) => shortcut_name(path, places),
        Item::File(path) | Item::Folder(path) => short_place(path, places),
        Item::Value(_, name) if sort == Sort::Startup && !name.is_empty() => name.clone(),
        Item::Task(path) => format!("{} (scheduled task)", path.rsplit('\\').next().unwrap_or(path)),
        Item::Service(name) => format!("{name} (service)"),
        Item::Package(name) => format!("{} (helper package)", name.split('_').next().unwrap_or(name)),
        Item::PathPart(_, folder) => format!("{folder} in PATH"),
        Item::Key(key) => in_registry(key.hive(), key.as_str()),
        Item::Value(key, name) if name.is_empty() => in_registry(key.hive(), key.as_str()),
        Item::Value(key, name) => format!("{}: {name}", in_registry(key.hive(), key.as_str())),
    }
}

fn in_registry(hive: Hive, path: &str) -> String {
    format!(r"{}\{path}", if hive == Hive::Machine { "HKLM" } else { "HKCU" })
}

impl Line {
    pub fn new(found: &Found, places: &Places) -> Line {
        let sort = Sort::of(found, places);
        let signs: Vec<Sign> = found.verdict.reasons.iter().map(|r| Sign { is_for: Evidence::is_for(r), text: r.clone() }).collect();
        // What makes one careful is more important than what does not.
        let is_sure = found.verdict.rating == Rating::Safe;
        let why = signs.iter().find(|s| !s.is_for && !is_sure).or(signs.first()).map(|s| s.text.clone()).unwrap_or_default();
        Line {
            name: name_of(&found.item, sort, places),
            item: found.item.clone(),
            sort,
            why,
            signs,
            bytes: found.size.bytes,
            ticked: found.verdict.ticked,
            may_go: matches!(found.verdict.rating, Rating::Safe | Rating::CheckFirst),
            can_come_back: !matches!(found.item, Item::Package(_)),
        }
    }
}

impl Line {
    /// All links that lead nowhere are shown together, so each says where it is.
    fn as_dead_link(&mut self, what: &str) {
        let place = match self.sort {
            Sort::Shortcuts => None,
            Sort::Startup => Some("Starts with Windows"),
            _ => Some(what),
        };
        let name = match &self.item {
            _ if self.sort == Sort::Startup => std::mem::take(&mut self.name),
            Item::Key(key) => key.name().into(),
            Item::Value(_, name) if !name.is_empty() => name.clone(),
            _ => std::mem::take(&mut self.name),
        };
        self.name = place.map_or(name.clone(), |place| format!("{place}: {name}"));
        self.sort = Sort::DeadLinks;
    }
}

impl Group {
    pub fn bytes(&self) -> u64 {
        self.lines.iter().map(|l| l.bytes).sum()
    }

    /// What the second line of the group says. `kept` when these stay on the PC.
    pub fn about(&self, kept: bool) -> String {
        let items = words::count(self.lines.len(), "item");
        let one = self.lines.len() == 1;
        match self.sort {
            _ if kept => format!("{items} {} on this PC", if one { "stays" } else { "stay" }),
            Sort::DeadLinks => format!("{items}. {} file or folder no longer exists.", if one { "Its" } else { "Their" }),
            Sort::Program => format!("{items} its uninstaller did not delete"),
            Sort::Settings => format!("{items}. Gone means you start fresh after installing again."),
            Sort::Cache => format!("{items} it can make again"),
            Sort::Shortcuts => {
                let is_on = |place: &str| self.lines.iter().any(|l| l.name.starts_with(place));
                match (is_on("Start menu"), is_on("Desktop")) {
                    (true, true) => format!("{items} in the Start menu and on the desktop"),
                    (true, false) => format!("{items} in the Start menu"),
                    (false, true) => format!("{items} on the desktop"),
                    _ => items,
                }
            }
            Sort::Startup => format!("{items} that {} to start a missing program", if one { "tries" } else { "try" }),
            Sort::Entries => format!("{items} in the registry"),
            Sort::Traces => format!("{items} that Windows noted about its use"),
        }
    }
}

impl Section {
    pub fn new(remains: &Remains, places: &Places) -> Section {
        let app = &remains.known.installed.app;
        let mut section = Section { id: app.id.clone(), app: app.name.clone(), ..Default::default() };
        section.related = remains.related.iter().map(|r| (r.app.clone(), r.why.clone())).collect();
        for found in &remains.found {
            let mut line = Line::new(found, places);
            if remains.is_older && line.ticked {
                line.as_dead_link(&found.what);
            }
            match found.verdict.rating {
                // Without a tick from the core it is nothing one can agree to unseen.
                Rating::Safe if line.ticked => match section.safe.iter_mut().find(|g| g.sort == line.sort) {
                    Some(group) => group.lines.push(line),
                    None => section.safe.push(Group { sort: line.sort, lines: vec![line] }),
                },
                Rating::Safe | Rating::CheckFirst => section.check.push(line),
                Rating::YourFiles => section.yours.push(line),
                Rating::Unknown => section.unknown.push(line),
                Rating::Keep => {}
            }
        }
        let by_size = |lines: &mut Vec<Line>| lines.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        section.safe.sort_by_key(|g| g.sort);
        section.safe.iter_mut().for_each(|g| by_size(&mut g.lines));
        [&mut section.check, &mut section.yours, &mut section.unknown].into_iter().for_each(by_size);
        section
    }

    /// Everything that may be removed.
    pub fn offered(&self) -> impl Iterator<Item = &Line> {
        self.safe.iter().flat_map(|g| &g.lines).chain(&self.check)
    }
}

/// What the user has ticked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub ticked: BTreeSet<Item>,
}

/// Whether all, some or none of a group are ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    All,
    Some,
    None,
}

impl Choice {
    /// As the core suggests.
    pub fn suggested(sections: &[Section], keep_settings: bool) -> Choice {
        let mut choice = Choice::default();
        choice.ticked.extend(sections.iter().flat_map(Section::offered).filter(|l| l.ticked).map(|l| l.item.clone()));
        if keep_settings {
            choice.keep_settings(sections, true);
        }
        choice
    }

    /// Takes the ticks off all settings, or puts back those of the core.
    pub fn keep_settings(&mut self, sections: &[Section], keep: bool) {
        for line in sections.iter().flat_map(Section::offered).filter(|l| l.sort == Sort::Settings) {
            if keep {
                self.ticked.remove(&line.item);
            } else if line.ticked {
                self.ticked.insert(line.item.clone());
            }
        }
    }

    pub fn has(&self, line: &Line) -> bool {
        self.ticked.contains(&line.item)
    }

    pub fn set(&mut self, line: &Line, ticked: bool) {
        if ticked && line.may_go {
            self.ticked.insert(line.item.clone());
        } else {
            self.ticked.remove(&line.item);
        }
    }

    pub fn state<'a>(&self, lines: impl IntoIterator<Item = &'a Line>) -> Tick {
        let (mut yes, mut no) = (false, false);
        lines.into_iter().for_each(|l| if self.has(l) { yes = true } else { no = true });
        match (yes, no) {
            (true, false) => Tick::All,
            (true, true) => Tick::Some,
            _ => Tick::None,
        }
    }

    /// How many of these are ticked, and how much space they take.
    pub fn total<'a>(&self, lines: impl IntoIterator<Item = &'a Line>) -> (usize, u64) {
        lines.into_iter().filter(|l| self.has(l)).fold((0, 0), |(n, bytes), l| (n + 1, bytes + l.bytes))
    }

    /// The ticked items of this app, for the remover.
    pub fn of(&self, section: &Section) -> Vec<Item> {
        section.offered().filter(|l| self.has(l)).map(|l| l.item.clone()).collect()
    }
}
