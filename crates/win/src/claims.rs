//! Collects the reasons to think something belongs to an app: installer
//! records, the app's own settings files, and what leads into its folder.
use crate::apps::{Installed, MsiItem, MsiRecords, Source};
use crate::folders::{Folders, full_path};
use crate::processes::Running;
use crate::registrations::{Registration, SHAREABLE, into_folder};
use records::stated::{self, Place};
use records::{inno, nsis};
use rules::{Claim, Evidence, Hive, Item, RegPath, WinPath};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_UNINSTALLER: u64 = 32 << 20;

fn read_file(path: impl AsRef<Path>, limit: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let info = std::fs::metadata(&path).ok()?;
    if !info.is_file() || crate::look::is_online_only(&info) {
        return None;
    }
    let mut out = Vec::new();
    std::fs::File::open(path).ok()?.take(limit).read_to_end(&mut out).ok()?;
    Some(out)
}

struct Collector<'a> {
    app: &'a Installed,
    folders: &'a Folders,
    out: Vec<Claim>,
}

impl Collector<'_> {
    fn add(&mut self, item: Item, evidence: Evidence, trusted: bool, shared: bool) {
        // Files inside the program folder go with the folder. Listing them
        // one by one would only cost time.
        if !shared && item.path().is_some_and(|p| self.is_own(p)) {
            return;
        }
        self.out.push(Claim { item, evidence, trusted, shared });
    }

    fn is_own(&self, path: &WinPath) -> bool {
        self.app.app.folders.iter().any(|f| path.is_inside(f))
    }

    /// Only an administrator could have written this record.
    fn is_protected(&self, record: &WinPath) -> bool {
        let places = &self.folders.places;
        self.app.is_machine_wide() && places.program_files.iter().chain(&places.windows).any(|p| record.is_inside(p))
    }

    fn msi(&mut self, records: &MsiRecords) {
        let Source::Desktop { msi_product: Some(code), .. } = &self.app.source else { return };
        for (item, shared) in records.by_product.get(code).into_iter().flatten() {
            let item = match item.clone() {
                MsiItem::File(p) => Item::File(p),
                MsiItem::Folder(p) => Item::Folder(p),
                MsiItem::Key(k) => Item::Key(k),
                MsiItem::Value(k, n) => Item::Value(k, n),
            };
            self.add(item, Evidence::MsiRecord, true, *shared);
        }
    }

    fn inno(&mut self, uninstaller: &WinPath) -> bool {
        let name = uninstaller.name().to_ascii_lowercase();
        let Some(number) = name.strip_prefix("unins").and_then(|n| n.strip_suffix(".exe")) else { return false };
        let Some(record) = uninstaller.parent().and_then(|p| p.join(&format!("unins{number}.dat"))) else { return false };
        let Some(log) = read_file(record.as_str(), 256 << 20).and_then(|raw| inno::read(&raw)) else { return false };
        let trusted = self.is_protected(&record);
        for entry in log.entries {
            match entry {
                inno::Entry::Folder { path, .. } => {
                    if let Some(path) = full_path(&path) {
                        self.add(Item::Folder(path), Evidence::InnoRecord, trusted, false);
                    }
                }
                inno::Entry::File { path, existed_before, shared, is_font } => {
                    if let Some(path) = full_path(&path) {
                        // An update finds its own older files. That is no sign of sharing.
                        let found_there = existed_before && !self.is_own(&path);
                        self.add(Item::File(path), Evidence::InnoRecord, trusted, found_there || shared || is_font);
                    }
                }
                // Keys that only go when empty are often the publisher's.
                inno::Entry::Key { root, path, is_64_bit, whole } => {
                    for key in inno_keys(root, &path, is_64_bit) {
                        self.add(Item::Key(key), if whole { Evidence::InnoRecord } else { Evidence::LeftEmpty }, trusted, false);
                    }
                }
                inno::Entry::Value { root, path, name, is_64_bit } => {
                    for key in inno_keys(root, &path, is_64_bit) {
                        self.add(Item::Value(key, name.clone()), Evidence::InnoRecord, trusted, false);
                    }
                }
            }
        }
        true
    }

    fn nsis(&mut self, uninstaller: &WinPath) {
        let Some(steps) = read_file(uninstaller.as_str(), MAX_UNINSTALLER).and_then(|raw| nsis::read(&raw)) else { return };
        let trusted = self.is_protected(uninstaller);
        let install = uninstaller.parent();
        // Old installers are 32-bit programs, so the 32-bit folder comes first.
        // An app installed for one user cannot own anything for everyone.
        let contexts: &[bool] = if self.app.is_machine_wide() { &[false, true] } else { &[false] };
        let fill = |text: &[nsis::Part], everyone: bool, is_32_bit: bool| {
            let folder = |n: u8| self.folders.by_number(n, is_32_bit).map(|p| p.as_str().to_string());
            nsis::fill_in(text, install.as_ref().map(WinPath::as_str), everyone, &folder)
        };
        // Without "and everything in it" a folder or key may be shared.
        let how = |whole: &bool| if *whole { Evidence::NsisRecord } else { Evidence::LeftEmpty };
        let mut found: Vec<(Item, Evidence)> = Vec::new();
        for step in &steps {
            for everyone in contexts {
                for is_32_bit in [true, false] {
                    match step {
                        nsis::Step::DeleteFile(path) => {
                            found.extend(fill(path, *everyone, is_32_bit).and_then(|p| full_path(&p)).map(|p| (Item::File(p), Evidence::NsisRecord)));
                        }
                        nsis::Step::DeleteFolder { path, whole } => {
                            found.extend(fill(path, *everyone, is_32_bit).and_then(|p| full_path(&p)).map(|p| (Item::Folder(p), how(whole))));
                        }
                        nsis::Step::DeleteKey { root, path, whole } => {
                            let path = fill(path, *everyone, is_32_bit).unwrap_or_default();
                            found.extend(nsis_key(*root, &path, *everyone, is_32_bit).map(|k| (Item::Key(k), how(whole))));
                        }
                        nsis::Step::DeleteValue { root, path, name } => {
                            let path = fill(path, *everyone, is_32_bit).unwrap_or_default();
                            let key = nsis_key(*root, &path, *everyone, is_32_bit);
                            found.extend(key.zip(fill(name, *everyone, is_32_bit)).map(|(k, n)| (Item::Value(k, n), Evidence::NsisRecord)));
                        }
                    }
                }
            }
        }
        found.sort();
        found.dedup();
        for (item, evidence) in found {
            self.add(item, evidence, trusted, false);
        }
    }

    fn stated(&mut self) {
        for folder in self.app.app.folders.clone() {
            for (place, name) in stated_in(folder.as_str().as_ref()) {
                let root = match place {
                    Place::Roaming => &self.folders.roaming,
                    Place::Local => &self.folders.local,
                    Place::LocalLow => &self.folders.local_low,
                    Place::Home => &self.folders.home,
                };
                let Some(path) = root.as_ref().and_then(|r| r.join(&name)) else { continue };
                if ENGINES.iter().any(|e| e.made(path.as_str().as_ref())) {
                    self.add(Item::Folder(path.clone()), Evidence::ContentsFit, false, false);
                }
                self.add(Item::Folder(path), Evidence::StatedByApp, false, false);
            }
        }
    }
}

