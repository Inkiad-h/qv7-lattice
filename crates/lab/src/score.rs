//! Compares what an app really left with what OCD found. Knows nothing about
//! how OCD decides, so it cannot make the same mistake.
use nasty::{Fact, Fate};
use rules::{Evidence, Item, Rating};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use win::Found;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Score {
    /// Things the app left, counting a folder or key with everything in it once.
    pub left: usize,
    /// How much of them OCD found, from 0 to `left`.
    pub shown: f64,
    /// The part of `shown` that is ticked.
    pub ticked: f64,
    /// The same three, but all things in one folder or key count as one. A program
    /// that leaves two hundred entries in one list weighs no more than others then.
    #[serde(default)]
    pub places: usize,
    #[serde(default)]
    pub places_shown: f64,
    #[serde(default)]
    pub places_ticked: f64,
    /// Each thing left, and what is in it. To compare with another uninstaller.
    #[serde(default)]
    pub units: Vec<(String, Vec<String>)>,
    pub missed: Vec<String>,
    /// The same, to look into them.
    #[serde(skip)]
    pub missed_items: Vec<Item>,
    /// Shown, but the user has to tick it.
    pub unticked: Vec<String>,
    /// Ticked although it existed before the app was installed. Must be empty.
    pub wrong: Vec<String>,
    /// Shown without a tick although it existed before. Each costs trust.
    #[serde(default)]
    pub doubtful: Vec<String>,
    /// Shown for no other reason than that it appeared during the installation or removal.
    /// Windows' own changes can be among them, and those are no real finds.
    #[serde(default)]
    pub only_arrived: Vec<String>,
}

/// Items of `list` (sorted) that no other one contains.
fn outermost(list: &[&Item]) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for item in list {
        if !list.iter().any(|o| *o != *item && o.covers(item)) {
            out.push((*item).clone());
        }
    }
    out
}

/// The folder or key in which this is.
fn place_of(item: &Item) -> String {
    let place = match item {
        Item::Key(key) => key.parent().map(Item::Key),
        Item::Value(key, _) | Item::PathPart(key, _) => Some(Item::Key(key.clone())),
        other => other.path().and_then(|p| p.parent()).map(Item::Folder),
    };
    place.as_ref().unwrap_or(item).to_string().to_uppercase()
}

