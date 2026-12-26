//! Waits in the background and notices when an app is uninstalled, whether in
//! Windows Settings, in the Start menu or by the app itself. Then it has the
//! leftovers checked and hands them to the user. It never removes anything.
//!
//! It also notices when an app is installed, and what appears during that and
//! while an app is removed. Some leftovers say nothing about their app, so nobody
//! could know this later.
mod decide;
mod store;

pub use decide::{Action, Decider};
pub use store::{Remains, Review, Store};

use rules::{Hive, WinPath};
use std::time::{Duration, Instant};
use win::wait::{Changes, Spot, Woke};
use win::{Folders, Installed, installed_in};

/// Code name. For the real name, change this and the two `[[bin]]` names.
pub const NAME: &str = "OCD";

/// Held by the window while it uninstalls something itself. Until it has looked for
/// the leftovers, the catcher keeps quiet.
pub fn busy() -> String {
    format!(r"Local\{NAME}-uninstalling")
}

/// Held by the catcher as long as it runs.
pub fn watching() -> String {
    format!(r"Local\{NAME}-catcher")
}

/// Setting this event ends the catcher.
pub fn stop() -> String {
    format!(r"Local\{NAME}-catcher-stop")
}

/// Changes come in bursts. The list is read after a short pause.
const PAUSE: Duration = Duration::from_millis(1500);
const LONGEST_PAUSE: Duration = Duration::from_secs(10);
/// An app that was removed may keep running. It gets this long to end.
const GOODBYE: Duration = Duration::from_secs(60);
/// Installers show several signs. Only the first one starts something, until the
/// installation has ended in the list of apps or this much time has passed.
const ONE_INSTALL: Duration = Duration::from_secs(15 * 60);
/// After this pause without any installer at work, a sign belongs to a new one.
const ONE_BURST: Duration = Duration::from_secs(60);
/// How long after saving the shortcuts are read once more.
const LATER: Duration = Duration::from_secs(40);

/// The signs of one installation: when they began, when the last one came, and
/// whether an installer was at work then.
struct Burst {
    first: Duration,
    last: Duration,
    at_work: bool,
}

impl Burst {
    fn goes_on(&self, time: Duration, at_work: bool) -> bool {
        time < self.first + ONE_INSTALL && (time < self.last + ONE_BURST || (self.at_work && at_work))
    }
}

/// The places where Windows keeps the lists of installed apps.
pub fn spots(keys: &[(Hive, &str)]) -> Vec<Spot> {
    let (hive, path) = win::STORE_KEY;
    let store = Spot { hive, path: path.into(), deep: false };
    keys.iter().map(|(hive, path)| Spot { hive: *hive, path: (*path).into(), deep: true }).chain([store]).collect()
}

/// Where installers show themselves before they add anything else: the notes that
/// Windows Installer and others make when they start, and the first folder.
pub fn signs(folders: &Folders) -> (Vec<Spot>, Vec<WinPath>) {
    let key = |hive, path: &str| Spot { hive, path: path.into(), deep: false };
    let keys = vec![
        key(Hive::Machine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer"),
        key(Hive::Machine, r"SOFTWARE\Microsoft\RestartManager"),
        key(Hive::User, r"SOFTWARE\Microsoft\RestartManager"),
    ];
    let places = &folders.places;
    let drive = places.windows.iter().filter_map(|w| WinPath::parse(&format!(r"{}\", &w.as_str()[..2])));
    let programs = places.app_data.iter().filter_map(|a| a.join("Programs"));
    let new_folders = places.program_files.iter().chain(&places.program_data).chain(&places.app_data).cloned();
    (keys, new_folders.chain(programs).chain(drive).collect())
}

/// What the catcher needs from the outside.
pub struct Setup<'a> {
    pub folders: &'a Folders,
    pub keys: &'a [(Hive, &'a str)],
    /// Says whether an installer is running, or a program in these folders.
    pub at_work: &'a dyn Fn(&[WinPath]) -> bool,
    /// Does the heavy work for an action and says whether it succeeded.
    pub run: &'a dyn Fn(&Action) -> bool,
}

/// Runs until it is told to stop.
pub fn watch(store: &Store, changes: &mut Changes, setup: &Setup) {
    let start = Instant::now();
    let mut decider = Decider::new(store.index());
    // When to read the list again, and when the first change came.
    let mut read_at = Some(Duration::ZERO);
    let mut first_change = None;
    let mut burst: Option<Burst> = None;
    let mut links_at: Option<Duration> = None;
    loop {
        let time = start.elapsed();
        let mut wait = None;
        match read_at {
            Some(at) if time < at => wait = Some(at - time),
            Some(_) => {
                first_change = None;
                let (list, complete) = installed_in(setup.folders, setup.keys);
                // An app that could not be read is not an app that is gone.
                read_at = if complete { None } else { Some(time + LONGEST_PAUSE) };
                if complete {
                    decider.list(list, time);
                }
            }
            None => {}
        }
        if wait.is_none() && read_at.is_none() {
            let at_work = |gone: &[&Installed], waited: Duration| {
                let own: Vec<WinPath> = if waited < GOODBYE { gone.iter().flat_map(|i| i.app.folders.clone()).collect() } else { vec![] };
                (setup.at_work)(&own)
            };
            match decider.next(time, at_work) {
                Action::Wait(longest) => wait = Some(longest),
                action => {
                    if (setup.run)(&action) {
                        decider.done(&action, store.index(), start.elapsed());
                        if matches!(action, Action::Save { .. }) {
                            links_at = Some(start.elapsed() + LATER);
                        }
                        // The next sign belongs to something new.
                        burst = None;
                    } else {
                        decider.failed(start.elapsed());
                    }
                }
            }
        }
        // Only when there is nothing better to do.
        if let (Some(at), Some(longest)) = (links_at, wait) {
            let time = start.elapsed();
            if time >= at {
                (setup.run)(&Action::Links);
                links_at = None;
            } else {
                wait = Some(longest.min(at - time));
            }
        }
        match wait.map(|w| changes.wait(w)) {
            Some(Woke::Stop) => return,
            Some(Woke::Change) => {
                let time = start.elapsed();
                let first = *first_change.get_or_insert(time);
                read_at = Some((time + PAUSE).min(first + LONGEST_PAUSE));
            }
            Some(Woke::Begin) => {
                let time = start.elapsed();
                let at_work = (setup.at_work)(&[]);
                let first = burst.as_ref().filter(|b| b.goes_on(time, at_work)).map(|b| b.first);
                if first.is_none() {
                    // Without this photo, only the clocks tell what is new.
                    (setup.run)(&Action::Photo);
                }
                burst = Some(Burst { first: first.unwrap_or(time), last: time, at_work });
            }
            Some(Woke::Time) | None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_a_new_installation_begins() {
        let s = Duration::from_secs;
        let quiet = Burst { first: s(100), last: s(100), at_work: false };
        assert!(quiet.goes_on(s(130), true) && !quiet.goes_on(s(200), true), "an installer started after an odd sign");
        let busy = Burst { first: s(100), last: s(400), at_work: true };
        assert!(busy.goes_on(s(600), true) && !busy.goes_on(s(600), false) && !busy.goes_on(s(1100), true));
    }
}
