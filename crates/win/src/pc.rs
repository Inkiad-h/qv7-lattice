//! The whole picture of this PC, read once and then asked from memory.
use crate::apps::{self, Installed, Source};
use crate::chain;
use crate::claims::{self, Engine, Sources};
use crate::corners;
use crate::folders::Folders;
use crate::look::{Context, Size, look};
use crate::naming::{self, DataPlaces};
use crate::registrations::{self, HIVES, Registration, kept_under};
use crate::processes::{self, Running};
use rules::{App, Claim, Evidence, Facts, Hive, Item, Kind, ONE_SIGN, Places, Presence, Rating, RegPath, Uses, Verdict, Veto, WinPath, World, judge, same_name};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// An app together with everything known to be its own. This is what must be
/// kept from before the uninstall, because the records disappear with the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub installed: Installed,
    pub claims: Vec<Claim>,
    /// What the app and its programs call themselves. Filled by `complete`.
    #[serde(default)]
    pub names: Vec<String>,
    /// What its maker is called.
    #[serde(default)]
    pub makers: Vec<String>,
    #[serde(default)]
    pub engine: Option<Engine>,
    /// The identities its shortcuts carry, under which Windows files things.
    #[serde(default)]
    pub ids: Vec<String>,
    /// When its program folder was made, in thousandths of a second since 1970.
    #[serde(default)]
    pub since: Option<u64>,
    /// The file names of its programs. Filled by `complete`, like the next one.
    #[serde(default)]
    pub programs: Vec<String>,
    /// Data folders that its settings files name with their full path.
    #[serde(default)]
    pub stated: Vec<WinPath>,
}

impl Known {
    /// Adds identities that shortcuts into the app carried later than the rest was
    /// written down.
    pub fn add_links(&mut self, links: &[(String, WinPath)]) {
        for (id, _) in links.iter().filter(|(_, file)| self.installed.app.folders.iter().any(|f| file.is_inside(f))) {
            if !self.ids.contains(id) {
                self.ids.push(id.clone());
                self.claims.extend(kept_under(id).into_iter().map(|item| Claim::new(item, Evidence::AppId)));
            }
        }
    }

    /// Adds what only the app's program files know. This takes some time, so it
    /// is done when an app is checked, or in the background.
    pub fn complete(&mut self, folders: &Folders) {
        if self.names.is_empty() {
            self.programs = naming::programs_of(&self.installed.app);
            self.stated = corners::stated_paths(folders, &self.installed.app.folders);
            (self.names, self.makers) = naming::names_of(&self.installed.app);
            // `FileZilla Client` is how the installer calls FileZilla.
            if let Source::Desktop { key, .. } = &self.installed.source
                && rules::starts_with_name(key.name(), &rules::name_without_version(&self.installed.app.name))
            {
                self.names.push(key.name().into());
            }
            self.engine = self.installed.app.folders.iter().find_map(|f| Engine::of(f.as_str().as_ref()));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub item: Item,
    /// What this is, in plain words.
    pub what: Cow<'static, str>,
    pub kind: Kind,
    pub verdict: Verdict,
    pub size: Size,
    /// What stays when the folder goes, because the user made it.
    #[serde(default)]
    pub except: Vec<WinPath>,
}

impl Found {
    /// True when removing this also removes `item`.
    pub fn takes(&self, item: &Item) -> bool {
        self.item.covers(item) && !item.path().is_some_and(|p| self.except.iter().any(|e| p.is_same_or_inside(e)))
    }
}

/// What only a check needs, and what takes too long to read every time.
pub(crate) struct Late {
    /// Tasks that are filed under Microsoft's name.
    pub tasks: Vec<Registration>,
    /// Settings that name a file or folder.
    pub mentions: Vec<Registration>,
}

pub struct Pc {
    pub folders: Folders,
    pub apps: Vec<Known>,
    /// The apps as Windows lists them, before joining parts.
    pub listed: Vec<Installed>,
    /// False when some of the lists could not be read.
    pub complete: bool,
    /// Files and folders that Windows deletes at the next start.
    pub going_away: Vec<WinPath>,
    pub registrations: Vec<Registration>,
    pub running: Vec<Running>,
    /// The identities that shortcuts carry, with the program each one starts.
    pub links: Vec<(String, WinPath)>,
    /// All identities that the Start menu knows.
    pub(crate) numbers: OnceLock<HashSet<String>>,
    pub(crate) data: DataPlaces,
    pub timings: Vec<(&'static str, Duration)>,
    pub(crate) world: World,
    late: OnceLock<Late>,
    /// The names of the files in `Common Files`, in small letters.
    common: OnceLock<HashSet<String>>,
    pub(crate) seen: Seen,
}

/// What was read from programs already. Going through all apps asks for the same
/// ones again and again.
#[derive(Default)]
pub(crate) struct Seen {
    programs: Mutex<HashMap<String, Arc<Vec<String>>>>,
    companies: Mutex<HashMap<PathBuf, Arc<str>>>,
    names: Mutex<HashMap<WinPath, Arc<HashSet<String>>>>,
    samples: Mutex<HashMap<WinPath, Arc<Vec<PathBuf>>>>,
}

impl Seen {
    /// The programs of an app, by its id.
    pub fn programs(&self, app: &App) -> Arc<Vec<String>> {
        remember(&self.programs, &app.id, || naming::programs_of(app).into())
    }

    /// True when a file of this name lies directly in the folder.
    pub fn has_file(&self, folder: &WinPath, name: &str) -> bool {
        let read = || {
            let entries = std::fs::read_dir(folder.as_str()).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()));
            entries.filter_map(|e| Some(e.file_name().to_str()?.to_lowercase())).collect::<HashSet<_>>().into()
        };
        remember(&self.names, folder, read).contains(&name.to_lowercase())
    }

    /// Some programs in this folder and the ones directly below it.
    pub fn sample(&self, folder: &WinPath) -> Arc<Vec<PathBuf>> {
        let read = || {
            let places = std::iter::once(folder.clone()).chain(list_folders(folder).into_iter().take(20));
            places.flat_map(|p| naming::programs_in(p.as_str().as_ref()).take(5).collect::<Vec<_>>()).collect::<Vec<_>>().into()
        };
        remember(&self.samples, folder, read)
    }

    /// The company that a program names. Empty when it names none.
    pub fn company(&self, file: &Path) -> Arc<str> {
        remember(&self.companies, file, || crate::version::names(file).1.into())
    }
}

/// Reads without holding the lock, so that the others need not wait.
fn remember<K, Q, V: Clone>(kept: &Mutex<HashMap<K, V>>, key: &Q, read: impl FnOnce() -> V) -> V
where
    K: std::borrow::Borrow<Q> + Eq + std::hash::Hash,
    Q: ToOwned<Owned = K> + Eq + std::hash::Hash + ?Sized,
{
    let lock = || kept.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some(value) = lock().get(key) {
        return value.clone();
    }
    let value = read();
    lock().insert(key.to_owned(), value.clone());
    value
}

pub(crate) fn list_folders(root: &WinPath) -> Vec<WinPath> {
    let entries = std::fs::read_dir(root.as_str()).into_iter().flatten().flatten();
    entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| root.join(e.file_name().to_str()?)).collect()
}

