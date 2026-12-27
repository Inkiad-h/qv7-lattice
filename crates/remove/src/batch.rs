//! Where removed things are kept, taking them there and bringing them back.
use crate::journal::{self, Journal};
use crate::problem::Problem;
use crate::step::Step;
use crate::{close, files, rights};
use rules::{Item, WinPath};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use win::Folders;

/// Whom a thing belongs to. What is everybody's needs an administrator, and is
/// kept where only administrators can change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    User,
    Machine,
}

const SCOPES: [Scope; 2] = [Scope::User, Scope::Machine];
/// When so many pieces of a folder stay, the rest will hardly go either.
const MOST_PROBLEMS: usize = 100;

/// OCD's own folders, where removed things are kept.
#[derive(Clone, Debug)]
pub struct Home {
    pub user: WinPath,
    pub machine: WinPath,
}

fn join(path: &WinPath, more: &str) -> WinPath {
    path.join(more).expect("a fixed name always fits")
}

fn drive(path: &WinPath) -> &str {
    path.as_str().split('\\').next().unwrap_or_default()
}

impl Home {
    pub fn usual(folders: &Folders, name: &str) -> Option<Home> {
        Some(Home { user: folders.local.as_ref()?.join(name)?, machine: folders.program_data.as_ref()?.join(name)? })
    }

    fn all(&self, scope: Scope) -> WinPath {
        join(if scope == Scope::User { &self.user } else { &self.machine }, "removed")
    }

    fn batch(&self, scope: Scope, id: u64) -> WinPath {
        join(&self.all(scope), &id.to_string())
    }

    /// Moving is only fast, and safe, on the same drive. So the other drives have
    /// a folder of their own.
    fn other_drive(&self, drive: &str) -> Option<WinPath> {
        WinPath::parse(&format!(r"{drive}\{} removed", self.machine.name()))
    }

    /// Where a file from this place is kept.
    fn shelf(&self, scope: Scope, id: u64, from: &WinPath) -> Option<WinPath> {
        let batch = self.batch(scope, id);
        if drive(&batch) == drive(from) { batch.join("files") } else { self.other_drive(drive(from))?.join(&id.to_string()) }
    }

    /// Whom this belongs to. `Scope::Machine` can only be removed by an administrator.
    pub fn scope_of(&self, item: &Item, folders: &Folders) -> Scope {
        let is_far = item.path().is_some_and(|p| drive(p) != drive(&self.user));
        if is_far || folders.places.is_machine_wide(item) { Scope::Machine } else { Scope::User }
    }

    /// A journal may only speak about things of its own scope, kept on its own
    /// shelf. Otherwise somebody else has written in it.
    fn is_sound(&self, scope: Scope, id: u64, step: &Step, folders: &Folders) -> bool {
        let is_kept_here = match step {
            Step::Moved { from, to } => to.parent().is_some() && to.parent() == self.shelf(scope, id, from),
            _ => true,
        };
        is_kept_here && self.scope_of(&step.item(), folders) == scope
    }

    fn read(&self, scope: Scope, id: u64) -> Result<journal::Content, Problem> {
        let folder = self.batch(scope, id);
        if scope == Scope::Machine && !files::is_protected(&folder)? {
            return Err(Problem::NoJournal);
        }
        journal::read(&folder)
    }
}

/// A number that no removal has yet.
pub fn free_id(home: &Home) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let is_free = |id: &u64| SCOPES.iter().all(|scope| !files::exists(&home.batch(*scope, *id)));
    (now..now + 1000).find(is_free).unwrap_or(now)
}

/// One removal, while it happens.
pub struct Batch<'a> {
    home: &'a Home,
    folders: &'a Folders,
    app: String,
    id: u64,
    journals: [Option<Journal>; 2],
    moved: usize,
    changed: Vec<Item>,
}