fn inno_keys(root: inno::Root, path: &str, is_64_bit: bool) -> Vec<RegPath> {
    let at = |hive, path: &str| if is_64_bit { RegPath::new(hive, path) } else { RegPath::from_32_bit(hive, path) };
    let classes = format!(r"Software\Classes\{path}");
    match root {
        inno::Root::Machine => at(Hive::Machine, path).into_iter().collect(),
        inno::Root::User => at(Hive::User, path).into_iter().collect(),
        inno::Root::Classes => [Hive::Machine, Hive::User].into_iter().filter_map(|h| at(h, &classes)).collect(),
    }
}

fn nsis_key(root: nsis::Root, path: &str, everyone: bool, is_32_bit: bool) -> Option<RegPath> {
    if path.trim().is_empty() {
        return None;
    }
    let shared = if everyone { Hive::Machine } else { Hive::User };
    let (hive, path) = match root {
        nsis::Root::Machine => (Hive::Machine, path.to_string()),
        nsis::Root::User => (Hive::User, path.to_string()),
        nsis::Root::Either => (shared, path.to_string()),
        nsis::Root::Classes => (shared, format!(r"Software\Classes\{path}")),
    };
    if is_32_bit { RegPath::from_32_bit(hive, &path) } else { RegPath::new(hive, &path) }
}

