//! Everything on this PC that starts or loads a file: services, tasks, startup
//! entries, file types and so on. Read once, then sorted by the file they lead
//! to, so "what points into this folder?" needs no second search.
use crate::folders::{Folders, full_path};
use crate::reg::{Data, Key};
use rules::{Hive, Item, Kind, RegPath, WinPath};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub struct Registration {
    pub item: Item,
    pub target: WinPath,
    pub kind: Kind,
    /// What this is, in plain words.
    pub what: &'static str,
}

pub const HIVES: [Hive; 2] = [Hive::Machine, Hive::User];
pub const VIEWS: [&str; 2] = ["", r"WOW6432Node\"];

type Found = Vec<Registration>;
type Job<'a> = Box<dyn Fn() -> Found + Send + Sync + 'a>;
/// Names that stand for a file, in small letters: components, file types.
type Targets = HashMap<String, WinPath>;

/// The folders, and the identities that shortcuts give their apps.
struct Reader<'a>(&'a Folders, Mutex<Vec<(String, WinPath)>>);

const COMPONENT: &str = "Component";
const LIBRARY: &str = "Type library";
const FILE_TYPE: &str = "File or link type";
/// Several apps of one maker may bring the same component.
pub const SHAREABLE: [&str; 2] = [COMPONENT, LIBRARY];

