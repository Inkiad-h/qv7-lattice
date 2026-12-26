//! Follows what an app left to the next thing it left. One sign leads to a data
//! folder, the folder to the service that starts a program in it, and the service
//! to the entry that lets it run in safe mode.
use crate::corners::USAGE_COUNT;
use crate::folders::{Folders, full_path};
use crate::naming::{self, begins_with, made_at};
use crate::pc::{Known, Pc, list_folders, list_keys};
use crate::reg::{Key, Problem};
use crate::registrations::{BROWSER_FEATURES, HIVES, Registration, VIEWS, into_folder, kept_for_icon};
use rules::{App, Claim, Evidence, Hive, Item, Kind, Places, RegPath, Strength, WinPath, same_maker, same_name, starts_with_name};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

pub(crate) const MINUTE: u64 = 60_000;

/// When a registry key was last written, in thousandths of a second since 1970.
fn written_at(key: &RegPath) -> Option<u64> {
    to_millis(Key::open(key).ok()?.changed())
}

/// Windows counts tenths of microseconds since 1601.
pub(crate) fn to_millis(ticks: u64) -> Option<u64> {
    (ticks / 10_000).checked_sub(11_644_473_600_000)
}

/// When something was made, or for the registry when it last changed. The list
/// that holds a value answers for it.
pub(crate) fn made_or_written(item: &Item) -> Option<u64> {
    match item {
        Item::Folder(path) | Item::File(path) => made_at(path.as_str().as_ref()),
        Item::Key(key) | Item::Value(key, _) => written_at(key),
        Item::Service(name) => written_at(&RegPath::new(Hive::Machine, &format!(r"{SERVICES}\{name}"))?),
        Item::Task(_) | Item::PathPart(..) | Item::Package(_) => None,
    }
}

/// True when the item was made with or after the app. A key only counts when it
/// was written while the app was being installed, because its clock starts anew
/// with every change.
fn came_with_app(known: &Known, item: &Item) -> bool {
    let at = made_or_written(item);
    match item {
        Item::Folder(_) | Item::File(_) => at.zip(known.since).is_some_and(|(made, since)| made >= since),
        Item::Key(_) | Item::Service(_) => at.is_some_and(|at| was_installing(known, at)),
        _ => false,
    }
}

pub(crate) fn was_installing(known: &Known, at: u64) -> bool {
    let first = known.since.is_some_and(|since| at + 2 * MINUTE >= since && at <= since + 10 * MINUTE);
    // Updates and repairs write the app's entry again, together with its other keys.
    first || to_millis(known.installed.changed).is_some_and(|last| at.abs_diff(last) <= 2 * MINUTE)
}

/// Adds the item's age to other signs, where it says something.
pub fn with_age(known: &Known, claims: &mut Vec<Claim>) {
    use Evidence::*;
    let mut items: Vec<Item> = claims
        .iter()
        .filter(|c| matches!(c.evidence, SameName | StatedByApp | MentionsApp | NamedAfterProgram | NameStart))
        .map(|c| c.item.clone())
        .collect();
    items.sort();
    items.dedup();
    claims.extend(items.into_iter().filter(|i| came_with_app(known, i)).map(|i| Claim::new(i, CameWithApp)));
}