impl<'a> Batch<'a> {
    /// Two programs can work on the same removal, one for each scope. They agree on
    /// its number before.
    pub fn start(home: &'a Home, folders: &'a Folders, app: &str, id: Option<u64>) -> Batch<'a> {
        let id = id.unwrap_or_else(|| free_id(home));
        Batch { home, folders, app: app.into(), id, journals: [None, None], moved: 0, changed: vec![] }
    }

    /// The folders and the journal are only made when there is something to keep.
    fn journal(&mut self, scope: Scope) -> Result<&mut Journal, Problem> {
        let place = &mut self.journals[scope as usize];
        if place.is_none() {
            let batch = self.home.batch(scope, self.id);
            let shelf = join(&batch, "files");
            if scope == Scope::User {
                files::make(&shelf)?;
            } else {
                for folder in [&self.home.machine, &self.home.all(scope), &batch, &shelf] {
                    files::make_protected(folder)?;
                }
            }
            *place = Some(Journal::create(&batch, &self.app)?);
        }
        place.as_mut().ok_or(Problem::NoJournal)
    }

    fn act(&mut self, item: &Item) -> Result<(), Problem> {
        let scope = self.home.scope_of(item, self.folders);
        if scope == Scope::Machine && !rights::use_admin_rights() {
            return Err(Problem::NeedsAdmin);
        }
        self.journal(scope)?;
        let mut to = self.home.batch(scope, self.id);
        if let Some(from) = item.path() {
            let shelf = self.home.shelf(scope, self.id, from).ok_or(Problem::LeadsElsewhere)?;
            if drive(from) != drive(&to) {
                self.home.other_drive(drive(from)).iter().chain([&shelf]).try_for_each(files::make_protected)?;
            }
            to = join(&shelf, &self.moved.to_string());
            self.moved += 1;
        }
        let step = Step::of(item, self.folders, &to)?;
        self.journal(scope)?.act(step)
    }

    /// Removes one item, except what must stay inside it. Gives what stayed
    /// against our will, and why.
    pub fn take(&mut self, item: &Item, keeps: &[WinPath]) -> Vec<(Item, Problem)> {
        let mut problems = Vec::new();
        match item {
            Item::Folder(path) => self.folder(path, keeps, &mut problems),
            _ => problems.extend(self.act(item).err().map(|p| (item.clone(), p))),
        }
        self.changed.push(item.clone());
        problems
    }

    fn folder(&mut self, path: &WinPath, keeps: &[WinPath], problems: &mut Vec<(Item, Problem)>) {
        let item = Item::Folder(path.clone());
        let holds_kept = keeps.iter().any(|k| k.is_inside(path));
        if !holds_kept {
            match self.act(&item) {
                Ok(()) => return,
                // While a program has something in it open, Windows does not let the
                // folder go. What nobody uses can go all the same.
                Err(Problem::InUse | Problem::NotAllowed) if files::is_real_folder(path) => {}
                Err(problem) => return problems.push((item, problem)),
            }
        }
        let inside = match files::entries(path) {
            Ok(inside) => inside,
            Err(problem) => return problems.push((item, problem)),
        };
        let before = problems.len();
        for entry in inside.iter().filter(|e| !keeps.contains(e)) {
            if problems.len() >= MOST_PROBLEMS {
                return problems.push((item, Problem::InUse));
            }
            if files::is_real_folder(entry) {
                self.folder(entry, keeps, problems);
            } else {
                let file = Item::File(entry.clone());
                problems.extend(self.act(&file).err().map(|p| (file, p)));
            }
        }
        if !holds_kept && problems.len() == before {
            problems.extend(self.act(&item).err().map(|p| (item, p)));
        }
    }

    /// The number to undo it with, if anything was removed.
    pub fn finish(self) -> Option<u64> {
        tell_windows(&self.changed);
        let has_any = |scope: &Scope| self.journals[*scope as usize].is_some() && self.home.read(*scope, self.id).is_ok_and(|c| !c.open.is_empty());
        let is_used = SCOPES.iter().any(has_any);
        let made: Vec<Scope> = SCOPES.into_iter().filter(|s| self.journals[*s as usize].is_some()).collect();
        // Closes the journals.
        let (home, id) = (self.home, self.id);
        drop(self.journals);
        if !is_used {
            made.iter().for_each(|scope| _ = files::delete(&home.batch(*scope, id)));
        }
        is_used.then_some(id)
    }
}

fn tell_windows(items: &[Item]) {
    let is_in = |item: &Item, name: &str| item.reg().is_some_and(|key| key.key().contains(name));
    if items.iter().any(|i| is_in(i, r"\ENVIRONMENT")) {
        close::variables_changed();
    }
    if items.iter().any(|i| is_in(i, r"\SOFTWARE\CLASSES")) {
        close::file_types_changed();
    }
}

/// A removal that can still be undone.
#[derive(Clone, Debug, PartialEq)]
pub struct Removal {
    /// Seconds since 1970, and the number to undo it with.
    pub id: u64,
    pub app: String,
    /// How many things can come back.
    pub things: usize,
}

