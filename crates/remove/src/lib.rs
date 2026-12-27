//! Removes what the user agreed to, and can bring all of it back.
//!
//! This is the only part of OCD that changes anything. Nothing is deleted right
//! away: files are moved aside, and everything else is written down first. Only
//! `forget` deletes for good.
mod batch;
mod close;
pub mod files;
mod journal;
mod packages;
mod problem;
pub mod registry;
mod rights;
pub mod services;
mod step;
pub mod tasks;

pub use batch::{Batch, Home, Removal, Scope, forget, forget_in, free_id, removals, things, undo, undo_in};
pub use problem::Problem;
pub use rights::use_admin_rights;

use rules::{Item, Rating, Veto, WinPath};
use std::cmp::Reverse;
use win::{Found, Known, Pc};

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Also close the app's programs that still run. Without this, whatever a
    /// running program uses stays.
    pub close_programs: bool,
    /// The number of this removal, when another program does a part of it.
    pub id: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// The number to undo it with. Nothing when nothing was removed.
    pub id: Option<u64>,
    pub gone: Vec<Item>,
    /// What stayed, or pieces of it, and why.
    pub stayed: Vec<(Item, Problem)>,
}

fn is_there(item: &Item, pc: &Pc) -> bool {
    match item {
        Item::Folder(path) | Item::File(path) => files::exists(path),
        Item::Key(key) => !matches!(win::Key::open(key), Err(win::Problem::Missing)),
        Item::Value(key, name) => !matches!(registry::read_value(key, name), Err(Problem::Gone)),
        Item::Service(name) => !matches!(services::read(name), Err(Problem::Gone)),
        Item::Task(path) => !matches!(tasks::read(path), Err(Problem::Gone)),
        Item::PathPart(..) | Item::Package(_) => pc.registrations.iter().any(|r| r.item == *item),
    }
}

/// Looks at the item once more. What the user saw may be old, and the records it
/// came from could have been changed. Gives what must stay inside it.
fn agree<'a>(pc: &Pc, now: &'a [Found], item: &Item, options: Options) -> Result<&'a [WinPath], Problem> {
    let found = now.iter().find(|f| f.item == *item);
    // By now it may go as a part of something larger. That can also be something that
    // must stay, and then it says nothing about an item that is gone by itself.
    let larger = || now.iter().find(|f| f.takes(item)).filter(|_| is_there(item, pc));
    let Some(found) = found.or_else(larger) else {
        // An uninstaller may have told Windows by now to delete it at the next restart.
        let goes_anyway = item.path().is_some_and(|p| pc.going_away.contains(p));
        return Err(if !goes_anyway && is_there(item, pc) { Problem::NotAgreed } else { Problem::Gone });
    };
    match (&found.verdict.veto, found.verdict.rating) {
        (Some(Veto::Running(_)), _) if !options.close_programs => Err(Problem::InUse),
        (Some(Veto::Running(_)) | None, Rating::Safe | Rating::CheckFirst | Rating::YourFiles) => Ok(&found.except),
        _ => Err(Problem::NotAgreed),
    }
}

/// What starts programs goes first, so that nothing comes back to life. Folders
/// go late, because others are often inside them. Windows makes a note when a
/// program ends, so its history comes last.
fn turn(item: &Item) -> u8 {
    match item {
        Item::Task(_) => 0,
        Item::Service(_) | Item::Package(_) => 1,
        Item::Value(key, _) if win::is_history_list(key) => 6,
        Item::Value(..) | Item::PathPart(..) => 2,
        Item::Key(_) => 3,
        Item::File(_) => 4,
        Item::Folder(_) => 5,
    }
}

/// Removes these items of an uninstalled app. `pc` must be read just before, and
/// `known` is what was known about the app while it was installed.
pub fn remove(home: &Home, pc: &Pc, known: &Known, wanted: &[Item], options: Options) -> Outcome {
    remove_step_by_step(home, pc, known, wanted, options, &mut |_| true)
}

/// Says after each item how many were dealt with. Stops when the answer is no.
/// What was not reached then is in neither list of the outcome.
pub fn remove_step_by_step(
    home: &Home, pc: &Pc, known: &Known, wanted: &[Item], options: Options, go_on: &mut dyn FnMut(usize) -> bool,
) -> Outcome {
    let mut outcome = Outcome::default();
    let now = pc.check(known, &|| false);
    let mut agreed: Vec<(&Item, &[WinPath])> = Vec::new();
    for item in wanted {
        match agree(pc, &now, item, options) {
            Ok(keeps) => agreed.push((item, keeps)),
            Err(problem) => {
                if std::env::var_os("OCD_TIMES").is_some() {
                    println!("    not agreed: {item}: {problem:?}, {:?}, there {}", now.iter().find(|f| f.item == *item).map(|f| &f.verdict), is_there(item, pc));
                }
                outcome.stayed.push((item.clone(), problem));
            }
        }
    }
    // What is further inside goes first, so that it is still where it was.
    agreed.sort_by_key(|(item, _)| (turn(item), Reverse(item.to_string().matches('\\').count())));
    let is_ours = |file: &WinPath| agreed.iter().any(|(item, _)| item.path().is_some_and(|p| file.is_same_or_inside(p)));
    let mut batch = Batch::start(home, &pc.folders, &known.installed.app.name, options.id);
    let mut must_close = options.close_programs;
    let refused = outcome.stayed.len();
    for (i, (item, keeps)) in agreed.iter().enumerate() {
        if !go_on(refused + i) {
            break;
        }
        if must_close && turn(item) > 1 {
            close::close(&is_ours);
            must_close = false;
        }
        let mut problems = batch.take(item, keeps);
        // Windows took it away with something that went before.
        problems.retain(|(what, problem)| what != *item || *problem != Problem::Gone);
        if problems.is_empty() {
            outcome.gone.push((*item).clone());
        }
        outcome.stayed.extend(problems);
    }
    outcome.id = batch.finish();
    outcome
}
