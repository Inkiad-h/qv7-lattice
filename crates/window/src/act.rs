//! What happens when the user presses something.
use crate::jobs::{Tell, Works};
use crate::look::Logo;
use crate::shell::Shell;
use crate::state::*;
use engine::count::Counted;
use engine::list::folder_of;
use engine::work::{At, Ended, Removed, until};
use engine::{Again, Choice, Left, Listed, Work, details, picture, run, watching, words};
use gpui::{AppContext, ClipboardItem, Context, SharedString};
use rules::Item;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// News about several apps, one after the other.
enum Turned {
    Began(usize),
    Ended(usize, Turn),
}

pub fn sentence(what: &str) -> SharedString {
    let what = what.trim();
    if what.is_empty() || what.ends_with(['.', '!', '?']) { what.to_string().into() } else { format!("{what}.").into() }
}

/// Reads the logos with a few threads, because some programs are large.
fn read_logos(apps: &[Listed], work: &Work, tell: Tell<Vec<(String, Logo)>>) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let mut ready = Vec::new();
                while let Some(app) = apps.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(logo) = picture::of(app, &work.folders, Some(&work.shelf)).and_then(Logo::from_picture) {
                        ready.push((app.app.id.clone(), logo));
                    }
                    if ready.len() == 12 {
                        tell(std::mem::take(&mut ready));
                    }
                }
                tell(ready);
            });
        }
    });
}

/// While OCD does something, instead of the user.
fn is_waiting(stage: &Stage) -> bool {
    matches!(stage, Stage::Saving | Stage::Uninstalling { .. } | Stage::Looking { .. } | Stage::Queue | Stage::Removing { .. })
}

impl Works for Shell {
    fn engine(&self) -> Option<Arc<Work>> {
        self.work.clone()
    }

    fn broke(&mut self, cx: &mut Context<Self>) {
        (self.is_undoing, self.is_resetting, self.is_reading) = (false, false, false);
        (self.news.is_looking, self.news.is_at_work, self.news.now) = (false, false, None);
        self.news.queue.clear();
        self.news.doing.clear();
        self.backups.broke();
        match self.flow.as_mut().filter(|f| self.route == Route::Flow && is_waiting(&f.stage)) {
            Some(flow) => flow.stage = Stage::Failed("OCD made a mistake and had to stop this.".into()),
            None => self.tell(false, "Something went wrong here", "OCD made a mistake and had to stop this. Please try it again.", cx),
        }
        cx.notify();
    }
}

impl Shell {
    /// The first thing after the window has opened.
    pub fn begin(&mut self, work: Option<Work>, cx: &mut Context<Self>) {
        self.work = work.map(Arc::new);
        let Some(work) = &self.work else {
            self.apps.is_read = true;
            self.tell(false, "OCD cannot find your folders", "Windows does not say where your account keeps its files.", cx);
            return;
        };
        self.settings = work.shelf.settings();
        self.news.known = work.shelf.updates();
        self.use_theme(cx);
        if !self.settings.is_begun {
            self.route = Route::Welcome;
        } else if self.settings.notices {
            self.work(
                cx,
                |_| watching::mend(),
                |this, is_on, cx| {
                    // Somebody has switched it off elsewhere. The setting shows what is true.
                    this.settings.notices = is_on;
                    cx.notify();
                },
            );
        }
        self.read_apps(cx);
        self.read_kept(cx);
        self.read_backups(cx);
        self.work(
            cx,
            |work| {
                work.tidy();
                work.catch_up();
            },
            |this, (), cx| this.read_kept(cx),
        );
    }

