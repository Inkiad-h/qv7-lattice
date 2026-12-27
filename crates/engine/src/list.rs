//! Reads the list of apps, with where each came from and when it was last used.
use crate::app::{App, Origin};
use crate::games;
use crate::packages::{self, Info};
use crate::used::Used;
use crate::when::Day;
use crate::winget::{self, Noted};
use crate::losses;
use rules::{Hive, WinPath};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::UNIX_EPOCH;
use win::{Folders, Installed, Key, Source};

/// How an app can be installed again.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Again {
    Winget(String),
    /// A family name.
    Store(String),
    Steam(u64),
}

/// An app, and what is needed to work with it.
#[derive(Clone, Debug)]
pub struct Listed {
    pub app: App,
    pub installed: Installed,
    pub again: Option<Again>,
    /// Where its logo is, for Store apps.
    pub logo: Option<std::path::PathBuf>,
}

pub struct List {
    pub apps: Vec<Listed>,
    /// False when Windows did not let us read everything.
    pub complete: bool,
}

/// Everything that is read once for all apps.
struct World {
    packages: HashMap<String, Info>,
    preinstalled: HashSet<String>,
    winget: Vec<Noted>,
    epic: Vec<(WinPath, u64)>,
    used: Used,
    /// When Windows was set up on this PC.
    begin: Option<Day>,
}