/// `packages` are helper packages the app brought, as (name, publisher's hash).
/// Windows notes each of them in many places, which count as one.
pub fn score(before: &[Item], after: &[Item], found: &[Found], packages: &[(String, String)]) -> Score {
    let left: Vec<&Item> = after.iter().filter(|i| before.binary_search(i).is_err() && !crate::snapshot::is_known_noise(i)).collect();
    let (of_package, left): (Vec<&Item>, Vec<&Item>) = left.into_iter().partition(|i| {
        let text = i.to_string();
        packages.iter().any(|(name, hash)| text.contains(name.as_str()) && text.contains(hash.as_str()))
    });
    let shown: Vec<&Found> = found.iter().filter(|f| f.verdict.rating < Rating::Unknown).collect();
    let covered = |item: &Item, ticked: bool| shown.iter().any(|f| (!ticked || f.verdict.ticked) && f.takes(item));
    let mut score = Score::default();
    let mut places: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
    for root in outermost(&left) {
        // A folder that only holds other left things is not counted by itself.
        let inside: Vec<&&Item> = left.iter().filter(|i| root.covers(i)).collect();
        let ends: Vec<&&&Item> = inside.iter().filter(|i| !inside.iter().any(|o| o != *i && i.covers(o))).collect();
        let part = |ticked: bool| ends.iter().filter(|i| covered(i, ticked)).count() as f64 / ends.len().max(1) as f64;
        let (seen, ticked) = (part(false), part(true));
        score.units.push((root.to_string(), ends.iter().map(|i| i.to_string()).collect()));
        places.entry(place_of(&root)).or_default().push((seen, ticked));
        score.left += 1;
        score.shown += seen;
        score.ticked += ticked;
        let line = |share: f64| if share > 0.0 { format!("{root} ({:.0}% of {})", share * 100.0, ends.len()) } else { root.to_string() };
        if seen < 1.0 {
            score.missed.push(line(1.0 - seen));
            score.missed_items.push(root.clone());
        }
        if seen > ticked {
            score.unticked.push(line(seen - ticked));
        }
    }
    score.places = places.len();
    score.places_shown = places.values().map(|all| all.iter().map(|(seen, _)| seen).sum::<f64>() / all.len() as f64).sum();
    score.places_ticked = places.values().map(|all| all.iter().map(|(_, ticked)| ticked).sum::<f64>() / all.len() as f64).sum();
    if !of_package.is_empty() {
        score.left += 1;
        score.places += 1;
        let (name, hash) = &packages[0];
        let found = shown.iter().find(|f| matches!(&f.item, Item::Package(full) if full.starts_with(name.as_str()) && full.ends_with(hash.as_str())));
        let is_ticked = found.is_some_and(|f| f.verdict.ticked);
        let line = format!("helper package {name} is still registered, in {} places", of_package.len());
        score.shown += f64::from(u8::from(found.is_some()));
        score.places_shown += f64::from(u8::from(found.is_some()));
        score.ticked += f64::from(u8::from(is_ticked));
        score.places_ticked += f64::from(u8::from(is_ticked));
        match found {
            None => score.missed.push(line),
            Some(_) if !is_ticked => score.unticked.push(line),
            Some(_) => {}
        }
    }
    for f in &shown {
        if let Some(old) = before.iter().find(|b| f.takes(b)) {
            let list = if f.verdict.ticked { &mut score.wrong } else { &mut score.doubtful };
            list.push(format!("{} (held {old} before)", f.item));
        }
    }
    // The second reason only says that this is little.
    let is_all = |f: &&&Found| !f.verdict.ticked && f.verdict.reasons.len() == 2 && f.verdict.reasons[0] == Evidence::SeenArriving.sentence();
    score.only_arrived = shown.iter().filter(is_all).map(|f| f.item.to_string()).collect();
    score
}

/// One known fact about a made-up app, and what OCD said about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Judged {
    pub fact: Fact,
    /// False when the made-up app itself did not work. Then it says nothing about OCD.
    pub exists: bool,
    /// How much of it OCD showed and ticked, from 0 to 1.
    pub shown: f64,
    pub ticked: f64,
    /// OCD's reasons, for what covers it or is in it.
    pub reasons: Vec<String>,
}

impl Judged {
    pub fn is_wrong(&self) -> bool {
        self.fact.fate == Fate::Keep && self.ticked > 0.0
    }
}

pub fn exists(item: &Item, after: &[Item]) -> bool {
    use win::{Key, Problem};
    match item {
        Item::Folder(p) | Item::File(p) => std::fs::symlink_metadata(p.as_str()).is_ok(),
        // A locked key is there too.
        Item::Key(k) => !matches!(Key::open(k), Err(Problem::Missing)),
        Item::Value(k, name) => Key::open(k).is_ok_and(|key| key.get("", name).is_some()),
        Item::Service(_) | Item::PathPart(..) => after.contains(item),
        Item::Package(name) => Key::open_at(win::STORE_KEY.0, &format!(r"{}\{name}", win::STORE_KEY.1)).is_ok(),
        Item::Task(name) => std::env::var("SystemRoot").is_ok_and(|w| std::path::Path::new(&format!(r"{w}\System32\Tasks{name}")).exists()),
    }
}

