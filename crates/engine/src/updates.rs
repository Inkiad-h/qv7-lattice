//! Newer versions of the installed apps, as far as winget knows them. Nothing in
//! here is asked before the user has turned it on.
use crate::Work;
use crate::app::{App, Origin};
use crate::keep::Shelf;
use crate::list::Listed;
use crate::when;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use win::Source;
use winget::{Newer, Winget};

pub use winget::{Ended, STOPPED, Step};

const DAY: u64 = 86_400;
const FILE: &str = "updates.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The same as in the list of apps.
    pub app_id: String,
    /// Winget's name for it.
    pub package: String,
    pub from: String,
    pub to: String,
    /// The version in the list when this was found. When it is another one now, the
    /// app was updated in some other way.
    pub listed: String,
}

/// What the last look has found, and what the user does not want to hear about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// Seconds since 1970. Zero when nobody has looked yet.
    pub looked: u64,
    found: Vec<Update>,
    /// By package: the version that is not wanted.
    skipped: BTreeMap<String, String>,
    never: BTreeSet<String>,
}

impl Updates {
    /// Those that the user should see, for apps that are still there.
    pub fn shown<'a>(&'a self, all: &'a [App]) -> impl Iterator<Item = (&'a Update, &'a App)> {
        let is_wanted = |u: &&Update| !self.never.contains(&u.package) && self.skipped.get(&u.package) != Some(&u.to);
        self.found.iter().filter(is_wanted).filter_map(|u| Some((u, all.iter().find(|a| a.id == u.app_id && a.version == u.listed)?)))
    }

    pub fn of(looked: u64, found: Vec<Update>) -> Updates {
        Updates { looked, found, ..Default::default() }
    }

    pub fn is_due(&self) -> bool {
        // A clock that was set back must not stop it for years.
        !(self.looked..self.looked + DAY).contains(&when::now())
    }
}

/// Steam, Epic and the Store update their apps themselves.
fn is_ours(app: &Listed) -> bool {
    matches!(app.installed.source, Source::Desktop { .. }) && !matches!(app.app.origin, Origin::Store | Origin::Steam | Origin::Epic)
}

fn key_of(app: &Listed) -> String {
    if let Source::Desktop { key, .. } = &app.installed.source { key.name().to_lowercase() } else { String::new() }
}

/// What winget calls the installed apps, by their id in our list. Empty when winget
/// does not answer. Nothing about the PC is sent for this.
pub(crate) fn winget_names(all: &[Listed]) -> HashMap<String, String> {
    let known = Winget::open().and_then(|w| w.known()).unwrap_or_default();
    let named = |app: &Listed| known.iter().find(|(_, keys)| keys.contains(&key_of(app))).map(|(name, _)| (app.app.id.clone(), name.clone()));
    all.iter().filter(|l| is_ours(l)).filter_map(named).collect()
}

fn matched(newer: Vec<Newer>, all: &[Listed]) -> Vec<Update> {
    let mut out: Vec<Update> = Vec::new();
    for one in newer {
        let Some(app) = all.iter().find(|l| is_ours(l) && one.keys.contains(&key_of(l))) else { continue };
        // Some packages hold the same app. The first one is as good as the others.
        if out.iter().all(|u| u.app_id != app.app.id) {
            out.push(Update { app_id: app.app.id.clone(), package: one.package, from: one.from, to: one.to, listed: app.app.version.clone() });
        }
    }
    out
}

impl Shelf {
    pub fn updates(&self) -> Updates {
        self.read(FILE).unwrap_or_default()
    }

    fn change_updates(&self, change: impl FnOnce(&mut Updates)) -> Updates {
        let mut all = self.updates();
        change(&mut all);
        // If it cannot be written, it holds as long as the window is open.
        _ = self.save(FILE, &all);
        all
    }

    /// Not this version, but the next one.
    pub fn skip_update(&self, update: &Update) -> Updates {
        self.change_updates(|all| _ = all.skipped.insert(update.package.clone(), update.to.clone()))
    }

    pub fn never_update(&self, update: &Update) -> Updates {
        self.change_updates(|all| _ = all.never.insert(update.package.clone()))
    }

