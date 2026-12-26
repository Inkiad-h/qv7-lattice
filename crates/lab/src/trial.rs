//! Removes what OCD found, looks at what is gone, brings it back, and looks
//! again. Nothing else may be missing in between, and nothing at all at the end.
use crate::score::{Judged, exists};
use crate::snapshot;
use catcher::Remains;
use nasty::Fate;
use remove::{Home, Options, registry, services, tasks};
use rules::{Item, Rating};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Instant;
use win::{Folders, Found, Pc};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Trial {
    /// How many things were to be removed, and how many of them went completely.
    pub chosen: usize,
    pub gone: usize,
    pub seconds: f64,
    pub undo_seconds: f64,
    /// How long reading the PC and checking the app again took, before that.
    #[serde(default)]
    pub reading: f64,
    /// What stayed, and why.
    pub stayed: Vec<String>,
    /// OCD says it is gone, but it is there. Must be empty.
    pub still_there: Vec<String>,
    /// Gone, although nobody chose it. Must be empty.
    pub lost: Vec<String>,
    /// Missing or different after bringing everything back. Must be empty.
    pub not_restored: Vec<String>,
}

impl Trial {
    pub fn went_wrong(&self) -> bool {
        !(self.still_there.is_empty() && self.lost.is_empty() && self.not_restored.is_empty())
    }
}

/// What is in a file or folder, with its dates and rights.
fn content(path: &Path, out: &mut BTreeMap<String, String>) {
    use std::os::windows::fs::MetadataExt;
    let about = match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => format!("folder {} {}", m.file_attributes(), m.creation_time()),
        Ok(m) => {
            let hash = std::fs::read(path).map(|raw| raw.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)));
            format!("file {} {} {} {} {hash:?}", m.file_attributes(), m.creation_time(), m.last_write_time(), m.len())
        }
        Err(problem) => problem.to_string(),
    };
    out.insert(path.display().to_string(), about);
    if path.is_dir() && !path.is_symlink() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            content(&entry.path(), out);
        }
    }
}

fn state(items: &[Item]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for item in items {
        let text = match item {
            Item::Folder(path) | Item::File(path) => {
                content(Path::new(path.as_str()), &mut out);
                let rights = Command::new("icacls").arg(path.as_str()).output();
                rights.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
            }
            Item::Key(key) => format!("{:?}", registry::read_tree(key)),
            Item::Value(key, name) => format!("{:?}", registry::read_value(key, name)),
            Item::PathPart(key, _) => format!("{:?}", registry::read_value(key, "Path")),
            Item::Service(name) => format!("{:?}", services::read(name)),
            Item::Task(path) => format!("{:?}", tasks::read(path)),
            // It cannot come back, and we say so.
            Item::Package(_) => continue,
        };
        out.insert(item.to_string(), text);
    }
    out
}

/// What the user would tick. In our own apps we know better, so there everything
/// goes that the app left, also what OCD does not dare to tick by itself.
fn is_chosen(found: &Found, facts: &[Judged]) -> bool {
    let about = |fate: Fate| facts.iter().any(|j| j.fact.fate == fate && (found.takes(&j.fact.item) || j.fact.item.covers(&found.item)));
    found.verdict.ticked || (found.verdict.rating < Rating::YourFiles && about(Fate::Left) && !about(Fate::Keep))
}

/// Windows writes these again by itself, whenever a program ends.
fn is_history(item: &Item) -> bool {
    matches!(item, Item::Value(key, _) if win::is_history_list(key))
}