/// Checks OCD against what we know, not against what changed on the machine.
pub fn check_facts(facts: Vec<Fact>, after: &[Item], found: &[Found]) -> Vec<Judged> {
    let shown: Vec<&Found> = found.iter().filter(|f| f.verdict.rating < Rating::Unknown).collect();
    let judge = |fact: Fact| {
        let inside: Vec<&Item> = after.iter().filter(|i| fact.item.covers(i)).collect();
        let mut ends: Vec<&Item> = inside.iter().filter(|i| !inside.iter().any(|o| o != *i && i.covers(o))).copied().collect();
        if ends.is_empty() {
            ends.push(&fact.item);
        }
        let part = |ticked: bool| {
            let is_covered = |i: &&&Item| shown.iter().any(|f| (!ticked || f.verdict.ticked) && f.takes(i));
            ends.iter().filter(is_covered).count() as f64 / ends.len() as f64
        };
        let about = found.iter().filter(|f| f.item.covers(&fact.item) || fact.item.covers(&f.item));
        let reasons = about.map(|f| format!("{:?} {}: {}", f.verdict.rating, f.item, f.verdict.reasons.join(" "))).take(5).collect();
        let (shown, ticked) = (part(false), part(true));
        Judged { exists: exists(&fact.item, after), shown, ticked, reasons, fact }
    };
    facts.into_iter().map(judge).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rules::{Kind, Verdict, WinPath};

    fn folder(p: &str) -> Item {
        Item::Folder(WinPath::parse(p).unwrap())
    }

    fn file(p: &str) -> Item {
        Item::File(WinPath::parse(p).unwrap())
    }

    fn found(item: Item, rating: Rating) -> Found {
        let verdict = Verdict { rating, ticked: rating == Rating::Safe, reasons: vec![], veto: None, owned: false };
        Found { item, what: "".into(), kind: Kind::Unknown, verdict, size: Default::default(), except: vec![] }
    }

    fn sorted(mut list: Vec<Item>) -> Vec<Item> {
        list.sort();
        list
    }

    #[test]
    fn counts_found_missed_and_wrong() {
        let before = sorted(vec![folder(r"C:\D"), folder(r"C:\D\Old"), file(r"C:\D\Old\a")]);
        let mut after = before.clone();
        after.extend([folder(r"C:\D\Maker"), folder(r"C:\D\Maker\App"), file(r"C:\D\Maker\App\1"), file(r"C:\D\Maker\2"), folder(r"C:\D\Other")]);
        let after = sorted(after);
        let s = score(&before, &after, &[found(folder(r"C:\D\Maker\App"), Rating::Safe), found(folder(r"C:\D\Other"), Rating::CheckFirst)], &[]);
        assert_eq!((s.left, s.shown, s.ticked), (2, 1.5, 0.5));
        assert_eq!((s.missed.len(), s.unticked.len(), s.wrong.len()), (1, 1, 0));
        // Both are in one folder.
        assert_eq!((s.places, s.places_shown, s.places_ticked), (1, 0.75, 0.25));
        let s = score(&before, &after, &[found(folder(r"C:\D\Old"), Rating::Safe)], &[]);
        assert_eq!(s.wrong.len(), 1);
        // Showing something old without a tick is allowed.
        assert!(score(&before, &after, &[found(folder(r"C:\D\Old"), Rating::CheckFirst)], &[]).wrong.is_empty());
    }

    #[test]
    fn facts_are_checked_one_by_one() {
        let fact = |item: Item, fate| Fact { item, fate, clue: nasty::Clue::Named, why: String::new() };
        let (ours, yours) = (folder(r"C:\No such folder\App"), file(r"C:\No such folder\App\Diary"));
        let after = sorted(vec![ours.clone(), yours.clone(), file(r"C:\No such folder\App\a")]);
        let list = || vec![fact(file(r"C:\No such folder\App\a"), Fate::Left), fact(yours.clone(), Fate::Keep)];
        let all = check_facts(list(), &after, &[found(ours.clone(), Rating::Safe)]);
        assert_eq!((all[0].ticked, all[0].is_wrong(), all[1].is_wrong()), (1.0, false, true));
        let spared = Found { except: vec![yours.path().unwrap().clone()], ..found(ours.clone(), Rating::Safe) };
        let all = check_facts(list(), &after, &[spared]);
        assert_eq!((all[0].ticked, all[1].is_wrong()), (1.0, false));
        let all = check_facts(list(), &after, &[found(ours, Rating::YourFiles)]);
        assert_eq!((all[0].shown, all[0].ticked, all[1].is_wrong(), all[0].exists), (1.0, 0.0, false, false));
    }

    #[test]
    fn nothing_left_is_nothing_missed() {
        let same = vec![folder(r"C:\D")];
        assert_eq!(score(&same, &same, &[], &[]), Score::default());
    }
}