/// The first day of this Windows. A large update sets the date anew and keeps the
/// old one elsewhere, so the oldest counts.
fn first_day() -> Option<Day> {
    let date = |key: &Key| key.number("", "InstallDate").filter(|d| *d > 0);
    let now = Key::open_at(Hive::Machine, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").ok().and_then(|k| date(&k));
    let setup = Key::open_at(Hive::Machine, r"SYSTEM\Setup").ok();
    let before = setup.iter().flat_map(|s| s.names().into_iter().filter(|n| n.starts_with("Source OS")).filter_map(|n| date(&s.sub(&n).ok()?)));
    before.chain(now).min().map(|seconds| Day::of(seconds.into()))
}

fn made(folder: &WinPath) -> Option<Day> {
    let time = std::fs::metadata(folder.as_str()).ok()?.created().ok()?;
    Some(Day::of(time.duration_since(UNIX_EPOCH).ok()?.as_secs()))
}

impl World {
    fn desktop(&self, installed: &Installed) -> Listed {
        let Source::Desktop { key, uninstall, .. } = &installed.source else { return self.store(installed) };
        let entry = Key::open(key).ok();
        let text = |name: &str| entry.as_ref().and_then(|e| e.text("", name));
        let own = &installed.app.folders;
        let mut size = entry.as_ref().and_then(|e| e.number("", "EstimatedSize")).filter(|kb| *kb > 0).map(|kb| u64::from(kb) << 10);
        let mut day = text("InstallDate").and_then(|t| Day::from_installer(&t)).or_else(|| own.iter().filter_map(made).min());
        let mut used = self.used.in_folders(own);
        let (mut again, mut origin) = (None, None);

        let of_winget = self.winget.iter().find(|n| n.key == key.name().to_lowercase());
        let portable = text("WinGetPackageIdentifier");
        if let Some(number) = games::steam_number(key.name(), uninstall) {
            origin = Some(Origin::Steam);
            again = Some(Again::Steam(number));
            if let Some(game) = own.iter().find_map(|f| games::steam_game(f, number)) {
                size = game.bytes.or(size);
                // Steam starts its games itself, so Windows does not notice.
                used = game.played.max(used);
                day = day.or(game.updated.map(Day::of));
            }
        } else if let Some((_, bytes)) = self.epic.iter().find(|(folder, _)| own.contains(folder)) {
            origin = Some(Origin::Epic);
            size = Some(*bytes).filter(|b| *b > 0).or(size);
            // Epic starts its games itself and does not say when.
            used = None;
        } else if let Some(package) = portable.or_else(|| of_winget.map(|n| n.package.clone())) {
            origin = Some(if of_winget.is_some_and(|n| n.is_from_store) { Origin::Store } else { Origin::Winget });
            again = Some(Again::Winget(package));
        } else if let (Some(day), Some(begin)) = (day, self.begin) {
            // On the first days, the maker of the PC may have done it, or a company.
            // After that, nothing but a file of its own sets up a desktop app.
            origin = (day.0 > begin.0 + 2).then_some(Origin::Website);
        }
        Listed {
            app: App {
                id: installed.app.id.clone(),
                name: installed.app.name.clone(),
                maker: installed.app.publisher.clone(),
                version: installed.app.version.clone(),
                origin: origin.unwrap_or_default(),
                installed: day,
                used: used.map(Day::of),
                size,
                data: None,
                loss: None,
            },
            installed: installed.clone(),
            again,
            logo: None,
        }
    }

    fn store(&self, installed: &Installed) -> Listed {
        let Source::Store { family } = &installed.source else { return self.desktop(installed) };
        let small = family.to_lowercase();
        let info = self.packages.get(&small).cloned().unwrap_or_default();
        let from_winget = self.winget.iter().find(|n| n.key == small);
        let is_preinstalled = self.preinstalled.contains(&small);
        let origin = match from_winget {
            _ if is_preinstalled => Origin::Preinstalled,
            Some(noted) if !noted.is_from_store => Origin::Winget,
            _ if info.is_from_store => Origin::Store,
            _ if self.packages.contains_key(&small) => Origin::Website,
            _ => Origin::Unknown,
        };
        let again = match (origin, from_winget) {
            (_, Some(noted)) => Some(Again::Winget(noted.package.clone())),
            (Origin::Store | Origin::Preinstalled, None) if info.is_from_store => Some(Again::Store(family.clone())),
            _ => None,
        };
        let name = if info.name.is_empty() { installed.app.name.clone() } else { info.name };
        Listed {
            app: App {
                id: installed.app.id.clone(),
                loss: is_preinstalled.then(|| losses::of(family, &info.maker)),
                name,
                maker: info.maker,
                version: installed.app.version.clone(),
                origin,
                installed: packages::installed_at(family).map(Day::of).or_else(|| installed.app.folders.iter().filter_map(made).max()),
                used: self.used.of_family(family).max(self.used.in_folders(&installed.app.folders)).map(Day::of),
                size: None,
                data: None,
            },
            logo: info.logo.and_then(|l| packages::best_picture(&l, installed.app.folders.first()?)),
            installed: installed.clone(),
            again,
        }
    }

    /// Whether the user should see it at all.
    fn is_shown(&self, installed: &Installed) -> bool {
        if installed.hidden || installed.helper {
            return false;
        }
        match &installed.source {
            Source::Desktop { .. } => true,
            // Without an answer from Windows, everything is shown.
            Source::Store { family } if self.packages.is_empty() => !packages::is_needed(family),
            Source::Store { family } => self.packages.get(&family.to_lowercase()).is_some_and(|i| !i.is_system),
        }
    }
}

impl List {
    pub fn read() -> List {
        let folders = Folders::find();
        std::thread::scope(|s| {
            let folders = &folders;
            let installed = s.spawn(|| win::installed_in(folders, &win::UNINSTALL_KEYS));
            let packages = s.spawn(packages::read);
            let used = s.spawn(|| Used::read(folders));
            let winget = s.spawn(|| winget::noted(folders));
            let (epic, preinstalled, begin) = (games::epic_games(folders), packages::preinstalled(), first_day());
            // A part that fails only means that less is known.
            let (all, complete) = installed.join().unwrap_or_default();
            let world = World {
                packages: packages.join().unwrap_or_default(),
                preinstalled,
                winget: winget.join().unwrap_or_default(),
                epic,
                used: used.join().unwrap_or_default(),
                begin,
            };
            let apps = all.iter().filter(|i| world.is_shown(i)).map(|i| world.desktop(i)).collect();
            List { apps, complete }
        })
    }
}

/// What is really on the disk, when it can be the whole app. Some apps name only a
/// part of their folders.
pub fn size_of(estimate: Option<u64>, measured: Option<u64>) -> Option<u64> {
    match (estimate, measured) {
        (Some(e), Some(m)) if m.saturating_mul(4) < e => Some(e),
        (estimate, measured) => measured.filter(|m| *m > 0).or(estimate),
    }
}

/// The folder to show for an app.
pub fn folder_of(installed: &Installed) -> Option<&WinPath> {
    installed.app.folders.iter().find(|f| Path::new(f.as_str()).is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_pc() {
        let start = std::time::Instant::now();
        let list = List::read();
        println!("{} apps in {} ms", list.apps.len(), start.elapsed().as_millis());
        for l in &list.apps {
            println!("{:?} | {} | {:?} | used {:?} | {:?} | {:?}", l.app.origin, l.app.name, l.app.installed.map(Day::short), l.app.used.map(Day::short), l.app.size, l.again);
        }
        assert!(list.complete && !list.apps.is_empty());
        assert!(list.apps.iter().all(|l| !l.app.name.is_empty()));
    }

    #[test]
    fn the_better_size() {
        assert_eq!(size_of(Some(100), Some(90)), Some(90));
        assert_eq!(size_of(Some(100), Some(10)), Some(100));
        assert_eq!(size_of(None, Some(0)), None);
        assert_eq!(size_of(Some(5), None), Some(5));
    }
}
