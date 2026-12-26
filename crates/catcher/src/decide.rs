//! Decides what a change in the list of installed apps means. An app that
//! disappears from the list may be uninstalled, or it may be in the middle of
//! an update. No Windows calls here, so every order of events can be tested.
use rules::{WinPath, same_name};
use std::collections::BTreeMap;
use std::time::Duration;
use win::Installed;

/// The list must stay the same this long before we believe it.
const QUIET: Duration = Duration::from_secs(6);
/// How often to look again while an installer is at work.
const LOOK_AGAIN: Duration = Duration::from_secs(3);
/// Then we stop waiting for it. A window left open must not block us forever.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// New and updated apps are saved after this pause. Updated ones not more often
/// than this, because some apps change their entry at every start.
const BEFORE_SAVING: Duration = Duration::from_secs(20);
const BETWEEN_SAVES: Duration = Duration::from_secs(5 * 60);
/// Apps make new files as they are used, so the records are renewed now and then.
const RENEW: Duration = Duration::from_secs(24 * 60 * 60);
const AFTER_FAILURE: Duration = Duration::from_secs(60);
const MOST_FAILURES: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing to do before this much time has passed or something changes.
    Wait(Duration),
    /// Save what is known about the installed apps. The named ones were replaced
    /// by another version, so their old records can go.
    Save { replaced: Vec<String> },
    /// These apps were uninstalled. Look for what they left.
    Check(Vec<String>),
    /// An installer seems to start. Note what there is before it adds anything.
    /// This comes straight from Windows' signs and not from the list of apps.
    Photo,
    /// Read the identities of all shortcuts again, some time after a new app was
    /// saved. Windows learns them later than we do.
    Links,
}

#[derive(Default)]
pub struct Decider {
    /// The apps we have records of, by id.
    saved: BTreeMap<String, Installed>,
    /// The apps that are installed now.
    now: Vec<Installed>,
    changed_at: Duration,
    /// When we first saw that something was gone.
    gone_since: Option<Duration>,
    saved_at: Option<Duration>,
    failures: u32,
    /// After a failure, nothing happens before this time.
    not_before: Duration,
}

pub(crate) fn is_replaced_by(old: &Installed, new: &Installed) -> bool {
    let near = |a: &WinPath, b: &WinPath| a.is_same_or_inside(b) || b.is_inside(a);
    same_name(&old.app.name, &new.app.name) || old.app.folders.iter().any(|a| new.app.folders.iter().any(|b| near(a, b)))
}

impl Decider {
    /// `saved` are the apps we have records of, from an earlier run too.
    pub fn new(saved: Vec<Installed>) -> Decider {
        Decider { saved: saved.into_iter().map(|i| (i.app.id.clone(), i)).collect(), ..Default::default() }
    }

    /// Takes a new, complete list of installed apps.
    pub fn list(&mut self, now: Vec<Installed>, time: Duration) {
        if self.now != now {
            self.now = now;
            self.changed_at = time;
            self.failures = 0;
        }
    }

    fn is_installed(&self, id: &str) -> bool {
        self.now.iter().any(|i| i.app.id == id)
    }

    /// The apps that disappeared.
    pub fn gone(&self) -> Vec<&Installed> {
        self.saved.values().filter(|i| !self.is_installed(&i.app.id)).collect()
    }

    fn has_news(&self) -> bool {
        self.now.iter().any(|i| !i.hidden && self.saved.get(&i.app.id) != Some(i))
    }

    /// `at_work` gets the apps that disappeared and how long we have waited for
    /// them. It says whether an installer or one of these apps is still running.
    pub fn next(&mut self, time: Duration, at_work: impl FnOnce(&[&Installed], Duration) -> bool) -> Action {
        if time < self.not_before {
            return Action::Wait(self.not_before - time);
        }
        let gone = self.gone();
        let quiet_for = time.saturating_sub(self.changed_at);
        if !gone.is_empty() {
            let since = self.gone_since.unwrap_or(time);
            if quiet_for < QUIET {
                self.gone_since = Some(since);
                return Action::Wait(QUIET - quiet_for);
            }
            let waited = time.saturating_sub(since);
            if waited < PATIENCE && at_work(&gone, waited) {
                self.gone_since = Some(since);
                return Action::Wait(LOOK_AGAIN);
            }
            // Only an entry we did not know can be the new version. Another
            // version that was already there is a different app.
            // There are no records of hidden entries, so they say nothing.
            let new: Vec<&Installed> = self.now.iter().filter(|i| !i.hidden && !self.saved.contains_key(&i.app.id)).collect();
            let (replaced, removed): (Vec<_>, Vec<_>) = gone.into_iter().partition(|old| new.iter().any(|n| is_replaced_by(old, n)));
            let ids = |list: Vec<&Installed>| list.iter().map(|i| i.app.id.clone()).collect::<Vec<_>>();
            return if removed.is_empty() { Action::Save { replaced: ids(replaced) } } else { Action::Check(ids(removed)) };
        }
        self.gone_since = None;
        let since_saving = self.saved_at.map(|at| time.saturating_sub(at));
        let until = |need: Duration, passed: Option<Duration>| passed.map_or(Duration::ZERO, |p| need.saturating_sub(p));
        let wait = if self.has_news() {
            // On the first run ever there is nothing to compare with, so begin at once.
            let settle = if self.saved.is_empty() { Duration::ZERO } else { until(BEFORE_SAVING, Some(quiet_for)) };
            let is_new = self.now.iter().any(|i| !i.hidden && !self.saved.contains_key(&i.app.id));
            if is_new { settle } else { settle.max(until(BETWEEN_SAVES, since_saving)) }
        } else {
            until(RENEW, since_saving)
        };
        if !wait.is_zero() {
            return Action::Wait(wait);
        }
        // Without any records an uninstall could not be noticed at all, so the
        // first save does not wait for anybody.
        if !self.saved.is_empty() && quiet_for < PATIENCE && at_work(&[], quiet_for) {
            return Action::Wait(BEFORE_SAVING);
        }
        Action::Save { replaced: vec![] }
    }