    /// How many apps or versions are left out because the user said so.
    pub fn allow_all_updates(&self) -> Updates {
        self.change_updates(|all| {
            all.skipped.clear();
            all.never.clear();
        })
    }
}

impl Updates {
    pub fn left_out(&self) -> usize {
        self.never.len() + self.skipped.keys().filter(|p| !self.never.contains(*p)).count()
    }
}

impl Work {
    /// Asks winget. This may take a while, because it loads its list.
    pub fn look_for_updates(&self, all: &[Listed], stop: &AtomicBool) -> Result<Updates, String> {
        let newer = Winget::open()?.newer(&|| !stop.load(Ordering::Relaxed))?;
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let found = matched(newer, all);
        Ok(self.shelf.change_updates(|u| (u.looked, u.found) = (when::now(), found)))
    }

    /// Installs the newer version over the old one.
    pub fn update(&self, update: &Update, stop: &AtomicBool, tell: &dyn Fn(Step)) -> Result<Ended, String> {
        let ended = Winget::open()?.update(&update.package, stop, tell)?;
        self.read_anew();
        self.shelf.change_updates(|u| u.found.retain(|f| f.package != update.package));
        Ok(ended)
    }
}

/// Opens the page that says what is new.
pub fn show_news(update: &Update) -> Result<(), String> {
    let page = Winget::open()?.news(&update.package)?.ok_or("Its maker does not say what is new.")?;
    crate::run::show(&page).map_err(|p| p.sentence())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rules::{Hive, RegPath};
    use win::Installed;

    fn listed(name: &str, version: &str, origin: Origin) -> Listed {
        let key = RegPath::new(Hive::User, &format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{name}")).unwrap();
        let app = rules::App { id: name.into(), name: name.into(), version: version.into(), ..Default::default() };
        let source = Source::Desktop { key, uninstall: String::new(), msi_product: None };
        Listed { app: App { id: name.into(), version: version.into(), origin, ..Default::default() }, installed: Installed { app, source, hidden: false, changed: 0, helper: false }, again: None, logo: None }
    }

    #[test]
    fn only_what_is_wanted_is_shown() {
        let newer = |package: &str, key: &str| Newer { package: package.into(), name: key.into(), from: "1".into(), to: "2".into(), keys: vec![key.to_lowercase()] };
        let mut all = vec![listed("Lamp", "1.0", Origin::Website), listed("Game", "1.0", Origin::Steam), listed("Book", "1.0", Origin::Unknown)];
        let found = matched(vec![newer("Paper.Lamp", "Lamp"), newer("Paper.Lamp.Beta", "Lamp"), newer("Big.Game", "Game"), newer("Old.Book", "Book"), newer("Not.Here", "x")], &all);
        assert_eq!(found.iter().map(|u| u.package.as_str()).collect::<Vec<_>>(), ["Paper.Lamp", "Old.Book"]);
        let shelf = Shelf::at(std::env::temp_dir().join(format!("ocd-updates-{}", std::process::id())));
        assert!(shelf.updates().is_due());
        let kept = shelf.change_updates(|u| (u.looked, u.found) = (when::now(), found.clone()));
        assert!(!kept.is_due() && kept == shelf.updates());
        let names = |u: &Updates, all: &[Listed]| u.shown(&all.iter().map(|l| l.app.clone()).collect::<Vec<_>>()).map(|(u, _)| u.app_id.clone()).collect::<Vec<_>>();
        assert_eq!(names(&shelf.skip_update(&found[0]), &all), ["Book"]);
        let later = shelf.change_updates(|u| u.found[0].to = "3".into());
        assert_eq!(names(&later, &all), ["Lamp", "Book"], "only that version was skipped");
        let never = shelf.never_update(&found[1]);
        assert_eq!((names(&never, &all), never.left_out()), (vec!["Lamp".to_string()], 2));
        all[0].app.version = "3.0".into();
        assert!(names(&never, &all).is_empty(), "it was updated by itself");
        assert_eq!(shelf.allow_all_updates().left_out(), 0);
        std::fs::remove_dir_all(shelf.folder()).unwrap();
    }
}
