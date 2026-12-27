//! Brings apps back from a backup.
//!
//! The file may come from anybody, so nothing in it is believed. A file or folder only
//! goes to a place where apps keep things, never into Windows, the Start menu or what
//! starts by itself, and never out of its own folder. Everything is unpacked beside its
//! place first and moved there when it is whole. What was there before goes to the
//! leftover trash. What the user made themselves is never replaced.
//!
//! What is for all users is done by the helper, which looks at all of this again by
//! itself, and only adds: it never replaces nor removes anything.
use super::make::{may_come, part_of};
use super::spots::{Moves, Place, Spots};
use super::{About, ENTRIES, Entries, NOT_A_BACKUP, Part, Piece, Saved, Zip, is_same, open_zip, read_about, read_text};
use crate::Work;
use crate::admin::{Reply, Request};
use crate::keep::{Fate, Past};
use crate::list::{Again, List};
use crate::updates::{STOPPED, Step};
use crate::{measure, run, updates};
use remove::registry::{self, Tree, Value};
use remove::{Batch, Home, Problem, Scope, files};
use rules::{Hive, Item, WinPath};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::time::SystemTime;
use win::Folders;
use win::wait::OnlyOne;

/// What the user wants back of one app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    pub app: usize,
    pub program: bool,
    pub data: bool,
    pub own: bool,
}

impl Wish {
    fn has(&self, part: Part) -> bool {
        match part {
            Part::Program => self.program,
            Part::Data => self.data,
            Part::Own => self.own,
        }
    }
}

/// What came back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Brought {
    pub files: usize,
    /// These were here already, and stay as they are.
    pub there: usize,
    /// What could not come back, and why.
    pub stayed: Vec<(String, Problem)>,
    /// What was here before and is in the leftover trash now.
    replaced: Vec<Item>,
    replaced_bytes: u64,
}

impl Brought {
    fn add(&mut self, more: Brought) {
        self.files += more.files;
        self.there += more.there;
        self.stayed.extend(more.stayed);
        self.replaced.extend(more.replaced);
        self.replaced_bytes += more.replaced_bytes;
    }
}

/// How far one app is.
#[derive(Clone, Debug, PartialEq)]
pub enum Restoring {
    Copying { bytes: u64, of: u64 },
    Installing(Step),
    Ended(Ended),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    Done { needs_restart: bool, brought: Brought },
    /// Its settings are here, and the user gets the app itself.
    SettingsOnly { brought: Brought },
    /// The error is a sentence.
    Failed(String),
    Stopped,
}

/// Who brings something back, and where to.
pub(crate) struct All<'a> {
    pub home: &'a Home,
    pub folders: &'a Folders,
    pub spots: Spots,
    pub scope: Scope,
}

impl<'a> All<'a> {
    pub fn new(home: &'a Home, folders: &'a Folders, scope: Scope) -> All<'a> {
        All { home, folders, spots: Spots::find(folders), scope }
    }
}

/// An open backup.
pub(super) struct Source {
    zip: Zip,
    pub about: About,
    /// By app: the files in its folder, by their place in the list of all.
    files: Vec<Vec<usize>>,
}

impl Source {
    pub fn open(file: &Path) -> Result<Source, String> {
        let mut zip = open_zip(file)?;
        let about = read_about(&mut zip)?;
        let by_folder: HashMap<String, usize> = about.apps.iter().enumerate().map(|(i, a)| (a.folder.clone(), i)).collect();
        let mut files = vec![vec![]; about.apps.len()];
        for i in 0..zip.len() {
            let Some(Ok(name)) = zip.name_for_index(i) else { continue };
            if let Some(app) = name.split_once('/').and_then(|(folder, _)| by_folder.get(folder)) {
                files[*app].push(i);
            }
        }
        Ok(Source { zip, about, files })
    }
}