/// What Windows keeps about a package goes with it, and comes back only with it.
fn is_of_package(what: &str, packages: &[(&str, &str)]) -> bool {
    let what = what.to_lowercase();
    let is_in = |(name, hash): &(&str, &str)| what.contains(&name.to_lowercase()) && what.contains(&hash.to_lowercase());
    packages.iter().any(is_in) || (!packages.is_empty() && what.contains(r"\packagedcom\"))
}

fn is_missing(item: &Item, now: &[Item]) -> bool {
    now.binary_search(item).is_err() && !snapshot::is_known_noise(item)
}

/// `before` is everything on the machine now.
pub fn run(folders: &Folders, remains: &[Remains], facts: &[Judged], before: &[Item]) -> Trial {
    let mut trial = Trial::default();
    let Some(home) = Home::usual(folders, "OCD") else { return trial };
    assert!(remove::use_admin_rights(), "GitHub's machines let us do everything");
    let chosen: Vec<&Found> = remains.iter().flat_map(|r| &r.found).filter(|f| is_chosen(f, facts)).collect();
    let items: Vec<Item> = chosen.iter().map(|f| f.item.clone()).collect();
    trial.chosen = items.len();
    let old = state(&items);
    let packages: Vec<(&str, &str)> = items.iter().filter_map(|i| match i {
        Item::Package(full) => Some((full.split_once('_')?.0, full.rsplit_once('_')?.1)),
        _ => None,
    }).collect();

    let mut numbers = Vec::new();
    for one in remains {
        let wanted: Vec<Item> = one.found.iter().map(|f| f.item.clone()).filter(|i| items.contains(i)).collect();
        let start = Instant::now();
        let pc = Pc::read();
        trial.reading += start.elapsed().as_secs_f64();
        println!("reading this PC: {:?}", pc.timings);
        let start = Instant::now();
        println!("checking again: {} things in {:?}", pc.check(&one.known, &|| false).len(), start.elapsed());
        let start = Instant::now();
        let outcome = remove::remove(&home, &pc, &one.known, &wanted, Options { close_programs: true, ..Default::default() });
        trial.seconds += start.elapsed().as_secs_f64();
        trial.gone += outcome.gone.len();
        trial.stayed.extend(outcome.stayed.iter().map(|(item, problem)| format!("{item}: {}", problem.sentence())));
        numbers.extend(outcome.id);
        let after = snapshot::take(folders);
        let keeps_something = |item: &Item| one.found.iter().any(|f| f.item == *item && !f.except.is_empty());
        let there = outcome.gone.iter().filter(|i| exists(i, &after) && !keeps_something(i) && !is_history(i));
        trial.still_there.extend(there.map(Item::to_string));
        let lost = before.iter().filter(|i| is_missing(i, &after) && !chosen.iter().any(|f| f.takes(i)) && !is_of_package(&i.to_string(), &packages));
        trial.lost.extend(lost.map(Item::to_string));
    }
    println!("removed {} of {} things in {:.1} s", trial.gone, trial.chosen, trial.seconds);

    let start = Instant::now();
    for number in numbers.into_iter().rev() {
        match remove::undo(&home, folders, number) {
            Ok(problems) => {
                let problems = problems.iter().filter(|(item, _)| !is_history(item) && !matches!(item, Item::Package(_)));
                trial.not_restored.extend(problems.map(|(item, problem)| format!("{item}: {}", problem.sentence())));
            }
            Err(problem) => trial.not_restored.push(format!("number {number}: {}", problem.sentence())),
        }
    }
    trial.undo_seconds = start.elapsed().as_secs_f64();
    let after = snapshot::take(folders);
    trial.not_restored.extend(before.iter().filter(|i| is_missing(i, &after) && !is_of_package(&i.to_string(), &packages)).map(|i| format!("{i} is missing")));
    let new = state(&items);
    let histories: Vec<String> = items.iter().filter(|i| is_history(i)).map(Item::to_string).collect();
    for (what, was) in &old {
        let is = new.get(what);
        if is != Some(was) && !histories.contains(what) && !is_of_package(what, &packages) {
            // From where they differ, which can be far behind the start.
            let same = is.map_or(0, |is| was.chars().zip(is.chars()).take_while(|(a, b)| a == b).count()).saturating_sub(80);
            let short = |text: &str| text.chars().skip(same).take(400).collect::<String>();
            trial.not_restored.push(format!("{what} was {} and is {}", short(was), short(is.map_or("missing", String::as_str))));
        }
    }
    trial
}
