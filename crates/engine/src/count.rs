//! How much space every app takes: the program itself, and what it keeps elsewhere.
use crate::keep::Measured;
use crate::list::{Listed, size_of};
use crate::work::{Work, lock};
use crate::{details, measure, when};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// News arrives together, because the list is drawn again each time.
const TOGETHER: Duration = Duration::from_millis(250);
/// So little is lost when the user closes the window while it counts.
const SAVE: Duration = Duration::from_secs(5);

/// By the app's id.
pub type Sizes = HashMap<String, u64>;

#[derive(Clone, Debug, PartialEq)]
pub enum Counted {
    Programs(Sizes),
    AllPrograms,
    Data(Sizes),
}

/// Whether a count must stop. Asked from several threads.
type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

/// What is told at once, and which apps must be counted, those without any number first.
fn plan<'a>(apps: &'a [Listed], known: &HashMap<String, Measured>, anew: bool, now: u64) -> (Sizes, Vec<&'a Listed>) {
    let same = |a: &Listed| known.get(&a.app.id).filter(|m| m.version == a.app.version && m.changed == a.installed.changed);
    let ready = apps.iter().filter_map(|a| Some((a.app.id.clone(), same(a)?.bytes))).collect();
    let mut todo: Vec<&Listed> = apps.iter().filter(|a| anew || same(a).is_none_or(|m| m.is_old(now))).collect();
    todo.sort_by_key(|a| same(a).is_some());
    (ready, todo)
}

impl Work {
    /// Tells what is known from an earlier time, and then counts what is missing or
    /// old, or everything. Only the newest call goes on, so false means that another
    /// one has taken over.
    pub fn count(&self, apps: &[Listed], anew: bool, tell: &dyn Fn(Counted)) -> bool {
        let mine = self.counting.fetch_add(1, Ordering::Relaxed) + 1;
        let is_over = || self.counting.load(Ordering::Relaxed) != mine;
        // The one before stops soon, and has then written down what it knows.
        let _one = lock(&self.one_counts);
        let program = |app: &Listed, stop: Stop| size_of(app.app.size, measure::folders(&app.installed.app.folders, stop));
        if !self.count_part("sizes.json", apps, anew, &is_over, &program, &|s| tell(Counted::Programs(s))) {
            return false;
        }
        tell(Counted::AllPrograms);
        // It takes a moment to read, so only when something must be counted.
        let pc = OnceCell::new();
        let data = |app: &Listed, stop: Stop| {
            let pc: &Arc<win::Pc> = pc.get_or_init(|| self.recent_pc());
            let mut known = details::known_of(pc, &app.app.id)?.clone();
            self.fill(&mut known);
            pc.complete(&mut known);
            Some(details::data_of(app, pc, &known, stop))
        };
        self.count_part("data.json", apps, anew, &is_over, &data, &|s| tell(Counted::Data(s)))
    }

    fn count_part(&self, file: &str, apps: &[Listed], anew: bool, is_over: Stop, count: &dyn Fn(&Listed, Stop) -> Option<u64>, tell: &dyn Fn(Sizes)) -> bool {
        let mut known = self.shelf.measured(file);
        known.retain(|id, _| apps.iter().any(|a| a.app.id == *id));
        let (mut ready, todo) = plan(apps, &known, anew, when::now());
        tell(std::mem::take(&mut ready));
        let is_busy = || self.is_busy.load(Ordering::Relaxed);
        let stop = || is_over() || is_busy();
        let (mut told, mut saved) = (Instant::now(), Instant::now());
        for app in todo {
            let bytes = loop {
                // An open folder could be in the way of an uninstaller.
                while is_busy() && !is_over() {
                    std::thread::sleep(Duration::from_millis(200));
                }
                let bytes = count(app, &stop);
                if is_over() {
                    self.shelf.save_measured(file, &known);
                    return false;
                }
                // Otherwise it was cut short.
                if !is_busy() {
                    break bytes;
                }
            };
            let Some(bytes) = bytes else { continue };
            known.insert(app.app.id.clone(), Measured { version: app.app.version.clone(), changed: app.installed.changed, bytes, at: when::now() });
            ready.insert(app.app.id.clone(), bytes);
            if told.elapsed() > TOGETHER {
                told = Instant::now();
                tell(std::mem::take(&mut ready));
            }
            if saved.elapsed() > SAVE {
                saved = Instant::now();
                self.shelf.save_measured(file, &known);
            }
        }
        tell(ready);
        self.shelf.save_measured(file, &known);
        true
    }