/// A piece on its way.
struct Goal {
    piece: Piece,
    /// Where it belongs on this PC.
    to: WinPath,
    /// Where it is unpacked first. The user's own files go to their place at once.
    shelf: Option<WinPath>,
}

/// Where this piece belongs here, if it may go there at all.
fn goal_of(piece: &Piece, all: &All) -> Option<WinPath> {
    let to = all.spots.join(piece.place, &piece.path)?;
    let item = if piece.is_folder { Item::Folder(to.clone()) } else { Item::File(to.clone()) };
    let places = &all.folders.places;
    let is_fine = match piece.part {
        Part::Program => {
            // Again after joining, because one place can be inside of another.
            let place = all.spots.split(&to).map(|(place, _)| place);
            piece.is_folder && matches!(place, Some(Place::Programs | Place::Programs32 | Place::Local | Place::Roaming)) && places.check(&item).is_none()
        }
        part => part_of(places, &all.spots, &item).is_some_and(|(found, ..)| found == part),
    };
    (is_fine && all.home.scope_of(&item, all.folders) == all.scope).then_some(to)
}

fn long(path: &WinPath) -> String {
    format!(r"\\?\{path}")
}

/// The time in a zip file is the one of the place where the PC was.
fn time_of(time: Option<zip::DateTime>) -> Option<SystemTime> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::LocalFileTimeToFileTime;
    use windows_sys::Win32::System::WindowsProgramming::DosDateTimeToFileTime;
    let time = time?;
    let (mut here, mut there) = (FILETIME::default(), FILETIME::default());
    // SAFETY: all of these are plain numbers.
    let worked = unsafe { DosDateTimeToFileTime(time.datepart(), time.timepart(), &mut here) != 0 && LocalFileTimeToFileTime(&here, &mut there) != 0 };
    let since_1601 = (u64::from(there.dwHighDateTime) << 32) | u64::from(there.dwLowDateTime);
    let since_1970 = since_1601.checked_sub(116_444_736_000_000_000).filter(|_| worked)?;
    Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(since_1970.checked_mul(100)?))
}

/// Smaller files are written by several threads. Making a file takes longer than
/// filling it, because the virus scanner looks at each.
const LARGE: u64 = 4 << 20;
const WRITERS: usize = 4;

struct Ready {
    to: WinPath,
    bytes: Vec<u8>,
    time: Option<SystemTime>,
}

fn write(ready: &Ready) -> std::io::Result<()> {
    let mut file = File::create_new(long(&ready.to))?;
    file.write_all(&ready.bytes)?;
    if let Some(time) = ready.time {
        _ = file.set_modified(time);
    }
    Ok(())
}

fn sentence(problem: std::io::Error) -> String {
    if problem.kind() == std::io::ErrorKind::InvalidData { NOT_A_BACKUP.into() } else { Problem::from(problem).sentence() }
}