pub(crate) fn list_files(root: &WinPath) -> Vec<WinPath> {
    let entries = std::fs::read_dir(root.as_str()).into_iter().flatten().flatten();
    entries.filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| root.join(e.file_name().to_str()?)).collect()
}

fn file_names(folder: &WinPath, depth: usize, out: &mut HashSet<String>) {
    out.extend(list_files(folder).iter().map(|f| f.name().to_lowercase()));
    if depth > 0 {
        list_folders(folder).iter().for_each(|f| file_names(f, depth - 1, out));
    }
}

pub(crate) fn list_keys(hive: Hive, path: &str) -> Vec<RegPath> {
    let names = crate::Key::open_at(hive, path).map(|k| k.names()).unwrap_or_default();
    names.iter().filter_map(|n| RegPath::new(hive, &format!(r"{path}\{n}"))).collect()
}

/// Bundles list themselves and their hidden parts as separate apps. To the user
/// that is one app, so the parts are added to the visible entry.
fn join_hidden_parts(apps: Vec<Known>) -> Vec<Known> {
    let (hidden, mut out): (Vec<Known>, Vec<Known>) = apps.into_iter().partition(|k| k.installed.hidden);
    for part in hidden {
        let p = &part.installed.app;
        let whole = out.iter_mut().find(|k| {
            let a = &k.installed.app;
            matches!(k.installed.source, Source::Desktop { .. })
                && a.version == p.version
                && a.publisher.eq_ignore_ascii_case(&p.publisher)
                && same_name(&a.name, &p.name)
        });
        match whole {
            Some(whole) => {
                whole.installed.app.folders.extend(part.installed.app.folders);
                whole.claims.extend(part.claims);
            }
            None => out.push(part),
        }
    }
    out
}

fn world_of(folders: &Folders, apps: &[Known]) -> World {
    let mut world = World::new(folders.places.clone());
    let living: Vec<&Known> = apps.iter().filter(|k| !k.installed.helper).collect();
    // These do not come back in the order of the list.
    let numbers: Vec<usize> = (0..living.len()).collect();
    let mut uses = crate::parallel(&numbers, |some| some.iter().map(|n| (*n, Uses::of(&folders.places, &living[*n].installed.app, &living[*n].claims))).collect());
    uses.sort_by_key(|(n, _)| *n);
    for (n, uses) in uses {
        world.add_with(living[n].installed.app.clone(), uses);
    }
    world
}

fn time_from_windows(ticks: u64) -> SystemTime {
    // Windows counts tenths of microseconds since 1601.
    let since_1970 = ticks.saturating_sub(116_444_736_000_000_000);
    SystemTime::UNIX_EPOCH + Duration::new(since_1970 / 10_000_000, (since_1970 % 10_000_000) as u32 * 100)
}

impl Pc {
    pub fn read() -> Pc {
        Pc::read_from(Folders::find(), &apps::UNINSTALL_KEYS)
    }