/// Looks for settings files that name the app's data folders. Some apps keep
/// each version in a folder of its own, so one level down is searched too.
fn stated_in(program: &Path) -> Vec<stated::Stated> {
    let mut folders: Vec<PathBuf> = vec![program.into()];
    let below = std::fs::read_dir(program).into_iter().flatten().flatten();
    folders.extend(below.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).take(100).map(|e| e.path()));
    let mut out = Vec::new();
    let text = |p: PathBuf| read_file(p, 16 << 20);
    for folder in folders {
        let resources = folder.join("resources");
        if resources.is_dir() {
            let packed = std::fs::File::open(resources.join("app.asar")).ok();
            let package = packed.and_then(|f| stated::from_asar(std::io::BufReader::new(f), "package.json"));
            let product = text(resources.join(r"app\product.json")).map(|t| stated::code_editor(&t)).unwrap_or_default();
            // An editor's own settings file is more exact than its package file.
            if product.is_empty() {
                out.extend(package.or_else(|| text(resources.join(r"app\package.json"))).map(|t| stated::electron(&t)).unwrap_or_default());
            }
            out.extend(product);
            let updater = text(resources.join("app-update.yml")).and_then(|t| String::from_utf8(t).ok());
            out.extend(updater.map(|t| stated::electron_updater(&t)).unwrap_or_default());
        }
        out.extend(text(folder.join("product-info.json")).map(|t| stated::jetbrains(&t)).unwrap_or_default());
        if folder.file_name().is_some_and(|n| n.to_string_lossy().ends_with("_Data")) {
            let info = text(folder.join("app.info")).and_then(|t| String::from_utf8(t).ok());
            out.extend(info.map(|t| stated::unity(&t)).unwrap_or_default());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The toolkit an app is built with. Each leaves typical files in the app's data folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Engine {
    Electron,
    ElectronUpdater,
    CodeEditor,
    JetBrains,
    Unity,
}

const ENGINES: &[Engine] = &[Engine::Electron, Engine::ElectronUpdater, Engine::CodeEditor, Engine::JetBrains, Engine::Unity];

impl Engine {
    /// Finds out from the app's program folder, one level down as well.
    pub fn of(program: &Path) -> Option<Engine> {
        let below = std::fs::read_dir(program).into_iter().flatten().flatten();
        let mut folders: Vec<PathBuf> = vec![program.into()];
        folders.extend(below.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).take(100).map(|e| e.path()));
        folders.iter().find_map(|f| {
            let has = |name: &str| f.join(name).is_file();
            if has(r"resources\app.asar") || has(r"resources\app\package.json") {
                Some(Engine::Electron)
            } else if has("product-info.json") {
                Some(Engine::JetBrains)
            } else {
                has("UnityPlayer.dll").then_some(Engine::Unity)
            }
        })
    }

    /// True when this folder looks like one this toolkit made.
    pub fn made(self, folder: &Path) -> bool {
        let signs: &[&str] = match self {
            Engine::Electron => &["Local State", "Code Cache", "GPUCache", "Local Storage"],
            Engine::ElectronUpdater => &["installer.exe", "pending"],
            Engine::CodeEditor => &["argv.json", "extensions"],
            Engine::JetBrains => &["options", "caches"],
            Engine::Unity => &["Player.log", "Player-prev.log"],
        };
        signs.iter().any(|s| std::fs::symlink_metadata(folder.join(s)).is_ok())
    }
}

/// MSI products often do not say where they are installed. Their file list does.
pub fn folder_from_msi(app: &Installed, records: &MsiRecords, folders: &Folders) -> Option<WinPath> {
    let Source::Desktop { msi_product: Some(code), .. } = &app.source else { return None };
    let mut common: Option<WinPath> = None;
    for (item, _) in records.by_product.get(code)? {
        let MsiItem::File(file) = item else { continue };
        if !folders.places.program_files.iter().any(|p| file.is_inside(p)) || folders.places.common_files.iter().any(|p| file.is_inside(p)) {
            continue;
        }
        let mut shared = common.take().or_else(|| file.parent())?;
        while !file.is_inside(&shared) {
            shared = shared.parent()?;
        }
        common = Some(shared);
    }
    common.filter(|c| folders.places.check(&Item::Folder(c.clone())).is_none())
}