/// Unpacks what belongs to these goals.
fn unpack(source: &mut Source, app: usize, goals: &[Goal], all: &All, moves: &Moves, out: &mut Brought, go_on: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
    let Source { zip, about, files } = source;
    let folder = &about.apps[app].folder;
    let is_broken = Mutex::new(None::<String>);
    let break_off = |problem: std::io::Error| _ = crate::work::lock(&is_broken).get_or_insert_with(|| sentence(problem));
    let (send, ready) = sync_channel::<Ready>(WRITERS * 8);
    let ready = Mutex::new(ready);
    std::thread::scope(|s| {
        for _ in 0..WRITERS {
            s.spawn(|| {
                loop {
                    let Ok(one) = crate::work::lock(&ready).recv() else { return };
                    if let Err(problem) = write(&one) {
                        break_off(problem);
                    }
                }
            });
        }
        // Dropped at the end of this, so that the threads end.
        let send = send;
        for at in &files[app] {
            if let Some(why) = crate::work::lock(&is_broken).clone() {
                return Err(why);
            }
            let mut entry = zip.by_index(*at).map_err(|_| NOT_A_BACKUP)?;
            let Ok(name) = entry.name().map(|n| n.into_owned()) else { continue };
            let Some((place, more)) = name.strip_prefix(folder.as_str()).and_then(|n| n.strip_prefix('/')).and_then(|n| n.split_once('/')) else { continue };
            let is_folder = more.ends_with('/');
            // The first goal around it. No place is a part of another in a sound file.
            let found = goals.iter().filter(|g| g.piece.place.name() == place).find_map(|goal| {
                let to = all.spots.join(goal.piece.place, more.trim_end_matches('/'))?;
                (to.is_inside(&goal.to) || (to == goal.to && !goal.piece.is_folder)).then_some((goal, to))
            });
            let Some((goal, to)) = found else { continue };
            let to = match &goal.shelf {
                Some(shelf) if to == goal.to => shelf.clone(),
                Some(shelf) => match to.as_str().get(goal.to.as_str().len() + 1..).and_then(|rest| shelf.join(rest)) {
                    Some(to) => to,
                    None => continue,
                },
                None if files::exists(&to) => {
                    out.there += usize::from(!is_folder);
                    continue;
                }
                None => to,
            };
            if is_folder {
                files::make(&to).map_err(|p| p.sentence())?;
                continue;
            }
            files::make(&to.parent().ok_or(NOT_A_BACKUP)?).map_err(|p| p.sentence())?;
            let (len, time) = (entry.size(), time_of(entry.last_modified()));
            // More than it says would be a trap.
            let mut content = (&mut entry).take(len);
            out.files += 1;
            if len < LARGE || moves.could_change(&name, len) {
                let mut bytes = Vec::with_capacity(len.min(LARGE) as usize);
                content.read_to_end(&mut bytes).map_err(sentence)?;
                let bytes = moves.in_file(&name, &bytes).unwrap_or(bytes);
                _ = send.send(Ready { to, bytes, time });
                if !go_on(len) {
                    return Err(STOPPED.into());
                }
                continue;
            }
            let mut file = File::create_new(long(&to)).map_err(sentence)?;
            let mut buffer = vec![0; 1 << 20];
            loop {
                let n = content.read(&mut buffer).map_err(sentence)?;
                if n == 0 {
                    break;
                }
                file.write_all(&buffer[..n]).map_err(sentence)?;
                if !go_on(n as u64) {
                    return Err(STOPPED.into());
                }
            }
            if let Some(time) = time {
                _ = file.set_modified(time);
            }
        }
        Ok(())
    })?;
    let broken = crate::work::lock(&is_broken).take();
    broken.map_or(Ok(()), Err)
}

/// Moves it to its place. When something is there that could not go, only what is
/// missing comes.
fn put(from: &WinPath, to: &WinPath, stayed: &mut Vec<(String, Problem)>) {
    match files::rename(from, to) {
        Ok(()) => {}
        Err(Problem::Taken | Problem::NotAllowed) if files::is_real_folder(from) && files::is_real_folder(to) => {
            for inner in files::entries(from).unwrap_or_default() {
                match to.join(inner.name()) {
                    Some(target) => put(&inner, &target, stayed),
                    None => stayed.push((inner.to_string(), Problem::LeadsElsewhere)),
                }
            }
        }
        Err(problem) => stayed.push((to.to_string(), problem)),
    }
}

/// Lets go of what is there now. It goes to the leftover trash.
fn replace(item: &Item, batch: &mut Batch, out: &mut Brought) {
    out.replaced_bytes += match item {
        Item::Folder(path) => measure::folders(std::slice::from_ref(path), &|| false).unwrap_or(0),
        Item::File(path) => std::fs::metadata(long(path)).map_or(0, |m| m.len()),
        _ => 0,
    };
    let problems = batch.take(item, &[]);
    if !problems.iter().any(|(what, _)| what == item) {
        out.replaced.push(item.clone());
    }
}

