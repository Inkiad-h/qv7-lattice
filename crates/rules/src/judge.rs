use crate::{App, Claim, Evidence, Item, Places, Strength, WinPath, exactly_named, is_general, is_makers_name, is_of_an_installer, same_name};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Whether the item is really there. "Could not read it" is not "missing".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    Present,
    Missing,
    #[default]
    Unreadable,
}

/// What the item is worth to the user. Who owns it is a separate question.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Program,
    /// Services, startup entries, file types and other links to the app.
    Registration,
    Cache,
    Log,
    /// Traces Windows keeps, such as "last started at".
    Trace,
    /// Settings and sign-ins.
    Settings,
    /// Documents, projects, game saves and other things the user made.
    UserWork,
    #[default]
    Unknown,
}

/// What was found when looking at the item itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    pub presence: Presence,
    pub kind: Kind,
    /// The item is a link to another place.
    pub is_link: bool,
    /// A file inside that looks like the user's own work.
    pub user_file: Option<String>,
    /// Another program inside that this app did not bring.
    pub other_program: Option<String>,
    /// The user's own files and folders in the app's program folder. They stay
    /// when the rest of it goes.
    pub keeps: Vec<WinPath>,
    /// A program inside, or the one it starts, that is running now.
    pub running: Option<String>,
    /// Something directly inside that nothing says is this app's.
    pub holds_others: Option<String>,
    /// There is nothing in this folder or key. For a file or link type, keys
    /// without any value in them count as nothing too.
    pub is_empty: bool,
    /// Everything in this file extension's key names this app's file types.
    pub only_own_types: bool,
    /// What it is about, such as a file or a service, is gone.
    pub leads_nowhere: bool,
    /// Nobody has changed it, or anything in it, for more than a day.
    pub rests: bool,
    /// Another installed app of the same maker that goes by this name too, or
    /// that has a program with this name.
    pub also_fits: Option<String>,
}

/// The last reason of what could be the app's, but has nothing else to show for it.
pub const ONE_SIGN: &str = "There is only one sign, so please check it.";

/// One reason that stops a removal, whatever the evidence says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Veto {
    SharedPlace,
    PartOfWindows,
    OtherUser,
    UserFolder,
    Unreadable,
    Gone,
    Link,
    SharedByInstaller,
    UsedBy(String),
    OtherVersion(String),
    OtherProgramInside(String),
    Running(String),
}