    /// Reads other lists of installed apps, for tests.
    pub fn read_from(folders: Folders, keys: &[(Hive, &str)]) -> Pc {
        let (mut installed, mut msi, mut registrations, mut running): (Vec<Installed>, _, _, _) = Default::default();
        let mut complete = false;
        let (mut data, mut ids): (DataPlaces, Vec<(String, WinPath)>) = Default::default();
        let mut timings = Vec::new();
        let start = Instant::now();
        std::thread::scope(|s| {
            fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
                let start = Instant::now();
                let out = f();
                (out, start.elapsed())
            }
            let folders = &folders;
            let a = s.spawn(|| timed(|| apps::installed_in(folders, keys)));
            let m = s.spawn(|| timed(apps::msi_records));
            let r = s.spawn(|| timed(|| registrations::read(folders)));
            let p = s.spawn(|| timed(processes::running));
            let n = s.spawn(|| timed(|| DataPlaces::read(folders)));
            let mut keep = |name, time| timings.push((name, time));
            let join = "a reading thread stopped unexpectedly";
            let (out, time) = a.join().expect(join);
            keep("installed apps", time);
            (installed, complete) = out;
            let (out, time) = m.join().expect(join);
            keep("MSI records", time);
            msi = out;
            let (out, time) = r.join().expect(join);
            keep("registrations", time);
            (registrations, ids) = out;
            let (out, time) = p.join().expect(join);
            keep("running programs", time);
            running = out;
            let (out, time) = n.join().expect(join);
            keep("data folder names", time);
            data = out;
        });
        let claiming = Instant::now();
        let listed = installed.clone();
        for app in installed.iter_mut().filter(|a: &&mut Installed| a.app.folders.is_empty()) {
            app.app.folders.extend(claims::folder_from_msi(app, &msi, &folders));
        }
        let from = Sources { folders: &folders, msi: &msi, registrations: &registrations, running: &running };
        let apps = crate::parallel(&installed, |apps| {
            let known = |i: &Installed| {
                let is_own = |file: &WinPath| i.app.folders.iter().any(|f| file.is_inside(f));
                let ids: BTreeSet<&String> = ids.iter().filter(|(_, file)| is_own(file)).map(|(id, _)| id).collect();
                let mut claims = claims::collect(i, &from);
                claims.extend(ids.iter().flat_map(|id| kept_under(id)).map(|item| Claim::new(item, Evidence::AppId)));
                Known {
                    claims,
                    installed: i.clone(),
                    names: vec![],
                    makers: vec![],
                    engine: None,
                    ids: ids.into_iter().cloned().collect(),
                    since: i.app.folders.iter().filter_map(|f| naming::made_at(f.as_str().as_ref())).min(),
                    programs: vec![],
                    stated: vec![],
                }
            };
            apps.iter().map(known).collect()
        });
        let apps = join_hidden_parts(apps);
        timings.push(("installer records", claiming.elapsed()));
        let world = world_of(&folders, &apps);
        timings.push(("everything together", start.elapsed()));
        let going_away = crate::folders::going_away();
        Pc { folders, apps, listed, complete, going_away, registrations, running, links: ids, numbers: OnceLock::new(), data, timings, world, late: OnceLock::new(), common: OnceLock::new(), seen: Seen::default() }
    }

    /// This PC as if this app were uninstalled already. For apps that cannot be
    /// uninstalled in any other way.
    pub fn without(mut self, id: &str) -> Pc {
        self.apps.retain(|k| k.installed.app.id != id);
        self.listed.retain(|i| i.app.id != id);
        self.world = world_of(&self.folders, &self.apps);
        self
    }

    pub fn is_installed(&self, id: &str) -> bool {
        self.listed.iter().any(|i| i.app.id == id)
    }

    /// Completes what is known about an app before it is saved.
    pub fn complete(&self, known: &mut Known) {
        known.complete(&self.folders);
        self.mark_shared(&known.installed, &mut known.claims);
    }

    fn mark_shared(&self, app: &Installed, claims: &mut [Claim]) {
        let common = || {
            let mut names = HashSet::new();
            self.folders.places.common_files.iter().for_each(|f| file_names(f, 3, &mut names));
            names
        };
        claims::mark_shared(app, claims, &self.registrations, &self.listed, &|name| self.common.get_or_init(common).contains(&name.to_lowercase()));
    }

    /// Reads what only a check needs, so that the first one is quick.
    pub fn warm(&self) {
        self.late();
    }

    pub(crate) fn late(&self) -> &Late {
        self.late.get_or_init(|| {
            std::thread::scope(|s| {
                let tasks = s.spawn(|| registrations::tasks(&self.folders, true));
                let mentions = corners::mentions(&self.folders);
                Late { tasks: tasks.join().expect("reading the tasks stopped unexpectedly"), mentions }
            })
        })
    }

    /// Everything of this app that is on the PC now, rated. For a removed app,
    /// `known` must come from before the uninstall.
    pub fn check(&self, known: &Known, stop: &(dyn Fn() -> bool + Sync)) -> Vec<Found> {
        let mut known = known.clone();
        let t0 = Instant::now();
        let mut marks: Vec<(String, u128)> = vec![];
        let mut mark = |what: &str| marks.push((what.to_string(), t0.elapsed().as_millis()));
        known.complete(&self.folders);
        mark("known.complete(&self.folders);");
        let (known, app) = (&known, &known.installed.app);
        let mut signs = known.claims.clone();
        let is_stale = self.lead_elsewhere(known);
        mark("let is_stale = self.lead_elsewhere(known);");
        signs.retain(|c| c.evidence != Evidence::PointsIntoApp || !is_stale.contains(&c.item));
        // Registrations can appear after the record was saved.
        signs.extend(claims::leading_in(&known.installed, &self.folders, &self.registrations));
        mark("signs.extend(claims::leading_in(&known.insta");
        signs.extend(claims::leading_in(&known.installed, &self.folders, &self.late().tasks));
        mark("signs.extend(claims::leading_in(&known.insta");
        self.mark_shared(&known.installed, &mut signs);
        mark("self.mark_shared(&known.installed, &mut sign");
        signs.extend(self.mozilla_updates(&known.ids));
        mark("signs.extend(self.mozilla_updates(&known.ids");
        signs.extend(naming::by_name(known, &self.folders, &self.data));
        mark("signs.extend(naming::by_name(known, &self.fo");
        signs.extend(naming::of_arrived(known));
        mark("signs.extend(naming::of_arrived(known));");
        signs.extend(self.mentioned(known));
        mark("signs.extend(self.mentioned(known));");
        signs.extend(self.makers_arrived(known));
        mark("signs.extend(self.makers_arrived(known));");
        signs.extend(self.by_maker(known));
        mark("signs.extend(self.by_maker(known));");
        signs.extend(self.from_shared_folder(known));
        mark("signs.extend(self.from_shared_folder(known))");
        signs.extend(self.of_gone_services(known));
        mark("signs.extend(self.of_gone_services(known));");
        let stated = known.stated.iter().cloned().map(chain::as_item).filter(|i| self.not_anothers(app, i));
        signs.extend(stated.map(|item| Claim { trusted: false, ..Claim::new(item, Evidence::StatedByApp) }));
        mark("signs.extend(stated.map(|item| Claim { trust");
        if let Source::Desktop { key, .. } = &known.installed.source {
            let numbered = corners::numbered(&self.folders.places, key.name(), &app.version).into_iter();
            signs.extend(numbered.map(|item| Claim { trusted: known.installed.is_machine_wide(), ..Claim::new(item, Evidence::AppId) }));
        }
        let notes = self.notes(known);
        mark("let notes = self.notes(known);");
        signs.extend(notes.iter().map(|n| Claim::new(n.item.clone(), Evidence::NamedAfterProgram)));
        mark("signs.extend(notes.iter().map(|n| Claim::new");
        self.only_ours(app, &mut signs);
        mark("self.only_ours(app, &mut signs);");

        let late = self.late();
        mark("let late = self.late();");
        let registered: HashMap<&Item, &Registration> =
            late.mentions.iter().chain(&notes).chain(&late.tasks).chain(&self.registrations).map(|r| (&r.item, r)).collect();
        let kin = self.kin(known);
        mark("let kin = self.kin(known);");
        // What is certain leads to more, until nothing new turns up.
        let (mut all, mut seen): (Vec<Claim>, HashSet<Claim>) = Default::default();
        let mut found: BTreeMap<Item, Found> = BTreeMap::new();
        for round in 0..6 {
            chain::with_age(known, &mut signs);
            let mut new: Vec<Claim> = signs.drain(..).filter(|c| seen.insert(c.clone())).collect();
            all.extend(new.iter().cloned());
            let named = new.iter().filter(|c| c.evidence != Evidence::SeenArriving);
            let ends: BTreeSet<Item> = named.flat_map(|c| extension_of(&c.item)).collect();
            let ends: Vec<Claim> = ends.into_iter().map(|item| Claim::new(item, Evidence::PointsIntoApp)).filter(|c| seen.insert(c.clone())).collect();
            all.extend(ends.iter().cloned());
            new.extend(ends);
            // A new sign may also change what we think of something inside.
            let again = all.iter().filter(|c| round == 0 || new.iter().any(|n| n.item.covers(&c.item)));
            let items: BTreeSet<Item> = again.map(|c| c.item.clone()).collect();
            let items: Vec<Item> = items.into_iter().collect();
            if items.is_empty() || (round > 0 && stop()) {
                break;
            }
            let seen_now = self.look_at(known, &items, &all, &kin, &registered, stop);
            mark("look");
            let owned: Vec<Item> = seen_now.iter().filter(|f| f.verdict.owned).map(|f| f.item.clone()).collect();
            found.extend(seen_now.into_iter().map(|f| (f.item.clone(), f)));
            signs = self.follow(known, &owned);
            mark("follow");
        }
        let mut found: Vec<Found> = found.into_values().collect();
        take_whole(&mut found, &all);
        mark("take_whole(&mut found, &all);");
        let out = self.tidy(found);
        mark("tidy");
        let mut last = 0;
        let steps: Vec<String> = marks.iter().filter_map(|(w, at)| { let took = at - last; last = *at; (took > 14).then(|| format!("{took} {w}")) }).collect();
        println!("CHECK {} {last}: {}", app.name, steps.join(" | "));
        out
    }

    /// What led into the app when that was written down, but leads to another
    /// program now, for example because the uninstaller put that one back.
    fn lead_elsewhere(&self, known: &Known) -> HashSet<Item> {
        let led: HashSet<&Item> = known.claims.iter().filter(|c| c.evidence == Evidence::PointsIntoApp).map(|c| &c.item).collect();
        let mut leads_in: HashMap<&Item, bool> = HashMap::new();
        // A file that is gone is nobody else's program.
        let is_there = |r: &&Registration| crate::look::file_presence(&r.target).0 != Presence::Missing;
        for r in self.registrations.iter().chain(&self.late().tasks).filter(|r| led.contains(&r.item)).filter(is_there) {
            *leads_in.entry(&r.item).or_default() |= known.installed.app.folders.iter().any(|f| r.target.is_same_or_inside(f));
        }
        leads_in.into_iter().filter(|(_, leads_in)| !leads_in).map(|(item, _)| item.clone()).collect()
    }

    /// Rates these items with all the signs there are.
    fn look_at(
        &self, known: &Known, items: &[Item], all: &[Claim], kin: &[chain::Kin], registered: &HashMap<&Item, &Registration>,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Vec<Found> {
        let app = &known.installed.app;
        let running: Vec<WinPath> = self.running.iter().map(|r| r.file.clone()).collect();
        let installed = time_from_windows(known.installed.changed);
        let (types, own_ends) = (own_types(all), own_ends(all));
        // They go together with the app.
        let packages: Vec<&str> = registered.keys().filter(|i| all.iter().any(|c| c.item == ***i && c.evidence == Evidence::PointsIntoApp))
            .filter_map(|i| if let Item::Package(name) = i { Some(name.as_str()) } else { None }).collect();
        let own_keys: HashSet<&str> = all.iter().filter(|c| c.evidence == Evidence::PointsIntoApp).filter_map(|c| if let Item::Key(k) = &c.item { Some(k.key()) } else { None }).collect();
        let with = |fits: fn(&Claim) -> bool| all.iter().filter(|c| fits(c)).map(|c| &c.item).collect::<HashSet<&Item>>();
        let arrived = with(|c| c.evidence == Evidence::SeenArriving);
        let context = |item: &Item| Context {
            places: &self.folders.places,
            running: &running,
            program_folder: item.path().filter(|p| app.folders.contains(p)).map(|_| installed),
            own_ends: &own_ends,
            app_name: &app.name,
            publisher: &app.publisher,
            arrived: arrived.contains(item),
            stop,
        };
        let check = |item: &Item| {
            let registered = registered.get(item);
            let came = arrived.contains(item);
            // Some uninstallers put a file type back that this PC never had.
            let is_own = |name: &str| name.is_empty() || types.contains(&name.to_lowercase()) || (came && !is_file_type(name));
            let only_own_types = Places::is_part_of_extension(item) && holds_only(item, &is_own, &app.folders, &own_keys, came);
            let is_link = item.path().is_some() && registered.is_some_and(|r| r.what == corners::LINK);
            // Places that must stay are refused before looking inside them.
            let present = Facts { presence: Presence::Present, only_own_types, is_link, ..Default::default() };
            let early = judge(app, item, all, &present, &self.world);
            let refused = early.rating == Rating::Keep;
            let is_history = || matches!(item, Item::Value(key, _) if registrations::is_history_list(key));
            let kind = registered.map(|r| r.kind).or_else(|| is_history().then_some(Kind::Trace));
            let (mut facts, size) = if refused { (cheap(item, &context(item)), Size::default()) } else { look(item, kind, &context(item)) };
            facts.only_own_types = only_own_types;
            facts.leads_nowhere = is_dead_choice(item)
                || (arrived.contains(item) && starts_nothing(item))
                || (arrived.contains(item) && (corners::is_of_gone_package(item, &packages) || self.is_of_a_gone_shortcut(item)))
                || registered.is_some_and(|r| self.is_empty_service(r))
                || registered.is_some_and(|r| r.kind == Kind::Trace && crate::look::file_presence(&r.target).0 == Presence::Missing);
            facts.also_fits = chain::also_fits(kin, item);
            // Tasks, packages and PATH entries are present only if Windows listed them just now.
            if matches!(item, Item::Task(_) | Item::PathPart(..) | Item::Package(_)) && registered.is_none() {
                facts.presence = Presence::Missing;
            }
            if facts.presence == Presence::Missing || item.path().is_some_and(|p| self.going_away.contains(p)) {
                return None;
            }
            if let (Item::Folder(folder), false) = (item, refused) {
                facts.holds_others = holds_others(folder, app, all);
            }
            // What starts a program that is running now is still in use as well.
            let started = registered.filter(|r| r.kind == Kind::Registration).and_then(|r| running.iter().find(|p| **p == r.target));
            facts.running = facts.running.or(started.map(|p| p.name().to_string()));
            let verdict = judge(app, item, all, &facts, &self.world);
            let what = registered.map_or(describe(item, facts.kind), |r| r.what);
            let except = if verdict.rating <= Rating::CheckFirst { std::mem::take(&mut facts.keeps) } else { vec![] };
            Some(Found { item: item.clone(), what: what.into(), kind: facts.kind, verdict, size, except })
        };
        crate::parallel(items, |items| items.iter().filter_map(check).collect())
    }

    /// Leaves out what goes with something else, and sorts the rest.
    fn tidy(&self, mut found: Vec<Found>) -> Vec<Found> {
        // A folder can only go as a whole when everything in it may go.
        let staying: Vec<(Item, String)> = found.iter().filter(|f| must_stay(&f.verdict)).map(|f| (f.item.clone(), f.item.to_string())).collect();
        for f in found.iter_mut().filter(|f| f.verdict.rating == Rating::Safe) {
            if let Some((_, name)) = staying.iter().find(|(item, _)| f.item.covers(item)) {
                f.verdict.rating = Rating::CheckFirst;
                f.verdict.ticked = false;
                f.verdict.reasons.push(format!("Something inside must stay: {name}."));
            }
        }
        // What goes with its folder or key needs no line of its own, unless it
        // may go more easily than the rest.
        let whole: Vec<(Item, Rating)> = found.iter().filter(|f| f.verdict.rating != Rating::Keep).map(|f| (f.item.clone(), f.verdict.rating)).collect();
        found.retain(|f| must_stay(&f.verdict) || !whole.iter().any(|(w, rating)| *w != f.item && *rating <= f.verdict.rating && w.covers(&f.item)));
        found.sort_by(|a, b| a.verdict.rating.cmp(&b.verdict.rating).then(b.size.bytes.cmp(&a.size.bytes)).then_with(|| a.item.cmp(&b.item)));
        found
    }
}