impl Reader<'_> {
    fn command(&self, item: Option<Item>, command: &str, is_32_bit: bool, what: &'static str) -> Option<Registration> {
        let target = self.0.program_in(command, is_32_bit)?;
        Some(Registration { item: item?, target, kind: Kind::Registration, what })
    }

    /// Subkeys of `path` that name a program in one of the `places` (subkey, value).
    fn keys(&self, hive: Hive, path: &str, places: &[(&str, &str)], what: &'static str) -> Found {
        if RegPath::is_second_name(hive, path) {
            return vec![];
        }
        let Ok(root) = Key::open_at(hive, path) else { return vec![] };
        let is_32_bit = path.contains("WOW6432Node");
        let names = root.names();
        names
            .iter()
            .filter_map(|name| {
                let item = || RegPath::new(hive, &format!(r"{path}\{name}")).map(Item::Key);
                places.iter().find_map(|(sub, value)| {
                    let sub = if sub.is_empty() { name.clone() } else { format!(r"{name}\{sub}") };
                    self.command(item(), &root.text(&sub, value)?, is_32_bit, what)
                })
            })
            .collect()
    }

    /// Values of `path` whose content names a program.
    fn values(&self, hive: Hive, path: &str, what: &'static str) -> Found {
        let Ok(key) = Key::open_at(hive, path) else { return vec![] };
        let is_32_bit = path.contains("WOW6432Node");
        key.values()
            .iter()
            .filter_map(|(name, data)| {
                let item = RegPath::new(hive, path).map(|k| Item::Value(k, name.clone()));
                self.command(item, data.text()?, is_32_bit, what)
            })
            .collect()
    }

    /// Values of `path` that have a program's path as their own name.
    fn value_names(&self, hive: Hive, path: &str, kind: Kind, what: &'static str) -> Found {
        let Ok(key) = Key::open_at(hive, path) else { return vec![] };
        let of = |name: &String| {
            // The name cache adds a word after the path, such as `foo.exe.FriendlyAppName`.
            let file = ["FriendlyAppName", "ApplicationCompany"].iter().find_map(|end| name.strip_suffix(end)?.strip_suffix('.'));
            let target = self.known_path(file.unwrap_or(name))?;
            let item = Item::Value(RegPath::new(hive, path)?, name.clone());
            Some(Registration { item, target, kind, what })
        };
        key.values().iter().filter_map(|(name, _)| of(name)).collect()
    }

    fn classes(&self, hive: Hive) -> Found {
        let path = r"SOFTWARE\Classes";
        let Ok(root) = Key::open_at(hive, path) else { return vec![] };
        let names: Vec<String> = root.names().into_iter().filter(|n| !n.starts_with('.')).collect();
        crate::parallel(&names, |names| {
            let of = |name: &String| {
                let item = RegPath::new(hive, &format!(r"{path}\{name}")).map(Item::Key);
                let command = root.text(&format!(r"{name}\shell\open\command"), "")?;
                self.command(item, &command, false, FILE_TYPE)
            };
            names.iter().filter_map(of).collect()
        })
    }

    fn com(&self, hive: Hive, view: &str) -> Found {
        let path = format!(r"SOFTWARE\Classes\{view}CLSID");
        let Ok(root) = Key::open_at(hive, &path) else { return vec![] };
        let is_32_bit = !view.is_empty();
        crate::parallel(&root.names(), |names| {
            let of = |name: &String| {
                let item = || RegPath::new(hive, &format!(r"{path}\{name}")).map(Item::Key);
                ["InprocServer32", "LocalServer32"].iter().find_map(|server| {
                    self.command(item(), &root.text(&format!(r"{name}\{server}"), "")?, is_32_bit, COMPONENT)
                })
            };
            names.iter().filter_map(of).collect()
        })
    }

    fn type_libraries(&self, hive: Hive, view: &str) -> Found {
        let path = format!(r"SOFTWARE\Classes\{view}TypeLib");
        if RegPath::is_second_name(hive, &path) {
            return vec![];
        }
        let Ok(root) = Key::open_at(hive, &path) else { return vec![] };
        let mut out = vec![];
        for id in root.names() {
            let Ok(library) = root.sub(&id) else { continue };
            let item = || RegPath::new(hive, &format!(r"{path}\{id}")).map(Item::Key);
            out.extend(library.names().iter().find_map(|version| {
                ["win64", "win32"].iter().find_map(|bits| {
                    let file = library.text(&format!(r"{version}\0\{bits}"), "")?;
                    // The file may be followed by the number of a part inside it.
                    self.command(item(), file.trim_end_matches(|c: char| c == '\\' || c.is_ascii_digit()), false, LIBRARY)
                        .or_else(|| self.command(item(), &file, false, LIBRARY))
                })
            }));
        }
        out
    }

    fn services(&self) -> Found {
        let Ok(root) = Key::open_at(Hive::Machine, r"SYSTEM\CurrentControlSet\Services") else { return vec![] };
        let of = |name: &String| {
            // Services inside svchost.exe name their real file separately.
            let file = root.text(&format!(r"{name}\Parameters"), "ServiceDll").or_else(|| root.text(name, "ImagePath"))?;
            let what = if root.number(name, "Type").is_some_and(|t| t & 0x0F != 0) { "Driver" } else { "Service" };
            self.command(Some(Item::Service(name.clone())), &file, false, what)
        };
        root.names().iter().filter_map(of).collect()
    }

    fn firewall(&self) -> Found {
        let path = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
        let Ok(key) = Key::open_at(Hive::Machine, path) else { return vec![] };
        let of = |(name, data): &(String, Data)| {
            let program = data.text()?.split('|').find_map(|part| part.strip_prefix("App="))?;
            let item = RegPath::new(Hive::Machine, path).map(|k| Item::Value(k, name.clone()));
            self.command(item, program, false, "Firewall rule")
        };
        key.values().iter().filter_map(of).collect()
    }

    /// Camera, microphone and other permissions, stored by program path.
    fn permissions(&self) -> Found {
        let path = r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
        let Ok(root) = Key::open_at(Hive::User, path) else { return vec![] };
        let mut out = vec![];
        for device in root.names() {
            let Ok(programs) = root.sub(&format!(r"{device}\NonPackaged")) else { continue };
            for name in programs.names() {
                let item = RegPath::new(Hive::User, &format!(r"{path}\{device}\NonPackaged\{name}")).map(Item::Key);
                if let (Some(item), Some(target)) = (item, full_path(&name.replace('#', "\\"))) {
                    out.push(Registration { item, target, kind: Kind::Trace, what: "Permission" });
                }
            }
        }
        out
    }

    fn path_variable(&self, hive: Hive) -> Found {
        let path = if hive == Hive::User { "Environment" } else { r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment" };
        let Some(text) = Key::open_at(hive, path).ok().and_then(|k| k.text("", "Path")) else { return vec![] };
        let of = |part: &str| {
            let target = self.0.path_part(part)?;
            let item = Item::PathPart(RegPath::new(hive, path)?, target.clone());
            Some(Registration { item, target, kind: Kind::Registration, what: "PATH entry" })
        };
        text.split(';').filter_map(of).collect()
    }

    fn shortcuts(&self) -> Found {
        let mut out = vec![];
        let places = &self.0.places;
        for root in places.shortcuts.iter().chain(&places.desktops) {
            // Shortcuts on the desktop are read from its top level only.
            let depth = if places.desktops.contains(root) { 0 } else { 4 };
            self.shortcuts_in(root, depth, &mut out);
        }
        out
    }

    /// Only tells the identities, because `shortcuts` finds the files.
    fn numbered_shortcuts(&self) -> Found {
        let of = |(id, target): (String, Option<String>)| Some((id, full_path(&target?)?));
        let known = crate::start_menu::read().into_iter().filter(|(id, _)| is_own_id(id)).filter_map(of);
        self.1.lock().unwrap_or_else(|e| e.into_inner()).extend(known);
        vec![]
    }

    fn shortcuts_in(&self, folder: &WinPath, depth: usize, out: &mut Found) {
        let Ok(entries) = std::fs::read_dir(folder.as_str()) else { return };
        for entry in entries.flatten() {
            let Ok(info) = entry.metadata() else { continue };
            let Some(path) = entry.file_name().to_str().and_then(|n| folder.join(n)) else { continue };
            if info.is_dir() && depth > 0 {
                self.shortcuts_in(&path, depth - 1, out);
            } else if info.is_file() && info.len() < 1 << 20 && path.key().ends_with(".LNK") && !crate::look::is_online_only(&info) {
                let Ok(raw) = std::fs::read(path.as_str()) else { continue };
                let target = records::shortcut::target(&raw).and_then(|t| full_path(&self.0.expand(&t, false)?));
                if let (Some(target), Some(id)) = (&target, records::shortcut::app_id(&raw).filter(|id| is_own_id(id))) {
                    self.1.lock().unwrap_or_else(|e| e.into_inner()).push((id, target.clone()));
                }
                out.extend(target.map(|target| Registration {
                    item: Item::File(path), target, kind: Kind::Registration, what: "Shortcut",
                }));
            }
        }
    }
}

