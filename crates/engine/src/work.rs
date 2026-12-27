//! The way from "Uninstall" to "it is gone", and back again. Everything in here
//! takes its time, so the window calls it from a thread of its own.
use crate::admin::{Admin, Look, Reply, Request};
use crate::details::{self, Details, Switch};
use crate::keep::{Fate, Later, Past, Shelf, too_old};
use crate::list::{Again, Listed};
use crate::review::Section;
use crate::run::{self, End};
use crate::when::Day;
use crate::{measure, watching, when};
use catcher::{Remains, Store};
use remove::{Home, Options, Outcome, Problem, Scope};
use rules::Item;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use win::wait::OnlyOne;
use win::{Folders, Known, Pc};

/// Windows and the uninstaller tidy up a little after they say that they are done.
const PAUSE: Duration = Duration::from_millis(1500);

/// For so long, what was read about this PC is good enough to show something.
const RECENT: Duration = Duration::from_secs(180);

/// What an app left, and where that is written down until the user has decided.
#[derive(Clone, Debug)]
pub struct Left {
    file: PathBuf,
    /// Seconds since 1970.
    pub made: u64,
    pub remains: Remains,
    pub section: Section,
}

impl Left {
    pub fn count(&self) -> usize {
        self.section.offered().count()
    }

    pub fn bytes(&self) -> u64 {
        self.section.offered().map(|l| l.bytes).sum()
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn id(&self) -> &str {
        &self.remains.known.installed.app.id
    }
}

/// How far an uninstall is, with what was noted about the app: files and entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Uninstalling { files: usize, entries: usize },
    Looking { files: usize, entries: usize },
}

#[derive(Clone, Debug)]
pub enum Ended {
    Left(Box<Left>),
    NothingLeft,
    StillInstalled,
    NoUninstaller,
    NeedsRestart,
    Stopped,
    Failed(String),
}

/// How a removal ended.
#[derive(Clone, Debug, Default)]
pub struct Removed {
    pub number: Option<u64>,
    pub wanted: usize,
    pub gone: usize,
    pub bytes: u64,
    /// What stayed, or pieces of it, and why.
    pub stayed: Vec<(Item, Problem)>,
    /// What was wanted and is still there, or not reached.
    pub rest: Vec<Item>,
    /// How many would go if the user gave permission.
    pub refused: usize,
}

pub struct Work {
    pub folders: Folders,
    pub shelf: Shelf,
    store: Store,
    home: Home,
    /// Lets the helper do its part even when this program could do it itself. For tests.
    pub always_asks: bool,
    admin: Mutex<Admin>,
    look: Mutex<Look>,
    /// What was read a moment ago, so that nobody waits for it twice.
    recent: Arc<Mutex<Option<(Instant, Arc<Pc>)>>>,
    /// Held by whoever writes the records of the apps.
    noting: Mutex<()>,
    /// An uninstall goes on, and the records of the other apps can wait.
    pub(crate) is_busy: AtomicBool,
    /// The number of the newest count of all apps. Older ones stop.
    pub(crate) counting: AtomicU64,
    pub(crate) one_counts: Mutex<()>,
}

pub(crate) fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|broken| broken.into_inner())
}

fn is_entry(item: &Item) -> bool {
    item.path().is_none()
}

impl Work {
    /// With the usual folders of this user.
    pub fn new() -> Option<Work> {
        let folders = Folders::find();
        let home = Home::usual(&folders, catcher::NAME)?;
        let folder = Store::usual_folder()?;
        Some(Work { folders, shelf: Shelf::at(folder.clone()), store: Store::at(folder), home, always_asks: false, admin: Mutex::default(), look: Mutex::default(), recent: Arc::default(), noting: Mutex::default(), is_busy: AtomicBool::new(false), counting: AtomicU64::new(0), one_counts: Mutex::default() })
    }

    /// Then no helper is needed.
    pub(crate) fn is_admin(&self) -> bool {
        !self.always_asks && remove::use_admin_rights()
    }

    pub(crate) fn home(&self) -> &Home {
        &self.home
    }