impl Veto {
    pub fn sentence(&self) -> String {
        match self {
            Veto::SharedPlace => "Many apps use this place.".into(),
            Veto::PartOfWindows => "This is part of Windows.".into(),
            Veto::OtherUser => "This belongs to another person's account.".into(),
            Veto::UserFolder => "It is inside one of your own folders.".into(),
            Veto::Unreadable => "It could not be read, so we cannot be sure.".into(),
            Veto::Gone => "It is already gone.".into(),
            Veto::Link => "It is a link to another place.".into(),
            Veto::SharedByInstaller => "Another app shares it, or it was there before this app.".into(),
            Veto::UsedBy(app) => format!("{app} also uses it."),
            Veto::OtherVersion(app) => format!("{app} is still installed and may use it."),
            Veto::OtherProgramInside(name) => format!("It also holds another program: {name}."),
            Veto::Running(name) => format!("{name} is still running. Close it first."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rating {
    /// Proven to be this app's, and nobody else uses it.
    Safe,
    /// Probably this app's, but the user should look.
    CheckFirst,
    /// The user's own files. Never ticked.
    YourFiles,
    /// We do not know whose it is.
    Unknown,
    /// Must stay. Never offered.
    Keep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub rating: Rating,
    pub ticked: bool,
    pub reasons: Vec<String>,
    pub veto: Option<Veto>,
    /// It is certain enough that this is the app's. What only leads here is too.
    #[serde(default)]
    pub owned: bool,
}

/// Everything that is still installed, and what it uses.
#[derive(Debug, Default)]
pub struct World {
    places: Places,
    living: Vec<App>,
    /// Who uses which folder or file, sorted by path.
    paths: BTreeMap<String, Vec<usize>>,
    /// Who uses which registry key, service or task, sorted by name.
    others: BTreeMap<String, Vec<usize>>,
    /// The same for entries of file extensions of which there is only a record.
    noted: BTreeMap<String, Vec<usize>>,
}

/// What one app is known to use, by the names under which `World` keeps it.
#[derive(Debug, Default)]
pub struct Uses {
    paths: Vec<String>,
    others: Vec<String>,
    noted: Vec<String>,
}

impl Uses {
    pub fn of(places: &Places, app: &App, claims: &[Claim]) -> Uses {
        let mut out = Uses::default();
        // Some installers list a place such as Program Files as "theirs". Counting
        // that would make them a user of everything inside it.
        let is_shared = |item: &Item| matches!(places.check(item), Some(Veto::SharedPlace));
        out.paths.extend(app.folders.iter().filter(|f| !is_shared(&Item::Folder((*f).clone()))).map(|f| f.key().to_string()));
        // The key of a file extension may have come with one app, but others put
        // their entries into it later.
        let is_for_all = |c: &Claim| is_shared(&c.item) || (c.evidence == Evidence::SeenArriving && places.check(&c.item).is_some());
        // A similar name is no reason to say an app uses something. That case is
        // handled by name in `judge`, where it can only make us more careful.
        for claim in claims.iter().filter(|c| c.evidence.strength() > Strength::Weak && !is_for_all(c)) {
            // An installer's record says what it wrote once. The registry says what is there.
            let is_record = matches!(claim.evidence, Evidence::MsiRecord | Evidence::InnoRecord | Evidence::NsisRecord);
            let list = match claim.item.path() {
                Some(_) => &mut out.paths,
                None if is_record && Places::is_in_extension(&claim.item) => &mut out.noted,
                None => &mut out.others,
            };
            list.push(other_key(&claim.item));
        }
        out
    }
}

fn other_key(item: &Item) -> String {
    match item {
        Item::Service(name) => format!("service {}", name.to_lowercase()),
        Item::Task(name) => format!("task {}", name.to_lowercase()),
        Item::Package(name) => format!("package {}", name.to_lowercase()),
        Item::Key(k) => k.key().into(),
        // A value sits below its key. The bar keeps it apart from a subkey.
        Item::Value(k, name) => format!(r"{}\|{}", k.key(), name.to_lowercase()),
        Item::PathPart(k, p) => format!(r"{}\|path|{}", k.key(), p.key()),
        Item::Folder(p) | Item::File(p) => p.key().into(),
    }
}

/// Everybody listed at `key`, inside it or around it.
fn near<'a>(map: &'a BTreeMap<String, Vec<usize>>, key: &'a str) -> impl Iterator<Item = usize> + 'a {
    let inside = map.range(format!("{key}\\")..format!("{key}]"));
    let around = std::iter::successors(Some(key), |k| k.rfind('\\').map(|at| &k[..at])).filter_map(|k| map.get(k));
    inside.map(|(_, who)| who).chain(around).flatten().copied()
}

impl World {
    pub fn new(places: Places) -> World {
        World { places, ..Default::default() }
    }

    pub fn places(&self) -> &Places {
        &self.places
    }

    /// All installed apps but this one.
    pub fn others<'a>(&'a self, app: &'a App) -> impl Iterator<Item = &'a App> {
        self.living.iter().filter(move |other| !Self::is_same_app(app, other))
    }

    /// Adds an installed app and what it is known to use.
    pub fn add(&mut self, app: App, claims: &[Claim]) {
        let uses = Uses::of(&self.places, &app, claims);
        self.add_with(app, uses);
    }

    /// The same, when the slow part was done before.
    pub fn add_with(&mut self, app: App, uses: Uses) {
        let who = self.living.len();
        for (map, list) in [(&mut self.paths, uses.paths), (&mut self.others, uses.others), (&mut self.noted, uses.noted)] {
            for key in list {
                let list = map.entry(key).or_default();
                if list.last() != Some(&who) {
                    list.push(who);
                }
            }
        }
        self.living.push(app);
    }

    /// Some apps are listed twice, for example by their installer and by the Store.
    fn is_same_app(a: &App, b: &App) -> bool {
        let overlap = |x: &WinPath| b.folders.iter().any(|y| x.is_same_or_inside(y) || y.is_inside(x));
        a.id == b.id || (same_name(&a.name, &b.name) && a.version == b.version && a.folders.iter().any(overlap))
    }

    /// `only_ours` says that all that is in this file extension now is the app's.
    fn other_user_of(&self, app: &App, item: &Item, only_ours: bool) -> Option<&App> {
        let key = other_key(item);
        let map = if item.path().is_some() { &self.paths } else { &self.others };
        let noted = (!only_ours).then(|| near(&self.noted, &key)).into_iter().flatten();
        near(map, &key).chain(noted).map(|who| &self.living[who]).find(|other| !Self::is_same_app(app, other))
    }

    /// True when this installed app is known to use exactly this.
    pub fn uses(&self, app: &App, item: &Item) -> bool {
        let maps = if item.path().is_some() { vec![&self.paths] } else { vec![&self.others, &self.noted] };
        maps.iter().filter_map(|map| map.get(&other_key(item))).flatten().any(|w| self.living[*w].id == app.id)
    }

    fn other_version_of(&self, app: &App) -> Option<&App> {
        self.living.iter().find(|other| same_name(&other.name, &app.name) && !Self::is_same_app(app, other))
    }

    /// Another installed app has this folder's name, as its own or its publisher's.
    /// The app's own program folder may look like another version's name.
    fn named_after(&self, app: &App, folder: &WinPath, is_own: bool) -> Option<&App> {
        let name = folder.name();
        self.living.iter().filter(|other| !Self::is_same_app(app, other)).find(|other| {
            (!is_own && same_name(&other.name, name))
                || (self.places.is_first_level(folder) && same_name(&other.publisher, name))
        })
    }
}

/// True when the item can only ever matter to this one installation.
fn is_tied_to_this_copy(app: &App, claim: &Claim) -> bool {
    matches!(claim.evidence, Evidence::PointsIntoApp | Evidence::GoesWith | Evidence::AppId | Evidence::UninstallEntry | Evidence::ProgramFolder)
        || claim.item.path().is_some_and(|p| app.folders.iter().any(|f| p.is_same_or_inside(f)))
}

/// Decides what may happen to `item`. `claims` are the reasons to think it
/// belongs to `app`, and `world` holds everything else that is installed.
pub fn judge(app: &App, item: &Item, claims: &[Claim], facts: &Facts, world: &World) -> Verdict {
    let mut verdict = rate(app, item, claims, facts, world);
    verdict.owned = verdict.rating == Rating::Safe;
    // Whatever still runs may still be needed. It is shown, so that the user can
    // close it, but it is never ticked.
    if let Some(name) = &facts.running
        && verdict.rating <= Rating::CheckFirst
    {
        let veto = Veto::Running(name.clone());
        verdict.reasons.push(veto.sentence());
        verdict = Verdict { rating: Rating::CheckFirst, ticked: false, veto: Some(veto), ..verdict };
    }
    verdict
}

fn rate(app: &App, item: &Item, claims: &[Claim], facts: &Facts, world: &World) -> Verdict {
    let claims: Vec<&Claim> = claims.iter().filter(|c| c.item.covers(item)).collect();
    let keep = |veto: Veto| Verdict { rating: Rating::Keep, ticked: false, reasons: vec![veto.sentence()], veto: Some(veto), owned: false };

    let arrived = claims.iter().any(|c| c.item == *item && c.evidence == Evidence::SeenArriving);
    // Nobody may look into it, but we saw it come.
    let is_locked = facts.presence == Presence::Unreadable && arrived && matches!(item, Item::Key(_));
    match facts.presence {
        Presence::Missing => return keep(Veto::Gone),
        Presence::Unreadable if !is_locked => return keep(Veto::Unreadable),
        Presence::Unreadable => {}
        Presence::Present => {}
    }
    // A link into the app's folder can go. That does not touch what it leads to.
    if facts.is_link && !claims.iter().any(|c| c.item == *item && c.evidence == Evidence::PointsIntoApp) {
        return keep(Veto::Link);
    }
    let leads_to_app = claims.iter().any(|c| {
        c.item == *item && matches!(c.evidence, Evidence::PointsIntoApp | Evidence::GoesWith | Evidence::AppId | Evidence::MentionsApp)
    });
    let in_user_folder = match world.places.check(item) {
        Some(Veto::UserFolder) => true,
        // `.foo` may go when nobody else is in it, but never `.txt`.
        Some(Veto::PartOfWindows) if facts.only_own_types && Places::is_part_of_extension(item) => false,
        Some(Veto::PartOfWindows) if (leads_to_app || arrived) && world.places.can_be_lent(item) => false,
        // `mailto` is everybody's, but not when it came with this app and is empty.
        Some(Veto::PartOfWindows) if arrived && facts.is_empty && Places::is_entry(item) => false,
        Some(veto) => return keep(veto),
        None => false,
    };
    if claims.iter().any(|c| c.shared) {
        return keep(Veto::SharedByInstaller);
    }
    if let Some(other) = world.other_user_of(app, item, facts.only_own_types && Places::is_part_of_extension(item)) {
        return keep(Veto::UsedBy(other.name.clone()));
    }
    let is_own = claims.iter().any(|c| is_tied_to_this_copy(app, c));
    // "Foo Beta" next to an installed "Foo": a folder with exactly the name of
    // the one that goes may be shown, but its name keeps it from being ticked.
    let only_ours = |other: &App| {
        claims.iter().any(|c| c.evidence == Evidence::SameName) && item.path().is_some_and(|p| !exactly_named(p.name(), &other.name))
    };
    if let Some(other) = world.other_version_of(app)
        && !is_own
        && !only_ours(other)
    {
        return keep(Veto::OtherVersion(other.name.clone()));
    }
    if let Some(name) = &facts.other_program {
        return keep(Veto::OtherProgramInside(name.clone()));
    }

    // Anything a normal program could have written is an unproven statement
    // when it is about a place shared by all users.
    let machine_wide = world.places.is_machine_wide(item);
    let worth = |e: Evidence| match e {
        Evidence::LeftEmpty if facts.is_empty => Strength::Proof,
        // Another app may have such a name too, but it did not come at this moment.
        Evidence::NameStart if arrived => Strength::Strong,
        _ => e.strength(),
    };
    let strength = |c: &Claim| match worth(c.evidence) {
        Strength::Proof if machine_wide && !c.trusted => Strength::Strong,
        other => other,
    };
    let mut kinds: Vec<Evidence> = claims.iter().map(|c| c.evidence).collect();
    kinds.sort_by_key(|e| (std::cmp::Reverse(worth(*e)), *e));
    kinds.dedup();
    let proven = claims.iter().any(|c| strength(c) == Strength::Proof);
    let mut strong: Vec<Evidence> =
        claims.iter().filter(|c| strength(c) == Strength::Strong).map(|c| c.evidence).collect();
    strong.sort();
    strong.dedup();
    // Both only say when it came, so together they are one sign.
    if strong.contains(&Evidence::SeenArriving) {
        strong.retain(|e| *e != Evidence::CameWithApp);
        kinds.retain(|e| *e != Evidence::CameWithApp);
    }

    let mut reasons: Vec<String> =
        kinds.iter().filter(|e| worth(**e) > Strength::Weak || **e == Evidence::NameStart).map(|e| e.sentence().to_string()).collect();
    let mut result = |rating: Rating, note: Option<String>| {
        reasons.extend(note);
        Verdict { rating, ticked: rating == Rating::Safe, reasons: std::mem::take(&mut reasons), veto: None, owned: false }
    };

    let folder = match item {
        Item::Folder(p) => Some(p),
        _ => None,
    };
    // `Foo\Cache` needs no name of its own when it is certain whose `Foo` is.
    let mut above: Vec<Evidence> = claims
        .iter()
        .filter(|c| c.item != *item && strength(c) >= Strength::Strong && c.item.path().is_some_and(|p| !is_general(p.name())))
        .map(|c| if c.evidence == Evidence::CameWithApp { Evidence::SeenArriving } else { c.evidence })
        .collect();
    above.sort();
    above.dedup();
    let is_general = !proven && above.len() < 2 && folder.is_some_and(|f| is_general(f.name()));
    if !proven && (strong.is_empty() || (is_general && !arrived)) {
        return result(Rating::Unknown, Some("We don't know whose this is.".into()));
    }
    if is_locked {
        return result(Rating::CheckFirst, Some(Veto::Unreadable.sentence()));
    }
    if in_user_folder {
        return result(Rating::YourFiles, Some(Veto::UserFolder.sentence()));
    }
    if let Some(file) = &facts.user_file {
        return result(Rating::YourFiles, Some(format!("It holds files that look like yours, such as {file}.")));
    }
    if facts.kind == Kind::UserWork {
        return result(Rating::YourFiles, Some("These look like things you made.".into()));
    }
    let leads_to = match item {
        Item::PathPart(_, p) => Some(p),
        other => other.path(),
    };
    if leads_to.is_some_and(|p| world.places.holds_other_tools(p)) {
        return result(Rating::CheckFirst, Some("Tools you installed yourself may be in here too.".into()));
    }
    // It was not there before, so nobody else can miss it.
    if arrived && facts.is_empty && (Places::is_entry(item) || world.places.is_for_programs(item)) {
        return result(Rating::Safe, Some("There is nothing in it.".into()));
    }
    if arrived && world.places.is_made_again(item) {
        return result(Rating::Safe, Some("Programs make this again when they need it.".into()));
    }
    if arrived && world.places.is_temporary(item) {
        if item.path().is_some_and(|p| is_of_an_installer(p.name())) {
            return result(Rating::Safe, Some("An installer left it behind when it had ended.".into()));
        }
        if facts.rests {
            return result(Rating::Safe, Some("It is a temporary file, and nobody has used it since.".into()));
        }
    }
    // `Common Files\Adobe` is where a maker puts what several of its apps need,
    // and where plug-ins of others end up.
    let is_common = |path: &WinPath| {
        let above = std::iter::successors(Some(path.clone()), WinPath::parent);
        let shared = above.filter(|p| world.places.common_files.iter().any(|c| p.is_inside(c))).last();
        shared.is_some_and(|s| is_makers_name(s.name(), app)) && !app.folders.iter().any(|f| path.is_same_or_inside(f))
    };
    if item.path().is_some_and(is_common) {
        return result(Rating::CheckFirst, Some("Other apps from the same maker may use it.".into()));
    }
    if let Some(name) = &facts.holds_others
        && folder.is_some_and(|f| is_makers_name(f.name(), app) && !app.folders.contains(f))
        // `vlc` of "VLC media player" looks like a maker's name, but it is the app's.
        && !(kinds.contains(&Evidence::SameName) && (kinds.contains(&Evidence::CameWithApp) || arrived))
        // It came with the maker's only app. Among the programs there may still be one
        // that is not in the list of installed apps.
        && !(arrived && kinds.contains(&Evidence::MakersName) && !world.places.is_among_programs(item))
        // Windows' copy of the app's own folder is no shared place either.
        && !claims.iter().any(|c| c.item == *item && c.evidence == Evidence::GoesWith)
    {
        return result(Rating::CheckFirst, Some(format!("Other apps from the same maker may use it. It also holds {name}.")));
    }
    // The name fits another installed app too, so even good evidence gets a second look.
    if let Some(other) = folder.and_then(|f| world.named_after(app, f, is_own)) {
        return result(Rating::CheckFirst, Some(format!("Its name also fits {}.", other.name)));
    }
    // Apps of one maker share parts. Whoever is installed last writes their settings
    // again, so neither the name nor the time says whose they are.
    if let Some(other) = facts.also_fits.as_ref().filter(|_| !proven) {
        return result(Rating::CheckFirst, Some(format!("{other} has a part with the same name and may need it.")));
    }
    if arrived && facts.only_own_types && Places::is_part_of_extension(item) {
        return result(Rating::Safe, Some("Nothing in it is for another app.".into()));
    }
    if arrived && facts.leads_nowhere {
        return result(Rating::Safe, Some("What it is about is gone.".into()));
    }
    if !arrived && Places::is_slot(item) {
        return result(Rating::CheckFirst, Some("Another app may have been set here before this one.".into()));
    }
    // Old programs put their settings straight into Windows' folder. Anything else
    // there may be needed by a program that we do not know. Only for drivers there
    // is a list of who loads them.
    let is_own_driver = |path: &WinPath| arrived && kinds.contains(&Evidence::GoesWith) && world.places.is_driver(path);
    if let Item::File(path) = item
        && world.places.windows.iter().any(|w| path.is_inside(w))
        && !path.key().ends_with(".INI")
        && !is_own_driver(path)
    {
        return result(Rating::CheckFirst, Some("It is inside Windows' own folder.".into()));
    }
    if is_general {
        return result(Rating::CheckFirst, Some("Its name says nothing about who made it.".into()));
    }
    let has_makers_name = match item {
        Item::Folder(path) => is_makers_name(path.name(), app),
        Item::Key(key) => is_makers_name(key.name(), app),
        _ => false,
    };
    if facts.is_empty && (kinds.contains(&Evidence::SameName) || (arrived && has_makers_name)) {
        return result(Rating::Safe, Some("There is nothing in it.".into()));
    }
    // It is the only thing that cannot be brought back, so nothing less than proof will do.
    if let Item::Package(_) = item {
        let rating = if proven { Rating::Safe } else { Rating::CheckFirst };
        return result(rating, Some("It cannot be brought back, but installing the app again brings a new one.".into()));
    }
    if proven || strong.len() >= 2 {
        let names: Vec<&str> = facts.keeps.iter().map(WinPath::name).take(5).collect();
        let note = format!("Your own files in it stay: {}{}.", names.join(", "), if facts.keeps.len() > names.len() { " and more" } else { "" });
        return result(Rating::Safe, (!names.is_empty()).then_some(note));
    }
    result(Rating::CheckFirst, Some(ONE_SIGN.into()))
}