/// All of them, oldest first. Without administrator's rights only those of this user.
pub fn removals(home: &Home) -> Vec<Removal> {
    let mut out: BTreeMap<u64, Removal> = BTreeMap::new();
    for scope in SCOPES {
        for folder in files::entries(&home.all(scope)).unwrap_or_default() {
            let Ok(id) = folder.name().parse() else { continue };
            let Ok(content) = home.read(scope, id) else { continue };
            out.entry(id).or_insert(Removal { id, app: content.app, things: 0 }).things += content.open.len();
        }
    }
    out.into_values().collect()
}

/// What this removal took, as far as this user may know.
pub fn things(home: &Home, id: u64) -> Vec<Item> {
    home.read(Scope::User, id).map(|content| content.open.iter().map(|(_, step)| step.item()).collect()).unwrap_or_default()
}

/// The parts of this removal that we can reach. The machine's part is an error
/// when it is there and we are no administrator.
fn parts(home: &Home, id: u64, scopes: &[Scope]) -> Result<Vec<(Scope, journal::Content)>, Problem> {
    let there = scopes.iter().copied().filter(|scope| files::exists(&home.batch(*scope, id)));
    let parts: Vec<_> = there.map(|scope| {
        if scope == Scope::Machine && !rights::use_admin_rights() {
            return Err(Problem::NeedsAdmin);
        }
        Ok((scope, home.read(scope, id)?))
    }).collect::<Result<_, _>>()?;
    if parts.is_empty() { Err(Problem::Gone) } else { Ok(parts) }
}

/// Deletes the folders of a removal that nothing is kept in any more.
fn clear(home: &Home, scope: Scope, id: u64, steps: &[(usize, Step)]) -> Result<(), Problem> {
    for (_, step) in steps {
        if let Step::Moved { from, .. } = step
            && let Some(shelf) = home.shelf(scope, id, from).filter(|s| drive(s) != drive(&home.machine) && files::exists(s))
        {
            files::delete(&shelf)?;
        }
    }
    files::delete(&home.batch(scope, id))
}

/// Brings everything back. Gives what could not come back, and why. Those things
/// are still kept, so it can be tried again, except what is gone for good.
pub fn undo(home: &Home, folders: &Folders, id: u64) -> Result<Vec<(Item, Problem)>, Problem> {
    undo_in(home, folders, id, &SCOPES)
}

/// The same for only a part of it. It is `Problem::Gone` when there is no such part.
pub fn undo_in(home: &Home, folders: &Folders, id: u64, scopes: &[Scope]) -> Result<Vec<(Item, Problem)>, Problem> {
    let mut problems = Vec::new();
    let (mut changed, mut lost) = (Vec::new(), Vec::new());
    for (scope, content) in parts(home, id, scopes)?.into_iter().rev() {
        let mut journal = Journal::open(&home.batch(scope, id))?;
        let before = problems.len();
        for (number, step) in content.open.iter().rev() {
            let result = if home.is_sound(scope, id, step, folders) { step.undo() } else { Err(Problem::NotAgreed) };
            match result {
                Ok(()) => journal.undone(*number),
                // Trying again would not help, so the rest need not wait for it.
                Err(Problem::GoneForGood) => {
                    lost.push((step.item(), Problem::GoneForGood));
                    journal.undone(*number);
                }
                Err(problem) => problems.push((step.item(), problem)),
            }
            changed.push(step.item());
        }
        drop(journal);
        if problems.len() == before {
            // Whatever is left of these folders is empty, so it can wait.
            let _ = clear(home, scope, id, &content.open);
        }
    }
    tell_windows(&changed);
    problems.extend(lost);
    Ok(problems)
}

/// Deletes a removal for good. Nothing of it can come back after this.
pub fn forget(home: &Home, folders: &Folders, id: u64) -> Result<(), Problem> {
    forget_in(home, folders, id, &SCOPES)
}

pub fn forget_in(home: &Home, folders: &Folders, id: u64, scopes: &[Scope]) -> Result<(), Problem> {
    for (scope, content) in parts(home, id, scopes)? {
        if content.open.iter().any(|(_, step)| !home.is_sound(scope, id, step, folders)) {
            return Err(Problem::NotAgreed);
        }
        clear(home, scope, id, &content.open)?;
    }
    Ok(())
}