    /// The helper does one thing at a time.
    pub(crate) fn admin(&self) -> MutexGuard<'_, Admin> {
        lock(&self.admin)
    }

    /// This PC, not older than a few minutes. Good for showing something and for
    /// noting what an app uses, but not for deciding what may go.
    pub(crate) fn recent_pc(&self) -> Arc<Pc> {
        let mut recent = lock(&self.recent);
        if let Some((at, pc)) = recent.as_ref()
            && at.elapsed() < RECENT
        {
            return pc.clone();
        }
        let (at, pc) = (Instant::now(), Arc::new(Pc::read()));
        *recent = Some((at, pc.clone()));
        // It is big, so it goes when nobody needs it any more.
        let kept = self.recent.clone();
        std::thread::spawn(move || {
            std::thread::sleep(RECENT);
            lock(&kept).take_if(|(other, _)| *other == at);
        });
        pc
    }

    /// Something has changed, so the next one who asks gets it as it is now.
    pub fn read_anew(&self) {
        lock(&self.recent).take();
    }

    fn is_recent(&self, pc: &Arc<Pc>) -> bool {
        // Whoever holds it is reading it anew.
        self.recent.try_lock().is_ok_and(|r| r.as_ref().is_some_and(|(_, other)| Arc::ptr_eq(pc, other)))
    }

    /// Reads ahead what the user will probably want next, and notes what is known
    /// about every app when the background program does not do that.
    pub fn prepare(&self) {
        let pc = self.recent_pc();
        pc.warm();
        if OnlyOne::is_held(&catcher::watching()) || OnlyOne::is_held(&catcher::busy()) {
            return;
        }
        let _noting = lock(&self.noting);
        let go_on = || !self.is_busy.load(Ordering::Relaxed) && self.is_recent(&pc);
        match self.store.save_while(&pc, &[], &go_on) {
            Err(problem) if problem.kind() != std::io::ErrorKind::Interrupted => self.store.log(&format!("could not note the apps: {problem}")),
            _ => {}
        }
    }

    /// What the app does on this PC.
    pub fn details(&self, app: &Listed, all: &[Listed]) -> Option<Details> {
        let find = |pc: &Pc| details::known_of(pc, &app.app.id).cloned();
        let mut pc = self.recent_pc();
        let mut known = find(&pc);
        if known.is_none() {
            // It was installed a moment ago.
            self.read_anew();
            pc = self.recent_pc();
            known = find(&pc);
        }
        let mut known = known?;
        self.store.fill(&mut known);
        Some(details::read(app, all, &pc, known))
    }

    fn left(&self, file: &Path, made: u64, remains: Remains) -> Left {
        Left { file: file.into(), made, section: Section::new(&remains, &self.folders.places), remains }
    }

    /// Everything that waits for a decision, newest first. Small notes that Windows
    /// itself made are not worth asking for.
    pub fn waiting(&self) -> Vec<Left> {
        let all = self.store.reviews().into_iter().filter(|(_, review)| !review.is_minor());
        let mut out: Vec<Left> = all.flat_map(|(file, review)| review.apps.into_iter().map(|a| self.left(&file, review.made, a)).collect::<Vec<_>>()).collect();
        out.retain(|l| l.count() > 0 && !l.remains.is_installed);
        out.sort_by_key(|l| std::cmp::Reverse(l.made));
        out
    }

    /// The apps of this one review.
    pub fn of_file(&self, file: &Path) -> Vec<Left> {
        let review = Store::review(file);
        review.map(|r| r.apps.into_iter().map(|a| self.left(file, r.made, a)).collect()).unwrap_or_default()
    }

    /// What of it still waits. Nothing when it is settled.
    pub fn again(&self, left: &Left) -> Option<Left> {
        self.of_file(&left.file).into_iter().find(|l| l.id() == left.id())
    }

    /// Notes everything about the app, runs its uninstaller and looks for leftovers.
    pub fn uninstall(&self, app: &Listed, stop: &AtomicBool, tell: &dyn Fn(At)) -> Ended {
        // The catcher keeps quiet as long as this lives.
        let _busy = OnlyOne::new(&catcher::busy());
        self.is_busy.store(true, Ordering::Relaxed);
        let ended = self.uninstall_now(app, stop, tell);
        self.read_anew();
        self.is_busy.store(false, Ordering::Relaxed);
        ended
    }

    fn uninstall_now(&self, app: &Listed, stop: &AtomicBool, tell: &dyn Fn(At)) -> Ended {
        let id = &app.app.id;
        let pc = self.recent_pc();
        // What the catcher saved before is good enough if this fails.
        let noted = {
            let _noting = lock(&self.noting);
            self.store.save_app(&pc, id).and_then(|()| self.store.begin(&self.folders))
        };
        if let Err(problem) = noted {
            self.store.log(&format!("could not note everything before uninstalling: {problem}"));
        }
        let known = self.store.known(id);
        let claims = known.iter().flat_map(|k| &k.claims);
        let entries = claims.clone().map(|c| &c.item).filter(|i| is_entry(i)).collect::<std::collections::BTreeSet<_>>().len();
        let files = measure::files(&app.installed.app.folders);
        drop(pc);
        if stop.load(Ordering::Relaxed) {
            return Ended::Stopped;
        }
        tell(At::Uninstalling { files, entries });
        match run::uninstall(&app.installed, &self.folders, stop) {
            Ok(End::Gone) => {}
            Ok(End::StillInstalled) => return Ended::StillInstalled,
            Ok(End::NoUninstaller) => return Ended::NoUninstaller,
            // What must wait for the restart would look like a leftover now.
            Ok(End::NeedsRestart) => return Ended::NeedsRestart,
            Ok(End::Stopped) => return Ended::Stopped,
            Err(why) => return Ended::Failed(why),
        }
        tell(At::Looking { files, entries });
        std::thread::sleep(PAUSE);
        self.look(id)
    }

    fn look(&self, id: &str) -> Ended {
        let pc = Pc::read();
        if pc.is_installed(id) {
            return Ended::StillInstalled;
        }
        match self.store.check(&pc, &[id.to_string()]) {
            Ok(Some(file)) => match self.of_file(&file).into_iter().find(|l| l.count() > 0) {
                Some(left) => Ended::Left(Box::new(left)),
                None => Ended::NothingLeft,
            },
            Ok(None) => Ended::NothingLeft,
            Err(problem) => Ended::Failed(problem.to_string()),
        }
    }

    /// Everything of an app that cannot be uninstalled in its own way.
    pub fn look_without_uninstaller(&self, app: &Listed) -> Ended {
        let pc = Pc::read();
        if !pc.is_installed(&app.app.id) {
            return self.look(&app.app.id);
        }
        match self.store.look_at_installed(pc, &app.app.id) {
            Ok(file) => match file.and_then(|f| self.of_file(&f).into_iter().find(|l| l.count() > 0)) {
                Some(left) => Ended::Left(Box::new(left)),
                None => Ended::Failed("OCD found nothing that it may remove.".into()),
            },
            Err(problem) => Ended::Failed(problem.to_string()),
        }
    }

    /// Looks for remains of apps that are gone for a long time. Nothing when there
    /// are none, or when it was stopped.
    pub fn look_for_older(&self, stop: &AtomicBool) -> Result<Option<Left>, String> {
        let pc = Pc::read();
        if !pc.complete {
            return Err("Windows did not let OCD read the whole list of installed apps.".into());
        }
        let Some(mut older) = pc.older(&|| stop.load(Ordering::Relaxed)) else { return Ok(None) };
        for found in &mut older.found {
            let is_shortcut = matches!(found.item, Item::File(_));
            let is_start = matches!(found.what.as_ref(), "Startup entry" | "Scheduled task" | "Service" | "Driver");
            let reasons = &mut found.verdict.reasons;
            if found.verdict.ticked {
                *reasons = vec![rules::LINK_GONE[if is_shortcut { 0 } else if is_start { 1 } else { 2 }].into(), "No installed app uses it.".into()];
            } else if let Some(last) = older.changed.get(&found.item) {
                reasons.insert(0, format!("{}, and nothing has changed in it since {}.", rules::PROGRAM_GONE, Day::of(last / 1000).in_month()));
            } else {
                reasons.insert(0, format!("{}.", rules::PROGRAM_GONE));
            }
        }
        if older.found.is_empty() || stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let file = self.store.keep_older(older.known, older.found).map_err(|e| e.to_string())?;
        Ok(self.of_file(&file).into_iter().find(|l| l.count() > 0))
    }

    /// Looks for what apps left that went away while nobody was watching.
    pub fn catch_up(&self) -> bool {
        if OnlyOne::is_held(&catcher::watching()) || OnlyOne::is_held(&catcher::busy()) {
            return false;
        }
        let index = self.store.index();
        if index.is_empty() {
            return false;
        }
        let (now, complete) = win::installed_in(&self.folders, &win::UNINSTALL_KEYS);
        let gone: Vec<String> = index.iter().map(|i| &i.app.id).filter(|id| !now.iter().any(|n| n.app.id == **id)).cloned().collect();
        if !complete || gone.is_empty() {
            return false;
        }
        matches!(self.store.check(&Pc::read(), &gone), Ok(Some(_)))
    }

    /// Removes these leftovers. `go_on` hears how many are done, and can end it.
    pub fn remove(&self, left: &Left, wanted: &[Item], again: Option<Again>, go_on: &mut dyn FnMut(usize) -> bool) -> Removed {
        self.remove_one(left, wanted, again, false, go_on)
    }

    fn remove_one(&self, left: &Left, wanted: &[Item], again: Option<Again>, is_followed: bool, go_on: &mut dyn FnMut(usize) -> bool) -> Removed {
        let known = &left.remains.known;
        // The catcher must not take this for an uninstall by somebody else.
        let _busy = left.remains.is_installed.then(|| OnlyOne::new(&catcher::busy()));
        let removed = self.remove_items(known, wanted, left.remains.is_installed, is_followed, go_on);
        self.read_anew();
        let size = |item: &Item| left.remains.found.iter().find(|f| f.item == *item).map_or(0, |f| f.size.bytes);
        let done = self.note(known, wanted, removed, again, &size, false);
        // What was not reached stays on the list, like what could not go.
        let is_gone = |item: &Item| done.1.contains(item);
        let stayed: Vec<Item> = wanted.iter().filter(|i| !is_gone(i)).cloned().collect();
        if let Err(problem) = self.store.settle_app(&left.file, left.id(), &stayed) {
            self.store.log(&format!("the review could not be updated: {problem}"));
        }
        if left.remains.is_installed && !run::is_listed(&known.installed) {
            _ = self.store.forget(&[left.id().to_string()]);
        }
        Removed { rest: stayed, ..done.0 }
    }

    /// Moves away what an app needs no longer, although it is still installed.
    pub(crate) fn move_away(&self, known: &Known, wanted: &[Item], again: Option<Again>, size: &dyn Fn(&Item) -> u64) -> Removed {
        let removed = self.remove_items(known, wanted, true, false, &mut |_| true);
        self.note(known, wanted, removed, again, size, true).0
    }

    pub(crate) fn scope_of(&self, item: &Item) -> Scope {
        self.home.scope_of(item, &self.folders)
    }

    /// For a removal that comes at once.
    pub(crate) fn look_with(&self, at: Instant, pc: Pc) {
        lock(&self.look).begin(at, pc);
    }

    pub(crate) fn fill(&self, known: &mut Known) {
        self.store.fill(known);
    }

    fn remove_items(&self, known: &Known, wanted: &[Item], is_installed: bool, is_followed: bool, go_on: &mut dyn FnMut(usize) -> bool) -> (u64, Outcome, bool) {
        let number = remove::free_id(&self.home);
        let options = Options { id: Some(number), ..Default::default() };
        let is_shared = |i: &&Item| self.home.scope_of(i, &self.folders) == Scope::Machine;
        let (shared, own): (Vec<&Item>, Vec<&Item>) = wanted.iter().partition(is_shared);
        let cloned = |items: &[&Item]| items.iter().map(|i| (*i).clone()).collect::<Vec<Item>>();
        // As administrator, one program can do all of it.
        if shared.is_empty() || self.is_admin() {
            let seen = lock(&self.look).take(known, is_installed);
            let out = remove::remove_step_by_step(&self.home, &seen.pc, known, wanted, options, go_on);
            lock(&self.look).keep(seen, is_followed);
            let is_shared = out.id.is_some() && !shared.is_empty();
            return (number, out, is_shared);
        }
        let mut out = Outcome::default();
        let mut goes_on = true;
        let request = Request::Remove { number, known: Box::new(known.clone()), wanted: cloned(&shared), is_installed, is_followed };
        let mut step = |n| {
            goes_on = go_on(n);
            goes_on
        };
        // Both sides look again at what is there. This side does it while the other works.
        let (answer, seen) = std::thread::scope(|s| {
            let seen = (!own.is_empty()).then(|| s.spawn(|| lock(&self.look).take(known, is_installed)));
            let answer = self.admin().ask(&request, &mut step);
            (answer, seen.and_then(|p| p.join().ok()))
        });
        let mut is_kept_there = false;
        match answer {
            Ok(Reply::Removed { is_any, gone, stayed }) => {
                (out.gone, out.stayed, is_kept_there) = (gone, stayed, is_any);
            }
            _ => out.stayed = shared.iter().map(|i| ((*i).clone(), Problem::NeedsAdmin)).collect(),
        }
        out.id = is_kept_there.then_some(number);
        if goes_on && !own.is_empty() {
            let seen = seen.unwrap_or_else(|| lock(&self.look).take(known, is_installed));
            let more = remove::remove_step_by_step(&self.home, &seen.pc, known, &cloned(&own), options, &mut |n| go_on(shared.len() + n));
            lock(&self.look).keep(seen, is_followed);
            out.id = out.id.or(more.id);
            out.gone.extend(more.gone);
            out.stayed.extend(more.stayed);
        }
        (number, out, is_kept_there)
    }

    /// Writes it into the history. Also gives what is gone.
    fn note(&self, known: &Known, wanted: &[Item], (_, out, needs_admin): (u64, Outcome, bool), again: Option<Again>, size: &dyn Fn(&Item) -> u64, is_reset: bool) -> (Removed, Vec<Item>) {
        let mut gone = out.gone;
        // It went away in some other way.
        gone.extend(out.stayed.iter().filter(|(i, p)| *p == Problem::Gone && wanted.contains(i)).map(|(i, _)| i.clone()));
        let stayed: Vec<_> = out.stayed.into_iter().filter(|(_, p)| *p != Problem::Gone).collect();
        let removed = Removed {
            number: out.id,
            wanted: wanted.len(),
            gone: gone.len(),
            bytes: gone.iter().map(size).sum(),
            rest: vec![],
            refused: stayed.iter().filter(|(_, p)| *p == Problem::NeedsAdmin).count(),
            stayed,
        };
        if let Some(number) = removed.number {
            let app = &known.installed.app;
            let past = Past {
                number,
                app: app.name.clone(),
                app_id: app.id.clone(),
                items: removed.gone,
                bytes: removed.bytes,
                stayed: removed.wanted - removed.gone,
                fate: Fate::Kept,
                again,
                needs_admin,
                is_reset,
                is_restore: false,
            };
            if let Err(problem) = self.shelf.change_history(|all| all.push(past)) {
                self.store.log(&format!("the history could not be written: {problem}"));
            }
        }
        (removed, gone)
    }

    /// The leftovers of several apps, one after the other. `tell` hears how many items
    /// are done.
    pub fn remove_many(&self, lefts: &[Left], wanted: Vec<(usize, Vec<Item>)>, again: &HashMap<String, Again>, stop: &AtomicBool, tell: &dyn Fn(usize)) -> Vec<(usize, Removed)> {
        let mut out = Vec::new();
        let mut before = 0;
        let mut rest = wanted.into_iter().peekable();
        while let Some((i, items)) = rest.next() {
            if stop.load(Ordering::Relaxed) {
                out.push((i, Removed { wanted: items.len(), rest: items, ..Default::default() }));
                continue;
            }
            let left = &lefts[i];
            let removed = self.remove_one(left, &items, again.get(left.id()).cloned(), rest.peek().is_some(), &mut |n| {
                tell(before + n);
                !stop.load(Ordering::Relaxed)
            });
            before += items.len();
            tell(before);
            out.push((i, removed));
        }
        // The user has given permission just now, or nothing needed it.
        self.skip_trash(out.iter_mut().map(|(_, r)| r));
        self.tidy();
        out
    }

    /// Removes these after the next restart, when no program uses them.
    pub fn remove_later(&self, lefts: &[Left], rest: &[(usize, Vec<Item>)]) -> Result<(), Problem> {
        let one = |(i, items): &(usize, Vec<Item>)| Later { review: lefts[*i].file.clone(), app_id: lefts[*i].id().into(), items: items.clone() };
        self.shelf.save_later(&rest.iter().map(one).collect::<Vec<_>>())?;
        watching::after_restart("--after-restart")
    }

    /// What was put off until after the restart. It was only asked for once.
    pub fn take_later(&self) -> (Vec<Left>, Vec<(usize, Vec<Item>)>) {
        let (mut lefts, mut wanted) = (Vec::new(), Vec::new());
        for later in self.shelf.take_later() {
            if let Some(left) = self.of_file(&later.review).into_iter().find(|l| l.id() == later.app_id) {
                wanted.push((lefts.len(), later.items));
                lefts.push(left);
            }
        }
        (lefts, wanted)
    }

    /// The user keeps everything. It will not be asked about again.
    pub fn keep_all(&self, left: &Left) {
        if let Err(problem) = self.store.settle_app(&left.file, left.id(), &[]) {
            self.store.log(&format!("the review could not be put away: {problem}"));
        }
    }

    /// Windows may ask for permission once more.
    pub fn ask_again(&self) {
        self.admin().ask_again();
    }

    fn past(&self, number: u64) -> Option<Past> {
        self.shelf.history().into_iter().find(|p| p.number == number)
    }

    fn set_fate(&self, numbers: &[u64], fate: Fate) {
        let change = |all: &mut Vec<Past>| all.iter_mut().filter(|p| numbers.contains(&p.number)).for_each(|p| p.fate = fate);
        if let Err(problem) = self.shelf.change_history(change) {
            self.store.log(&format!("the history could not be written: {problem}"));
        }
    }

    /// Brings a removal back. Gives what could not come back, and why.
    pub fn undo(&self, number: u64) -> Result<Vec<(Item, Problem)>, Problem> {
        self.make_room(number)?;
        let is_shared = self.past(number).is_none_or(|p| p.needs_admin);
        let is_admin = self.is_admin();
        let mut problems = Vec::new();
        let mut is_any = false;
        let mut take = |result: Result<Vec<(Item, Problem)>, Problem>| match result {
            Ok(more) => {
                is_any = true;
                problems.extend(more);
                Ok(())
            }
            // There is no such part.
            Err(Problem::Gone) => Ok(()),
            Err(problem) => Err(problem),
        };
        if is_admin {
            take(remove::undo(&self.home, &self.folders, number))?;
        } else {
            // The part that can fail comes first, so that a no leaves all as it was.
            if is_shared {
                self.admin().ask_again();
                let reply = self.admin().ask(&Request::Undo { number }, &mut |_| true)?;
                take(if let Reply::Undone(result) = reply { result } else { Err(Problem::NeedsAdmin) })?;
            }
            take(remove::undo_in(&self.home, &self.folders, number, &[Scope::User]))?;
        }
        self.read_anew();
        if let Some(past) = self.past(number) {
            self.forget_data(&past.app_id);
        }
        if !is_any {
            return Err(Problem::Gone);
        }
        // What is gone for good will not come back by trying again.
        if problems.iter().all(|(_, p)| *p == Problem::GoneForGood) {
            self.set_fate(&[number], Fate::BroughtBack(Day::today()));
        }
        Ok(problems)
    }

    /// Deletes what was just removed, if the user wants no leftover trash. Then there is
    /// no number to undo it with. What cannot be deleted keeps its number.
    pub(crate) fn skip_trash<'a>(&self, removed: impl Iterator<Item = &'a mut Removed>) {
        if !self.shelf.settings().deletes {
            return;
        }
        let removed: Vec<&mut Removed> = removed.filter(|r| r.number.is_some()).collect();
        let numbers: Vec<u64> = removed.iter().filter_map(|r| r.number).collect();
        if numbers.is_empty() {
            return;
        }
        let still_there = self.delete(&numbers);
        for one in removed {
            one.number = one.number.filter(|n| still_there.contains(n));
        }
    }

    /// Deletes these removals for good. Gives those that are still there.
    pub fn delete(&self, numbers: &[u64]) -> Vec<u64> {
        let history = self.shelf.history();
        let is_shared = |n: &u64| history.iter().find(|p| p.number == *n).is_none_or(|p| p.needs_admin);
        let (shared, own): (Vec<u64>, Vec<u64>) = numbers.iter().partition(|n| is_shared(n));
        let mut done: Vec<u64> = Vec::new();
        if !shared.is_empty() {
            done = if self.is_admin() {
                shared.into_iter().filter(|n| self.forget(*n, &[Scope::Machine])).collect()
            } else {
                self.admin().ask_again();
                match self.admin().ask(&Request::Forget { numbers: shared }, &mut |_| true) {
                    Ok(Reply::Forgotten(done)) => done,
                    _ => vec![],
                }
            };
        }
        done.extend(own);
        done.retain(|n| self.forget(*n, &[Scope::User]));
        self.set_fate(&done, Fate::Deleted(Day::today()));
        numbers.iter().filter(|n| !done.contains(n)).copied().collect()
    }

    fn forget(&self, number: u64, scopes: &[Scope]) -> bool {
        matches!(remove::forget_in(&self.home, &self.folders, number, scopes), Ok(()) | Err(Problem::Gone))
    }

    /// Deletes what is too old, or too much. What needs permission waits until the
    /// user has given it for something else.
    pub fn tidy(&self) {
        // Nobody asks about these again, because the app is still there.
        let is_old = |made: u64| made + 86_400 < when::now();
        for (file, review) in self.store.reviews().into_iter().filter(|(_, r)| is_old(r.made)) {
            for app in review.apps.iter().filter(|a| a.is_installed) {
                _ = self.store.settle_app(&file, &app.known.installed.app.id, &[]);
            }
        }
        let history = self.shelf.history();
        let old = too_old(&history, &self.shelf.settings(), Day::today());
        let is_shared = |n: &u64| history.iter().any(|p| p.number == *n && p.needs_admin);
        let can_ask = self.admin().is_open() || self.is_admin();
        let now: Vec<u64> = old.into_iter().filter(|n| can_ask || !is_shared(n)).collect();
        if !now.is_empty() {
            self.delete(&now);
        }
    }

    pub fn switch(&self, switch: &Switch, on: bool) -> Result<(), Problem> {
        if !switch.needs_admin() || self.is_admin() {
            return details::switch(switch, on);
        }
        self.admin().ask_again();
        match self.admin().ask(&Request::Switch { switch: switch.clone(), on }, &mut |_| true)? {
            Reply::Switched(None) => Ok(()),
            Reply::Switched(Some(problem)) => Err(problem),
            _ => Err(Problem::NeedsAdmin),
        }
    }

    /// Removes a line from the history.
    pub fn drop_line(&self, number: u64) -> Vec<Past> {
        self.shelf.change_history(|all| all.retain(|p| p.number != number || p.fate == Fate::Kept)).unwrap_or_else(|_| self.shelf.history())
    }
}

/// When it can be undone until, from now on.
pub fn until(days: u32) -> Day {
    Day(Day::of(when::now()).0 + days as i32)
}
