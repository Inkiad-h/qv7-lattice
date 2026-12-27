//! Makes an app start like new: its settings, sign-ins and cache move away, as in a
//! removal, and the app itself stays.
use crate::Work;
use crate::keep::Fate;
use crate::list::{Again, List, Listed};
use crate::when::Day;
use crate::work::Removed;
use remove::{Problem, Scope};
use rules::{Item, Kind, WinPath};
use std::time::Instant;
use win::wait::OnlyOne;
use win::{Found, Key, Known, Pc, Source};

/// A Store app has the same button in Windows' settings, and Windows wants to do that itself.
pub fn can_reset(app: &Listed) -> bool {
    matches!(app.installed.source, Source::Desktop { .. })
}

/// True when something in this key says where the app's programs are. Then the app may
/// need it to run.
fn leads_into(key: &Key, folders: &[WinPath], depth: u8) -> bool {
    let is_in = |text: &str| folders.iter().any(|f| text.to_lowercase().contains(&f.as_str().to_lowercase()));
    let own = key.values().iter().any(|(name, data)| is_in(name) || data.text().is_some_and(is_in));
    // What is too deep to look at counts as well.
    own || key.names().iter().any(|n| depth == 0 || key.sub(n).map_or(true, |k| leads_into(&k, folders, depth - 1)))
}

/// Settings, cache and logs outside the program's own folder, which only this user has.
fn is_data(found: &Found, known: &Known, pc: &Pc) -> bool {
    let own = &known.installed.app.folders;
    if !found.verdict.ticked || !matches!(found.kind, Kind::Settings | Kind::Cache | Kind::Log) {
        return false;
    }
    match &found.item {
        Item::Folder(path) | Item::File(path) => {
            // Some keep their programs, plug-ins or services beside their settings.
            let holds = |other: &WinPath| other.is_same_or_inside(path);
            !own.iter().any(|f| path.is_same_or_inside(f) || f.is_inside(path)) && !pc.registrations.iter().any(|r| holds(&r.target))
        }
        Item::Key(key) => Key::open(key).is_ok_and(|k| !leads_into(&k, own, 4)),
        _ => false,
    }
}

impl Work {
    /// The way back is in the history, unless the user wants no leftover trash. The
    /// error is a sentence.
    pub fn reset(&self, app: &Listed, again: Option<Again>) -> Result<Removed, String> {
        let mut removed = self.reset_and_keep(app, again)?;
        self.skip_trash(std::iter::once(&mut removed));
        Ok(removed)
    }

    fn reset_and_keep(&self, app: &Listed, again: Option<Again>) -> Result<Removed, String> {
        let name = &app.app.name;
        if !can_reset(app) {
            return Err("Windows resets this app itself. Look for it in the settings of Windows, under Apps.".into());
        }
        let own = &app.installed.app.folders;
        if win::processes::running().iter().any(|r| own.iter().any(|f| r.file.is_inside(f))) {
            return Err(format!("{name} is open. Close it first, also beside the clock, and try again."));
        }
        // The catcher must not take this for an uninstall.
        let _busy = OnlyOne::new(&catcher::busy());
        let at = Instant::now();
        let told = |what: &str| if std::env::var_os("OCD_TIMES").is_some() { println!("    {what} after {} ms", at.elapsed().as_millis()) };
        let pc = Pc::read();
        told(&format!("read {:?}", pc.timings));
        let Some(mut known) = crate::details::known_of(&pc, &app.app.id).cloned() else { return Err(format!("{name} is not installed any more.")) };
        self.fill(&mut known);
        pc.complete(&mut known);
        // As if it were gone, because otherwise all of it is in use by the app itself.
        let pc = pc.without(&app.app.id);
        told("completed");
        let found: Vec<Found> = pc.check(&known, &|| false).into_iter().filter(|f| self.is_of_user(&f.item) && is_data(f, &known, &pc)).collect();
        told("checked");
        let wanted: Vec<Item> = found.iter().map(|f| f.item.clone()).collect();
        if wanted.is_empty() {
            return Err(format!("{name} keeps nothing that OCD can move away."));
        }
        self.look_with(at, pc);
        let size = |item: &Item| found.iter().find(|f| f.item == *item).map_or(0, |f| f.size.bytes);
        let removed = self.move_away(&known, &wanted, again, &size);
        told("moved");
        self.read_anew();
        self.forget_data(&app.app.id);
        if removed.gone == 0 {
            return Err(removed.stayed.first().map_or_else(|| "Nothing could be moved away.".into(), |(_, p)| p.sentence()));
        }
        Ok(removed)
    }

    /// Before the old settings come back, the ones made since then move away. Nothing is
    /// lost: they have a line of their own in the history.
    pub(crate) fn make_room(&self, number: u64) -> Result<(), Problem> {
        let Some(past) = self.shelf.history().into_iter().find(|p| p.number == number && (p.is_reset || p.is_restore) && p.fate == Fate::Kept) else { return Ok(()) };
        if past.is_restore {
            return self.make_room_again(&past);
        }
        let list = List::read();
        // When the app is gone, nothing is in the way.
        let Some(app) = list.apps.iter().find(|l| l.app.id == past.app_id) else { return Ok(()) };
        let own = &app.installed.app.folders;
        if win::processes::running().iter().any(|r| own.iter().any(|f| r.file.is_inside(f))) {
            return Err(Problem::InUse);
        }
        // It may not have been started since then.
        _ = self.reset_and_keep(app, past.again);
        Ok(())
    }

    fn is_of_user(&self, item: &Item) -> bool {
        self.scope_of(item) == Scope::User
    }
}

/// What the history says about it.
pub fn done_on(day: Day) -> String {
    format!("Reset {}", day.near())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rules::{Hive, RegPath};

    #[test]
    fn a_key_that_leads_into_the_program_stays() {
        let windows = [WinPath::parse(r"C:\Windows").unwrap()];
        let elsewhere = [WinPath::parse(r"C:\There is no such folder").unwrap()];
        let key = Key::open(&RegPath::new(Hive::Machine, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon").unwrap()).unwrap();
        assert!(leads_into(&key, &windows, 4));
        assert!(!leads_into(&key, &elsewhere, 4));
    }
}