fn place(goal: &Goal, shelf: &WinPath, all: &All, batch: Option<&mut Batch>, out: &mut Brought) -> Result<(), String> {
    // There was nothing in it.
    if !files::exists(shelf) {
        return Ok(());
    }
    let to = &goal.to;
    let mut stayed = Vec::new();
    if goal.piece.stays {
        let Some(batch) = batch else { return Ok(()) };
        // Windows makes this folder when it installs the app.
        if !files::is_real_folder(to) {
            out.stayed.push((to.to_string(), Problem::Gone));
            return Ok(());
        }
        for old in files::entries(to).unwrap_or_default() {
            let item = if files::is_real_folder(&old) { Item::Folder(old) } else { Item::File(old) };
            replace(&item, batch, out);
        }
        for new in files::entries(shelf).unwrap_or_default() {
            let Some(target) = to.join(new.name()) else { continue };
            put(&new, &target, &mut stayed);
            _ = files::inherit_rights(&target);
        }
    } else {
        if files::exists(to) {
            let item = if files::is_real_folder(to) { Item::Folder(to.clone()) } else { Item::File(to.clone()) };
            match batch {
                Some(batch) => replace(&item, batch, out),
                None if goal.piece.part == Part::Program => return Err(format!("The folder {to} is still there from before. Remove it first.")),
                // Settings of all users, which another one may need.
                None => {
                    out.there += 1;
                    return Ok(());
                }
            }
        }
        if let Some(above) = to.parent() {
            files::make(&above).map_err(|p| p.sentence())?;
        }
        put(shelf, to, &mut stayed);
        if all.scope == Scope::Machine {
            files::inherit_rights(to).map_err(|p| p.sentence())?;
        }
    }
    out.stayed.extend(stayed);
    Ok(())
}

fn changed(value: Value, moves: &Moves) -> Value {
    const MULTI: u32 = 7;
    if let Some(new) = registry::text_of(&value).and_then(|text| moves.in_registry(&text)) {
        return registry::with_text(&value, &new);
    }
    if value.kind == MULTI {
        let units: Vec<u16> = value.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        if let Some(new) = String::from_utf16(&units).ok().and_then(|text| moves.in_registry(&text)) {
            return Value { data: new.encode_utf16().flat_map(u16::to_le_bytes).collect(), ..value };
        }
    }
    value
}

fn follow(tree: Tree, moves: &Moves) -> Tree {
    const LINK: u32 = 6;
    Tree {
        name: tree.name,
        // A link in the registry would lead elsewhere.
        values: tree.values.into_iter().filter(|v| v.kind != LINK).map(|v| changed(v, moves)).collect(),
        below: tree.below.into_iter().filter(|b| !b.name.contains('\\')).map(|b| follow(b, moves)).collect(),
        rights: vec![],
    }
}

