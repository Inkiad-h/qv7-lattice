//! One change, with everything that is needed to take it back.
use crate::problem::Problem;
use crate::registry::{self, Tree, Value};
use crate::services::{self, Service};
use crate::tasks::{self, Task};
use crate::{files, packages};
use rules::{Hive, Item, RegPath, WinPath};
use serde::{Deserialize, Serialize};
use win::Folders;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Step {
    /// A file or a whole folder went to where removed things are kept.
    Moved { from: WinPath, to: WinPath },
    Key { path: RegPath, saved: Tree },
    Value { key: RegPath, saved: Value },
    /// Some folders were taken out of a PATH variable. Each has its position.
    PathParts { key: RegPath, parts: Vec<(usize, String)>, saved: Value },
    Service { name: String, config: Service, saved: Tree },
    Task { path: String, saved: Task },
    /// Windows gives no copy of a package, so this is the one thing that cannot return.
    Package { name: String },
}

fn service_key(name: &str) -> Result<RegPath, Problem> {
    RegPath::new(Hive::Machine, &format!(r"SYSTEM\CurrentControlSet\Services\{name}")).ok_or(Problem::Gone)
}

fn parts_of(text: &str) -> Vec<&str> {
    if text.is_empty() { vec![] } else { text.split(';').collect() }
}

impl Step {
    /// Reads what it takes to bring this item back. `to` is only for files.
    pub fn of(item: &Item, folders: &Folders, to: &WinPath) -> Result<Step, Problem> {
        Ok(match item {
            Item::Folder(from) | Item::File(from) => {
                if !files::exists(from) {
                    return Err(Problem::Gone);
                }
                Step::Moved { from: from.clone(), to: to.clone() }
            }
            Item::Key(path) => Step::Key { path: path.clone(), saved: registry::read_tree(path)? },
            Item::Value(key, name) => Step::Value { key: key.clone(), saved: registry::read_value(key, name)? },
            Item::PathPart(key, folder) => {
                let saved = registry::read_value(key, "Path")?;
                let text = registry::text_of(&saved).ok_or(Problem::NotAgreed)?;
                let parts = parts_of(&text).into_iter().enumerate();
                let parts: Vec<(usize, String)> = parts.filter(|(_, p)| folders.path_part(p).as_ref() == Some(folder)).map(|(i, p)| (i, p.into())).collect();
                if parts.is_empty() {
                    return Err(Problem::Gone);
                }
                Step::PathParts { key: key.clone(), parts, saved }
            }
            Item::Service(name) => {
                let mut saved = registry::read_tree(&service_key(name)?)?;
                // Windows keeps this for as long as the driver runs, and makes it again.
                saved.below.retain(|key| !key.name.eq_ignore_ascii_case("Enum"));
                Step::Service { name: name.clone(), config: services::read(name)?, saved }
            }
            Item::Task(path) => Step::Task { path: path.clone(), saved: tasks::read(path)? },
            Item::Package(name) => Step::Package { name: name.clone() },
        })
    }

    /// What the user agreed to remove with this step, or a piece of it.
    pub fn item(&self) -> Item {
        match self {
            // Only the place matters here, and both kinds have the same rules.
            Step::Moved { from, .. } => Item::Folder(from.clone()),
            Step::Key { path, .. } => Item::Key(path.clone()),
            Step::Value { key, saved } => Item::Value(key.clone(), saved.name.clone()),
            Step::PathParts { key, saved, .. } => Item::Value(key.clone(), saved.name.clone()),
            Step::Service { name, .. } => Item::Service(name.clone()),
            Step::Task { path, .. } => Item::Task(path.clone()),
            Step::Package { name } => Item::Package(name.clone()),
        }
    }

    pub fn act(&self) -> Result<(), Problem> {
        match self {
            Step::Moved { from, to } => files::rename(from, to),
            Step::Key { path, .. } => registry::delete_tree(path),
            Step::Value { key, saved } => registry::delete_value(key, &saved.name),
            Step::PathParts { key, parts, saved } => {
                if registry::read_value(key, &saved.name)? != *saved {
                    return Err(Problem::NotAgreed);
                }
                let text = registry::text_of(saved).ok_or(Problem::NotAgreed)?;
                let rest = parts_of(&text).into_iter().enumerate().filter(|(i, _)| parts.iter().all(|(at, _)| at != i));
                let rest: Vec<&str> = rest.map(|(_, part)| part).collect();
                registry::write_value(key, &registry::with_text(saved, &rest.join(";")))
            }
            Step::Service { name, .. } => services::delete(name),
            Step::Task { path, .. } => tasks::delete(path),
            Step::Package { name } => packages::delete(name),
        }
    }

    /// Works from any state in between, and may be done twice.
    pub fn undo(&self) -> Result<(), Problem> {
        match self {
            Step::Moved { from, to } => give_back(to, from),
            Step::Key { path, saved } => registry::restore_tree(path, saved),
            Step::Value { key, saved } => registry::restore_value(key, saved),
            Step::PathParts { key, parts, saved } => {
                let now = match registry::read_value(key, &saved.name) {
                    Err(Problem::Gone) => return registry::restore_value(key, saved),
                    now => now?,
                };
                // Others may have changed it since, so only our parts go back in.
                let text = registry::text_of(&now).ok_or(Problem::Taken)?;
                let mut all = parts_of(&text);
                for (at, part) in parts {
                    if !all.iter().any(|p| p.eq_ignore_ascii_case(part)) {
                        all.insert((*at).min(all.len()), part);
                    }
                }
                registry::write_value(key, &registry::with_text(&now, &all.join(";")))
            }
            Step::Service { name, config, saved } => {
                services::create(name, config)?;
                registry::restore_tree(&service_key(name)?, saved)
            }
            Step::Task { path, saved } => tasks::create(path, saved),
            Step::Package { .. } => Err(Problem::GoneForGood),
        }
    }
}

/// Moves something back to its place. When something newer is there, only what is
/// missing comes back, and the rest stays where it is kept.
fn give_back(kept: &WinPath, place: &WinPath) -> Result<(), Problem> {
    if !files::exists(kept) {
        return if files::exists(place) { Ok(()) } else { Err(Problem::Gone) };
    }
    if let Some(above) = place.parent().filter(|p| !p.is_drive()) {
        files::make(&above)?;
    }
    match files::rename(kept, place) {
        Err(Problem::Taken) if files::is_real_folder(kept) && files::is_real_folder(place) => {
            let mut result = Ok(());
            for inner in files::entries(kept)? {
                let target = place.join(inner.name()).ok_or(Problem::LeadsElsewhere)?;
                result = result.and(give_back(&inner, &target));
            }
            result?;
            files::delete(kept)
        }
        other => other,
    }
}