    /// The records were saved or an uninstalled app was dealt with. `saved` is
    /// what there are records of now.
    pub fn done(&mut self, action: &Action, saved: Vec<Installed>, time: Duration) {
        self.saved = Decider::new(saved).saved;
        self.failures = 0;
        self.gone_since = None;
        match action {
            Action::Save { .. } => self.saved_at = Some(time),
            // Never check the same app again and again.
            Action::Check(ids) if self.gone().iter().any(|i| ids.contains(&i.app.id)) => self.failed(time),
            _ => {}
        }
    }

    /// Tries again in a while, but not forever.
    pub fn failed(&mut self, time: Duration) {
        self.failures += 1;
        self.not_before = time + if self.failures < MOST_FAILURES { AFTER_FAILURE } else { RENEW };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rules::{App, Hive, RegPath};
    use win::Source;

    fn app(id: &str, name: &str, folder: &str) -> Installed {
        let key = RegPath::new(Hive::User, &format!(r"Software\Test\{id}")).unwrap();
        Installed {
            app: App { id: id.into(), name: name.into(), folders: WinPath::parse(folder).into_iter().collect(), ..Default::default() },
            source: Source::Desktop { key, uninstall: String::new(), msi_product: None },
            hidden: false,
            changed: 1,
            helper: false,
        }
    }

    fn foo() -> Installed {
        app("foo", "Foo 1.0", r"C:\Apps\Foo")
    }

    fn bar() -> Installed {
        app("bar", "Bar", r"C:\Apps\Bar")
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Found in the test lab: Notepad++ leaves its right-click helper package
    /// behind, in the same folder. That was taken for an update.
    #[test]
    fn a_hidden_helper_is_not_a_new_version() {
        let helper = Installed { hidden: true, helper: true, ..app("store foo", "Foo", r"C:\Apps\Foo") };
        let mut d = Decider::new(vec![foo(), bar()]);
        d.list(vec![helper, bar()], secs(0));
        assert!(matches!(run(&mut d, 0, 60, |_| false), Some((_, Action::Check(ids))) if ids == ["foo"]));
    }

    /// Runs the clock and gives the first thing to do that is not waiting.
    fn run(d: &mut Decider, from: u64, to: u64, at_work: impl Fn(u64) -> bool) -> Option<(u64, Action)> {
        let mut t = secs(from);
        while t <= secs(to) {
            match d.next(t, |_, _| at_work(t.as_secs())) {
                Action::Wait(d) => {
                    assert!(!d.is_zero(), "would spin");
                    t += d;
                }
                action => return Some((t.as_secs(), action)),
            }
        }
        None
    }

    fn settled() -> Decider {
        let mut d = Decider::new(vec![foo(), bar()]);
        d.list(vec![foo(), bar()], secs(0));
        d.done(&Action::Save { replaced: vec![] }, vec![foo(), bar()], secs(0));
        d
    }

    #[test]
    fn an_uninstall_is_noticed_soon() {
        let mut d = settled();
        d.list(vec![bar()], secs(100));
        assert_eq!(run(&mut d, 100, 200, |_| false), Some((106, Action::Check(vec!["foo".into()]))));
        d.done(&Action::Check(vec![]), vec![bar()], secs(110));
        assert_eq!(run(&mut d, 110, 10_000, |_| false), None);
    }

    #[test]
    fn it_waits_for_the_uninstaller_to_finish() {
        let mut d = settled();
        d.list(vec![bar()], secs(100));
        let (at, action) = run(&mut d, 100, 1000, |t| t < 160).unwrap();
        assert!((160..165).contains(&at) && matches!(action, Action::Check(_)));
        // But not forever.
        let mut d = settled();
        d.list(vec![bar()], secs(100));
        let (at, _) = run(&mut d, 100, 5000, |_| true).unwrap();
        assert!((700..710).contains(&at), "{at}");
    }

    #[test]
    fn an_update_under_the_same_id_is_no_uninstall() {
        let mut d = settled();
        d.list(vec![bar()], secs(100));
        assert!(matches!(d.next(secs(102), |_, _| false), Action::Wait(_)));
        let newer = Installed { changed: 2, ..foo() };
        d.list(vec![newer, bar()], secs(103));
        let (_, action) = run(&mut d, 103, 5000, |_| false).unwrap();
        assert_eq!(action, Action::Save { replaced: vec![] });
    }

    #[test]
    fn an_update_under_a_new_id_is_no_uninstall() {
        let newer = app("foo2", "Foo 2.0", r"C:\Elsewhere\Foo");
        for first_new in [true, false] {
            let mut d = settled();
            let between = if first_new { vec![foo(), bar(), newer.clone()] } else { vec![bar()] };
            d.list(between, secs(100));
            assert!(matches!(d.next(secs(101), |_, _| true), Action::Wait(_)));
            d.list(vec![bar(), newer.clone()], secs(104));
            let (_, action) = run(&mut d, 104, 1000, |_| false).unwrap();
            assert_eq!(action, Action::Save { replaced: vec!["foo".into()] });
        }
        // Also when it only keeps its folder and gets another name.
        let mut d = settled();
        d.list(vec![bar(), app("x", "Foobaz", r"C:\Apps\Foo")], secs(100));
        assert!(matches!(run(&mut d, 100, 1000, |_| false), Some((_, Action::Save { .. }))));
    }

    #[test]
    fn removing_one_of_two_known_versions_is_an_uninstall() {
        let (old, new) = (app("b4", "Blender 4.1", r"C:\B\4.1"), app("b5", "Blender 5.3", r"C:\B\5.3"));
        let mut d = Decider::new(vec![old, new.clone()]);
        d.list(vec![new], secs(0));
        assert_eq!(run(&mut d, 0, 100, |_| false), Some((6, Action::Check(vec!["b4".into()]))));
    }

    #[test]
    fn uninstalls_while_it_was_not_running_are_found_at_the_start() {
        let mut d = Decider::new(vec![foo(), bar()]);
        d.list(vec![bar()], secs(0));
        assert_eq!(run(&mut d, 0, 100, |_| false), Some((6, Action::Check(vec!["foo".into()]))));
    }

    #[test]
    fn several_uninstalls_together_give_one_answer() {
        let mut d = settled();
        d.list(vec![bar()], secs(100));
        assert!(matches!(d.next(secs(104), |_, _| false), Action::Wait(_)));
        d.list(vec![], secs(104));
        assert_eq!(run(&mut d, 104, 200, |_| false), Some((110, Action::Check(vec!["bar".into(), "foo".into()]))));
    }

    #[test]
    fn the_first_run_saves_at_once_and_reports_nothing() {
        let mut d = Decider::new(vec![]);
        d.list(vec![foo(), bar()], secs(0));
        assert_eq!(d.next(secs(0), |_, _| true), Action::Save { replaced: vec![] });
        d.done(&Action::Save { replaced: vec![] }, vec![foo(), bar()], secs(3));
        // Then it sleeps until the records are renewed.
        assert_eq!(d.next(secs(3), |_, _| false), Action::Wait(RENEW));
    }

    #[test]
    fn apps_that_change_their_entry_all_the_time_cost_little() {
        let mut d = settled();
        let mut saves = 0;
        for t in (1000..4600).step_by(30) {
            d.list(vec![Installed { changed: t, ..foo() }, bar()], secs(t));
            if let Some((at, action)) = run(&mut d, t, t + 29, |_| false) {
                saves += 1;
                let saved = d.now.clone();
                d.done(&action, saved, secs(at));
            }
        }
        assert!((1..=12).contains(&saves), "{saves} saves in an hour");
    }

    #[test]
    fn a_new_app_is_saved_soon_even_right_after_another() {
        let mut d = settled();
        d.list(vec![foo(), bar(), app("new", "New", r"C:\Apps\New")], secs(10));
        assert_eq!(run(&mut d, 10, 1000, |_| false), Some((30, Action::Save { replaced: vec![] })));
    }

    #[test]
    fn failures_are_tried_again_but_not_forever() {
        let mut d = settled();
        d.list(vec![bar()], secs(100));
        let mut tries = vec![];
        let mut t = 100;
        while let Some((at, _)) = run(&mut d, t, 5000, |_| false) {
            tries.push(at);
            d.failed(secs(at));
            t = at;
        }
        assert_eq!(tries, [106, 166, 226]);
        // A new change starts over, after the pause.
        assert_eq!(d.gone().len(), 1);
    }
}