impl Pc {
    /// True for a service or driver whose file is gone. Windows sets up some of its
    /// own only later, so a file of Windows says nothing, except for drivers.
    fn is_empty_service(&self, r: &Registration) -> bool {
        let is_windows = self.folders.places.windows.iter().any(|w| r.target.is_inside(w)) && !r.target.key().ends_with(".SYS");
        matches!(r.item, Item::Service(_)) && !is_windows && crate::look::file_presence(&r.target).0 == Presence::Missing
    }

    /// Firefox and Thunderbird keep updates in folders for everybody, named after
    /// the number that is also their identity.
    fn mozilla_updates(&self, ids: &[String]) -> Vec<Claim> {
        let is_number = |id: &&String| id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit());
        let ids: Vec<&String> = ids.iter().filter(is_number).collect();
        if ids.is_empty() {
            return vec![];
        }
        let mut out = Vec::new();
        for root in self.data.folders.iter().filter(|f| f.name().starts_with("Mozilla-")) {
            for below in std::iter::once(root.clone()).chain(list_folders(root)) {
                for entry in std::fs::read_dir(below.as_str()).into_iter().flatten().flatten() {
                    let Some(path) = entry.file_name().to_str().and_then(|n| below.join(n)) else { continue };
                    if ids.iter().any(|id| path.name().contains(id.as_str())) {
                        let item = if entry.path().is_dir() { Item::Folder(path) } else { Item::File(path) };
                        out.push(Claim::new(item, Evidence::AppId));
                    }
                }
            }
        }
        out
    }
}