/// Another app of the same maker brings the same component, or it is among the
/// files that apps share. Installing one app makes the entry lead to its own copy,
/// but the entry is still for all of them.
fn is_shared_component(r: &Registration, folder: &WinPath, app: &Installed, all: &[Installed], is_common: &dyn Fn(&str) -> bool) -> bool {
    let publisher = &app.app.publisher;
    if !SHAREABLE.contains(&r.what) {
        return false;
    }
    if !r.target.key().ends_with(".EXE") && is_common(r.target.name()) {
        return true;
    }
    if publisher.is_empty() {
        return false;
    }
    let Some(inside) = r.target.as_str().get(folder.as_str().len()..).map(|t| t.trim_start_matches('\\')) else { return false };
    let others = all.iter().filter(|o| o.app.id != app.app.id && !o.hidden && rules::same_name(&o.app.publisher, publisher));
    others.flat_map(|o| &o.app.folders).filter(|f| !f.is_same_or_inside(folder) && !folder.is_inside(f)).any(|f| {
        !inside.is_empty() && Path::new(f.as_str()).join(inside).is_file()
    })
}

/// Marks the components that another installed app needs too. Only done for apps
/// that are saved or checked, because it looks for many files. `is_common` knows
/// the names of the files in `Common Files`.
pub fn mark_shared(app: &Installed, claims: &mut [Claim], registrations: &[Registration], all: &[Installed], is_common: &dyn Fn(&str) -> bool) {
    let leading = app.app.folders.iter().flat_map(|f| into_folder(registrations, f).map(move |r| (r, f)));
    let shared: HashSet<&Item> = leading.filter(|(r, f)| is_shared_component(r, f, app, all, is_common)).map(|(r, _)| &r.item).collect();
    claims.iter_mut().filter(|c| shared.contains(&c.item)).for_each(|c| c.shared = true);
}

/// What leads into the app's folders.
pub fn leading_in(app: &Installed, folders: &Folders, registrations: &[Registration]) -> Vec<Claim> {
    let mut out = Vec::new();
    for folder in &app.app.folders {
        for r in into_folder(registrations, folder) {
            // Nobody else can depend on something that leads into this user's own folder.
            // Only Windows itself can put a Store app into Program Files.
            let is_store = matches!(app.source, Source::Store { .. }) && folders.places.program_files.iter().any(|p| r.target.is_inside(p));
            let trusted = app.is_machine_wide() || is_store || folders.places.profile.iter().any(|p| r.target.is_inside(p));
            out.push(Claim { trusted, ..Claim::new(r.item.clone(), Evidence::PointsIntoApp) });
        }
    }
    out
}

/// Everything that is known before anything is uninstalled.
pub struct Sources<'a> {
    pub folders: &'a Folders,
    pub msi: &'a MsiRecords,
    pub registrations: &'a [Registration],
    pub running: &'a [Running],
}

pub fn collect(app: &Installed, from: &Sources) -> Vec<Claim> {
    let Sources { folders, msi, registrations, running } = *from;
    let mut c = Collector { app, folders, out: Vec::new() };
    let machine_wide = app.is_machine_wide();
    let evidence = match &app.source {
        Source::Desktop { key, .. } => {
            c.add(Item::Key(key.clone()), Evidence::UninstallEntry, true, false);
            Evidence::ProgramFolder
        }
        Source::Store { family } => {
            let data = folders.local.as_ref().and_then(|l| l.join(&format!(r"Packages\{family}")));
            c.out.extend(data.map(|d| Claim::new(Item::Folder(d), Evidence::StorePackage)));
            // Windows itself removes the program folder of a Store app.
            Evidence::StorePackage
        }
    };
    for folder in &app.app.folders {
        c.out.push(Claim { item: Item::Folder(folder.clone()), evidence, trusted: machine_wide, shared: false });
        // `Maker` in `Maker\App`. Places that are for everybody are refused by the rules.
        c.out.extend(folder.parent().map(|above| Claim { trusted: machine_wide, ..Claim::new(Item::Folder(above), Evidence::LeftEmpty) }));
    }
    for claim in leading_in(app, folders, registrations) {
        c.add(claim.item, claim.evidence, claim.trusted, claim.shared);
    }
    for r in running {
        if !r.data.is_empty() && c.is_own(&r.file) {
            r.data.iter().for_each(|d| c.add(Item::Folder(d.clone()), Evidence::UsedByRunningApp, false, false));
        }
    }
    c.msi(msi);
    if let Some(uninstaller) = app.uninstaller(folders)
        && !c.inno(&uninstaller)
    {
        c.nsis(&uninstaller);
    }
    if !app.hidden {
        c.stated();
    }
    c.out
}