/// Uninstalling starts whatever is written here, often as administrator. So it must be
/// one of the app's own programs.
fn only_own_programs(tree: &mut Tree, own: &[WinPath]) {
    let is_own = |value: &Value| {
        let text = registry::text_of(value).unwrap_or_default().to_uppercase();
        let text = text.trim_start().trim_start_matches('"');
        own.iter().any(|f| text.strip_prefix(f.key()).is_some_and(|rest| rest.starts_with('\\') && !rest.contains(r"\..\")))
    };
    tree.values.retain(|v| !["uninstallstring", "quietuninstallstring", "modifypath"].contains(&v.name.to_lowercase().as_str()) || is_own(v));
}

fn is_uninstall_entry(item: &Item) -> bool {
    item.reg().is_some_and(|k| k.key().contains(r"\CURRENTVERSION\UNINSTALL\"))
}

fn entries(content: Entries, wish: &Wish, programs: &[WinPath], all: &All, moves: &Moves, mut batch: Option<&mut Batch>, out: &mut Brought) {
    let hive = if all.scope == Scope::Machine { Hive::Machine } else { Hive::User };
    let places = &all.folders.places;
    for (part, key, tree) in content.keys {
        let item = Item::Key(key.clone());
        if !wish.has(part) || key.hive() != hive || !may_come(places, &item, part) {
            continue;
        }
        let mut tree = follow(tree, moves);
        if is_uninstall_entry(&item) {
            only_own_programs(&mut tree, programs);
        }
        if part == Part::Data
            && let Some(batch) = batch.as_deref_mut()
            && registry::read_tree(&key).is_ok()
        {
            replace(&item, batch, out);
        }
        if let Err(problem) = registry::restore_tree(&key, &tree) {
            out.stayed.push((key.to_string(), problem));
        }
    }
    for (key, value) in content.values {
        let item = Item::Value(key.clone(), value.name.clone());
        if wish.program && key.hive() == hive && may_come(places, &item, Part::Program) {
            // Another app's choice stays.
            _ = registry::restore_value(&key, &changed(value, moves));
        }
    }
    let is_ours = |place: Place| (matches!(place, Place::SharedStartMenu | Place::SharedDesktop)) == (all.scope == Scope::Machine);
    for link in content.links.iter().filter(|_| wish.program) {
        let leads_in = link.target.as_ref().and_then(|(place, more)| all.spots.join(*place, more)).is_some_and(|t| programs.iter().any(|f| t.is_inside(f)));
        if leads_in && link.at.as_ref().is_some_and(|(place, _)| is_ours(*place)) {
            _ = link.make(&all.spots);
        }
    }
}

fn tell_windows() {
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    // SAFETY: this message has no content.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}

fn goals(saved: &Saved, wish: &Wish, all: &All) -> Vec<(Piece, WinPath)> {
    saved.pieces.iter().filter(|p| wish.has(p.part)).filter_map(|p| Some((p.clone(), goal_of(p, all)?))).collect()
}

pub(super) fn bring_from(source: &mut Source, all: &All, wish: &Wish, number: u64, mut batch: Option<&mut Batch>, go_on: &mut dyn FnMut(u64) -> bool) -> Result<Brought, String> {
    let saved = source.about.apps.get(wish.app).ok_or(NOT_A_BACKUP)?.clone();
    let moves = Moves::between(&source.about.spots, &all.spots);
    let mut out = Brought::default();
    let around = match all.scope {
        Scope::User => all.home.user.join("restoring"),
        Scope::Machine => all.home.machine.join("restoring"),
    };
    let around = around.ok_or(NOT_A_BACKUP)?;
    let shelf = around.join(&number.to_string()).ok_or(NOT_A_BACKUP)?;
    let goals: Vec<Goal> = goals(&saved, wish, all)
        .into_iter()
        .enumerate()
        .map(|(i, (piece, to))| Goal { shelf: (piece.part != Part::Own).then(|| shelf.join(&i.to_string())).flatten(), piece, to })
        .collect();
    let programs: Vec<WinPath> = saved.pieces.iter().filter(|p| p.part == Part::Program).filter_map(|p| all.spots.join(p.place, &p.path)).collect();
    let content = read_text::<Entries>(&mut source.zip, &format!("{}/{ENTRIES}", saved.folder)).unwrap_or_default();
    let work = || {
        if goals.iter().any(|g| g.shelf.is_some()) {
            if all.scope == Scope::Machine {
                [&all.home.machine, &around, &shelf].into_iter().try_for_each(files::make_protected)
            } else {
                files::make(&shelf)
            }
            .map_err(|p| p.sentence())?;
        }
        unpack(source, wish.app, &goals, all, &moves, &mut out, go_on)?;
        for goal in &goals {
            if let Some(shelf) = &goal.shelf {
                place(goal, shelf, all, batch.as_deref_mut(), &mut out)?;
            }
        }
        entries(content, wish, &programs, all, &moves, batch, &mut out);
        Ok(())
    };
    let result: Result<(), String> = work();
    if files::exists(&shelf) {
        _ = files::delete(&shelf);
    }
    if wish.program {
        tell_windows();
    }
    result.map(|()| out)
}

/// The helper's part: what is for all users.
pub(crate) fn bring(file: &Path, all: &All, wish: &Wish, number: u64, go_on: &mut dyn FnMut(u64) -> bool) -> Result<Brought, String> {
    bring_from(&mut Source::open(file)?, all, wish, number, None, go_on)
}

/// True when something of it is for all users.
fn has_shared(source: &mut Source, all: &All, wish: &Wish) -> bool {
    let Some(saved) = source.about.apps.get(wish.app).cloned() else { return false };
    if !goals(&saved, wish, all).is_empty() {
        return true;
    }
    let content = read_text::<Entries>(&mut source.zip, &format!("{}/{ENTRIES}", saved.folder)).unwrap_or_default();
    wish.program
        && (content.keys.iter().any(|(part, key, _)| *part == Part::Program && key.hive() == Hive::Machine)
            || content.links.iter().any(|l| matches!(l.at, Some((Place::SharedStartMenu | Place::SharedDesktop, _)))))
}

impl Work {
    /// Brings these apps back, one after the other. `tell` hears about each, by its place
    /// in the backup. The error is a sentence, and then nothing was done.
    pub fn restore(&self, file: &Path, wishes: &[Wish], stop: &AtomicBool, tell: &(dyn Fn(usize, Restoring) + Sync)) -> Result<(), String> {
        let mut source = Source::open(file)?;
        let all = List::read().apps;
        // The catcher must not take the changes for an uninstall.
        let _busy = OnlyOne::new(&catcher::busy());
        for wish in wishes {
            let ended = if stop.load(Ordering::Relaxed) { Ok(Ended::Stopped) } else { self.restore_one(file, &mut source, wish, &all, stop, tell) };
            let ended = ended.unwrap_or_else(|why| if why == STOPPED { Ended::Stopped } else { Ended::Failed(why) });
            tell(wish.app, Restoring::Ended(ended));
        }
        self.read_anew();
        Ok(())
    }

    fn restore_one(&self, file: &Path, source: &mut Source, wish: &Wish, apps: &[crate::Listed], stop: &AtomicBool, tell: &(dyn Fn(usize, Restoring) + Sync)) -> Result<Ended, String> {
        let saved = source.about.apps.get(wish.app).ok_or(NOT_A_BACKUP)?.clone();
        let here = apps.iter().find(|l| is_same(&saved.app, l));
        if here.is_some_and(|l| win::processes::running().iter().any(|r| l.installed.app.folders.iter().any(|f| r.file.is_inside(f)))) {
            return Err(format!("{} is open. Close it first, also beside the clock, and try again.", saved.app.name));
        }
        let wants_app = wish.program && here.is_none();
        let part = Wish { program: wants_app && saved.has_program, data: wish.data && saved.has_data, own: wish.own && saved.has_own, ..*wish };
        let of = [(part.program, saved.program), (part.data, saved.data), (part.own, saved.own)].iter().filter(|(is_on, _)| *is_on).map(|(_, n)| n).sum::<u64>();
        let mut done = 0;
        let mut go_on = |n: u64| {
            done += n;
            tell(wish.app, Restoring::Copying { bytes: done.min(of), of });
            !stop.load(Ordering::Relaxed)
        };
        let number = remove::free_id(self.home());
        let mut brought = Brought::default();
        let shared = All::new(self.home(), &self.folders, Scope::Machine);
        if has_shared(source, &shared, &part) {
            let result = if self.is_admin() {
                bring_from(source, &shared, &part, number, None, &mut go_on)
            } else {
                self.admin().ask_again();
                let mut last = 0;
                // The helper says how much it has done, and not how much came since.
                let mut step = |n: usize| go_on((n as u64).saturating_sub(std::mem::replace(&mut last, n as u64)));
                match self.admin().ask(&Request::Bring { number, file: file.into(), wish: part }, &mut step) {
                    Ok(Reply::Brought(result)) => result,
                    _ => Err(Problem::NeedsAdmin.sentence()),
                }
            };
            match result {
                Ok(more) => brought.add(more),
                // Without the app, its settings are of little use now.
                Err(why) if part.program || why == STOPPED => return Err(why),
                Err(_) => brought.stayed.push(("Settings for all users".into(), Problem::NeedsAdmin)),
            }
        }
        // Windows makes the folders of a Store app when it installs it. All others find
        // their settings when they start for the first time.
        let is_late = matches!(saved.app.again, Some(Again::Store(_))) || saved.pieces.iter().any(|p| p.stays);
        let own = All::new(self.home(), &self.folders, Scope::User);
        let mut batch = Batch::start(self.home(), &self.folders, &saved.app.name, Some(number));
        let mut result = Ok(());
        let mut bring_own = |source: &mut Source, batch: &mut Batch, brought: &mut Brought| bring_from(source, &own, &part, number, Some(batch), &mut go_on).map(|more| brought.add(more));
        if !is_late {
            result = bring_own(source, &mut batch, &mut brought);
        }
        let mut needs_restart = false;
        if result.is_ok()
            && wants_app
            && !part.program
            && let Some(again) = saved.again()
        {
            result = run::install_quietly(again, stop, &|step| tell(wish.app, Restoring::Installing(step))).map(|how| needs_restart = how == updates::Ended::NeedsRestart);
        }
        if is_late && result.is_ok() && (part.data || part.own) {
            result = bring_own(source, &mut batch, &mut brought);
        }
        let id = here.map_or_else(|| saved.app.name.clone(), |l| l.app.id.clone());
        let past = Past {
            number,
            app: saved.app.name.clone(),
            app_id: id.clone(),
            items: brought.replaced.len(),
            bytes: brought.replaced_bytes,
            stayed: 0,
            fate: Fate::Kept,
            again: None,
            needs_admin: false,
            is_reset: false,
            is_restore: true,
        };
        if batch.finish().is_some() {
            _ = self.shelf.change_history(|all| all.push(past));
        }
        self.forget_data(&id);
        result?;
        let is_whole = here.is_some() || !wants_app || part.program || saved.again().is_some();
        Ok(if is_whole { Ended::Done { needs_restart, brought } } else { Ended::SettingsOnly { brought } })
    }

    /// Before the settings from before a restore come back, the restored ones go to the
    /// leftover trash in their turn.
    pub(crate) fn make_room_again(&self, past: &Past) -> Result<(), Problem> {
        let there: Vec<Item> = remove::things(self.home(), past.number).into_iter().filter(|item| match item {
            Item::Folder(path) | Item::File(path) => files::exists(path),
            Item::Key(key) => registry::read_tree(key).is_ok(),
            _ => false,
        }).collect();
        if there.is_empty() {
            return Ok(());
        }
        let list = List::read();
        let own = list.apps.iter().find(|l| l.app.id == past.app_id).map(|l| l.installed.app.folders.clone()).unwrap_or_default();
        if win::processes::running().iter().any(|r| own.iter().any(|f| r.file.is_inside(f))) {
            return Err(Problem::InUse);
        }
        let number = remove::free_id(self.home());
        let (mut out, mut batch) = (Brought::default(), Batch::start(self.home(), &self.folders, &past.app, Some(number)));
        there.iter().for_each(|item| replace(item, &mut batch, &mut out));
        if batch.finish().is_some() {
            let new = Past { number, items: out.replaced.len(), bytes: out.replaced_bytes, ..past.clone() };
            _ = self.shelf.change_history(|all| all.push(new));
        }
        Ok(())
    }
}