    /// What another program of ours has found shows up when the user comes back.
    pub fn watch_window(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read_kept(cx);
                this.read_backups(cx);
                this.look_if_due(cx);
            }
        })
        .detach();
    }

    /// Opens the review of these files, as the small window asks for, or a backup that
    /// somebody has opened in Windows.
    pub fn show_files(&mut self, files: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        let is_backup = |f: &std::path::PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(engine::backup::END));
        if let Some(file) = files.iter().find(|f| is_backup(f)) {
            // The first page waits for an answer.
            if self.route != Route::Welcome {
                self.open_backup(file.clone(), cx);
            }
            return;
        }
        if files.is_empty() {
            return;
        }
        self.work(
            cx,
            move |work| files.iter().flat_map(|f| work.of_file(f)).filter(|l| l.count() > 0).collect::<Vec<Left>>(),
            |this, lefts, cx| {
                // Something that is going on is more important.
                let is_busy = this.flow.as_ref().is_some_and(|f| !matches!(f.stage, Stage::Review | Stage::Done { .. } | Stage::NothingLeft));
                if is_busy {
                    return;
                }
                if this.route == Route::Flow {
                    this.leave_flow(cx);
                }
                this.go(Route::Leftovers, cx);
                this.review_of(lefts, cx);
            },
        );
    }

    /// Shows a sentence above the page.
    pub fn tell(&mut self, is_good: bool, title: impl Into<SharedString>, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(Notice { is_good, title: title.into(), text: text.into() });
        cx.notify();
    }

    pub fn read_apps(&mut self, cx: &mut Context<Self>) {
        self.read_apps_and_count(false, cx);
    }

    /// `anew` counts every size again, also those that were counted a moment ago.
    pub fn read_apps_and_count(&mut self, anew: bool, cx: &mut Context<Self>) {
        // Two at once would only disturb each other.
        if std::mem::replace(&mut self.is_reading, true) {
            return;
        }
        self.work(
            cx,
            |work| {
                work.read_anew();
                let list = engine::List::read();
                let sources = work.shelf.note_sources(list.apps.iter().filter_map(|l| Some((l.app.id.clone(), l.again.clone()?))));
                (list, sources)
            },
            move |this, (list, sources), cx| {
                this.sources = Arc::new(sources);
                this.is_reading = false;
                this.apps.is_read = true;
                this.apps.problem = (!list.complete).then(|| "Windows did not let OCD read everything. Read the list again in a moment.".into());
                // What was measured before is better than an estimate.
                let before: HashMap<&String, &engine::App> = this.apps.all.iter().map(|a| (&a.id, a)).collect();
                let apps = list.apps.iter().map(|l| {
                    let old = before.get(&l.app.id);
                    engine::App { size: old.and_then(|o| o.size).or(l.app.size), data: old.and_then(|o| o.data), ..l.app.clone() }
                });
                this.apps.all = Rc::new(apps.collect());
                this.listed = Arc::new(list.apps);
                let is_there = |id: &String| this.listed.iter().any(|l| l.app.id == *id);
                this.apps.picked.retain(is_there);
                if this.apps.open.as_ref().is_some_and(|o| !is_there(&o.id)) {
                    this.apps.open = None;
                }
                let apps = this.listed.clone();
                this.work_on(
                    cx,
                    move |work, tell| read_logos(&apps, work, tell),
                    |this, logos, cx| {
                        this.apps.logos.extend(logos);
                        cx.notify();
                    },
                    // Only now, so that the list is complete first.
                    |this, (), cx| this.work(cx, Work::prepare, |_, (), _| {}),
                );
                let apps = this.listed.clone();
                this.work_on(
                    cx,
                    move |work, tell| work.count(&apps, anew, tell),
                    |this, counted, cx| {
                        match counted {
                            Counted::Programs(new) => this.change_apps(|a| a.size = new.get(&a.id).copied().or(a.size)),
                            Counted::Data(new) => this.change_apps(|a| a.data = new.get(&a.id).copied().or(a.data)),
                            Counted::AllPrograms => {
                                this.apps.is_measured = true;
                                this.look_if_due(cx);
                            }
                        }
                        cx.notify();
                    },
                    |this, is_complete, cx| {
                        this.apps.is_data_measured |= is_complete;
                        cx.notify();
                    },
                );
                cx.notify();
            },
        );
    }

    fn change_apps(&mut self, change: impl Fn(&mut engine::App)) {
        let mut apps = self.apps.all.to_vec();
        apps.iter_mut().for_each(change);
        self.apps.all = Rc::new(apps);
    }

    /// Reads what waits for an answer, and the history.
    pub fn read_kept(&mut self, cx: &mut Context<Self>) {
        let known: Vec<String> = self.apps.logos.keys().cloned().collect();
        self.work(
            cx,
            move |work| {
                let (waiting, history) = (work.waiting(), work.shelf.history());
                let ids = waiting.iter().map(|l| &l.section.id).chain(history.iter().map(|p| &p.app_id));
                let mut ids: Vec<String> = ids.filter(|id| !known.contains(id)).cloned().collect();
                ids.sort();
                ids.dedup();
                let logos: Vec<(String, Logo)> = ids.into_iter().filter_map(|id| Some((id.clone(), Logo::from_picture(picture::kept(&id, &work.shelf)?)?))).collect();
                (waiting, history, logos)
            },
            |this, (waiting, history, logos), cx| {
                let one = |l: Left| Waiting { id: l.section.id.clone(), app: l.section.app.clone().into(), items: l.count(), bytes: l.bytes(), since: l.made, left: Some(Box::new(l)) };
                this.waiting = waiting.into_iter().map(one).collect();
                this.history = history;
                // The list of installed apps may have come first, and its logos are newer.
                logos.into_iter().for_each(|(id, logo)| _ = this.apps.logos.entry(id).or_insert(logo));
                cx.notify();
            },
        );
    }

    fn find(&self, id: &str) -> Option<&Listed> {
        self.listed.iter().find(|l| l.app.id == id)
    }

    pub fn open_app(&mut self, id: &str, cx: &mut Context<Self>) {
        let can_install_again = self.find(id).is_some_and(|l| l.again.is_some());
        let can_reset = self.find(id).is_some_and(engine::reset::can_reset);
        self.apps.open = Some(Details { id: id.into(), can_install_again, can_reset, ..Default::default() });
        #[cfg(feature = "show")]
        if self.work.is_none() {
            self.apps.open = Some(crate::sample::details(id));
        }
        cx.notify();
        let (all, id) = (self.listed.clone(), id.to_string());
        self.work(
            cx,
            move |work| {
                let app = all.iter().find(|l| l.app.id == id)?;
                let found = work.details(app, &all)?;
                let along = found.came_along.iter().filter_map(|id| all.iter().find(|l| l.app.id == *id)).map(|l| (l.app.name.clone(), l.app.size.unwrap_or(0))).collect();
                Some((id, found, along))
            },
            |this, found, cx| {
                // The user may have chosen another one in the meantime.
                if let Some((id, found, _)) = &found {
                    // The list must not say something else than the pane.
                    this.change_apps(|a| a.data = if a.id == *id { Some(found.data) } else { a.data });
                }
                if let Some((id, found, came_along)) = found
                    && let Some(open) = this.apps.open.as_mut().filter(|o| o.id == id)
                {
                    open.data = Some(found.data);
                    open.starts = found.starts;
                    open.services = found.services;
                    open.came_along = came_along;
                    open.is_well_known = found.is_well_known;
                    open.can_change = found.change.is_some();
                } else if let Some(open) = this.apps.open.as_mut().filter(|o| o.data.is_none()) {
                    open.data = Some(0);
                }
                cx.notify();
            },
        );
    }

    fn set_start(&mut self, id: &str, number: usize, on: bool, cx: &mut Context<Self>) {
        if let Some(start) = self.apps.open.as_mut().filter(|o| o.id == id).and_then(|o| o.starts.get_mut(number)) {
            start.is_on = on;
        }
        cx.notify();
    }

    pub fn switch_start(&mut self, id: &str, number: usize, on: bool, cx: &mut Context<Self>) {
        let Some(start) = self.apps.open.as_ref().filter(|o| o.id == id).and_then(|o| o.starts.get(number)) else { return };
        let (switch, id) = (start.switch.clone(), id.to_string());
        self.set_start(&id, number, on, cx);
        self.work(
            cx,
            move |work| work.switch(&switch, on),
            move |this, result, cx| {
                if let Err(problem) = result {
                    this.set_start(&id, number, !on, cx);
                    this.tell(false, "The start could not be changed", problem.sentence(), cx);
                }
            },
        );
    }

    /// Does something for one app that only needs to be started.
    fn for_app(&mut self, id: &str, what: &'static str, act: fn(&Listed, &Work) -> Result<(), String>, cx: &mut Context<Self>) {
        let Some(app) = self.find(id).cloned() else { return };
        self.show_over(None, cx);
        self.work(
            cx,
            move |work| act(&app, work),
            move |this, result, cx| {
                if let Err(why) = result {
                    this.tell(false, what, sentence(&why), cx);
                }
            },
        );
    }

    pub fn change_app(&mut self, id: &str, cx: &mut Context<Self>) {
        self.for_app(id, "It could not be changed", |app, work| details::change(app, &work.folders), cx);
    }

    pub fn open_folder_of(&mut self, id: &str, cx: &mut Context<Self>) {
        let open = |app: &Listed, _: &Work| {
            let folder = folder_of(&app.installed).ok_or("OCD does not know where it is.")?;
            run::show(folder.as_str()).map_err(|p| p.sentence())
        };
        self.for_app(id, "Its folder could not be opened", open, cx);
    }

    pub fn install_again(&mut self, id: &str, cx: &mut Context<Self>) {
        let app = self.find(id).map(|l| (l.app.name.clone(), l.again.clone()));
        let past = || self.history.iter().find(|p| p.app_id == id && p.again.is_some()).map(|p| (p.app.clone(), p.again.clone()));
        let Some((name, Some(again))) = app.or_else(past) else { return };
        let is_quiet = matches!(again, Again::Winget(_));
        let can_undo = self.history.iter().any(|p| p.app_id == id && p.fate == Fate::Kept);
        self.show_over(None, cx);
        if is_quiet {
            self.tell(true, format!("Installing {name}"), "Winget does the work. This can take a few minutes.", cx);
        }
        self.work(
            cx,
            move |_| run::install(&again, &AtomicBool::new(false), &|_| {}).map(drop),
            move |this, result, cx| match result {
                Err(why) => this.tell(false, format!("{name} could not be installed"), sentence(&why), cx),
                Ok(()) if is_quiet => {
                    this.tell(true, format!("{name} is installed again"), if can_undo { "If you removed its settings, Undo in the history brings them back." } else { "" }, cx);
                    this.read_apps(cx);
                }
                Ok(()) => {}
            },
        );
    }

    /// Moves its settings away, so that it starts like new.
    pub fn reset_app(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(app) = self.find(id).cloned().filter(|_| !self.is_resetting) else { return };
        self.is_resetting = true;
        self.show_over(None, cx);
        let (name, id) = (app.app.name.clone(), id.to_string());
        self.tell(true, format!("Resetting {name}"), "This takes a few seconds.", cx);
        self.work(
            cx,
            move |work| work.reset(&app, app.again.clone()),
            move |this, result, cx| {
                this.is_resetting = false;
                this.read_kept(cx);
                this.read_apps(cx);
                match result {
                    Err(why) => this.tell(false, format!("{name} was not reset"), sentence(&why), cx),
                    Ok(done) if done.stayed.is_empty() => {
                        let size = words::size(done.bytes);
                        let text = if done.number.is_some() { format!("{size} moved to the leftover trash. Undo in the history brings it back.") } else { format!("{size} permanently deleted.") };
                        this.tell(true, format!("{name} starts like new"), text, cx);
                    }
                    Ok(done) => this.tell(false, format!("{name} was reset, but not completely"), {
                        let back = if done.number.is_some() { " Undo in the history brings the rest back." } else { "" };
                        format!("{} stayed, because something uses it.{back}", words::count(done.stayed.len(), "item"))
                    }, cx),
                }
                // How much it keeps is another number now.
                if this.apps.open.as_ref().is_some_and(|o| o.id == id) {
                    this.open_app(&id, cx);
                }
            },
        );
    }

    pub fn copy_details(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(app) = self.app(id) else { return };
        let mut lines = vec![app.name.clone()];
        let mut add = |name: &str, value: Option<String>| lines.extend(value.filter(|v| !v.is_empty()).map(|v| format!("{name}: {v}")));
        add("Maker", Some(app.maker.clone()));
        add("Version", Some(app.version.clone()));
        add("Source", Some(app.origin.name().into()));
        add("Installed", app.installed.map(|d| d.long()));
        add("Last used", app.used.map(|d| d.ago()));
        add("Size", app.size.map(words::size));
        add("Settings and data", app.data.map(words::data));
        add("Folder", self.find(id).and_then(|l| folder_of(&l.installed)).map(|f| f.to_string()));
        cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\r\n")));
        self.show_over(None, cx);
    }

    /// What somebody needs who is asked for help. It names no files.
    pub fn copy_problem(&mut self, cx: &mut Context<Self>) {
        let Some(Flow { stage: Stage::Failed(why), name, ids, .. }) = &self.flow else { return };
        let version = ids.first().and_then(|id| self.app(id)).map(|a| format!(" {}", a.version)).unwrap_or_default();
        let lines = [format!("{} on {}", engine::VERSION, engine::windows_version()), format!("{name}{version}"), why.to_string()];
        cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\r\n")));
    }

    /// Opens the page for a new uninstall or review.
    fn open_flow(&mut self, name: String, ids: Vec<String>, stage: Stage, lefts: Vec<Left>, cx: &mut Context<Self>) -> (u64, Arc<AtomicBool>) {
        self.flows += 1;
        let from = if self.route == Route::Flow { self.flow.as_ref().map_or(Route::Apps, |f| f.from) } else { self.route };
        if self.route != Route::Flow {
            self.back.push(self.route);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let mut flow = Flow::new(from, name.into(), ids, stage);
        (flow.number, flow.stop) = (self.flows, stop.clone());
        flow.take(lefts, self.settings.keeps_settings);
        self.flow = Some(flow);
        self.route = Route::Flow;
        (self.over, self.notice, self.apps.open) = (None, None, None);
        self.scroll.set_offset(Default::default());
        cx.notify();
        (self.flows, stop)
    }

    /// The flow with this number, if it is still the one that is shown.
    fn flow_of(&mut self, number: u64) -> Option<&mut Flow> {
        self.flow.as_mut().filter(|f| f.number == number)
    }

    fn at(&mut self, number: u64, stage: Stage, cx: &mut Context<Self>) {
        if let Some(flow) = self.flow_of(number) {
            flow.stage = stage;
            cx.notify();
        }
    }

    pub fn uninstall(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let apps: Vec<Listed> = ids.iter().filter_map(|id| self.find(id)).cloned().collect();
        self.choose_several(false, cx);
        match apps.as_slice() {
            [] => {}
            [one] => self.uninstall_one(one.clone(), cx),
            _ => self.uninstall_many(apps, cx),
        }
    }

    fn uninstall_one(&mut self, app: Listed, cx: &mut Context<Self>) {
        let (number, stop) = self.open_flow(app.app.name.clone(), vec![app.app.id.clone()], Stage::Saving, vec![], cx);
        self.work_on(
            cx,
            move |work, tell| work.uninstall(&app, &stop, &|at| tell(at)),
            move |this, at, cx| {
                let stage = match at {
                    At::Uninstalling { files, entries } => Stage::Uninstalling { files, entries },
                    At::Looking { files, entries } => Stage::Looking { files, entries },
                };
                this.at(number, stage, cx);
            },
            move |this, ended, cx| this.ended(number, ended, cx),
        );
    }

    fn ended(&mut self, number: u64, ended: Ended, cx: &mut Context<Self>) {
        self.read_apps(cx);
        self.read_kept(cx);
        let stage = match ended {
            Ended::Left(left) => {
                let keeps = self.settings.keeps_settings;
                if let Some(flow) = self.flow_of(number) {
                    flow.take(vec![*left], keeps);
                }
                Stage::Review
            }
            Ended::NothingLeft => Stage::NothingLeft,
            Ended::StillInstalled => Stage::StillInstalled,
            Ended::NoUninstaller => Stage::NoUninstaller,
            Ended::NeedsRestart => Stage::NeedsRestart,
            Ended::Stopped => return,
            Ended::Failed(why) => Stage::Failed(sentence(&why)),
        };
        self.at(number, stage, cx);
    }

    fn uninstall_many(&mut self, apps: Vec<Listed>, cx: &mut Context<Self>) {
        let (name, ids) = (words::count(apps.len(), "app"), apps.iter().map(|a| a.app.id.clone()).collect());
        let (number, stop) = self.open_flow(name, ids, Stage::Queue, vec![], cx);
        if let Some(flow) = &mut self.flow {
            flow.queue = apps.iter().map(|a| Queued { id: a.app.id.clone(), name: a.app.name.clone().into(), turn: Turn::Next }).collect();
        }
        self.work_on(
            cx,
            move |work, tell| {
                let mut lefts = Vec::new();
                for (i, app) in apps.iter().enumerate() {
                    // It ends after the app that is being uninstalled.
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    tell(Turned::Began(i));
                    let turn = match work.uninstall(app, &AtomicBool::new(false), &|_| {}) {
                        Ended::Left(left) => {
                            let found = left.count();
                            lefts.push(*left);
                            Turn::Done { found }
                        }
                        Ended::NothingLeft => Turn::Done { found: 0 },
                        Ended::StillInstalled | Ended::Stopped => Turn::Failed("It is still installed.".into()),
                        Ended::NoUninstaller => Turn::Failed("Its uninstaller is missing. Uninstall it alone to remove it without.".into()),
                        Ended::NeedsRestart => Turn::Failed("It needs a restart to go completely.".into()),
                        Ended::Failed(why) => Turn::Failed(sentence(&why)),
                    };
                    tell(Turned::Ended(i, turn));
                }
                lefts
            },
            move |this, turned, cx| {
                let Some(flow) = this.flow_of(number) else { return };
                let (i, turn) = match turned {
                    Turned::Began(i) => (i, Turn::AtWork),
                    Turned::Ended(i, turn) => (i, turn),
                };
                if let Some(app) = flow.queue.get_mut(i) {
                    app.turn = turn;
                }
                cx.notify();
            },
            move |this, lefts, cx| {
                this.read_apps(cx);
                this.read_kept(cx);
                let keeps = this.settings.keeps_settings;
                let Some(flow) = this.flow_of(number) else { return };
                let failed: Vec<String> = flow.queue.iter().filter(|q| !matches!(q.turn, Turn::Done { .. })).map(|q| q.name.to_string()).collect();
                let is_all = failed.is_empty();
                match (lefts.is_empty(), is_all) {
                    (true, true) => flow.stage = Stage::NothingLeft,
                    // The list says what happened to each of them.
                    (true, false) => flow.is_over = true,
                    (false, _) => {
                        flow.take(lefts, keeps);
                        flow.stage = Stage::Review;
                        if !is_all {
                            let title = format!("{} not uninstalled", if failed.len() == 1 { "1 app was".into() } else { format!("{} apps were", failed.len()) });
                            this.tell(false, title, format!("Still here: {}.", failed.join(", ")), cx);
                        }
                    }
                }
                cx.notify();
            },
        );
    }

    /// Opens the review of these leftovers.
    pub fn review_of(&mut self, lefts: Vec<Left>, cx: &mut Context<Self>) {
        let name = match lefts.as_slice() {
            [] => return,
            [one] => one.section.app.clone(),
            many => words::count(many.len(), "app"),
        };
        let ids = lefts.iter().map(|l| l.section.id.clone()).collect();
        self.open_flow(name, ids, Stage::Review, lefts, cx);
    }

    pub fn open_waiting(&mut self, number: usize, cx: &mut Context<Self>) {
        if let Some(left) = self.waiting.get(number).and_then(|w| w.left.clone()) {
            self.review_of(vec![*left], cx);
        }
    }

    /// Looks for remains of apps that are gone for a long time.
    pub fn look_for_older(&mut self, cx: &mut Context<Self>) {
        self.go(Route::Leftovers, cx);
        let (number, stop) = self.open_flow("Older apps".into(), vec![], Stage::Looking { files: 0, entries: 0 }, vec![], cx);
        if let Some(flow) = &mut self.flow {
            flow.is_older = true;
        }
        self.work(
            cx,
            move |work| work.look_for_older(&stop),
            move |this, result, cx| {
                let Some(flow) = this.flow_of(number) else { return };
                flow.stage = match result {
                    Ok(Some(left)) => {
                        flow.take(vec![left], false);
                        flow.open.insert((0, engine::Sort::DeadLinks));
                        Stage::Review
                    }
                    Ok(None) => Stage::NothingLeft,
                    Err(why) => Stage::Failed(sentence(&why)),
                };
                cx.notify();
            },
        );
    }

    /// Removes everything that is ticked, or only that of one section.
    pub fn remove_ticked(&mut self, section: Option<usize>, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.flow else { return };
        let is_meant = |i: usize| section.is_none_or(|s| s == i) && !flow.gone.contains_key(&i);
        let wanted: Vec<(usize, Vec<Item>)> = flow.sections.iter().enumerate().filter(|(i, _)| is_meant(*i)).map(|(i, s)| (i, flow.choice.of(s))).filter(|(_, items)| !items.is_empty()).collect();
        flow.sum = Sum { of: wanted.iter().map(|(_, items)| items.len()).sum(), ..Default::default() };
        flow.is_part = section.is_some();
        self.remove_all(wanted, cx);
    }

    fn remove_all(&mut self, wanted: Vec<(usize, Vec<Item>)>, cx: &mut Context<Self>) {
        let of = wanted.iter().map(|(_, items)| items.len()).sum();
        let again = self.sources.clone();
        let Some(flow) = &mut self.flow else { return };
        if of == 0 || flow.lefts.is_empty() {
            return;
        }
        let number = flow.number;
        flow.stage = Stage::Removing { done: 0, of };
        flow.stop = Arc::new(AtomicBool::new(false));
        (flow.stayed, flow.rest) = (vec![], vec![]);
        let (stop, lefts) = (flow.stop.clone(), flow.lefts.clone());
        (self.over, self.notice) = (None, None);
        cx.notify();
        self.work_on(
            cx,
            move |work, tell| work.remove_many(&lefts, wanted, &again, &stop, &|n| tell(n)),
            move |this, done, cx| this.at(number, Stage::Removing { done, of }, cx),
            move |this, out, cx| this.removed(number, out, cx),
        );
    }

    fn removed(&mut self, number: u64, out: Vec<(usize, Removed)>, cx: &mut Context<Self>) {
        self.read_kept(cx);
        // An app without its own uninstaller is gone from the list now.
        if self.flow.as_ref().is_some_and(|f| f.lefts.iter().any(|l| l.remains.is_installed)) {
            self.read_apps(cx);
        }
        let until = until(self.settings.days);
        let Some(flow) = self.flow_of(number) else { return };
        let mut refused = 0;
        for (i, one) in out {
            flow.sum.gone += one.gone;
            flow.sum.bytes += one.bytes;
            refused += one.refused;
            let (n, bytes) = flow.gone.get(&i).copied().unwrap_or_default();
            flow.gone.insert(i, (n + one.gone, bytes + one.bytes));
            flow.undo.entry(i).or_default().extend(one.number);
            let size = |item: &Item| flow.lefts.get(i).and_then(|l| l.remains.found.iter().find(|f| f.item == *item)).map_or(0, |f| f.size.bytes);
            flow.stayed.extend(one.stayed.iter().map(|(item, problem)| Stayed { name: item.to_string().into(), why: problem.sentence().into(), bytes: size(item) }));
            if !one.rest.is_empty() {
                flow.rest.push((i, one.rest));
            }
        }
        let until = flow.undo.values().any(|numbers| !numbers.is_empty()).then_some(until);
        let left: usize = flow.rest.iter().map(|(_, items)| items.len()).sum();
        flow.stage = match () {
            _ if left == 0 && flow.is_part && flow.has_more() => Stage::Review,
            _ if left == 0 => Stage::Done { items: flow.sum.gone, bytes: flow.sum.bytes, until },
            _ if refused == left => Stage::NeedsPermission { gone: flow.sum.gone, left },
            _ => Stage::SomeStayed { gone: flow.sum.gone, of: flow.sum.of, until },
        };
        cx.notify();
    }

    pub fn try_removal_again(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.flow else { return };
        let rest = std::mem::take(&mut flow.rest);
        self.work(cx, |work| work.ask_again(), move |this, (), cx| this.remove_all(rest, cx));
    }

    /// The user does not want to remove any of it, or not the rest.
    pub fn keep_all(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = &self.flow {
            let lefts: Vec<Left> = flow.lefts.iter().enumerate().filter(|(i, _)| !flow.gone.contains_key(i) || flow.rest.iter().any(|(r, _)| r == i)).map(|(_, l)| l.clone()).collect();
            self.work(cx, move |work| lefts.iter().for_each(|l| work.keep_all(l)), |this, (), cx| this.read_kept(cx));
        }
        self.leave_flow(cx);
    }

    /// Closes the last page of a removal. When only one of several apps was done, the
    /// others come next.
    pub fn close_ending(&mut self, cx: &mut Context<Self>) {
        match &mut self.flow {
            Some(flow) if flow.is_part && flow.has_more() => {
                flow.stage = Stage::Review;
                cx.notify();
            }
            _ => self.leave_flow(cx),
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &self.flow else { return };
        flow.stop.store(true, Ordering::Relaxed);
        // Removing and the queue end by themselves, after what they are doing.
        if flow.is_older && matches!(flow.stage, Stage::Looking { .. }) || matches!(flow.stage, Stage::Saving | Stage::Uninstalling { .. }) {
            self.leave_flow(cx);
        }
        cx.notify();
    }

    pub fn try_uninstall_again(&mut self, cx: &mut Context<Self>) {
        let ids = self.flow.as_ref().map(|f| f.ids.clone()).unwrap_or_default();
        self.uninstall(ids, cx);
    }

    pub fn can_go_without(&self, flow: &Flow) -> bool {
        self.work.is_none() || flow.ids.first().and_then(|id| self.find(id)).is_some_and(|l| run::can_go_without(&l.installed))
    }

    pub fn remove_without_uninstaller(&mut self, cx: &mut Context<Self>) {
        let Some(app) = self.flow.as_ref().and_then(|f| f.ids.first()).and_then(|id| self.find(id)).cloned() else { return };
        let (number, _) = self.open_flow(app.app.name.clone(), vec![app.app.id.clone()], Stage::Looking { files: 0, entries: 0 }, vec![], cx);
        self.work(cx, move |work| work.look_without_uninstaller(&app), move |this, ended, cx| this.ended(number, ended, cx));
    }

    pub fn remove_at_restart(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &self.flow else { return };
        let (lefts, rest) = (flow.lefts.clone(), flow.rest.clone());
        self.work(
            cx,
            move |work| work.remove_later(&lefts, &rest),
            |this, result, cx| match result {
                Ok(()) => {
                    this.close_ending(cx);
                    this.tell(true, "They go after the next restart", if this.settings.deletes { "OCD permanently deletes them when you sign in again." } else { "OCD removes them when you sign in again. You can undo that too." }, cx);
                }
                Err(problem) => this.tell(false, "This could not be noted", problem.sentence(), cx),
            },
        );
    }

    pub fn restart_now(&mut self, cx: &mut Context<Self>) {
        self.work(
            cx,
            |_| run::restart(),
            |this, result, cx| {
                if let Err(problem) = result {
                    this.tell(false, "Windows does not restart", problem.sentence(), cx);
                }
            },
        );
    }

    pub fn show_item(&mut self, item: &Item, cx: &mut Context<Self>) {
        let Some(path) = item.path().cloned() else { return };
        self.show_over(None, cx);
        self.work(
            cx,
            move |_| run::show_in_folder(&path),
            |this, result, cx| {
                if let Err(problem) = result {
                    this.tell(false, "The folder could not be opened", problem.sentence(), cx);
                }
            },
        );
    }

    /// Brings these removals back, the newest first.
    fn undo_all(&mut self, mut numbers: Vec<u64>, back: &'static str, done: impl FnOnce(&mut Shell, bool, &mut Context<Shell>) + 'static, cx: &mut Context<Self>) {
        numbers.sort_by_key(|n| std::cmp::Reverse(*n));
        if self.is_undoing || numbers.is_empty() {
            return;
        }
        self.is_undoing = true;
        self.notice = None;
        cx.notify();
        self.work(
            cx,
            move |work| {
                let results: Vec<_> = numbers.into_iter().map(|n| work.undo(n)).collect();
                let failed = results.iter().find_map(|r| r.as_ref().err().map(|p| p.sentence()));
                let stayed: Vec<String> = results.into_iter().flatten().flatten().map(|(item, problem)| format!("{item}. {}", problem.sentence())).collect();
                (failed, stayed)
            },
            move |this, (failed, stayed), cx| {
                this.is_undoing = false;
                this.read_kept(cx);
                this.read_apps(cx);
                match (&failed, stayed.as_slice()) {
                    (Some(why), _) => this.tell(false, "It could not be undone", why.clone(), cx),
                    (None, []) => this.tell(true, back, "Everything is where it was before.", cx),
                    (None, [first, more @ ..]) => {
                        let rest = if more.is_empty() { String::new() } else { format!(" And {} more.", more.len()) };
                        this.tell(false, "Not everything came back", format!("{first}{rest}"), cx);
                    }
                }
                done(this, failed.is_none(), cx);
            },
        );
    }

    pub fn undo(&mut self, number: u64, cx: &mut Context<Self>) {
        let is_old = self.history.iter().any(|p| p.number == number && (p.is_reset || p.is_restore));
        self.undo_all(vec![number], if is_old { "Its old settings are back" } else { "The leftovers are back" }, |_, _, _| {}, cx);
    }

    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        let numbers = self.flow.as_ref().map(|f| f.undo.values().flatten().copied().collect()).unwrap_or_default();
        let done = |this: &mut Shell, is_ok: bool, cx: &mut Context<Shell>| {
            if is_ok {
                let notice = this.notice.take();
                this.leave_flow(cx);
                this.notice = notice;
            }
        };
        self.undo_all(numbers, "The leftovers are back", done, cx);
    }

    pub fn undo_section(&mut self, section: usize, cx: &mut Context<Self>) {
        let numbers = self.flow.as_ref().and_then(|f| f.undo.get(&section)).cloned().unwrap_or_default();
        let done = move |this: &mut Shell, is_ok: bool, cx: &mut Context<Shell>| {
            if let Some(flow) = this.flow.as_mut().filter(|_| is_ok) {
                // It is all back, but the review is settled. It stays as a line without Undo.
                flow.undo.remove(&section);
                flow.back.insert(section);
            }
            cx.notify();
        };
        self.undo_all(numbers, "The leftovers are back", done, cx);
    }

    pub fn forget_entry(&mut self, number: u64, cx: &mut Context<Self>) {
        self.work(cx, move |work| work.drop_line(number), |this, history, cx| {
            this.history = history;
            cx.notify();
        });
    }

    pub fn delete_for_good(&mut self, numbers: Vec<u64>, cx: &mut Context<Self>) {
        self.work(
            cx,
            move |work| work.delete(&numbers),
            |this, left, cx| {
                if !left.is_empty() {
                    let text = "Windows asks for permission before these can go, because all users of this PC share them.";
                    this.tell(false, format!("{} still here", if left.len() == 1 { "1 entry is".into() } else { format!("{} entries are", left.len()) }), text, cx);
                }
                this.read_kept(cx);
            },
        );
    }

    pub fn leave_flow(&mut self, cx: &mut Context<Self>) {
        let from = self.flow.take().map_or(Route::Apps, |f| f.from);
        self.back.pop();
        self.route = from;
        (self.over, self.notice) = (None, None);
        self.scroll.set_offset(Default::default());
        cx.notify();
    }

    pub fn settings_changed(&mut self, before: Settings, cx: &mut Context<Self>) {
        self.use_theme(cx);
        if self.settings.looks_for_updates && !before.looks_for_updates {
            self.news.tried = None;
            self.look_if_due(cx);
        }
        cx.notify();
        let now = self.settings.clone();
        self.work(
            cx,
            move |work| {
                work.shelf.save_settings(&now).map_err(|e| e.to_string())?;
                if now.is_begun && (now.notices != before.notices || !before.is_begun) {
                    watching::set(now.notices).map_err(|p| p.sentence())?;
                }
                work.tidy();
                Ok::<(), String>(())
            },
            |this, result, cx| {
                if let Err(why) = result {
                    // It must show what is true.
                    if let Some(work) = &this.work {
                        this.settings.notices = watching::is_on();
                        _ = work.shelf.save_settings(&this.settings);
                    }
                    this.tell(false, "The setting could not be saved", sentence(&why), cx);
                }
            },
        );
    }

    /// Shows how OCD asks, with an app that does not exist.
    pub fn show_preview(&mut self, cx: &mut Context<Self>) {
        if !self.settings.asks_in_window {
            return crate::small::preview_notification();
        }
        if let Some(old) = self.preview.take() {
            _ = old.update(cx, |_, window, _| window.remove_window());
        }
        let settings = self.settings.clone();
        let small = cx.new(|_| crate::small::Small::preview(settings));
        let opened = crate::open_small(cx, small);
        cx.spawn(async move |this, cx| {
            if let Ok(window) = opened.await {
                _ = this.update(cx, |this, _| this.preview = Some(window));
            }
        })
        .detach();
    }

    /// Closes OCD and everything of it in the background.
    pub fn quit(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let Some(work) = &self.work else { return cx.quit() };
        let is_busy = self.flow.as_ref().is_some_and(|f| is_waiting(&f.stage))
            || self.is_undoing
            || self.is_resetting
            || self.news.is_at_work
            || self.backups.is_at_work();
        if is_busy {
            return self.tell(false, "OCD is still at work", "Quit when it is done, so that nothing stays half finished.", cx);
        }
        work.shelf.save_place(crate::place::now(window));
        self.work(
            cx,
            |_| watching::quit(),
            |this, is_over, cx| {
                if is_over {
                    cx.quit();
                } else {
                    this.tell(false, "OCD still runs in the background", "The part that notices uninstalls did not stop. Try again in a moment.", cx);
                }
            },
        );
    }

    /// The user has answered the first page.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        let before = self.settings.clone();
        self.settings.is_begun = true;
        self.route = Route::Apps;
        self.settings_changed(before, cx);
    }
}

/// How much is gone, over all tries.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sum {
    pub gone: usize,
    pub bytes: u64,
    pub of: usize,
}

impl Flow {
    pub fn new(from: Route, name: SharedString, ids: Vec<String>, stage: Stage) -> Flow {
        Flow {
            from,
            name,
            ids,
            stage,
            queue: vec![],
            sections: vec![],
            lefts: vec![],
            choice: Choice::default(),
            keeps_settings: false,
            open: Default::default(),
            shows_unknown: false,
            gone: Default::default(),
            back: Default::default(),
            stayed: vec![],
            rest: vec![],
            undo: Default::default(),
            sum: Sum::default(),
            is_part: false,
            is_over: false,
            is_older: false,
            stop: Default::default(),
            number: 0,
        }
    }

    pub fn take(&mut self, lefts: Vec<Left>, keeps_settings: bool) {
        self.sections = lefts.iter().map(|l| l.section.clone()).collect();
        self.choice = Choice::suggested(&self.sections, keeps_settings);
        (self.keeps_settings, self.lefts) = (keeps_settings, lefts);
    }

    /// Some apps are not decided yet.
    pub fn has_more(&self) -> bool {
        (0..self.sections.len()).any(|i| !self.gone.contains_key(&i))
    }
}