/// False for file types and components, which hold no settings.
fn is_settings(key: &RegPath) -> bool {
    let path = key.as_str().to_ascii_uppercase();
    path.starts_with(r"SOFTWARE\") && !path.starts_with(r"SOFTWARE\CLASSES\")
}

/// The copy that Windows made when an old program wrote where it must not.
fn redirected(folders: &Folders, item: &Item) -> Option<Item> {
    let below = |path: &WinPath| folders.local.as_ref()?.join(&format!(r"VirtualStore\{}", path.as_str().get(3..)?));
    let is_guarded = |path: &WinPath| !folders.places.users.iter().any(|u| path.is_inside(u));
    match item {
        Item::Folder(path) => below(path).filter(|_| is_guarded(path)).map(Item::Folder),
        Item::File(path) => below(path).filter(|_| is_guarded(path)).map(Item::File),
        Item::Key(key) if key.hive() == Hive::Machine && is_settings(key) => {
            RegPath::new(Hive::User, &format!(r"SOFTWARE\Classes\VirtualStore\MACHINE\{}", key.as_str())).map(Item::Key)
        }
        _ => None,
    }
}

const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";

/// The entry for the kind of content that a file extension names, if it names the
/// extension as well.
fn content_type_of(extension: &RegPath) -> Option<RegPath> {
    let kind = Key::open(extension).ok()?.text("", "Content Type")?;
    let entry = RegPath::new(extension.hive(), &format!(r"SOFTWARE\Classes\MIME\Database\Content Type\{kind}"))?;
    let end = Key::open(&entry).ok()?.text("", "Extension")?;
    end.eq_ignore_ascii_case(extension.name()).then_some(entry)
}

/// The entries that only serve a service or driver with this name.
fn entries_for_service(name: &str) -> impl Iterator<Item = Item> {
    let lists = [r"Control\SafeBoot\Minimal", r"Control\SafeBoot\Network", r"Services\EventLog\Application", r"Services\EventLog\System"];
    lists.into_iter().filter_map(move |list| RegPath::new(Hive::Machine, &format!(r"SYSTEM\CurrentControlSet\{list}\{name}"))).map(Item::Key)
}

impl Pc {
    /// The app's makers, if none of their other apps is installed. Otherwise a
    /// maker's name does not say which app something belongs to.
    fn only_app_of<'a>(&self, known: &'a Known) -> &'a [String] {
        let app = &known.installed.app;
        let is_makers = |other: &App| known.makers.iter().any(|m| is_same_maker(m, &other.publisher));
        if self.world.others(app).any(is_makers) { &[] } else { &known.makers }
    }

    /// The maker's other installed apps, each with every name it and its programs
    /// go by, in small letters without spaces.
    pub(crate) fn kin(&self, known: &Known) -> Vec<Kin> {
        let is_makers = |other: &&App| known.makers.iter().any(|m| is_same_maker(m, &other.publisher));
        let names_of = |other: &App| {
            let programs = naming::programs_of(other);
            let stems = programs.iter().filter_map(|p| Some(p.rsplit_once('.')?.0.to_string()));
            stems.chain([rules::name_without_version(&other.name)]).map(|n| naming::letters(&n)).collect()
        };
        self.world.others(&known.installed.app).filter(is_makers).map(|o| Kin { app: o.name.clone(), names: names_of(o) }).collect()
    }

    pub(crate) fn is_named_after_another(&self, app: &App, name: &str) -> bool {
        self.world.others(app).any(|o| {
            same_name(&o.name, name) || begins_with(name, &o.name) || (same_name(&o.publisher, name) && !same_name(&app.publisher, name))
        })
    }

    /// Settings anywhere below `Software` that name the app's folder.
    pub(crate) fn mentioned(&self, known: &Known) -> Vec<Claim> {
        let app = &known.installed.app;
        let mut out = Vec::new();
        for r in app.folders.iter().flat_map(|f| into_folder(&self.late().mentions, f)) {
            let is_anothers = r.item.reg().is_some_and(|k| k.as_str().split('\\').skip(1).any(|part| self.is_named_after_another(app, part)));
            if !is_anothers {
                out.push(Claim::new(r.item.clone(), Evidence::MentionsApp));
            }
        }
        out
    }

    /// What appeared together with the app and is named after its maker, who has
    /// nothing else here.
    pub(crate) fn makers_arrived(&self, known: &Known) -> Vec<Claim> {
        let makers = self.only_app_of(known);
        let arrived = known.claims.iter().filter(|c| c.evidence == Evidence::SeenArriving && matches!(c.item, Item::Folder(_) | Item::Key(_)));
        let is_makers = |name: &str| makers.iter().any(|m| is_same_maker(m, name) || (name.chars().count() >= 4 && starts_with_name(m, name)));
        arrived.filter(|c| is_makers(crate::photo::own_name(&c.item))).map(|c| Claim::new(c.item.clone(), Evidence::MakersName)).collect()
    }

    /// Installed apps that belong together with this one, for a warning before it
    /// is uninstalled and before its leftovers go.
    pub fn related(&self, known: &Known) -> Vec<Related> {
        let app = &known.installed.app;
        let is_beside = |folder: &WinPath| app.folders.iter().any(|f| f.is_same_or_inside(folder) || folder.is_inside(f));
        let shared: Vec<&Item> = known.claims.iter().filter(|c| c.shared && c.item.path().is_some()).map(|c| &c.item).collect();
        let why = |other: &App| {
            if let Some(folder) = other.folders.iter().find(|f| is_beside(f)) {
                Some(format!("Both are in the folder {folder}."))
            } else if known.makers.iter().chain([&app.publisher]).any(|m| is_same_maker(m, &other.publisher)) {
                Some("It is from the same maker, so they may share settings and parts.".into())
            } else {
                shared.iter().find(|item| self.world.uses(other, item)).map(|item| format!("Both use {item}."))
            }
        };
        let mut out: Vec<Related> = self.world.others(app).filter_map(|o| Some(Related { app: o.name.clone(), why: why(o)? })).collect();
        out.sort_by(|a, b| a.app.cmp(&b.app));
        out.dedup();
        out
    }

    /// Folders with another program of the same maker, and drivers of theirs.
    pub(crate) fn by_maker(&self, known: &Known) -> Vec<Claim> {
        let (app, makers) = (&known.installed.app, self.only_app_of(known));
        let Some(since) = known.since.filter(|_| !makers.is_empty()) else { return vec![] };
        let is_makers = |file: &Path| {
            let company = crate::version::names(file).1;
            (!company.is_empty()).then(|| makers.iter().any(|m| same_name(m, &company)))
        };
        let is_new = |folder: &WinPath| made_at(folder.as_str().as_ref()).is_some_and(|made| made >= since);
        let is_in = |roots: &[WinPath], path: &WinPath| roots.iter().any(|r| path.is_same_or_inside(r));
        let starts = |r: &&Registration| ["Service", "Driver", "Scheduled task", "Startup entry", "Firewall rule"].contains(&r.what);
        let started = self.registrations.iter().chain(&self.late().tasks).filter(starts);
        let (windows, elsewhere): (Vec<&Registration>, Vec<&Registration>) = started.partition(|r| is_in(&self.folders.places.windows, &r.target));

        // Uninstallers often start a copy of themselves from a new folder in Temp.
        let arrived = known.claims.iter().filter(|c| c.evidence == Evidence::SeenArriving).filter_map(|c| match &c.item {
            Item::Folder(path) => Some(path.clone()),
            _ => None,
        });
        let started = elsewhere.iter().filter_map(|r| r.target.parent());
        let mut folders: Vec<WinPath> = self.data.folders.iter().cloned().chain(started).chain(arrived).collect();
        folders.sort();
        folders.dedup();
        folders.retain(|f| !is_in(&app.folders, f) && !self.world.others(app).any(|o| is_in(&o.folders, f)) && is_new(f));
        let holds_makers = |folder: &WinPath| {
            let places = std::iter::once(folder.clone()).chain(list_folders(folder).into_iter().take(20));
            let programs = places.flat_map(|p| naming::programs_in(p.as_str().as_ref()).take(5).collect::<Vec<_>>());
            let mut said = programs.filter_map(|p| is_makers(&p)).peekable();
            // One program of somebody else, and the folder is not only this maker's.
            said.peek().is_some() && said.all(|is| is)
        };
        let mut items: Vec<Item> = crate::parallel(&folders, |folders| folders.iter().filter(|f| holds_makers(f)).cloned().map(Item::Folder).collect());
        let drivers = windows.iter().filter(|r| matches!(r.item, Item::Service(_)) && is_makers(r.target.as_str().as_ref()) == Some(true));
        items.extend(drivers.map(|r| r.item.clone()));
        let signs = |item: Item| {
            // The maker may have more programs without an entry in the list. Only
            // what was made together with this app is this app's.
            let together = match &item {
                Item::Folder(path) => made_at(path.as_str().as_ref()).is_some_and(|at| was_installing(known, at)),
                other => came_with_app(known, other),
            };
            let also = together.then(|| Claim::new(item.clone(), Evidence::CameWithApp));
            std::iter::once(Claim::new(item, Evidence::SameMaker)).chain(also)
        };
        items.into_iter().flat_map(signs).collect()
    }

    /// Files in the maker's shared folder that only one app counts on, and that
    /// came with this one.
    pub(crate) fn from_shared_folder(&self, known: &Known) -> Vec<Claim> {
        let first = |name: &str| name.split(' ').next().unwrap_or_default().to_lowercase();
        let maker = first(&known.installed.app.publisher);
        let places = &self.folders.places;
        let counts = self.registrations.iter().filter(|r| r.what == USAGE_COUNT);
        let fits = |r: &&Registration| {
            let folder = places.common_files.iter().find_map(|c| r.target.first_step_inside(c));
            let Item::Value(key, name) = &r.item else { return false };
            folder.is_some_and(|f| !rules::is_general(&maker) && first(f.name()) == maker)
                && Key::open(key).is_ok_and(|k| k.number("", name) == Some(1))
                && made_at(r.target.as_str().as_ref()).is_some_and(|at| was_installing(known, at))
        };
        counts.filter(fits).flat_map(|r| [Item::File(r.target.clone()), r.item.clone()]).map(|i| Claim::new(i, Evidence::CameWithApp)).collect()
    }

    /// Notes that Windows makes about a program under its file name.
    pub(crate) fn notes(&self, known: &Known) -> Vec<Registration> {
        const REPORTS: &str = r"SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps";
        const LEAKS: &str = r"SOFTWARE\Microsoft\RADAR\HeapLeakDetection\DiagnosedApplications";
        let app = &known.installed.app;
        let Some(target) = app.folders.first() else { return vec![] };
        let folders_of_others: Vec<&WinPath> = self.world.others(app).flat_map(|o| &o.folders).collect();
        // Some apps bring a program that Windows has too, such as `curl.exe`.
        let of_windows: Vec<WinPath> = self.folders.places.windows.iter().flat_map(|w| [Some(w.clone()), w.join("System32"), w.join("SysWOW64")]).flatten().collect();
        let is_only_ours = |program: &&String| {
            let stem = program.rsplit_once('.').map_or("", |(stem, _)| stem);
            let mut elsewhere = folders_of_others.iter().copied().chain(&of_windows);
            !rules::is_general(stem) && !elsewhere.any(|f| Path::new(f.as_str()).join(program).is_file())
        };
        let dumps = self.folders.local.as_ref().and_then(|l| l.join("CrashDumps"));
        let dumps: Vec<WinPath> = dumps.iter().flat_map(crate::pc::list_files).collect();
        let mut out = Vec::new();
        for program in known.programs.iter().filter(is_only_ours) {
            let mut keep = |item: Item, what| out.push(Registration { item, target: target.clone(), kind: Kind::Trace, what });
            let begin = format!("{}.", program.to_lowercase());
            for file in dumps.iter().filter(|d| d.name().to_lowercase().starts_with(&begin)) {
                keep(Item::File(file.clone()), "Crash report");
            }
            let stem = program.rsplit_once('.').map_or("", |(stem, _)| stem);
            let mut keys = vec![format!(r"{REPORTS}\{program}"), format!(r"{LEAKS}\{program}")];
            for view in ["", r"WOW6432Node\"] {
                keys.push(format!(r"SOFTWARE\{view}Microsoft\MediaPlayer\ShimInclusionList\{program}"));
                keys.extend(["RASAPI32", "RASMANCS"].map(|end| format!(r"SOFTWARE\{view}Microsoft\Tracing\{stem}_{end}")));
            }
            keys.push(format!(r"SOFTWARE\Classes\AppID\{program}"));
            let keys = keys.iter().filter_map(|k| RegPath::new(Hive::Machine, k)).filter(|k| Key::open(k).is_ok());
            keys.for_each(|k| keep(Item::Key(k), "Note about the program"));
            // Where Windows looks for a program by its name. It leads nowhere any more.
            let paths = HIVES.into_iter().flat_map(|hive| VIEWS.map(|view| (hive, format!(r"SOFTWARE\{view}Microsoft\Windows\CurrentVersion\App Paths\{program}"))));
            for key in paths.filter_map(|(hive, path)| RegPath::new(hive, &path)) {
                let Ok(open) = Key::open(&key) else { continue };
                let file = open.text("", "").and_then(|text| full_path(&self.folders.expand(text.trim().trim_matches('"'), false)?));
                if file.is_none_or(|f| !Path::new(f.as_str()).exists()) {
                    keep(Item::Key(key), "Entry for the program's name");
                }
            }
        }
        let programs: HashSet<String> = known.programs.iter().filter(is_only_ours).map(|p| p.to_lowercase()).collect();
        let is_ours = |name: &str| programs.contains(&name.to_lowercase());
        let mut keep = |item: Item, kind, what| out.push(Registration { item, target: target.clone(), kind, what });
        // DirectX names its notes after the program, followed by a long number.
        for key in list_keys(Hive::User, r"SOFTWARE\Microsoft\DirectInput") {
            let program = key.name().len().checked_sub(16).and_then(|end| key.name().get(..end));
            if program.is_some_and(is_ours) {
                keep(Item::Key(key), Kind::Trace, "Note about the program");
            }
        }
        let last = VIEWS.map(|view| (Hive::Machine, format!(r"SOFTWARE\{view}Microsoft\Direct3D\MostRecentApplication")));
        for (hive, path) in last.into_iter().chain([(Hive::User, r"SOFTWARE\Microsoft\DirectInput\MostRecentApplication".into())]) {
            let name = Key::open_at(hive, &path).ok().and_then(|k| k.text("", "Name"));
            if let Some(key) = RegPath::new(hive, &path).filter(|_| name.is_some_and(|n| is_ours(&n))) {
                keep(Item::Key(key), Kind::Trace, "Note about the program");
            }
        }
        for (hive, view) in HIVES.into_iter().flat_map(|hive| VIEWS.map(|view| (hive, view))) {
            for key in list_keys(hive, &format!(r"SOFTWARE\{view}{BROWSER_FEATURES}")) {
                let names = Key::open(&key).map(|k| k.values()).unwrap_or_default();
                names.into_iter().filter(|(name, _)| is_ours(name)).for_each(|(name, _)| keep(Item::Value(key.clone(), name), Kind::Registration, "Browser setting"));
            }
        }
        out
    }

    /// What follows from the items that are certainly the app's.
    pub(crate) fn follow(&self, known: &Known, owned: &[Item]) -> Vec<Claim> {
        let app = &known.installed;
        let places = &self.folders.places;
        let mut out = Vec::new();
        for item in owned {
            // The program folder's own entries are known already.
            if let Some(path) = item.path().filter(|p| !app.app.folders.iter().any(|f| p.is_same_or_inside(f))) {
                let leading = into_folder(&self.registrations, path).chain(into_folder(&self.late().tasks, path));
                out.extend(leading.map(|r| {
                    let trusted = app.is_machine_wide() || places.profile.iter().any(|p| r.target.is_inside(p));
                    Claim { trusted, ..Claim::new(r.item.clone(), Evidence::PointsIntoApp) }
                }));
            }
            let with = |item: Item| Claim { trusted: app.is_machine_wide(), ..Claim::new(item, Evidence::GoesWith) };
            out.extend(redirected(&self.folders, item).map(with));
            match item {
                Item::Service(name) => {
                    out.extend(entries_for_service(name).map(with));
                    out.extend(self.driver_file(item).map(|file| with(Item::File(file))));
                }
                Item::Key(key) if key.as_str().to_ascii_uppercase().starts_with(r"CONTROL PANEL\") => out.extend(kept_for_icon(key).into_iter().map(with)),
                Item::Key(key) if is_settings(key) => {
                    let trusted = key.hive() == Hive::Machine;
                    let states = |path| Claim { trusted, ..Claim::new(path, Evidence::StatedByApp) };
                    out.extend(self.stated_in_key(key).into_iter().map(as_item).filter(|i| self.not_anothers(&app.app, i)).map(states));
                }
                Item::Key(key) | Item::Value(key, _) if Places::is_part_of_extension(item) => {
                    // Windows has a long list of these itself.
                    let came = |entry: &Item| known.claims.iter().any(|c| c.item == *entry && c.evidence == Evidence::SeenArriving);
                    out.extend(content_type_of(key).map(Item::Key).filter(came).map(with));
                }
                _ => {}
            }
        }
        out
    }

    /// What a service or driver left that came with this app and is gone by now.
    pub(crate) fn of_gone_services(&self, known: &Known) -> Vec<Claim> {
        let arrived: HashSet<&Item> = known.claims.iter().filter(|c| c.evidence == Evidence::SeenArriving).map(|c| &c.item).collect();
        let is_gone = |name: &str| matches!(Key::open_at(Hive::Machine, &format!(r"{SERVICES}\{name}")), Err(Problem::Missing));
        let is_loaded = |file: &WinPath| self.registrations.iter().any(|r| r.target == *file && r.kind != Kind::Trace);
        let mut out = Vec::new();
        for claim in known.claims.iter().filter(|c| !c.shared) {
            let Item::Service(name) = &claim.item else { continue };
            let is_proven = claim.trusted && claim.evidence.strength() == Strength::Proof;
            if !(is_proven || claim.evidence == Evidence::SeenArriving) || !is_gone(name) {
                continue;
            }
            let entries = entries_for_service(name).filter(|item| is_proven || arrived.contains(item));
            // Drivers are nearly always named after their file.
            let files = self.folders.places.windows.iter().filter_map(|w| w.join(&format!(r"System32\drivers\{name}.sys")));
            let files = files.filter(|f| !is_loaded(f)).map(Item::File).filter(|item| arrived.contains(item));
            out.extend(entries.chain(files).map(|item| Claim { trusted: known.installed.is_machine_wide(), ..Claim::new(item, Evidence::GoesWith) }));
        }
        out
    }

    /// The file of a driver, unless another service uses it too.
    fn driver_file(&self, service: &Item) -> Option<WinPath> {
        let file = &self.registrations.iter().find(|r| r.item == *service && r.what == "Driver")?.target;
        let others = self.registrations.iter().filter(|r| r.target == *file && r.item != *service && r.kind != Kind::Trace).count();
        (others == 0).then(|| file.clone())
    }

    /// Data folders that the app's own key names.
    fn stated_in_key(&self, key: &RegPath) -> Vec<WinPath> {
        let Ok(open) = Key::open(key) else { return vec![] };
        let mut values = open.values();
        values.extend(open.names().iter().take(20).filter_map(|n| open.sub(n).ok()).flat_map(|k| k.values()));
        let places = &self.folders.places;
        let is_data = |p: &WinPath| places.app_data.iter().chain(&places.program_data).any(|root| p.is_inside(root));
        let path = |text: &str| full_path(&self.folders.expand(text.trim().trim_matches('"'), false)?);
        let texts = values.iter().take(300).filter(|(name, _)| !crate::corners::is_history(name)).filter_map(|(_, data)| data.text());
        texts.filter_map(path).filter(is_data).take(20).collect()
    }

    /// Folders that the app's own settings name, unless they have another app's name.
    pub(crate) fn not_anothers(&self, app: &App, item: &Item) -> bool {
        item.path().is_none_or(|p| !p.names().any(|part| self.is_named_after_another(app, part)))
    }

    /// Drops signs by name that fit another installed app as well.
    pub(crate) fn only_ours(&self, app: &App, claims: &mut Vec<Claim>) {
        let others_of_maker: Vec<&App> = self.world.others(app).filter(|o| same_name(&o.publisher, &app.publisher)).collect();
        claims.retain(|c| {
            let name = c.item.path().map(WinPath::name).or_else(|| c.item.reg().map(RegPath::name)).unwrap_or_default();
            match c.evidence {
                Evidence::NameStart => !self.is_named_after_another(app, name),
                // `Maker\App` may also be the folder of `App Pro`.
                Evidence::UnderMaker => !others_of_maker.iter().any(|o| naming::letters(&o.name).contains(&naming::letters(name))),
                _ => true,
            }
        });
    }
}

