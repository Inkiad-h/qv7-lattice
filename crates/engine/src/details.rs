//! What an app does on this PC, for the pane beside the list.
use crate::list::Listed;
use rules::{Evidence, Hive, Item, Kind, Rating, RegPath, WinPath};
use std::path::Path;
use win::{Data, Key, Known, Pc, Registration, Source};
use windows_sys::Win32::System::Services::*;

/// Where Task Manager notes what was switched off.
const SWITCHES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
/// Where Store apps have their own switches.
const STORE_SWITCHES: &str = r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub name: String,
    pub is_on: bool,
    pub switch: Switch,
}

/// Where a start can be switched, without changing the start itself.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Switch {
    /// A value in one of Task Manager's lists.
    Listed { key: RegPath, name: String },
    /// A task of a Store app.
    Store { key: RegPath },
}

impl Switch {
    pub fn needs_admin(&self) -> bool {
        matches!(self, Switch::Listed { key, .. } if key.hive() == Hive::Machine)
    }

    /// True for the places that `starts` gives, and no others.
    pub fn is_sound(&self) -> bool {
        match self {
            Switch::Listed { key, name } => {
                let known = ["Run", "Run32", "StartupFolder"].iter().any(|list| key.as_str().eq_ignore_ascii_case(&format!(r"{SWITCHES}\{list}")));
                known && !name.is_empty()
            }
            Switch::Store { key } => key.hive() == Hive::User && key.key().starts_with(&format!(r"{}\", STORE_SWITCHES.to_uppercase())),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Details {
    /// Settings, sign-ins and other data.
    pub data: u64,
    pub starts: Vec<Start>,
    /// The name of each service, and whether it runs now.
    pub services: Vec<(String, bool)>,
    /// Other apps that arrived with it, by their id.
    pub came_along: Vec<String>,
    pub is_well_known: bool,
    pub change: Option<Change>,
}

/// How to change an installed app, as in Windows Settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Command(String),
    Product(String),
}

fn is_on(key: &RegPath, name: &str) -> bool {
    // An odd first number means off. Without a note, it is on.
    let Ok(key) = Key::open(key) else { return true };
    !matches!(key.get("", name), Some(Data::Other(raw)) if raw.first().is_some_and(|b| b % 2 == 1))
}

/// The switch for a start that the registry or the Startup folder holds.
fn switch_of(item: &Item) -> Option<(String, Switch)> {
    let (hive, list, name) = match item {
        Item::Value(key, name) => {
            // One-time starts have no switch.
            if !key.name().eq_ignore_ascii_case("Run") {
                return None;
            }
            (key.hive(), if key.key().contains(r"\WOW6432NODE\") { "Run32" } else { "Run" }, name.clone())
        }
        Item::File(path) => {
            let place = path.key();
            if !place.contains(r"\START MENU\PROGRAMS\STARTUP\") {
                return None;
            }
            let hive = if place.contains(r"\PROGRAMDATA\") { Hive::Machine } else { Hive::User };
            (hive, "StartupFolder", path.name().to_string())
        }
        _ => return None,
    };
    let key = RegPath::new(hive, &format!(r"{SWITCHES}\{list}"))?;
    let shown = name.strip_suffix(".lnk").unwrap_or(&name).to_string();
    Some((shown, Switch::Listed { key, name }))
}

fn store_starts(family: &str) -> Vec<Start> {
    let place = format!(r"{STORE_SWITCHES}\{family}");
    let Ok(root) = Key::open_at(Hive::User, &place) else { return vec![] };
    let of = |task: String| {
        let state = root.number(&task, "State")?;
        let key = RegPath::new(Hive::User, &format!(r"{place}\{task}"))?;
        // 2 and 4 are on, by the user and by a company. The others are kinds of off.
        Some(Start { name: task, is_on: matches!(state, 2 | 4), switch: Switch::Store { key } })
    };
    root.names().into_iter().filter_map(of).collect()
}

fn starts(app: &Listed, registrations: &[Registration]) -> Vec<Start> {
    if let Source::Store { family } = &app.installed.source {
        return store_starts(family);
    }
    let own = |target: &WinPath| app.installed.app.folders.iter().any(|f| target.is_same_or_inside(f));
    let mut out: Vec<Start> = Vec::new();
    for (name, switch) in registrations.iter().filter(|r| own(&r.target)).filter_map(|r| switch_of(&r.item)) {
        if out.iter().any(|s| s.switch == switch) {
            continue;
        }
        let Switch::Listed { key, name: value } = &switch else { continue };
        out.push(Start { name, is_on: is_on(key, value), switch });
    }
    out
}

/// Whether this service runs now, and the name that people see.
fn service(name: &str) -> Option<(String, bool)> {
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // SAFETY: the names end with zero, both handles are closed again, and the
    // buffer has the size that is told.
    unsafe {
        let manager = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return None;
        }
        let one = OpenServiceW(manager, wide(name).as_ptr(), SERVICE_QUERY_STATUS);
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let known = !one.is_null() && QueryServiceStatus(one, &mut status) != 0;
        let (mut text, mut len) = ([0u16; 256], 256);
        let has_name = GetServiceDisplayNameW(manager, wide(name).as_ptr(), text.as_mut_ptr(), &mut len) != 0;
        if !one.is_null() {
            CloseServiceHandle(one);
        }
        CloseServiceHandle(manager);
        let shown = if has_name { String::from_utf16_lossy(&text[..(len as usize).min(255)]) } else { name.into() };
        // Drivers are no services in the eyes of people.
        (known && status.dwServiceType & (SERVICE_WIN32_OWN_PROCESS | SERVICE_WIN32_SHARE_PROCESS) != 0).then_some((shown, status.dwCurrentState == SERVICE_RUNNING))
    }
}

/// The steps by which an installer noted what it added.
fn is_exact(evidence: Evidence) -> bool {
    matches!(evidence, Evidence::MsiRecord | Evidence::InnoRecord | Evidence::NsisRecord | Evidence::StorePackage | Evidence::SeenArriving)
}

/// Apps that were put on the disk within these minutes of each other came together.
const TOGETHER: u64 = 5 * 60;

fn made(folders: &[WinPath]) -> Option<u64> {
    let time = |f: &WinPath| std::fs::metadata(f.as_str()).ok()?.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs());
    folders.iter().filter_map(time).min()
}

fn came_along(app: &Listed, all: &[Listed], pc: &Pc, known: &Known) -> Vec<String> {
    let related = pc.related(known);
    let Some(time) = made(&app.installed.app.folders) else { return vec![] };
    let is_with = |other: &&Listed| {
        other.app.id != app.app.id && related.iter().any(|r| r.app == other.app.name) && made(&other.installed.app.folders).is_some_and(|t| (time.saturating_sub(5)..time + TOGETHER).contains(&t))
    };
    all.iter().filter(is_with).map(|o| o.app.id.clone()).collect()
}

fn change_of(app: &Listed) -> Option<Change> {
    let Source::Desktop { key, msi_product, .. } = &app.installed.source else { return None };
    let entry = Key::open(key).ok()?;
    if entry.number("", "NoModify") == Some(1) {
        return None;
    }
    if let Some(code) = msi_product {
        return Some(Change::Product(code.clone()));
    }
    entry.text("", "ModifyPath").map(Change::Command)
}

/// Finds the app in what was just read. Bundles have more than one entry.
pub fn known_of<'a>(pc: &'a Pc, id: &str) -> Option<&'a Known> {
    pc.apps.iter().find(|k| k.installed.app.id == id)
}

/// How much the app keeps outside of its own folder.
pub fn data_of(app: &Listed, pc: &Pc, known: &Known, stop: &(dyn Fn() -> bool + Sync)) -> u64 {
    let is_data = |f: &&win::Found| {
        let is_outside = f.item.path().is_some_and(|p| !app.installed.app.folders.iter().any(|o| p.is_same_or_inside(o)));
        is_outside && matches!(f.kind, Kind::Settings | Kind::Cache | Kind::Log) && f.verdict.rating <= Rating::CheckFirst
    };
    pc.check(known, stop).iter().filter(is_data).map(|f| f.size.bytes).sum()
}

/// What this app does and keeps on this PC.
pub fn read(app: &Listed, all: &[Listed], pc: &Pc, mut known: Known) -> Details {
    pc.complete(&mut known);
    let own = |target: &WinPath| app.installed.app.folders.iter().any(|f| target.is_same_or_inside(f));
    let mut services: Vec<(String, bool)> = pc.registrations.iter().filter(|r| own(&r.target)).filter_map(|r| if let Item::Service(name) = &r.item { service(name) } else { None }).collect();
    services.sort();
    services.dedup();
    Details {
        data: data_of(app, pc, &known, &|| false),
        starts: starts(app, &pc.registrations),
        services,
        came_along: came_along(app, all, pc, &known),
        is_well_known: known.claims.iter().any(|c| is_exact(c.evidence)),
        change: change_of(app),
    }
}

/// Switches a start on or off, in the way Task Manager does.
pub fn switch(switch: &Switch, on: bool) -> Result<(), remove::Problem> {
    if !switch.is_sound() {
        return Err(remove::Problem::NotAgreed);
    }
    match switch {
        Switch::Listed { key, name } => {
            let mut data = vec![0u8; 12];
            data[0] = if on { 2 } else { 3 };
            if !on {
                let ticks = (crate::when::now() + 11_644_473_600) * 10_000_000;
                data[4..].copy_from_slice(&ticks.to_le_bytes());
            }
            write(key, name, windows_sys::Win32::System::Registry::REG_BINARY, &data)
        }
        Switch::Store { key } => write(key, "State", windows_sys::Win32::System::Registry::REG_DWORD, &(if on { 2u32 } else { 1 }).to_le_bytes()),
    }
}

pub(crate) fn write(key: &RegPath, name: &str, kind: u32, data: &[u8]) -> Result<(), remove::Problem> {
    use windows_sys::Win32::System::Registry::*;
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let root = if key.hive() == Hive::Machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
    let mut open = std::ptr::null_mut();
    // SAFETY: names end with zero, the length matches the data, and the key is closed.
    let code = unsafe {
        let code = RegCreateKeyExW(root, wide(key.as_str()).as_ptr(), 0, std::ptr::null(), 0, KEY_SET_VALUE | KEY_WOW64_64KEY, std::ptr::null(), &mut open, std::ptr::null_mut());
        if code != 0 {
            return Err(remove::Problem::from_code(code));
        }
        let code = RegSetValueExW(open, wide(name).as_ptr(), 0, kind, data.as_ptr(), data.len() as u32);
        RegCloseKey(open);
        code
    };
    if code == 0 { Ok(()) } else { Err(remove::Problem::from_code(code)) }
}

/// Opens the installer to change the app, as Windows Settings does.
pub fn change(app: &Listed, folders: &win::Folders) -> Result<(), String> {
    let (program, words) = match change_of(app) {
        Some(Change::Product(code)) => folders.split_command(&format!("msiexec.exe /i {code}"), false),
        Some(Change::Command(command)) => folders.split_command(&command, app.installed.is_32_bit()),
        None => None,
    }
    .ok_or("It has nothing to change.")?;
    crate::run::start(Path::new(program.as_str()), &words).map(drop).map_err(|p| p.sentence())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches() {
        let run = Item::Value(RegPath::new(Hive::User, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run").unwrap(), "Foo".into());
        let (name, switch) = switch_of(&run).unwrap();
        assert!(name == "Foo" && switch.is_sound() && !switch.needs_admin());
        let old = Item::Value(RegPath::new(Hive::Machine, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run").unwrap(), "Foo".into());
        let (_, switch) = switch_of(&old).unwrap();
        assert!(switch.needs_admin() && matches!(&switch, Switch::Listed { key, .. } if key.name() == "Run32"));
        let link = Item::File(WinPath::parse(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Startup\Foo.lnk").unwrap());
        let (name, switch) = switch_of(&link).unwrap();
        assert!(name == "Foo" && switch.needs_admin());
        let other = Switch::Listed { key: RegPath::new(Hive::Machine, r"SOFTWARE\Foo").unwrap(), name: "x".into() };
        assert!(!other.is_sound(), "the helper must not write anywhere else");
    }
}
