//! Which names there are in the places where apps put things. Two such photos,
//! from before and after an installation or a removal, show what came with an app,
//! even when nothing about it says so.
//!
//! A photo holds numbers instead of names. It can answer "was this there?", but
//! it is no list of what is on the PC.
use crate::apps::Source;
use crate::chain::{MINUTE, made_or_written, to_millis, was_installing};
use crate::corners::BROWSERS;
use crate::folders::Folders;
use crate::look::file_presence;
use crate::pc::{Known, Pc, list_folders, list_keys};
use crate::reg::{Data, Key, Problem};
use crate::registrations::{BROWSER_FEATURES, COMPONENT_LISTS, HIVES, VIEWS, histories, is_history_list, unscramble};
use crate::Registration;
use rules::{Claim, Evidence, Facts, Hive, Item, Places, Presence, Rating, RegPath, Strength, WinPath, judge, same_name, starts_with_name};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::time::{SystemTime, UNIX_EPOCH};

/// An installation that takes longer than this is not followed.
const LONGEST_INSTALL: u64 = 60 * MINUTE;
/// Removing an app is quicker, and nothing in the list of apps says when it began.
const LONGEST_REMOVAL: u64 = 15 * MINUTE;
/// So many things without any other sign would help nobody.
const MOST: usize = 300;
/// With a new number whenever photos cover more places. What an old photo does not
/// know would look new.
const START: &[u8; 8] = b"photo 8\0";
const SERVICES: &str = "services";
const TASKS: &str = "tasks";

/// One place, of which only the direct entries count.
enum Spot {
    /// `inner` is a folder or key that may be an app's or maker's own.
    Folder { path: WinPath, folders: bool, files: fn(&str) -> bool, inner: bool },
    Keys { hive: Hive, path: String, inner: bool },
    Values(Hive, String),
    /// File extensions, and which of them have a usual file type.
    Extensions(Hive),
    Services,
    Tasks,
}

enum Line {
    There(Item, bool),
    /// This place could not be read, so nobody knows what was in it.
    Unread(String),
}

/// The place an item sits in, as `Line::Unread` calls it.
fn place_of(item: &Item) -> String {
    match item {
        Item::Folder(p) | Item::File(p) => p.parent().map(|p| p.key().to_string()),
        Item::Key(k) => k.parent().map(|k| k.key().to_string()),
        Item::Value(k, _) | Item::PathPart(k, _) => Some(k.key().to_string()),
        Item::Service(_) => Some(SERVICES.into()),
        Item::Task(_) => Some(TASKS.into()),
        Item::Package(_) => Some(crate::STORE_KEY.1.into()),
    }
    .unwrap_or_default()
}