fn is_same_maker(a: &str, b: &str) -> bool {
    same_name(a, b) || same_maker(a, b)
}

/// An installed app that belongs together with another one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Related {
    pub app: String,
    /// The reason, as a sentence.
    pub why: String,
}

/// Another installed app of the same maker.
pub(crate) struct Kin {
    app: String,
    names: HashSet<String>,
}

/// The one of them that goes by the name of this item as well.
pub(crate) fn also_fits(kin: &[Kin], item: &Item) -> Option<String> {
    let (above, name) = match item {
        Item::Folder(path) => (path.parent().map(|p| p.name().to_string()), path.name()),
        Item::File(path) => (None, path.name().rsplit_once('.').map_or(path.name(), |(stem, _)| stem)),
        Item::Key(key) => (key.parent().map(|k| k.name().to_string()), key.name()),
        _ => return None,
    };
    let name = naming::letters(name);
    // `Maker\App` is the `Maker App` in the list of installed apps.
    let whole = above.map(|a| naming::letters(&a) + &name);
    kin.iter().find(|k| k.names.contains(&name) || whole.as_ref().is_some_and(|w| k.names.contains(w))).map(|k| k.app.clone())
}

/// A path that somebody named, as what it is now.
pub fn as_item(path: WinPath) -> Item {
    if Path::new(path.as_str()).is_file() { Item::File(path) } else { Item::Folder(path) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_that_two_apps_of_a_maker_have() {
        let kin = [Kin { app: "Maker Browser".into(), names: ["browser", "maintenanceservice", "makerbrowser"].map(String::from).into() }];
        let fits = |path: &str| also_fits(&kin, &Item::Key(RegPath::new(Hive::Machine, path).unwrap())).is_some();
        assert!(fits(r"SOFTWARE\Maker\MaintenanceService") && fits(r"SOFTWARE\Maker\Browser") && fits(r"SOFTWARE\Maker Browser"));
        assert!(!fits(r"SOFTWARE\Maker\Mail") && !fits(r"SOFTWARE\Maker"));
        let file = Item::File(WinPath::parse(r"C:\Users\Ana\AppData\Local\MaintenanceService.log").unwrap());
        assert_eq!(also_fits(&kin, &file).as_deref(), Some("Maker Browser"));
    }

    #[test]
    fn windows_time() {
        assert_eq!(to_millis(116_444_736_000_000_000), Some(0));
        assert_eq!(to_millis(0), None);
    }
}