/// Scheduled tasks. `among_windows` gives those filed under Microsoft's name,
/// where some apps hide theirs. There are many of them, so this takes longer.
pub fn tasks(folders: &Folders, among_windows: bool) -> Found {
    let of = |task: crate::tasks::Task| {
        // A task that also starts something else is not only this app's.
        let [only] = task.programs.as_slice() else { return None };
        // An unknown variable among the switches must not hide the program.
        let bare = || Some(&only[..only[1..].find('"')? + 2]);
        let target = folders.program_in(only, false).or_else(|| folders.program_in(bare()?, false))?;
        Some(Registration { item: Item::Task(task.path), target, kind: Kind::Registration, what: "Scheduled task" })
    };
    let mut out: Found = crate::tasks::read(among_windows).into_iter().filter_map(of).collect();
    out.sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.item.cmp(&b.item)));
    out
}

/// Windows scrambles these names by moving every letter 13 places.
pub fn unscramble(name: &str) -> String {
    let turn = |c: char, a: u8| ((c as u8 - a + 13) % 26 + a) as char;
    name.chars().map(|c| match c {
        'a'..='z' => turn(c, b'a'),
        'A'..='Z' => turn(c, b'A'),
        other => other,
    }).collect()
}

/// False for the identities of Windows' own programs and of Store apps.
fn is_own_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    id.len() >= 3 && id.len() <= 128 && !id.contains(['\\', '!', '/']) && !lower.starts_with("microsoft.windows") && !lower.starts_with("windows.")
}

/// Where Windows files things under an app's identity.
pub fn kept_under(id: &str) -> Vec<Item> {
    const NOW: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
    let key = |hive, path: String| RegPath::new(hive, &path).map(Item::Key);
    let value = |path: String, name: &str| RegPath::new(Hive::User, &path).map(|k| Item::Value(k, name.into()));
    let mut out = vec![
        key(Hive::User, format!(r"{NOW}\Notifications\Settings\{id}")),
        key(Hive::User, format!(r"{NOW}\PushNotifications\Backup\{id}")),
        key(Hive::User, format!(r"SOFTWARE\Classes\AppUserModelId\{id}")),
        key(Hive::Machine, format!(r"SOFTWARE\Classes\AppUserModelId\{id}")),
        value(format!(r"{NOW}\Search\JumplistData"), id),
    ];
    let scrambled = unscramble(id);
    out.extend(START_LISTS.iter().map(|list| value(format!(r"{NOW}\Explorer\UserAssist\{list}\Count"), &scrambled)));
    out.extend(USAGE.iter().map(|list| value(format!(r"{NOW}\Explorer\FeatureUsage\{list}"), id)));
    out.into_iter().flatten().collect()
}

/// The messages of a program with an icon beside the clock are filed under the
/// icon's number, if the program gave no identity.
pub fn kept_for_icon(icon: &RegPath) -> Vec<Item> {
    let is_icon = icon.parent().is_some_and(|p| p.key().ends_with(&TRAY_ICONS.to_uppercase()));
    if is_icon { kept_under(&format!("NotifyIconGeneratedAumid_{}", icon.name())) } else { vec![] }
}

const NAME_CACHE: &str = r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
const JUMP_LISTS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Search\JumplistData";
const COMPATIBILITY: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store",
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Persisted",
];

/// Lists of values in which Windows remembers every program that was started.
pub fn histories() -> Vec<String> {
    let explorer = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer";
    let counts = START_LISTS.map(|list| format!(r"{explorer}\UserAssist\{list}\Count"));
    let usage = USAGE.map(|list| format!(r"{explorer}\FeatureUsage\{list}"));
    counts.into_iter().chain(usage).chain([NAME_CACHE, JUMP_LISTS].into_iter().chain(COMPATIBILITY).map(String::from)).collect()
}

pub fn is_history_list(key: &RegPath) -> bool {
    key.hive() == Hive::User && histories().iter().any(|path| path.eq_ignore_ascii_case(key.as_str()))
}

