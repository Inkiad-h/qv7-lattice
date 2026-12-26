use crate::{RegPath, WinPath};
use serde::{Deserialize, Serialize};

/// Something an app can leave behind.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Item {
    /// A folder with everything in it.
    Folder(WinPath),
    File(WinPath),
    /// A registry key with everything in it.
    Key(RegPath),
    /// One registry value. An empty name is the key's default value.
    Value(RegPath, String),
    /// A Windows service or driver, by its internal name.
    Service(String),
    /// A scheduled task, by its full path in the task list.
    Task(String),
    /// One folder inside a PATH variable. The rest of the variable stays.
    PathPart(RegPath, WinPath),
    /// A small package that a normal app registered, by its full name.
    Package(String),
}

impl Item {
    pub fn path(&self) -> Option<&WinPath> {
        match self {
            Item::Folder(p) | Item::File(p) => Some(p),
            _ => None,
        }
    }

    pub fn reg(&self) -> Option<&RegPath> {
        match self {
            Item::Key(k) | Item::Value(k, _) | Item::PathPart(k, _) => Some(k),
            _ => None,
        }
    }

    /// True when removing `self` would also remove `other`.
    pub fn covers(&self, other: &Item) -> bool {
        if self == other {
            return true;
        }
        match (self, other) {
            (Item::Folder(a), Item::Folder(b) | Item::File(b)) => b.is_inside(a),
            (Item::Key(a), Item::Key(b)) => b.is_inside(a),
            (Item::Key(a), Item::Value(b, _) | Item::PathPart(b, _)) => b.is_same_or_inside(a),
            (Item::Value(a, n), Item::PathPart(b, _)) => a == b && n.eq_ignore_ascii_case("Path"),
            _ => false,
        }
    }
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Item::Folder(p) | Item::File(p) => write!(f, "{p}"),
            Item::Key(k) => write!(f, "{k}"),
            Item::Value(k, n) if n.is_empty() => write!(f, "{k} (default)"),
            Item::Value(k, n) => write!(f, "{k} : {n}"),
            Item::Service(n) => write!(f, "service {n}"),
            Item::Task(n) => write!(f, "task {n}"),
            Item::PathPart(k, p) => write!(f, "{p} in PATH ({k})"),
            Item::Package(n) => write!(f, "package {n}"),
        }
    }
}
