//! Finds everything that is installed.
use crate::folders::{Folders, full_path};
use crate::reg::{Key, Problem};
use crate::registrations::Registration;
use rules::{App, Hive, Item, Kind, RegPath, WinPath};
use serde::{Deserialize, Serialize};
use windows::core::HSTRING;

pub const UNINSTALL_KEYS: [(Hive, &str); 3] = [
    (Hive::Machine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    (Hive::Machine, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    (Hive::User, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
];
pub const STORE_KEY: (Hive, &str) = (
    Hive::User,
    r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages",
);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// Has an entry in the classic list of installed apps.
    Desktop { key: RegPath, uninstall: String, msi_product: Option<String> },
    /// A Store app. The family name stays the same between versions.
    Store { family: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub app: App,
    pub source: Source,
    /// Parts of Windows and helper packages, which the user never sees.
    pub hidden: bool,
    /// When the entry last changed. Updates and repairs change it.
    pub changed: u64,
    /// A small package that a normal app brings along, for example for its entry
    /// in the right-click menu. It says nothing about the app being installed.
    #[serde(default)]
    pub helper: bool,
}

impl Installed {
    pub fn is_machine_wide(&self) -> bool {
        matches!(&self.source, Source::Desktop { key, .. } if key.hive() == Hive::Machine)
    }

    pub fn is_32_bit(&self) -> bool {
        matches!(&self.source, Source::Desktop { key, .. } if key.as_str().to_ascii_uppercase().contains(r"\WOW6432NODE\"))
    }

    /// The program that Windows starts to uninstall it.
    pub fn uninstaller(&self, folders: &Folders) -> Option<WinPath> {
        match &self.source {
            Source::Desktop { uninstall, .. } => folders.program_in(uninstall, self.is_32_bit()),
            Source::Store { .. } => None,
        }
    }
}

/// Finds a `{...}` product code in a text.
fn product_code(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let code = text.get(start..start + 38)?;
    let plain = code[1..37].bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() });
    (plain && code.ends_with('}')).then(|| code.to_ascii_uppercase())
}

/// True for a folder that can be one app's own program folder.
fn can_be_program_folder(folders: &Folders, path: &WinPath) -> bool {
    use rules::{Item, Veto};
    matches!(folders.places.check(&Item::Folder(path.clone())), None | Some(Veto::UserFolder))
        // Installers often live in a shared folder for uninstallers.
        && !path.names().any(|n| ["InstallShield Installation Information", "Package Cache", "Installer"].iter().any(|s| n.eq_ignore_ascii_case(s)))
}

/// Many entries only name `Foo\bin`. The app is then all of `Foo`, if both were
/// made together and `Foo` is no place where people or makers keep several apps.
fn whole_program(folders: &Folders, folder: WinPath, name: &str, publisher: &str) -> WinPath {
    let app = App { name: name.into(), publisher: publisher.into(), ..Default::default() };
    let made = |p: &WinPath| crate::naming::made_at(p.as_str().as_ref());
    let is_personal = |p: &WinPath| folders.places.users.iter().any(|u| p.is_inside(u));
    let mut whole = folder.clone();
    while rules::is_general(whole.name()) {
        let Some(above) = whole.parent() else { return folder };
        let together = made(&above).zip(made(&whole)).is_some_and(|(outer, inner)| outer + 10 * 60_000 >= inner);
        if !together || !can_be_program_folder(folders, &above) || is_personal(&above) || rules::is_makers_name(above.name(), &app) {
            return folder;
        }
        whole = above;
    }
    whole
}

fn read_entry(folders: &Folders, hive: Hive, root: &str, parent: &Key, name: &str) -> Option<Installed> {
    let entry = parent.sub(name).ok()?;
    let title = entry.text("", "DisplayName")?;
    let key = RegPath::new(hive, &format!(r"{root}\{name}"))?;
    let is_32_bit = root.contains("WOW6432Node");
    let uninstall = entry.text("", "UninstallString").or_else(|| entry.text("", "QuietUninstallString")).unwrap_or_default();
    let is_msi = entry.number("", "WindowsInstaller") == Some(1) || uninstall.to_ascii_lowercase().contains("msiexec");
    let msi_product = if is_msi { product_code(name).or_else(|| product_code(&uninstall)) } else { None };

    let stated = entry.text("", "InstallLocation").and_then(|t| {
        let text = folders.expand(t.trim().trim_matches('"').trim_end_matches('\\'), is_32_bit)?;
        full_path(&text)
    });
    let publisher = entry.text("", "Publisher").unwrap_or_default().trim().to_string();
    let beside = |command: Option<String>| command.and_then(|c| folders.program_in(&c, is_32_bit)?.parent());
    let mut own: Vec<WinPath> = Vec::new();
    for folder in [stated, beside(Some(uninstall.clone())), beside(entry.text("", "DisplayIcon"))].into_iter().flatten() {
        let folder = whole_program(folders, folder, &title, &publisher);
        // One folder is enough when the others are inside it.
        if can_be_program_folder(folders, &folder) && !own.iter().any(|o| folder.is_same_or_inside(o)) {
            own.push(folder);
        }
    }
    Some(Installed {
        app: App {
            id: key.to_string(),
            name: title.trim().into(),
            publisher,
            version: entry.text("", "DisplayVersion").unwrap_or_default().trim().into(),
            folders: own,
        },
        hidden: entry.number("", "SystemComponent") == Some(1)
            || entry.text("", "ParentKeyName").is_some()
            || (uninstall.is_empty() && !is_msi),
        source: Source::Desktop { key, uninstall, msi_product },
        changed: entry.changed(),
        helper: false,
    })
}

/// True for a package whose program files are outside of it. Its description says
/// so, or Windows gives the normal app's folder, which has no description.
fn is_helper_package(place: &WinPath) -> bool {
    let text = match std::fs::read(format!(r"{place}\AppxManifest.xml")) {
        Ok(text) => text,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    String::from_utf8_lossy(&text).split("AllowExternalContent>").nth(1).is_some_and(|t| t.trim_start().starts_with("true"))
}

/// The helper packages of this user, and the folder with the programs of each.
pub fn helper_packages(folders: &Folders) -> Vec<Registration> {
    let (hive, path) = STORE_KEY;
    let Ok(root) = Key::open_at(hive, path) else { return vec![] };
    let of = |full: &String| {
        let place = root.text(full, "PackageRootFolder").and_then(|t| full_path(&t))?;
        if folders.places.windows.iter().any(|w| place.is_inside(w)) || !is_helper_package(&place) {
            return None;
        }
        let target = programs_of_package(full).unwrap_or(place);
        Some(Registration { item: Item::Package(full.clone()), target, kind: Kind::Registration, what: "Helper package" })
    };
    root.names().iter().filter_map(of).collect()
}

/// Where the programs of a helper package are. Windows 10 knows this since 2020.
fn programs_of_package(full: &str) -> Option<WinPath> {
    let manager = windows::Management::Deployment::PackageManager::new().ok()?;
    // No name means the user who runs this.
    let package = manager.FindPackageByUserSecurityIdPackageFullName(&HSTRING::new(), &HSTRING::from(full)).ok()?;
    full_path(&package.EffectiveExternalPath().ok()?.to_string())
}

/// `Name_1.0_x64__hash` becomes `Name_hash`.
fn family_name(full: &str) -> Option<String> {
    let (name, rest) = full.split_once('_')?;
    Some(format!("{name}_{}", rest.rsplit('_').next()?))
}

/// Gives nothing when the list could not be read completely.
fn read_store(folders: &Folders) -> Option<Vec<Installed>> {
    let (hive, path) = STORE_KEY;
    let root = match Key::open_at(hive, path) {
        Ok(root) => root,
        Err(Problem::Missing) => return Some(vec![]),
        Err(Problem::Refused) => return None,
    };
    let mut out: Vec<Installed> = Vec::new();
    let (names, true) = root.names_checked() else { return None };
    for full in names {
        let Some(family) = family_name(&full) else { continue };
        let Ok(entry) = root.sub(&full) else { continue };
        let place = entry.text("", "PackageRootFolder").and_then(|t| full_path(&t));
        let title = entry.text("", "DisplayName").filter(|t| !t.starts_with('@') && !t.starts_with("ms-resource"));
        let part_of_windows = place.as_ref().is_none_or(|p| folders.places.windows.iter().any(|w| p.is_inside(w)));
        // Language and graphics packs share the family of their main package.
        if let Some(known) = out.iter_mut().find(|i| i.app.id == format!("store {family}")) {
            known.app.folders.extend(place);
            known.hidden &= part_of_windows;
            if let Some(title) = title {
                known.app.name = title;
            }
            continue;
        }
        let short = full.split('_').next().unwrap_or(&full);
        let helper = !part_of_windows && place.as_ref().is_some_and(is_helper_package);
        out.push(Installed {
            app: App {
                id: format!("store {family}"),
                name: title.unwrap_or_else(|| short.rsplit('.').next().unwrap_or(short).into()),
                publisher: String::new(),
                version: full.split('_').nth(1).unwrap_or_default().into(),
                folders: place.into_iter().collect(),
            },
            source: Source::Store { family },
            hidden: part_of_windows || helper,
            changed: entry.changed(),
            helper,
        });
    }
    Some(out)
}

/// Everything installed for this user and for everyone.
pub fn installed(folders: &Folders) -> Vec<Installed> {
    installed_in(folders, &UNINSTALL_KEYS).0
}

/// Also says whether the list is complete. An app that is missing from an
/// incomplete list may still be there.
pub fn installed_in(folders: &Folders, keys: &[(Hive, &str)]) -> (Vec<Installed>, bool) {
    let (mut out, mut complete) = (Vec::new(), true);
    for (hive, path) in keys {
        match Key::open_at(*hive, path) {
            Ok(root) => {
                let (names, all) = root.names_checked();
                complete &= all;
                out.extend(names.iter().filter_map(|name| read_entry(folders, *hive, path, &root, name)));
            }
            // A new user has no list of their own yet. The one for everybody is always there.
            Err(Problem::Missing) => complete &= *hive == Hive::User,
            Err(Problem::Refused) => complete = false,
        }
    }
    let store = read_store(folders);
    complete &= store.is_some();
    out.extend(store.unwrap_or_default());
    (out, complete)
}

/// What the MSI database says each product installed.
#[derive(Default, Debug)]
pub struct MsiRecords {
    /// Product code to files and registry entries, and whether others share them.
    pub by_product: std::collections::HashMap<String, Vec<(MsiItem, bool)>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MsiItem {
    File(WinPath),
    Folder(WinPath),
    Key(RegPath),
    Value(RegPath, String),
}

/// Windows Installer stores product codes with their digits rearranged.
fn unpack_code(packed: &str) -> Option<String> {
    if packed.len() != 32 || !packed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let turn = |from: usize, to: usize| packed[from..to].chars().rev().collect::<String>();
    let pairs = |from: usize, to: usize| (from..to).step_by(2).map(|i| turn(i, i + 2)).collect::<String>();
    Some(format!("{{{}-{}-{}-{}-{}}}", turn(0, 8), turn(8, 12), turn(12, 16), pairs(16, 20), pairs(20, 32)).to_ascii_uppercase())
}

fn msi_item(text: &str) -> Option<MsiItem> {
    // Registry entries look like `02:\Software\Foo\Name`. A leading 2 means 64-bit.
    if text.as_bytes().get(2) == Some(&b':') {
        let (root, rest) = (text.get(..2)?, text.get(3..)?.trim_start_matches('\\'));
        let (key, name) = rest.rsplit_once('\\')?;
        let (hive, prefix) = match root.as_bytes()[1] {
            b'0' => (Hive::Machine, r"SOFTWARE\Classes\"),
            b'1' => (Hive::User, ""),
            b'2' => (Hive::Machine, ""),
            _ => return None,
        };
        let full = format!("{prefix}{key}");
        let path = if root.starts_with('2') { RegPath::new(hive, &full) } else { RegPath::from_32_bit(hive, &full) }?;
        return Some(if name.is_empty() { MsiItem::Key(path) } else { MsiItem::Value(path, name.into()) });
    }
    // A question mark stands in for the colon of a file that must not be checked.
    let text = text.replacen("?", ":", usize::from(text.as_bytes().get(1) == Some(&b'?')));
    let path = WinPath::parse(&text)?;
    Some(if text.ends_with('\\') { MsiItem::Folder(path) } else { MsiItem::File(path) })
}

/// Reads all products in one go, because the database is sorted by file.
pub fn msi_records() -> MsiRecords {
    let mut out = MsiRecords::default();
    let Ok(root) = Key::open_at(Hive::Machine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData") else { return out };
    for user in root.names() {
        let Ok(parts) = root.sub(&format!(r"{user}\Components")) else { continue };
        let names = parts.names();
        let read = |names: &[String]| {
            let mut found = Vec::new();
            for values in names.iter().filter_map(|n| Some(parts.sub(n).ok()?.values())) {
                // More than one product on this part means they share it. The one that
                // is all zeros only says that the part stays after an uninstall.
                let shared = values.iter().filter(|(product, _)| product.contains(|c| c != '0')).count() > 1;
                for (product, data) in values {
                    if let (Some(code), Some(item)) = (unpack_code(&product), data.text().and_then(msi_item)) {
                        found.push((code, item, shared));
                    }
                }
            }
            found
        };
        for (code, item, shared) in crate::parallel(&names, read) {
            out.by_product.entry(code).or_default().push((item, shared));
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_codes_are_turned_back() {
        assert_eq!(unpack_code("0D1E9F2C5B8A3764F0E1D2C3B4A59687").unwrap(), "{C2F9E1D0-A8B5-4673-0F1E-2D3C4B5A6978}");
        assert_eq!(unpack_code("xyz"), None);
        assert_eq!(product_code("MsiExec.exe /X{c2f9e1d0-a8b5-4673-0f1e-2d3c4b5a6978} /q").unwrap(), "{C2F9E1D0-A8B5-4673-0F1E-2D3C4B5A6978}");
        assert_eq!(product_code("{not a code at all, just some long text }"), None);
        assert_eq!(product_code("{é}"), None);
    }

    #[test]
    fn msi_items_are_understood() {
        let show = |t: &str| format!("{:?}", msi_item(t));
        assert_eq!(msi_item(r"C:\Foo\a.exe"), WinPath::parse(r"C:\Foo\a.exe").map(MsiItem::File));
        assert_eq!(msi_item(r"C?\Foo\a.exe"), WinPath::parse(r"C:\Foo\a.exe").map(MsiItem::File));
        assert_eq!(msi_item(r"C:\Foo\"), WinPath::parse(r"C:\Foo").map(MsiItem::Folder));
        assert_eq!(msi_item(r"22:\SOFTWARE\Foo\"), RegPath::new(Hive::Machine, r"SOFTWARE\Foo").map(MsiItem::Key));
        assert_eq!(msi_item(r"02:\SOFTWARE\Foo\X"), Some(MsiItem::Value(RegPath::new(Hive::Machine, r"SOFTWARE\WOW6432Node\Foo").unwrap(), "X".into())));
        assert_eq!(show(r"<\Some.Assembly,version=1"), "None");
        assert_eq!(show(""), "None");
    }

    #[test]
    fn store_names() {
        assert_eq!(family_name("Acme.App_1.2.0.0_x64__abc123").unwrap(), "Acme.App_abc123");
        assert_eq!(family_name("Acme.App_1.2.0.0_neutral_split.scale-100_abc123").unwrap(), "Acme.App_abc123");
    }
}