/// Programs and shortcuts that were started.
pub const START_LISTS: [&str; 2] = ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"];
/// What was clicked on the taskbar.
const USAGE: [&str; 5] = ["AppBadgeUpdated", "AppLaunch", "AppSwitched", "ShowJumpView", "TrayButtonClicked"];
/// Windows keeps a picture and a setting for every icon beside the clock.
const TRAY_ICONS: &str = r"Control Panel\NotifyIconSettings";
/// Lists in which programs that show web pages choose how, by their file name.
pub const BROWSER_FEATURES: &str = r"Microsoft\Internet Explorer\Main\FeatureControl";
/// Keys in which Windows looks for components of a certain kind.
pub const COMPONENT_LISTS: [&str; 6] = [
    r"Explorer\ShellIconOverlayIdentifiers", r"Explorer\Browser Helper Objects", r"Explorer\Desktop\NameSpace",
    r"Explorer\MyComputer\NameSpace", r"Explorer\ControlPanel\NameSpace", r"Authentication\Credential Providers",
];
/// Lists in which each app has its own entry for the right-click menu and the like.
const HANDLER_LISTS: [&str; 4] = ["ContextMenuHandlers", "PropertySheetHandlers", "DragDropHandlers", "CopyHookHandlers"];

/// Collects what stands for a file, by the last part of its name. The user can give a
/// name another meaning than everybody has. An entry for everybody, such as one of
/// Windows itself, then still means the common one, so `first` goes first.
fn targets_of<'a>(found: impl Iterator<Item = &'a Registration>, first: Hive) -> Targets {
    let mut found: Vec<&Registration> = found.collect();
    found.sort_by_key(|r| (r.item.reg().is_none_or(|k| k.hive() != first), &r.item));
    let mut out = Targets::new();
    for r in found {
        if let Item::Key(key) = &r.item {
            out.entry(key.name().to_lowercase()).or_insert_with(|| r.target.clone());
        }
    }
    out
}

fn behind<'a>(targets: &'a Targets, name: Option<String>) -> Option<&'a WinPath> {
    targets.get(&name?.trim().to_lowercase())
}