    /// Its data has just been moved, so the old number says nothing.
    pub(crate) fn forget_data(&self, id: &str) {
        self.counting.fetch_add(1, Ordering::Relaxed);
        let _one = lock(&self.one_counts);
        let mut known = self.shelf.measured("data.json");
        if known.remove(id).is_some() {
            self.shelf.save_measured("data.json", &known);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use win::{Installed, Source};

    const DAY: u64 = 86_400;

    #[test]
    fn old_numbers_are_shown_and_counted_again() {
        let app = |id: &str| Listed {
            app: App { id: id.into(), version: "1".into(), ..Default::default() },
            installed: Installed { app: rules::App { id: id.into(), ..Default::default() }, source: Source::Store { family: "x".into() }, hidden: false, changed: 7, helper: false },
            again: None,
            logo: None,
        };
        let apps = ["fresh", "old", "updated", "new"].map(app);
        let now = 100 * DAY;
        let note = |version: &str, at| Measured { version: version.into(), changed: 7, bytes: 5, at };
        let known = HashMap::from([("fresh".into(), note("1", now - DAY)), ("old".into(), note("1", now - 4 * DAY)), ("updated".into(), note("0", now))]);
        let ids = |list: &[&Listed]| list.iter().map(|a| a.app.id.clone()).collect::<Vec<_>>();
        let (ready, todo) = plan(&apps, &known, false, now);
        assert_eq!(ready, Sizes::from([("fresh".into(), 5), ("old".into(), 5)]));
        assert_eq!(ids(&todo), ["updated", "new", "old"]);
        assert_eq!(plan(&apps, &known, true, now).1.len(), 4);
        // Written by a version that did not note the time, or by a clock that was wrong.
        assert!(note("1", 0).is_old(now) && note("1", now + DAY).is_old(now));
    }

    #[test]
    fn everything_on_this_pc() {
        let folder = std::env::temp_dir().join(format!("ocd-count-{}", std::process::id()));
        let mut work = Work::new().unwrap();
        work.shelf = crate::keep::Shelf::at(folder.clone());
        let apps = crate::List::read().apps;
        let run = |anew| {
            let (begin, programs, news) = (Instant::now(), std::cell::Cell::new(0), std::cell::RefCell::new(Sizes::new()));
            let done = work.count(&apps, anew, &|c| match c {
                Counted::AllPrograms => programs.set(begin.elapsed().as_millis()),
                Counted::Data(d) => news.borrow_mut().extend(d),
                Counted::Programs(_) => {}
            });
            assert!(done);
            println!("{} apps: programs {} ms, with data {} ms", apps.len(), programs.get(), begin.elapsed().as_millis());
            news.into_inner()
        };
        let first = run(false);
        let pc = work.recent_pc();
        for round in 0..2 {
            let mut slow = Vec::new();
            for app in &apps {
                let Some(mut known) = details::known_of(&pc, &app.app.id).cloned() else { continue };
                let at = Instant::now();
                pc.complete(&mut known);
                let completed = at.elapsed().as_millis();
                let found = pc.check(&known, &|| false);
                slow.push((at.elapsed().as_millis(), completed, found.len(), app.app.name.clone()));
            }
            slow.sort_by_key(|s| std::cmp::Reverse(s.0));
            println!("round {round}: {} ms, completing {} ms", slow.iter().map(|s| s.0).sum::<u128>(), slow.iter().map(|s| s.1).sum::<u128>());
            slow.iter().take(12).for_each(|s| println!("  {s:?}"));
        }
        assert!(!first.is_empty());
        let again = run(false);
        assert_eq!(first, again);
        run(true);
        let mut all: Vec<_> = first.iter().filter(|(_, b)| **b > 0).collect();
        all.sort_by_key(|(_, b)| std::cmp::Reverse(**b));
        all.iter().take(15).for_each(|(id, b)| println!("{id}: {}", crate::words::size(**b)));
        let id = first.keys().next().unwrap();
        work.forget_data(id);
        assert!(!work.shelf.measured("data.json").contains_key(id));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