fn number(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

fn number_of(item: &Item) -> u64 {
    match item {
        Item::Folder(p) | Item::File(p) => number(p.key()),
        Item::Key(k) => number(k.key()),
        Item::Value(k, name) => number(&format!("{}|{}", k.key(), name.to_uppercase())),
        Item::PathPart(k, p) => number(&format!("{}|{}", k.key(), p.key())),
        Item::Service(name) | Item::Task(name) | Item::Package(name) => number(&format!("{}|{}", place_of(item), name.to_uppercase())),
    }
}

fn number_of_unread(place: &str) -> u64 {
    number(&format!("?{place}"))
}

impl Spot {
    fn read(&self, out: &mut Vec<Line>) {
        match self {
            Spot::Folder { path, folders, files, inner } => {
                // With its slash, because `C:` alone is another folder.
                let entries = match std::fs::read_dir(path.to_string()) {
                    Ok(entries) => entries,
                    Err(e) if e.kind() == ErrorKind::NotFound => return,
                    Err(_) => return out.push(Line::Unread(path.key().into())),
                };
                for entry in entries {
                    let Ok(entry) = entry else { return out.push(Line::Unread(path.key().into())) };
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let (Ok(kind), Some(full)) = (entry.file_type(), path.join(&name)) else { continue };
                    if kind.is_dir() && *folders {
                        out.push(Line::There(Item::Folder(full), *inner));
                    } else if kind.is_file() && files(&name.to_lowercase()) {
                        out.push(Line::There(Item::File(full), *inner));
                    }
                }
            }
            Spot::Keys { hive, path, inner } => {
                let Some(at) = RegPath::new(*hive, path) else { return };
                let (names, complete) = match Key::open(&at) {
                    Ok(key) => key.names_checked(),
                    Err(Problem::Missing) => return,
                    Err(Problem::Refused) => (vec![], false),
                };
                if !complete {
                    out.push(Line::Unread(at.key().into()));
                }
                out.extend(names.iter().filter_map(|n| at.join(n)).map(|k| Line::There(Item::Key(k), *inner)));
            }
            Spot::Values(hive, path) => {
                let Some(at) = RegPath::new(*hive, path) else { return };
                match Key::open(&at) {
                    Ok(key) => {
                        let names = key.values().into_iter().map(|(name, _)| name).filter(|n| !n.is_empty());
                        out.extend(names.map(|n| Line::There(Item::Value(at.clone(), n), false)));
                    }
                    Err(Problem::Missing) => {}
                    Err(Problem::Refused) => out.push(Line::Unread(at.key().into())),
                }
            }
            Spot::Extensions(hive) => {
                let Ok(root) = Key::open_at(*hive, r"SOFTWARE\Classes") else { return };
                for name in root.names().iter().filter(|n| n.starts_with('.')) {
                    let Some(key) = RegPath::new(*hive, &format!(r"SOFTWARE\Classes\{name}")) else { continue };
                    if root.get(name, "").is_some() {
                        out.push(Line::There(Item::Value(key.clone(), String::new()), false));
                    }
                    // Its lists, such as `OpenWithList`. Some uninstallers leave them empty.
                    let below = root.sub(name).map(|k| k.names()).unwrap_or_default();
                    if below.iter().any(|n| n.eq_ignore_ascii_case("shellex")) {
                        let slots = root.sub(&format!(r"{name}\shellex")).map(|k| k.names()).unwrap_or_default();
                        let slots = slots.iter().filter_map(|id| key.join(&format!(r"shellex\{id}"))).map(Item::Key);
                        out.extend(slots.filter(Places::is_slot).map(|slot| Line::There(slot, false)));
                    }
                    out.extend(below.iter().filter_map(|n| key.join(n)).map(|k| Line::There(Item::Key(k), false)));
                    out.push(Line::There(Item::Key(key), false));
                }
            }
            Spot::Services => match Key::open_at(Hive::Machine, r"SYSTEM\CurrentControlSet\Services").map(|k| k.names_checked()) {
                Ok((names, true)) => out.extend(names.into_iter().map(|n| Line::There(Item::Service(n), false))),
                _ => out.push(Line::Unread(SERVICES.into())),
            },
            Spot::Tasks => match crate::tasks::names() {
                Some(names) => out.extend(names.into_iter().map(|n| Line::There(Item::Task(n), false))),
                None => out.push(Line::Unread(TASKS.into())),
            },
        }
    }
}

fn spots(folders: &Folders) -> Vec<Spot> {
    let p = &folders.places;
    let mut out = vec![Spot::Tasks, Spot::Services];
    let mut add = |path: Option<WinPath>, folders: bool, files: fn(&str) -> bool, inner: bool| {
        out.extend(path.map(|path| Spot::Folder { path, folders, files, inner }));
    };
    let all: fn(&str) -> bool = |_| true;
    let none: fn(&str) -> bool = |_| false;
    let links: fn(&str) -> bool = |n| n.ends_with(".lnk") || n.ends_with(".url");
    let drives: HashSet<WinPath> = p.windows.iter().chain(&p.profile).filter_map(|w| WinPath::parse(&format!(r"{}\", &w.as_str()[..2]))).collect();
    drives.into_iter().for_each(|d| add(Some(d), true, none, false));
    p.program_files.iter().for_each(|f| add(Some(f.clone()), true, none, false));
    p.common_files.iter().chain(&p.program_data).chain(&p.app_data).chain(&p.temp).for_each(|f| add(Some(f.clone()), true, all, false));
    p.app_data.iter().for_each(|f| add(f.join("Programs"), true, all, false));
    for home in &p.profile {
        add(Some(home.clone()), true, |n| n.starts_with(['.', '_']), false);
        [".config", ".cache", r".local\share", r".local\state"].iter().for_each(|below| add(home.join(below), true, all, false));
    }
    p.desktops.iter().for_each(|d| add(Some(d.clone()), false, links, false));
    for menu in &p.shortcuts {
        ["Programs", r"Programs\Startup"].iter().for_each(|below| add(menu.join(below), true, links, false));
    }
    for windows in &p.windows {
        add(Some(windows.clone()), false, |n| n.ends_with(".ini"), false);
        ["System32", "SysWOW64", r"System32\drivers", "Fonts"].iter().for_each(|below| add(windows.join(below), false, all, false));
    }
    // One step deeper, in folders that a maker keeps for several apps.
    for root in p.program_files.iter().chain(&p.common_files).chain(&p.program_data).chain(&p.app_data) {
        let own = list_folders(root).into_iter().filter(|f| p.check(&Item::Folder(f.clone())).is_none());
        own.for_each(|f| add(Some(f), true, none, true));
    }
    registry(folders, &mut out);
    // What both kinds of programs share is read only once.
    out.retain(|spot| !matches!(spot, Spot::Keys { hive, path, .. } | Spot::Values(hive, path) if RegPath::is_second_name(*hive, path)));
    out
}

fn registry(folders: &Folders, out: &mut Vec<Spot>) {
    let mut keys = |hive, path: String, inner| out.push(Spot::Keys { hive, path, inner });
    for hive in HIVES {
        let roots = VIEWS.map(|view| format!(r"SOFTWARE\{view}").trim_end_matches('\\').to_string());
        for root in roots.into_iter().chain([r"SOFTWARE\AppDataLow\Software".to_string()]) {
            let own = list_keys(hive, &root).into_iter().filter(|k| folders.places.check(&Item::Key(k.clone())).is_none());
            own.for_each(|k| keys(hive, k.as_str().into(), true));
            keys(hive, root, false);
        }
        keys(hive, r"SOFTWARE\Classes".into(), false);
        keys(hive, r"SOFTWARE\Classes\Applications".into(), false);
        keys(hive, r"SOFTWARE\Policies".into(), false);
        keys(hive, r"SOFTWARE\Classes\MIME\Database\Content Type".into(), false);
        keys(hive, r"SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps".into(), false);
        keys(hive, crate::corners::PACKAGE_DATA.into(), false);
        keys(hive, crate::corners::PACKAGE_COMPONENTS.into(), false);
        for view in VIEWS {
            ["CLSID", "AppID", "Interface", "TypeLib"].iter().for_each(|list| keys(hive, format!(r"SOFTWARE\Classes\{view}{list}"), false));
            let now = format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion");
            let more = ["App Paths", r"Notifications\Settings", r"Explorer\AutoplayHandlers\Handlers", r"Setup\PnpLockdownFiles"];
            COMPONENT_LISTS.iter().chain(&more).for_each(|list| {
                keys(hive, format!(r"{now}\{list}"), false);
            });
            let lists = [
                r"Microsoft\Windows NT\CurrentVersion\Image File Execution Options", r"Microsoft\Internet Explorer\SearchScopes",
                r"Microsoft\Internet Explorer\Low Rights\ElevationPolicy", r"Microsoft\Active Setup\Installed Components",
                r"Microsoft\Windows\Shell\Associations\UrlAssociations", r"Microsoft\SystemCertificates\ROOT\Certificates",
                r"Microsoft\SystemCertificates\TrustedPublisher\Certificates", r"ODBC\ODBC.INI", r"ODBC\ODBCINST.INI",
            ];
            lists.iter().for_each(|list| keys(hive, format!(r"SOFTWARE\{view}{list}"), false));
            for browser in BROWSERS {
                ["Extensions", "NativeMessagingHosts"].iter().for_each(|list| keys(hive, format!(r"SOFTWARE\{view}{browser}\{list}"), false));
            }
            // Other apps than Mozilla's have a key in there too.
            keys(hive, format!(r"SOFTWARE\{view}Mozilla"), false);
            keys(hive, format!(r"SOFTWARE\{view}Clients"), false);
            list_keys(hive, &format!(r"SOFTWARE\{view}Clients")).into_iter().for_each(|k| keys(hive, k.as_str().into(), false));
        }
    }
    keys(Hive::User, r"SOFTWARE\Microsoft\DirectInput".into(), false);
    let control = r"SYSTEM\CurrentControlSet";
    for list in [r"Services\EventLog\Application", r"Services\EventLog\System", r"Control\SafeBoot\Minimal", r"Control\SafeBoot\Network"] {
        keys(Hive::Machine, format!(r"{control}\{list}"), false);
    }
    out.extend(HIVES.map(Spot::Extensions));
    let mut values = |hive, path: String| out.push(Spot::Values(hive, path));
    histories().into_iter().for_each(|path| values(Hive::User, path));
    values(Hive::User, "Environment".into());
    values(Hive::Machine, format!(r"{control}\Control\Session Manager\Environment"));
    values(Hive::Machine, format!(r"{control}\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules"));
    for hive in HIVES {
        for view in VIEWS {
            let lists = [
                r"Microsoft\Windows\CurrentVersion\Run", r"Microsoft\Windows\CurrentVersion\RunOnce", r"Microsoft\Windows\CurrentVersion\SharedDLLs",
                r"Microsoft\Windows\CurrentVersion\Shell Extensions\Approved", r"Microsoft\Windows\CurrentVersion\Explorer\ShellExecuteHooks",
                r"Microsoft\Windows\Help", r"Microsoft\Windows\HTML Help", r"Microsoft\Windows NT\CurrentVersion\Fonts", "RegisteredApplications",
                r"ODBC\ODBC.INI\ODBC Data Sources", r"ODBC\ODBCINST.INI\ODBC Drivers",
            ];
            lists.iter().for_each(|list| values(hive, format!(r"SOFTWARE\{view}{list}")));
            list_keys(hive, &format!(r"SOFTWARE\{view}{BROWSER_FEATURES}")).iter().for_each(|k| values(hive, k.as_str().into()));
        }
        for list in ["Run", "Run32", "StartupFolder"] {
            values(hive, format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{list}"));
        }
    }
}

/// Everything that is in these places now, with its names.
pub struct Shot {
    taken: u64,
    there: Vec<(Item, bool)>,
    unread: Vec<String>,
}

impl Shot {
    pub fn take(folders: &Folders) -> Shot {
        let taken = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let lines = crate::parallel(&spots(folders), |spots| {
            let mut out = Vec::new();
            spots.iter().for_each(|s| s.read(&mut out));
            out
        });
        let mut shot = Shot { taken: u64::try_from(taken).unwrap_or(u64::MAX), there: vec![], unread: vec![] };
        for line in lines {
            match line {
                Line::There(item, inner) => shot.there.push((item, inner)),
                Line::Unread(place) => shot.unread.push(place),
            }
        }
        shot
    }

    pub fn photo(&self) -> Photo {
        let there = self.there.iter().map(|(item, _)| number_of(item));
        let mut seen: Vec<u64> = there.chain(self.unread.iter().map(|p| number_of_unread(p))).collect();
        seen.sort_unstable();
        seen.dedup();
        Photo { taken: self.taken, seen }
    }
}

/// What remains of a `Shot`: enough to say whether something was there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Photo {
    /// In thousandths of a second since 1970.
    pub taken: u64,
    seen: Vec<u64>,
}

impl Photo {
    pub fn count(&self) -> usize {
        self.seen.len()
    }

    /// False only when it certainly was not there.
    fn may_have(&self, item: &Item) -> bool {
        let has = |n: u64| self.seen.binary_search(&n).is_ok();
        has(number_of(item)) || has(number_of_unread(&place_of(item)))
    }

    /// True when it is not much older than `now`.
    pub fn is_fresh_at(&self, now: u64) -> bool {
        self.taken <= now && now <= self.taken + LONGEST_INSTALL
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let numbers = std::iter::once(&self.taken).chain(&self.seen).flat_map(|n| n.to_le_bytes());
        START.iter().copied().chain(numbers).collect()
    }

    /// Nothing for a damaged file.
    pub fn from_bytes(raw: &[u8]) -> Option<Photo> {
        let rest = raw.strip_prefix(START)?;
        let (numbers, []) = rest.as_chunks::<8>() else { return None };
        let mut numbers = numbers.iter().map(|n| u64::from_le_bytes(*n));
        let photo = Photo { taken: numbers.next()?, seen: numbers.collect() };
        photo.seen.is_sorted().then_some(photo)
    }
}

/// The photos from before an installation or a removal.
#[derive(Clone, Debug, Default)]
pub struct Before {
    /// From the last quiet moment.
    pub calm: Option<Photo>,
    /// From the moment an installer or uninstaller seemed to start. It may have
    /// been faster.
    pub begin: Option<Photo>,
}

impl Before {
    /// `clock` says when an item was made or last changed, if it says so at all.
    /// `end` is when the app's entry in the list of installed apps was written, or
    /// when we found that it is gone.
    fn is_new(&self, item: &Item, end: u64, clock: impl Fn(&Item) -> Option<u64>, was_busy: impl Fn(u64) -> bool) -> bool {
        // A photo from before another installation says nothing about this one.
        let begin = self.begin.as_ref().filter(|b| b.is_fresh_at(end + 2 * MINUTE));
        if begin.is_some_and(|b| !b.may_have(item)) {
            return true;
        }
        let Some(calm) = self.calm.as_ref().filter(|c| !c.may_have(item)) else { return false };
        match (clock(item), begin) {
            (Some(at), Some(begin)) => at + 2 * MINUTE >= begin.taken,
            (Some(at), None) => was_busy(at),
            (None, _) => calm.is_fresh_at(end + 2 * MINUTE),
        }
    }
}

/// When an item was made, or when it last changed.
fn clock(item: &Item) -> Option<u64> {
    let Item::Value(key, name) = item else { return made_or_written(item) };
    if !is_history_list(key) {
        return made_or_written(item);
    }
    // These lists change all the time, so the list's own clock says nothing. Some
    // entries hold the moment when the program was last started.
    let Data::Other(raw) = Key::open(key).ok()?.get("", name)? else { return None };
    to_millis(u64::from_le_bytes(raw.get(60..68)?.try_into().ok()?))
}

fn stem(file: &WinPath) -> &str {
    file.name().rsplit_once('.').map_or(file.name(), |(stem, _)| stem)
}

/// The name an item goes by, for comparing it with apps and makers.
pub(crate) fn own_name(item: &Item) -> &str {
    match item {
        Item::Folder(p) | Item::PathPart(_, p) => p.name(),
        Item::File(p) => stem(p),
        Item::Key(k) => k.name(),
        Item::Value(_, name) => name,
        Item::Service(name) => name,
        Item::Package(name) => name.split('_').next().unwrap_or_default(),
        Item::Task(name) => name.rsplit('\\').next().unwrap_or_default(),
    }
}

/// Windows gives some shortcuts a number and keeps their history under it.
fn is_of_a_shortcut(item: &Item) -> bool {
    shortcut_number(item).is_some()
}

fn shortcut_number(item: &Item) -> Option<String> {
    let Item::Value(key, name) = item else { return None };
    let is_number = |name: &String| name.starts_with("Microsoft.AutoGenerated.");
    [name.clone(), unscramble(name)].into_iter().find(is_number).filter(|_| is_history_list(key))
}

/// Windows adds things of its own at any time.
fn sounds_like_windows(name: &str) -> bool {
    let name = name.trim_start_matches(['.', '{']).to_ascii_lowercase();
    ["microsoft", "windows.", "appx", "ms-", "msedge", "onedrive"].iter().any(|w| name.starts_with(w))
}

impl Pc {
    /// True for the history of a shortcut that is not in the Start menu any more.
    pub(crate) fn is_of_a_gone_shortcut(&self, item: &Item) -> bool {
        let numbers = || crate::start_menu::read().into_iter().map(|(id, _)| id.to_lowercase()).collect::<HashSet<String>>();
        shortcut_number(item).is_some_and(|number| {
            let now = self.numbers.get_or_init(numbers);
            // Without a list, nobody knows.
            !now.is_empty() && !now.contains(&number.to_lowercase())
        })
    }

    /// What appeared while this app was being installed, and is nobody else's as
    /// far as we can tell. `now` was taken right after the installation.
    pub fn arrived(&self, known: &Known, now: &Shot, before: &Before) -> Vec<Claim> {
        let Some(listed) = to_millis(known.installed.changed) else { return vec![] };
        self.news(known, now, false, |item| before.is_new(item, listed, clock, |at| was_installing(known, at)))
    }

    /// What appeared while this app was being removed. Uninstallers make notes too,
    /// and some switch off entries in the registry by writing empty ones.
    pub fn arrived_at_the_end(&self, known: &Known, now: &Shot, before: &Before) -> Vec<Claim> {
        let is_recent = |at: u64| at + LONGEST_REMOVAL >= now.taken;
        self.news(known, now, true, |item| before.is_new(item, now.taken, clock, is_recent) && clock(item).is_none_or(is_recent))
    }

    /// The new things that can be this app's.
    fn news(&self, known: &Known, now: &Shot, at_the_end: bool, is_new: impl Fn(&Item) -> bool) -> Vec<Claim> {
        let app = &known.installed.app;
        if !matches!(known.installed.source, Source::Desktop { .. }) {
            return vec![];
        }
        // What is certain already needs no weaker sign.
        let certain: HashSet<&Item> = known.claims.iter().filter(|c| c.evidence.strength() == Strength::Proof).map(|c| &c.item).collect();
        // For a file extension it also matters whether another app was set there before.
        let is_certain = |item: &Item| certain.contains(item) && !Places::is_part_of_extension(item) && !Places::is_slot(item);
        let is_own = |item: &Item| is_certain(item) || item.path().is_some_and(|p| app.folders.iter().any(|f| p.is_same_or_inside(f)));
        let is_makers = |name: &str| known.makers.iter().chain(&known.names).any(|n| same_name(n, name) || starts_with_name(n, name));
        // A new folder inside `Bar` is Bar's, whoever is being installed.
        let is_in_own = |item: &Item| match item {
            Item::Folder(p) | Item::File(p) => p.parent().is_some_and(|p| is_makers(p.name())),
            Item::Key(k) => k.parent().is_some_and(|k| is_makers(k.name())),
            _ => false,
        };
        let targets: HashMap<&Item, &WinPath> = self.registrations.iter().map(|r| (&r.item, &r.target)).collect();
        let identities: HashSet<Item> = crate::naming::identities(known).into_iter().collect();
        // Windows remembers every program that was started. One that still exists
        // is somebody else's, because what leads to the app's own is known already.
        let is_others_history = |item: &Item| match (item, targets.get(item)) {
            (Item::Value(key, _), _) if !is_history_list(key) => false,
            (Item::Value(..), Some(file)) => file_presence(file).0 != Presence::Missing,
            (Item::Value(..), None) => !identities.contains(item),
            _ => false,
        };
        let name_of = |item: &Item| match (item, targets.get(item)) {
            (Item::Value(key, _), Some(file)) if is_history_list(key) => stem(file).to_string(),
            _ => own_name(item).to_string(),
        };
        // The package manager's folder is not the app's.
        let is_for_tools = |item: &Item| item.path().is_some_and(|p| self.folders.places.holds_other_tools(p));
        let is_by_microsoft = |file: &WinPath| {
            // Components written in .NET are all run by this one.
            !file.name().eq_ignore_ascii_case("mscoree.dll") && crate::version::names(file.as_str().as_ref()).1.to_lowercase().starts_with("microsoft")
        };
        let is_in_windows = |p: &WinPath| self.folders.places.windows.iter().any(|w| p.is_inside(w));
        let is_windows = |item: &Item| {
            let file = match item {
                Item::File(path) if is_in_windows(path) => Some(path),
                _ => targets.get(item).copied(),
            };
            // Windows brings services that it only sets up when somebody wants them.
            let is_a_part = matches!(item, Item::Service(_)) && file.is_some_and(|f| is_in_windows(f) && !f.key().ends_with(".SYS") && file_presence(f).0 == Presence::Missing);
            sounds_like_windows(&name_of(item)) || is_a_part || file.is_some_and(is_by_microsoft)
        };
        // A number says nothing, but whose shortcuts came at that moment does.
        let is_link_place = |item: &Item| item.path().is_some_and(|p| self.folders.places.shortcuts.iter().chain(&self.folders.places.desktops).any(|m| p.is_inside(m)));
        let new_links: Vec<&Item> = now.there.iter().map(|(item, _)| item).filter(|item| is_link_place(item) && is_new(item)).collect();
        let leads_in = |r: &&Registration| app.folders.iter().any(|f| r.target.is_same_or_inside(f));
        let behind_links: Vec<&Registration> = self.registrations.iter().filter(|r| new_links.iter().any(|link| link.covers(&r.item))).collect();
        // Some lead to a tool of Windows or to a web page as well.
        let is_foreign_link = |r: &&&Registration| !leads_in(*r) && !is_in_windows(&r.target);
        let only_own_links = behind_links.iter().any(leads_in) && !behind_links.iter().any(|r| is_foreign_link(&r));
        let made_by_microsoft = app.publisher.to_lowercase().starts_with("microsoft");
        let may_be = |item: &Item| {
            // Whether an extension's key is for this app alone, or a link type is
            // empty, is seen when it is checked.
            let (only_own_types, is_empty) = (Places::is_part_of_extension(item), Places::is_entry(item));
            let facts = Facts { presence: Presence::Present, only_own_types, is_empty, ..Default::default() };
            let claim = Claim::new(item.clone(), Evidence::SeenArriving);
            judge(app, item, std::slice::from_ref(&claim), &facts, &self.world).rating != Rating::Keep
        };
        let news = now.there.iter().filter(|(item, inner)| is_new(item) && !is_own(item) && (!inner || is_in_own(item)));
        let ours = news.map(|(item, _)| item).filter(|item| {
            if is_of_a_shortcut(item) {
                return only_own_links || (at_the_end && self.is_of_a_gone_shortcut(item));
            }
            let is_foreign = self.is_named_after_another(app, &name_of(item)) || (!made_by_microsoft && is_windows(item));
            !is_foreign && !is_others_history(item) && !is_for_tools(item) && may_be(item)
        });
        let signs = |item: &Item| {
            let with = (only_own_links && is_of_a_shortcut(item)).then(|| Claim { trusted: false, ..Claim::new(item.clone(), Evidence::GoesWith) });
            std::iter::once(Claim::new(item.clone(), Evidence::SeenArriving)).chain(with)
        };
        ours.take(MOST).flat_map(signs).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(path: &str) -> Item {
        Item::Folder(WinPath::parse(path).unwrap())
    }

    fn key(path: &str) -> Item {
        Item::Key(RegPath::new(Hive::User, path).unwrap())
    }

    fn photo(taken: u64, items: &[Item], unread: &[&str]) -> Photo {
        let there = items.iter().map(|i| (i.clone(), false)).collect();
        Shot { taken, there, unread: unread.iter().map(|u| u.to_string()).collect() }.photo()
    }

    #[test]
    fn a_photo_survives_the_disk_and_damage_is_noticed() {
        let old = photo(5, &[folder(r"C:\Foo"), key(r"Software\Foo"), Item::Task(r"\Foo".into())], &[]);
        let raw = old.to_bytes();
        assert_eq!(Photo::from_bytes(&raw), Some(old.clone()));
        assert!(old.may_have(&folder(r"c:\FOO")) && !old.may_have(&folder(r"C:\Bar")) && !old.may_have(&Item::Service("Foo".into())));
        for damaged in [&raw[..raw.len() - 1], &raw[..8], &b""[..], &b"something else"[..]] {
            assert_eq!(Photo::from_bytes(damaged), None);
        }
    }

    #[test]
    fn unreadable_is_not_missing() {
        let old = photo(5, &[], &[r"C:\LOCKED", "tasks"]);
        assert!(old.may_have(&folder(r"C:\Locked\Foo")) && old.may_have(&Item::Task(r"\Foo".into())));
        assert!(!old.may_have(&folder(r"C:\Open\Foo")));
    }

    #[test]
    fn what_counts_as_new() {
        const START: u64 = 1_000 * MINUTE;
        let (old, fast, odd) = (folder(r"C:\Old"), folder(r"C:\Fast"), folder(r"C:\Odd"));
        let calm = |taken| Some(photo(taken, std::slice::from_ref(&old), &[]));
        // The installer had made one folder before the photo was ready.
        let begin = Some(photo(START, &[old.clone(), fast.clone()], &[]));
        let is_new = |before: &Before, item: &Item, clock: Option<u64>| {
            before.is_new(item, START + MINUTE, |_| clock, |at| at.abs_diff(START) < 10 * MINUTE)
        };
        let both = Before { calm: calm(START - 600 * MINUTE), begin: begin.clone() };
        assert!(is_new(&both, &odd, None) && is_new(&both, &fast, Some(START - 1)));
        assert!(!is_new(&both, &old, Some(START)), "it was there all the time");
        assert!(!is_new(&both, &fast, Some(START - 30 * MINUTE)), "made between the two photos, long before");
        assert!(!is_new(&both, &fast, None), "nobody knows when");
        // Nothing was noticed at the start.
        let only_calm = Before { calm: calm(START - 600 * MINUTE), begin: None };
        assert!(is_new(&only_calm, &odd, Some(START)) && !is_new(&only_calm, &odd, Some(START - 60 * MINUTE)) && !is_new(&only_calm, &odd, None));
        assert!(is_new(&Before { calm: calm(START - MINUTE), begin: None }, &odd, None));
        // A photo from the start of another installation, hours ago.
        let stale = Before { calm: None, begin: Some(photo(START - 200 * MINUTE, &[], &[])) };
        assert!(!is_new(&stale, &odd, Some(START)) && !is_new(&Before::default(), &odd, Some(START)));
    }
}