/// The parts of a key below `Classes`, in small letters.
fn below_classes(key: &RegPath) -> Option<String> {
    key.as_str().to_lowercase().strip_prefix(r"software\classes\").map(str::to_string)
}

/// The app's own file types, by name.
fn own_types(claims: &[Claim]) -> BTreeSet<String> {
    let proven = claims.iter().filter(|c| c.evidence.strength() == rules::Strength::Proof && !c.shared);
    let of = |item: &Item| match item {
        Item::Key(key) => below_classes(key).filter(|n| !n.contains('\\') && !n.starts_with('.') && !Places::is_shared_class(n)),
        Item::Value(key, name) => key.as_str().to_lowercase().ends_with(r"\openwithprogids").then(|| name.to_lowercase()),
        _ => None,
    };
    proven.filter_map(|c| of(&c.item)).filter(|n| !n.is_empty()).collect()
}

/// The extensions that belong to nobody else, so that such files are documents of
/// this app. In small letters, without the dot.
fn own_ends(claims: &[Claim]) -> BTreeSet<String> {
    let proven = claims.iter().filter(|c| c.evidence.strength() == rules::Strength::Proof && !c.shared);
    let of = |item: &Item| match item {
        Item::Value(key, name) if name.is_empty() => below_classes(key)?.strip_prefix('.').map(str::to_string),
        _ => None,
    };
    // Programs write these by themselves.
    const PROGRAMS_OWN: [&str; 8] = ["cfg", "conf", "db", "ini", "json", "log", "tmp", "xml"];
    proven.filter_map(|c| of(&c.item)).filter(|end| !end.contains('\\') && !PROGRAMS_OWN.contains(&end.as_str())).collect()
}

/// The extension's whole key and its list, for an entry that names a file type in it.
fn extension_of(item: &Item) -> Vec<Item> {
    let Item::Value(key, _) = item else { return vec![] };
    let name = below_classes(key).and_then(|k| k.split('\\').next().map(str::to_string)).unwrap_or_default();
    let keys = ["", r"\OpenWithProgids"].map(|below| RegPath::new(key.hive(), &format!(r"SOFTWARE\Classes\{name}{below}")).map(Item::Key));
    keys.into_iter().flatten().filter(Places::is_part_of_extension).collect()
}

/// False only when Windows certainly knows no file or link type by this name.
fn is_file_type(name: &str) -> bool {
    HIVES.iter().any(|hive| !matches!(crate::Key::open_at(*hive, &format!(r"SOFTWARE\Classes\{name}")), Err(crate::Problem::Missing)))
}

/// True when this chooses a program for a kind of link, but there is no such
/// program any more.
fn is_dead_choice(item: &Item) -> bool {
    let Item::Key(path) = item else { return false };
    if !path.parent().is_some_and(|p| p.name().eq_ignore_ascii_case("UrlAssociations")) {
        return false;
    }
    // Newer versions of Windows keep `UserChoiceLatest` as well.
    let is_all = |k: &crate::Key| matches!(k.names_checked(), (names, true) if names.iter().all(|n| n.starts_with("UserChoice")));
    let choice = crate::Key::open(path).ok().filter(|k| k.values().is_empty() && is_all(k));
    choice.and_then(|k| k.text("UserChoice", "ProgId")).is_some_and(|name| !is_file_type(&name))
}

/// True for the name of a file or link type under which no program, icon or
/// anything else is left, only what the type is called.
fn starts_nothing(item: &Item) -> bool {
    const LABELS: [&str; 6] = ["", "BrowserFlags", "Content Type", "EditFlags", "FriendlyTypeName", "URL Protocol"];
    let Item::Key(path) = item else { return false };
    let is_type = below_classes(path).is_some_and(|name| !name.contains('\\') && !name.starts_with('.') && !Places::is_shared_class(&name));
    is_type && crate::Key::open(path).is_ok_and(|key| {
        key.names_checked() == (vec![], true) && matches!(key.values_checked(), (values, true) if values.iter().all(|(name, _)| LABELS.iter().any(|l| name.eq_ignore_ascii_case(l))))
    })
}

/// True when nothing in this extension's key is for anybody else. Anything we
/// do not know, such as a kind of content that Windows noted, means no. Unless
/// the key `came` with the app, because then such notes did too.
fn holds_only(item: &Item, is_own: &dyn Fn(&str) -> bool, own: &[WinPath], own_keys: &HashSet<&str>, came: bool) -> bool {
    let path = match item {
        Item::Key(path) => path,
        // Some uninstallers write an empty text instead of deleting their entry.
        Item::Value(path, name) => return crate::Key::open(path).ok().and_then(|k| k.get("", name)).is_some_and(|d| d.text().is_some_and(is_own)),
        _ => return false,
    };
    let Ok(key) = crate::Key::open(path) else { return false };
    if path.name().eq_ignore_ascii_case("OpenWithProgids") {
        return key.names().is_empty() && key.values().iter().all(|(name, _)| is_own(name));
    }
    let is_note = |name: &str| came && ["Content Type", "PerceivedType", "Treatment"].iter().any(|n| name.eq_ignore_ascii_case(n));
    let default_is_own = key.values().iter().all(|(name, data)| is_note(name) || (name.is_empty() && data.text().is_some_and(is_own)));
    let (below, true) = key.names_checked() else { return false };
    default_is_own && below.iter().all(|name| {
        let Ok(sub) = key.sub(name) else { return false };
        let values = sub.values();
        if came && ["DefaultIcon", "shell"].iter().any(|n| name.eq_ignore_ascii_case(n)) {
            return leads_only_into(&sub, name, own, 3);
        }
        // Previews and pictures of such files, made by a component of this app.
        if came && name.eq_ignore_ascii_case("ShellEx") {
            let is_ours = |id: &String| path.join(&format!(r"{name}\{id}")).is_some_and(|k| own_keys.contains(k.key()));
            return values.is_empty() && matches!(sub.names_checked(), (ids, true) if ids.iter().all(is_ours));
        }
        let is_list = name.eq_ignore_ascii_case("OpenWithProgids") && values.iter().all(|(name, _)| is_own(name));
        // The template behind "New" in the right-click menu belongs to the file type.
        let is_ours = |text: &str| crate::full_path(text).is_none_or(|p| own.iter().any(|f| p.is_inside(f)));
        let is_template = name.eq_ignore_ascii_case("ShellNew") && !key.values().is_empty() && values.iter().all(|(_, data)| data.text().is_none_or(is_ours));
        sub.names().is_empty() && (values.is_empty() || is_list || is_template)
    })
}

/// True when every icon and command in here is a file of this app.
fn leads_only_into(key: &crate::Key, name: &str, own: &[WinPath], depth: usize) -> bool {
    let is_ours = |text: &str| own.iter().any(|f| text.to_lowercase().contains(&format!(r"{}\", f.as_str().to_lowercase())));
    let is_file = ["DefaultIcon", "command"].iter().any(|n| name.eq_ignore_ascii_case(n));
    let (below, true) = key.names_checked() else { return false };
    (!is_file || key.text("", "").is_some_and(|t| is_ours(&t)))
        && below.iter().all(|n| depth > 0 && key.sub(n).is_ok_and(|k| leads_only_into(&k, n, own, depth - 1)))
}

/// What is directly in this folder or key, or nothing if that is not certain.
fn entries_of(item: &Item) -> Option<Vec<Item>> {
    match item {
        Item::Folder(folder) => {
            let entry = |e: std::io::Result<std::fs::DirEntry>| {
                let e = e.ok()?;
                let path = folder.join(e.file_name().to_str()?)?;
                Some(if e.file_type().ok()?.is_file() { Item::File(path) } else { Item::Folder(path) })
            };
            std::fs::read_dir(folder.as_str()).ok()?.map(entry).collect()
        }
        Item::Key(path) => {
            let key = crate::Key::open(path).ok()?;
            let (names, true) = key.names_checked() else { return None };
            let below = names.iter().map(|n| path.join(n).map(Item::Key));
            below.chain(key.values().into_iter().map(|(name, _)| Some(Item::Value(path.clone(), name)))).collect()
        }
        _ => None,
    }
}

/// The maker's folder around the app's own one came with the app too. When all
/// that is in it goes, it would stay behind empty, so it goes as a whole.
fn take_whole(found: &mut [Found], claims: &[Claim]) {
    let arrived: HashSet<&Item> = claims.iter().filter(|c| c.evidence == Evidence::SeenArriving).map(|c| &c.item).collect();
    let has_one_sign = |f: &Found| f.verdict.veto.is_none() && f.verdict.reasons.last().is_some_and(|r| r == ONE_SIGN);
    let mut waiting: Vec<usize> = (0..found.len()).filter(|i| arrived.contains(&found[*i].item) && has_one_sign(&found[*i])).collect();
    // The innermost ones first, because they decide about the ones around them.
    waiting.sort_by_key(|i| std::cmp::Reverse(found[*i].item.to_string().matches('\\').count()));
    for i in waiting {
        let Some(inside) = entries_of(&found[i].item).filter(|inside| !inside.is_empty()) else { continue };
        let goes: Vec<&Found> = found.iter().filter(|f| f.verdict.ticked && f.except.is_empty() && inside.contains(&f.item)).collect();
        if goes.len() < inside.len() {
            continue;
        }
        let holds_settings = goes.iter().any(|f| f.kind == Kind::Settings);
        let whole = &mut found[i];
        // Whoever keeps the settings must keep what they are in.
        whole.kind = if holds_settings { Kind::Settings } else { whole.kind };
        (whole.verdict.rating, whole.verdict.ticked) = (Rating::Safe, true);
        whole.verdict.reasons.pop();
        whole.verdict.reasons.push(rules::ALL_INSIDE_GOES.into());
    }
}

/// Other owners, as opposed to things that are only in the way right now.
fn must_stay(verdict: &Verdict) -> bool {
    matches!(&verdict.veto, Some(Veto::SharedByInstaller | Veto::UsedBy(_) | Veto::OtherVersion(_) | Veto::OtherProgramInside(_)))
}

/// Finds something directly inside the folder that no record or sign gives to this app.
fn holds_others(folder: &WinPath, app: &App, claims: &[Claim]) -> Option<String> {
    let entries = std::fs::read_dir(folder.as_str()).into_iter().flatten().flatten();
    entries.filter_map(|e| folder.join(e.file_name().to_str()?)).find_map(|path| {
        let is_ours = app.folders.iter().any(|f| f.is_same_or_inside(&path))
            || claims.iter().any(|c| c.item.path().is_some_and(|p| p != folder && p.is_same_or_inside(&path)));
        (!is_ours).then(|| path.name().to_string())
    })
}

/// Checks only whether the item is there, without looking inside.
fn cheap(item: &Item, context: &Context) -> Facts {
    match item.path() {
        Some(path) => Facts { presence: crate::look::file_presence(path).0, ..Default::default() },
        None => look(item, None, context).0,
    }
}

fn describe(item: &Item, kind: Kind) -> &'static str {
    match (item, kind) {
        (Item::Folder(_), Kind::Program) => "Program folder",
        (Item::Folder(_), Kind::Cache) => "Cache",
        (Item::Folder(_), Kind::Log) => "Logs",
        (Item::Folder(_), _) => "Data folder",
        (Item::File(_), _) => "File",
        (Item::Key(_), _) => "Registry key",
        (Item::Value(..), _) => "Registry value",
        (Item::Service(_), _) => "Service",
        (Item::Task(_), _) => "Scheduled task",
        (Item::PathPart(..), _) => "PATH entry",
        (Item::Package(_), _) => "Helper package",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_makers_folder_goes_with_all_that_is_in_it() {
        let base = std::env::temp_dir().join(format!("pc-{}", std::process::id()));
        std::fs::create_dir_all(base.join(r"Maker\App")).unwrap();
        let at = |below: &str| Item::Folder(WinPath::parse(base.join(below).to_str().unwrap()).unwrap());
        let found = |item: Item, ticked: bool| {
            let rating = if ticked { Rating::Safe } else { Rating::CheckFirst };
            let verdict = Verdict { rating, ticked, reasons: vec![ONE_SIGN.into()], veto: None, owned: ticked };
            Found { item, what: "".into(), kind: Kind::Settings, verdict, size: Size::default(), except: vec![] }
        };
        let is_ticked = |inner: bool, why: Evidence| {
            let mut all = vec![found(at("Maker"), false), found(at(r"Maker\App"), inner)];
            take_whole(&mut all, &[Claim::new(at("Maker"), why)]);
            all[0].verdict.ticked
        };
        assert!(is_ticked(true, Evidence::SeenArriving) && !is_ticked(false, Evidence::SeenArriving));
        assert!(!is_ticked(true, Evidence::CameWithApp), "nobody saw it come");
        std::fs::write(base.join(r"Maker\notes.txt"), "x").unwrap();
        assert!(!is_ticked(true, Evidence::SeenArriving), "it holds something else");
        std::fs::remove_dir_all(base).unwrap();
    }
}