impl Reader<'_> {
    /// Windows writes some paths with a number for the folder they start in.
    fn known_path(&self, text: &str) -> Option<WinPath> {
        let folders = [
            ("{6D809377-6AF0-444B-8957-A3773F02200E}", &self.0.program_files),
            ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", &self.0.program_files_32),
        ];
        match folders.iter().find_map(|(id, folder)| Some((folder.as_ref()?, text.strip_prefix(id)?))) {
            Some((folder, rest)) => folder.join(rest.trim_start_matches('\\')),
            None => full_path(text),
        }
    }

    /// Entries in right-click menus and similar, and names of components. They
    /// sit in the class of a file type that often belongs to somebody else.
    fn shell_entries(&self, hive: Hive, below: &str, servers: &Targets) -> Found {
        let path = format!(r"SOFTWARE\Classes{below}");
        let Ok(root) = Key::open_at(hive, &path) else { return vec![] };
        crate::parallel(&root.names(), |names| {
            let mut out = vec![];
            for name in names {
                let Ok(class) = root.sub(name) else { continue };
                let base = format!(r"{path}\{name}");
                self.shell_entries_in(hive, &base, &class, servers, &mut out);
                if name.eq_ignore_ascii_case("Directory") && let Ok(back) = class.sub("Background") {
                    self.shell_entries_in(hive, &format!(r"{base}\Background"), &back, servers, &mut out);
                }
                if !name.starts_with('.') && let Some(target) = behind(servers, class.text("CLSID", "")) {
                    let item = RegPath::new(hive, &base).map(Item::Key);
                    out.extend(item.map(|item| Registration { item, target: target.clone(), kind: Kind::Registration, what: FILE_TYPE }));
                }
            }
            out
        })
    }

    fn shell_entries_in(&self, hive: Hive, base: &str, class: &Key, servers: &Targets, out: &mut Found) {
        let mut keep = |below: String, target: Option<WinPath>| {
            if let (Some(target), Some(key)) = (target, RegPath::new(hive, &format!(r"{base}\{below}"))) {
                out.push(Registration { item: Item::Key(key), target, kind: Kind::Registration, what: "Right-click entry" });
            }
        };
        if let Ok(shell) = class.sub("shell") {
            for verb in shell.names() {
                let command = format!(r"{verb}\command");
                let target = shell.text(&command, "").and_then(|c| self.0.program_in(&c, false));
                let handler = || behind(servers, shell.text(&command, "DelegateExecute").or_else(|| shell.text(&verb, "ExplorerCommandHandler")));
                keep(format!(r"shell\{verb}"), target.or_else(|| handler().cloned()));
            }
        }
        if let Ok(handlers) = class.sub("shellex") {
            for name in handlers.names() {
                if !HANDLER_LISTS.iter().any(|l| l.eq_ignore_ascii_case(&name)) {
                    keep(format!(r"shellex\{name}"), behind(servers, handlers.text(&name, "")).cloned());
                    continue;
                }
                let Ok(list) = handlers.sub(&name) else { continue };
                for entry in list.names() {
                    // Either the entry's name or its content is the component's number.
                    let target = behind(servers, list.text(&entry, "")).or_else(|| behind(servers, Some(entry.clone())));
                    keep(format!(r"shellex\{name}\{entry}"), target.cloned());
                }
            }
        }
    }

    /// Lists in which Windows looks for components of a certain kind.
    fn component_lists(&self, hive: Hive, view: &str, servers: &Targets) -> Found {
        let what = "Extension of Windows Explorer";
        let mut out = vec![];
        for list in COMPONENT_LISTS {
            let path = format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion\{list}");
            let Ok(root) = Key::open_at(hive, &path) else { continue };
            for name in root.names() {
                let target = behind(servers, root.text(&name, "")).or_else(|| behind(servers, Some(name.clone())));
                if let (Some(target), Some(key)) = (target, RegPath::new(hive, &format!(r"{path}\{name}"))) {
                    out.push(Registration { item: Item::Key(key), target: target.clone(), kind: Kind::Registration, what });
                }
            }
        }
        for list in [r"Shell Extensions\Approved", r"Explorer\ShellExecuteHooks"] {
            let path = format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion\{list}");
            for (name, _) in Key::open_at(hive, &path).map(|k| k.values()).unwrap_or_default() {
                if let (Some(target), Some(key)) = (behind(servers, Some(name.clone())), RegPath::new(hive, &path)) {
                    out.push(Registration { item: Item::Value(key, name), target: target.clone(), kind: Kind::Registration, what });
                }
            }
        }
        out
    }

    /// Identities that name the component Windows starts for a notification.
    fn identities(&self, hive: Hive, servers: &Targets) -> Found {
        let path = r"SOFTWARE\Classes\AppUserModelId";
        let Ok(root) = Key::open_at(hive, path) else { return vec![] };
        let of = |id: String| {
            // Without an identity of its own, an app is named after its path.
            let by_path = || self.known_path(&id.replace('/', r"\"));
            let target = behind(servers, root.text(&id, "CustomActivator")).cloned().or_else(by_path)?;
            let item = Item::Key(RegPath::new(hive, &format!(r"{path}\{id}"))?);
            if is_own_id(&id) {
                self.1.lock().unwrap_or_else(|e| e.into_inner()).push((id, target.clone()));
            }
            Some(Registration { item, target, kind: Kind::Registration, what: "Notification entry" })
        };
        root.names().into_iter().filter_map(of).collect()
    }

    fn tray_icons(&self) -> Found {
        let Ok(root) = Key::open_at(Hive::User, TRAY_ICONS) else { return vec![] };
        let of = |number: String| {
            let target = self.known_path(&root.text(&number, "ExecutablePath")?)?;
            let item = Item::Key(RegPath::new(Hive::User, &format!(r"{TRAY_ICONS}\{number}"))?);
            Some(Registration { item, target, kind: Kind::Trace, what: "Icon beside the clock" })
        };
        root.names().into_iter().filter_map(of).collect()
    }

    /// Settings of a component, filed under the component's own number.
    fn component_settings(&self, hive: Hive, view: &str, servers: &Targets) -> Found {
        let path = format!(r"SOFTWARE\Classes\{view}AppID");
        let names = Key::open_at(hive, &path).map(|k| k.names()).unwrap_or_default();
        let of = |name: String| {
            let target = behind(servers, Some(name.clone()))?.clone();
            let item = Item::Key(RegPath::new(hive, &format!(r"{path}\{name}"))?);
            Some(Registration { item, target, kind: Kind::Registration, what: COMPONENT })
        };
        names.into_iter().filter_map(of).collect()
    }

    /// What other programs use to talk to a component.
    fn interfaces(&self, hive: Hive, view: &str, servers: &Targets, libraries: &Targets) -> Found {
        // Windows' own helper, which works for every type library.
        const COMMON: [&str; 2] = ["{00020424-0000-0000-c000-000000000046}", "{00020420-0000-0000-c000-000000000046}"];
        let path = format!(r"SOFTWARE\Classes\{view}Interface");
        let Ok(root) = Key::open_at(hive, &path) else { return vec![] };
        crate::parallel(&root.names(), |names| {
            let of = |name: &String| {
                let helper = root.text(&format!(r"{name}\ProxyStubClsid32"), "")?;
                let target = if COMMON.iter().any(|c| helper.eq_ignore_ascii_case(c)) {
                    behind(libraries, root.text(&format!(r"{name}\TypeLib"), ""))
                } else {
                    behind(servers, Some(helper))
                };
                let item = Item::Key(RegPath::new(hive, &format!(r"{path}\{name}"))?);
                Some(Registration { item, target: target?.clone(), kind: Kind::Registration, what: COMPONENT })
            };
            names.iter().filter_map(of).collect()
        })
    }

    /// File extensions that name one of the known file types.
    fn extensions(&self, hive: Hive, path: &str, types: &Targets) -> Found {
        let Ok(root) = Key::open_at(hive, path) else { return vec![] };
        let names: Vec<String> = root.names().into_iter().filter(|n| n.starts_with('.')).collect();
        crate::parallel(&names, |names| {
            let mut out = vec![];
            for name in names {
                let mut keep = |below: &str, value: &str, target: &WinPath| {
                    let key = RegPath::new(hive, &format!(r"{path}\{name}{below}"));
                    out.extend(key.map(|key| Registration {
                        item: Item::Value(key, value.into()), target: target.clone(), kind: Kind::Registration, what: "File type",
                    }));
                };
                if let Some(target) = behind(types, root.text(name, "")) {
                    keep("", "", target);
                }
                for (id, _) in root.sub(&format!(r"{name}\OpenWithProgids")).map(|k| k.values()).unwrap_or_default() {
                    if let Some(target) = behind(types, Some(id.clone())) {
                        keep(r"\OpenWithProgids", &id, target);
                    }
                }
            }
            out
        })
    }

    /// The list from which Windows Settings offers default apps.
    fn default_apps(&self, hive: Hive, view: &str, types: &Targets) -> Found {
        let path = format!(r"SOFTWARE\{view}RegisteredApplications");
        let Ok(list) = Key::open_at(hive, &path) else { return vec![] };
        let of = |(name, data): &(String, Data)| {
            let place = RegPath::new(hive, data.text()?)?;
            let key = Key::open(&place).ok()?;
            let command = || Key::open(&place.parent()?).ok()?.text(r"shell\open\command", "");
            let file = key.text("", "ApplicationIcon").or_else(command).and_then(|c| self.0.program_in(&c, false));
            let through_type = || ["FileAssociations", "URLAssociations"].iter().find_map(|kind| {
                key.sub(kind).ok()?.values().iter().find_map(|(_, id)| behind(types, Some(id.text()?.into())).cloned())
            });
            let item = Item::Value(RegPath::new(hive, &path)?, name.clone());
            Some(Registration { item, target: file.or_else(through_type)?, kind: Kind::Registration, what: "Default apps entry" })
        };
        list.values().iter().filter_map(of).collect()
    }

    /// Mail programs, browsers and players that Windows knows by kind.
    fn clients(&self, hive: Hive, view: &str) -> Found {
        let path = format!(r"SOFTWARE\{view}Clients");
        let kinds = Key::open_at(hive, &path).map(|k| k.names()).unwrap_or_default();
        kinds.iter().flat_map(|kind| self.keys(hive, &format!(r"{path}\{kind}"), &[(r"shell\open\command", "")], "Default apps entry")).collect()
    }

    /// What Windows offers to do with a disc or a camera.
    fn autoplay(&self, hive: Hive, view: &str, types: &Targets) -> Found {
        let path = format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers");
        if RegPath::is_second_name(hive, &path) {
            return vec![];
        }
        let Ok(root) = Key::open_at(hive, &path) else { return vec![] };
        let what = "Autoplay entry";
        let mut handlers = Targets::new();
        let mut out = vec![];
        for name in root.sub("Handlers").map(|k| k.names()).unwrap_or_default() {
            let at = format!(r"Handlers\{name}");
            let by_type = behind(types, root.text(&at, "InvokeProgID").or_else(|| root.text(&at, "ProgID"))).cloned();
            let target = by_type.or_else(|| self.0.program_in(&root.text(&at, "DefaultIcon")?, !view.is_empty()));
            if let (Some(target), Some(key)) = (target, RegPath::new(hive, &format!(r"{path}\{at}"))) {
                handlers.insert(name.to_lowercase(), target.clone());
                out.push(Registration { item: Item::Key(key), target, kind: Kind::Registration, what });
            }
        }
        for event in root.sub("EventHandlers").map(|k| k.names()).unwrap_or_default() {
            let at = format!(r"EventHandlers\{event}");
            for (name, _) in root.sub(&at).map(|k| k.values()).unwrap_or_default() {
                if let (Some(target), Some(key)) = (behind(&handlers, Some(name.clone())), RegPath::new(hive, &format!(r"{path}\{at}"))) {
                    out.push(Registration { item: Item::Value(key, name), target: target.clone(), kind: Kind::Registration, what });
                }
            }
        }
        out
    }

    /// Programs that start with Windows, and whether Task Manager switched them off.
    fn startup(&self, hive: Hive, view: &str) -> Found {
        let base = r"Microsoft\Windows\CurrentVersion";
        let mut out = vec![];
        for run in ["Run", "RunOnce"] {
            out.extend(self.values(hive, &format!(r"SOFTWARE\{view}{base}\{run}"), "Startup entry"));
        }
        let list = if view.is_empty() { "Run" } else { "Run32" };
        let path = format!(r"SOFTWARE\{base}\Explorer\StartupApproved\{list}");
        let switches = Key::open_at(hive, &path).map(|k| k.values()).unwrap_or_default();
        for (name, _) in switches {
            let entry = out.iter().find(|r| matches!(&r.item, Item::Value(_, n) if n.eq_ignore_ascii_case(&name)));
            if let (Some(target), Some(key)) = (entry.map(|r| r.target.clone()), RegPath::new(hive, &path)) {
                out.push(Registration { item: Item::Value(key, name), target, kind: Kind::Registration, what: "Startup switch" });
            }
        }
        out
    }

    /// How often and when each program was started from the desktop or Start menu.
    fn start_counts(&self) -> Found {
        const PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
        let Ok(root) = Key::open_at(Hive::User, PATH) else { return vec![] };
        let mut out = vec![];
        for list in root.names() {
            let path = format!(r"{PATH}\{list}\Count");
            for (name, _) in Key::open_at(Hive::User, &path).map(|k| k.values()).unwrap_or_default() {
                if let (Some(target), Some(key)) = (self.known_path(&unscramble(&name)), RegPath::new(Hive::User, &path)) {
                    out.push(Registration { item: Item::Value(key, name), target, kind: Kind::Trace, what: "Start history" });
                }
            }
        }
        out
    }
}

fn run(jobs: Vec<Job>) -> Found {
    crate::parallel(&jobs, |jobs| jobs.iter().flat_map(|job| job()).collect())
}

/// Reads all places, several at a time. Also gives the identities that
/// shortcuts carry, with the program each one starts.
pub fn read(folders: &Folders) -> (Found, Vec<(String, WinPath)>) {
    let reader = Reader(folders, Mutex::default());
    let r = &reader;
    let mut jobs: Vec<Job> = vec![
        Box::new(|| r.services()),
        Box::new(|| tasks(folders, false)),
        Box::new(|| r.firewall()),
        Box::new(|| r.permissions()),
        Box::new(|| r.shortcuts()),
        Box::new(|| r.numbered_shortcuts()),
        Box::new(|| r.tray_icons()),
        Box::new(|| r.start_counts()),
        Box::new(|| crate::corners::read(folders)),
        Box::new(|| crate::apps::helper_packages(folders)),
        Box::new(|| r.keys(Hive::Machine, r"SYSTEM\CurrentControlSet\Services\EventLog\Application", &[("", "EventMessageFile")], "Event log source")),
        Box::new(|| r.value_names(Hive::User, NAME_CACHE, Kind::Trace, "Name cache")),
        Box::new(|| r.value_names(Hive::User, JUMP_LISTS, Kind::Trace, "Start history")),
        Box::new(|| r.value_names(Hive::User, r"SOFTWARE\Microsoft\DirectX\UserGpuPreferences", Kind::Trace, "Graphics choice")),
        Box::new(|| COMPATIBILITY.iter().flat_map(|list| r.value_names(Hive::User, list, Kind::Trace, "Start history")).collect()),
    ];
    for list in USAGE {
        let path = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\{list}");
        jobs.push(Box::new(move || r.value_names(Hive::User, &path, Kind::Trace, "Start history")));
    }
    for hive in HIVES {
        jobs.push(Box::new(move || r.classes(hive)));
        jobs.push(Box::new(move || r.path_variable(hive)));
        jobs.push(Box::new(move || r.value_names(hive, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers", Kind::Trace, "Compatibility setting")));
        jobs.push(Box::new(move || r.keys(hive, r"SOFTWARE\Classes\Applications", &[(r"shell\open\command", "")], "Open with")));
        for view in VIEWS {
            jobs.push(Box::new(move || r.com(hive, view)));
            jobs.push(Box::new(move || r.type_libraries(hive, view)));
            jobs.push(Box::new(move || r.startup(hive, view)));
            jobs.push(Box::new(move || r.clients(hive, view)));
            jobs.push(Box::new(move || {
                r.keys(hive, &format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion\App Paths"), &[("", "")], "App path")
            }));
        }
    }
    let mut out = run(jobs);

    // What only names a component, which leads to a file.
    let servers = &HIVES.map(|hive| targets_of(out.iter().filter(|r| r.what == COMPONENT), hive));
    let libraries = &HIVES.map(|hive| targets_of(out.iter().filter(|r| r.what == LIBRARY), hive));
    let mut jobs: Vec<Job> = vec![];
    for ((hive, servers), libraries) in HIVES.into_iter().zip(servers).zip(libraries) {
        for below in ["", r"\SystemFileAssociations"] {
            jobs.push(Box::new(move || r.shell_entries(hive, below, servers)));
        }
        jobs.push(Box::new(move || r.identities(hive, servers)));
        for view in VIEWS {
            jobs.push(Box::new(move || r.component_settings(hive, view, servers)));
            jobs.push(Box::new(move || r.component_lists(hive, view, servers)));
            jobs.push(Box::new(move || r.interfaces(hive, view, servers, libraries)));
        }
    }
    let more = run(jobs);
    out.extend(more);

    // What only names a file type, which leads to a program.
    let types = &HIVES.map(|hive| targets_of(out.iter().filter(|r| r.what == FILE_TYPE), hive));
    let mut jobs: Vec<Job> = vec![Box::new(|| {
        // The user's own.
        r.extensions(Hive::User, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FileExts", &types[1])
    })];
    for (hive, types) in HIVES.into_iter().zip(types) {
        jobs.push(Box::new(move || r.extensions(hive, r"SOFTWARE\Classes", types)));
        for view in VIEWS {
            jobs.push(Box::new(move || r.default_apps(hive, view, types)));
            jobs.push(Box::new(move || r.autoplay(hive, view, types)));
        }
    }
    let more = run(jobs);
    out.extend(more);
    out.sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.item.cmp(&b.item)));
    out.dedup_by(|a, b| a.target == b.target && a.item == b.item);
    (out, reader.1.into_inner().unwrap_or_else(|e| e.into_inner()))
}

/// Only the identities that shortcuts carry now, with the program each one starts.
/// Windows notices a new shortcut later than we do, and some apps make theirs when
/// they are first started, so this is read again from time to time.
pub fn links(folders: &Folders) -> Vec<(String, WinPath)> {
    let reader = Reader(folders, Mutex::default());
    let (r, none) = (&reader, &Targets::new());
    run(vec![
        Box::new(|| r.shortcuts()),
        Box::new(|| r.numbered_shortcuts()),
        Box::new(|| r.identities(Hive::Machine, none)),
        Box::new(|| r.identities(Hive::User, none)),
    ]);
    let mut out = reader.1.into_inner().unwrap_or_else(|e| e.into_inner());
    out.sort();
    out.dedup();
    out
}

/// All registrations that lead into `folder`.
pub fn into_folder<'a>(all: &'a [Registration], folder: &WinPath) -> impl Iterator<Item = &'a Registration> {
    let from = all.partition_point(|r| r.target < *folder);
    let folder = folder.clone();
    // Names such as `Foo Bar` sort between `Foo` and `Foo\...`, so they are skipped, not the end.
    let prefix = folder.key().to_string();
    all[from..].iter().take_while(move |r| r.target.key().starts_with(&prefix)).filter(move |r| r.target.is_same_or_inside(&folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_two_meanings() {
        let kind = |hive, target: &str| Registration {
            item: Item::Key(RegPath::new(hive, r"SOFTWARE\Classes\Folder").unwrap()),
            target: WinPath::parse(target).unwrap(),
            kind: Kind::Registration,
            what: FILE_TYPE,
        };
        let (windows, own) = (kind(Hive::Machine, r"C:\Windows\explorer.exe"), kind(Hive::User, r"C:\Foo\foo.exe"));
        for both in [[&windows, &own], [&own, &windows]] {
            assert_eq!(targets_of(both.into_iter(), Hive::Machine)["folder"], windows.target);
            assert_eq!(targets_of(both.into_iter(), Hive::User)["folder"], own.target);
        }
        assert_eq!(targets_of([&own].into_iter(), Hive::Machine)["folder"], own.target);
    }

    #[test]
    fn identities() {
        assert!(super::is_own_id("Telegram.TelegramDesktop"));
        for id in ["Microsoft.Windows.Explorer", "windows.immersivecontrolpanel", "Foo_abc!App", r"a\b", ""] {
            assert!(!super::is_own_id(id), "{id}");
        }
        // Every place must be one the rules allow, or it would never be shown.
        let places = rules::Places::default();
        for item in super::kept_under("Foo.App") {
            assert_eq!(places.check(&item), None, "{item}");
        }
        assert_eq!(super::kept_under("Foo.App").len(), 12);
        let icon = rules::RegPath::new(rules::Hive::User, r"Control Panel\NotifyIconSettings\123").unwrap();
        assert_eq!(places.check(&rules::Item::Key(icon.clone())), None);
        assert!(places.check(&rules::Item::Key(icon.parent().unwrap())).is_some());
        assert_eq!((super::kept_for_icon(&icon).len(), super::kept_for_icon(&icon.parent().unwrap()).len()), (12, 0));
        for path in super::histories() {
            let list = super::RegPath::new(super::Hive::User, &path).unwrap();
            assert!(super::is_history_list(&list) && places.check(&super::Item::Value(list, "foo".into())).is_none(), "{path}");
        }
    }

    #[test]
    fn scrambled_names() {
        let name = r"{6Q809377-6NS0-444O-8957-N3773S02200R}\Abgrcnq++\abgrcnq++.rkr";
        assert_eq!(super::unscramble(name), r"{6D809377-6AF0-444B-8957-A3773F02200E}\Notepad++\notepad++.exe");
    }
}
