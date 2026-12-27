//! Backup and restore: apps with their settings in one file, for a new Windows or
//! another PC.
use crate::act::sentence;
use crate::flow_page::sign_color;
use crate::jobs::Works;
use crate::look::{self, Logo, Mood, body, caption, card, color, icon, logo, message, Quiet as _, strong, subtitle, tick_box};
use crate::newer::{step_text, two_problems};
use crate::other_pages::{part, sentence_day, setting};
use crate::shell::{Shell, Width};
use crate::state::*;
use engine::backup::{self, Brought, Choices, Ended, Made, Making, Opened, Planned, Recent, Restoring, Saved, Way, Wish};
use engine::updates::STOPPED;
use engine::{Again, Listed, Origin, run, words};
use gpui::{AnyElement, Context, Div, IntoElement, PathPromptOptions, SharedString, Window, div, prelude::*, px};
use gpui_winui::common::overlay::FlyoutPlacementMode;
use gpui_winui::icons::glyphs;
use gpui_winui::theme::keys;
use gpui_winui::{Button, CheckBox, InfoBar, MenuFlyout, MenuFlyoutItem, ProgressBar, ProgressRing, ToggleState, ToolTip, ToolTipExt};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the pages about backups know.
#[derive(Default)]
pub struct Backups {
    pub recent: Vec<(Recent, bool)>,
    pub packing: Option<Packing>,
    pub unpacking: Option<Unpacking>,
}

impl Backups {
    pub fn is_at_work(&self) -> bool {
        self.packing.as_ref().is_some_and(Packing::is_at_work) || self.unpacking.as_ref().is_some_and(|u| u.is_at_work)
    }

    /// The work crashed, and never gives a result.
    pub fn broke(&mut self) {
        if let Some(packing) = self.packing.as_mut().filter(|p| p.is_at_work()) {
            packing.stage = Stage::Failed("OCD made a mistake and had to stop this.".into());
        }
        if let Some(unpacking) = &mut self.unpacking {
            unpacking.is_at_work = false;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Choosing,
    AtWork(Making),
    Done(Box<Made>),
    Failed(SharedString),
}

/// The page "Back up".
pub struct Packing {
    pub picked: HashSet<String>,
    pub choices: Choices,
    /// How each app would come back, without copies and with them. Empty until it is
    /// known.
    pub ways: [HashMap<String, Way>; 2],
    /// The apps that go into the file, by id and name, in its order.
    pub apps: Vec<(String, String)>,
    pub stage: Stage,
    pub stop: Arc<AtomicBool>,
}

impl Packing {
    pub fn new(picked: HashSet<String>) -> Packing {
        Packing { picked, choices: Choices::default(), ways: Default::default(), apps: vec![], stage: Stage::Choosing, stop: Arc::default() }
    }

    fn is_at_work(&self) -> bool {
        matches!(self.stage, Stage::AtWork(_))
    }

    fn way(&self, id: &str) -> Option<Way> {
        self.ways[usize::from(self.choices.copies)].get(id).copied()
    }

    /// About how much of this app goes into the file.
    fn bytes(&self, app: &engine::App) -> u64 {
        let program = if self.way(&app.id) == Some(Way::Copied) { app.size.unwrap_or(0) } else { 0 };
        program + if self.choices.data { app.data.unwrap_or(0) } else { 0 }
    }
}

/// How far one app in a backup is.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Ticked(bool),
    Waiting,
    At(Restoring),
    Ended(Ended),
}

/// The page "Restore".
pub struct Unpacking {
    /// Or why it cannot be read.
    pub opened: Result<Opened, String>,
    pub logos: Vec<Option<Logo>>,
    /// The apps, their settings, and the user's own files.
    pub wants: [bool; 3],
    /// By place in the backup.
    pub rows: Vec<Row>,
    pub is_at_work: bool,
    pub stop: Arc<AtomicBool>,
    /// News for an earlier backup is ignored.
    pub number: u64,
}

/// The app comes back by itself, or it is there already, or there is something of it.
fn can_restore(app: &Saved, is_here: bool) -> bool {
    app.has_data || app.has_own || (!is_here && app.is_easy())
}

impl Unpacking {
    pub fn new(opened: Result<Opened, String>, logos: Vec<Option<Logo>>, number: u64) -> Unpacking {
        let rows = opened.iter().flat_map(|o| o.apps.iter().zip(&o.here)).map(|(a, is_here)| Row::Ticked(can_restore(a, *is_here))).collect();
        Unpacking { opened, logos, wants: [true; 3], rows, is_at_work: false, stop: Arc::default(), number }
    }

    fn wish(&self, app: usize) -> Wish {
        let [program, data, own] = self.wants;
        Wish { app, program, data, own }
    }

    /// With the switches as they are now.
    fn brings(&self, i: usize) -> bool {
        let Ok(opened) = &self.opened else { return false };
        let (app, is_here, [program, data, own]) = (&opened.apps[i], opened.here[i], self.wants);
        (program && !is_here && app.is_easy()) || (data && app.has_data) || (own && app.has_own)
    }

    fn ticked(&self) -> Vec<usize> {
        (0..self.rows.len()).filter(|i| self.rows[*i] == Row::Ticked(true) && self.brings(*i)).collect()
    }

    fn bytes(&self, i: usize) -> u64 {
        let Ok(opened) = &self.opened else { return 0 };
        let (app, [program, data, own]) = (&opened.apps[i], self.wants);
        [(program && !opened.here[i], app.program), (data, app.data), (own, app.own)].iter().filter(|(is_on, _)| *is_on).map(|(_, n)| n).sum()
    }
}

/// What to press when OCD cannot do it, and what is behind it.
fn help(app: &Planned) -> (&'static str, Option<(&'static str, String)>) {
    match (&app.again, app.origin, &app.website) {
        (Some(Again::Steam(number)), ..) => ("Install it in Steam", Some(("Open Steam", format!("steam://install/{number}")))),
        (_, Origin::Steam, _) => ("Install it in Steam", Some(("Open Steam", "steam://open/games".into()))),
        (_, Origin::Epic, _) => ("Install it in Epic", Some(("Open Epic", "com.epicgames.launcher://store".into()))),
        (_, _, Some(page)) => ("Get the app from its website", Some(("Open website", page.clone()))),
        _ => ("Get the app where you got it before", None),
    }
}

/// How this app comes back, said while one chooses what goes into the file.
fn way_text(way: Option<Way>, app: &engine::App, has_data: bool) -> String {
    let settings = |rest: &str| if has_data { format!("Its settings come back. {rest}") } else { rest.into() };
    match way {
        None => String::new(),
        Some(Way::Again) if app.origin == Origin::Store => "Comes back from the Store".into(),
        Some(Way::Again) => "OCD installs it again, in its newest version".into(),
        Some(Way::Copied) => "The app itself goes into the file".into(),
        Some(Way::Launcher) => settings(&format!("You install it in {}.", app.origin.name())),
        Some(Way::Yourself) if app.origin == Origin::Preinstalled => settings("Windows brings the app itself."),
        Some(Way::Yourself) => settings("You install the app yourself."),
    }
}

/// Lets something through a few times in a second, however often it is told.
struct Seldom(Mutex<Option<Instant>>);

impl Seldom {
    fn new() -> Seldom {
        Seldom(Mutex::default())
    }

    fn is_time(&self) -> bool {
        let Ok(mut last) = self.0.lock() else { return true };
        let is_time = last.is_none_or(|l| l.elapsed() > Duration::from_millis(80));
        if is_time {
            *last = Some(Instant::now());
        }
        is_time
    }
}

fn file_name(file: &std::path::Path) -> String {
    file.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// One app that can be ticked. It looks like a row of the list of apps.
struct Line {
    id: (&'static str, usize),
    is_ticked: bool,
    /// The box, or how far it is.
    sign: AnyElement,
    logo: AnyElement,
    text: Div,
    button: Option<AnyElement>,
    state: String,
}

impl Line {
    fn draw(self, is_narrow: bool, on_click: impl Fn(&mut Shell, &mut Context<Shell>) + 'static, cx: &mut Context<Shell>) -> AnyElement {
        let this = cx.entity();
        let (fill, over) = (keys::LIST_VIEW_ITEM_BACKGROUND_SELECTED, keys::LIST_VIEW_ITEM_BACKGROUND_SELECTED_POINTER_OVER);
        let mark = div().w(px(3.)).h(px(16.)).rounded(px(1.5)).bg(color(keys::ACCENT_FILL_COLOR_DEFAULT_BRUSH, cx));
        let mark = div().absolute().left_0().top_0().bottom_0().flex().items_center().child(mark);
        let is_ticked = self.is_ticked;
        div()
            .id(self.id)
            .relative()
            .min_h(px(52.))
            .py(px(6.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(16.))
            .rounded(px(4.))
            .when(is_ticked, |d| d.bg(color(fill, cx)).text_color(color(keys::LIST_VIEW_ITEM_FOREGROUND_SELECTED, cx)).child(mark))
            .hover(|s| s.bg(color(if is_ticked { over } else { keys::LIST_VIEW_ITEM_BACKGROUND_POINTER_OVER }, cx)).text_color(color(keys::LIST_VIEW_ITEM_FOREGROUND_POINTER_OVER, cx)))
            // The box has told it already when it was the box.
            .on_click(move |_, _, cx| this.update(cx, |this, cx| on_click(this, cx)))
            .child(div().w(px(20.)).flex_none().flex().justify_center().on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(self.sign))
            .child(self.logo)
            .child(self.text)
            .children(self.button)
            .child(body(self.state, cx).w(px(if is_narrow { 80. } else { 128. } * look::growth())).flex_none().text_right().quietly(cx))
            .into_any_element()
    }
}

impl Shell {
    fn foot(window: &Window, cx: &Context<Self>) -> Div {
        div().flex_none().min_h(px(68.)).px(px(Self::edge(window))).py(px(12.)).flex().items_center().gap(px(8.)).border_t_1().border_color(color(keys::DIVIDER_STROKE_COLOR_DEFAULT_BRUSH, cx))
    }

    fn foot_text(head: String, about: impl Into<SharedString>, cx: &Context<Self>) -> Div {
        div().flex_1().min_w_0().child(strong(head, cx)).child(caption(about, cx))
    }

    pub fn open_address(&mut self, address: String, name: &'static str, cx: &mut Context<Self>) {
        self.work(
            cx,
            move |_| run::show(&address),
            move |this, result, cx| {
                if let Err(problem) = result {
                    this.tell(false, format!("{name} did not work"), format!("Maybe it is not on this PC yet. {}", problem.sentence()), cx);
                }
            },
        );
    }

    // The page itself

    pub fn backup_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (choose, open) = (cx.entity(), cx.entity());
        let is_packing = self.backups.packing.as_ref().is_some_and(Packing::is_at_work);
        let is_unpacking = self.backups.unpacking.as_ref().is_some_and(|u| u.is_at_work);
        let button = Button::new("choose").content(if is_packing { "Show progress" } else { "Choose apps" }).disabled(!self.apps.is_read);
        let button = button.on_click(move |_, _, cx| choose.update(cx, |this, cx| this.start_backup(None, cx)));
        let about = if is_packing { "A backup is being made right now" } else { "Puts apps with their settings into one file" };
        let back_up = setting(glyphs::SAVE, "Back up apps", about, button, cx);
        let button = Button::new("open").content(if is_unpacking { "Show progress" } else { "Open a backup" });
        let button = button.on_click(move |_, _, cx| open.update(cx, |this, cx| if is_unpacking { this.go(Route::Restore, cx) } else { this.choose_backup(cx) }));
        let about = if is_unpacking { "Apps are coming back right now" } else { "Shows what is in the file first. Works on this PC and on any other with OCD." };
        let restore = setting(glyphs::UPDATE_RESTORE, "Restore apps", about, button, cx);
        let intro = "Before you install Windows again, or when you move to another PC: take your apps with you, one of them or all.";
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(body(intro, cx).quietly(cx))
            .child(div().flex().flex_col().gap(px(4.)).child(back_up).child(restore));
        let recent: Vec<AnyElement> = self.backups.recent.iter().enumerate().map(|(i, (one, is_there))| self.recent_card(i, one, *is_there, cx)).collect();
        let none = recent.is_empty();
        content = content.child(part("Your backups", recent, cx).when(none, |d| d.child(caption("The files that you make or open show up here.", cx))));
        let head = self.head("Backup and restore", window, cx);
        let content = self.scrolling("backup", content, window);
        div().size_full().flex().flex_col().child(head).child(content).into_any_element()
    }

    fn recent_card(&self, i: usize, one: &Recent, is_there: bool, cx: &mut Context<Self>) -> AnyElement {
        let about = if is_there {
            let pc = if one.pc.is_empty() { String::new() } else { format!(" on {}", one.pc) };
            format!("{}. Made {}{pc}", words::count_and_size(one.apps, "app", one.bytes), sentence_day(one.made))
        } else {
            "The file is not there any more. Maybe its drive is not connected.".into()
        };
        let name = file_name(&one.file);
        let (this, file) = (cx.entity(), one.file.clone());
        let restore = Button::new("restore").content("Restore").disabled(!is_there || self.backups.unpacking.as_ref().is_some_and(|u| u.is_at_work)).accessibility_label(format!("Restore {name}"));
        let restore = restore.on_click(move |_, _, cx| this.update(cx, |this, cx| this.open_backup(file.clone(), cx)));
        let (show, forget, file, gone) = (cx.entity(), cx.entity(), one.file.clone(), one.file.clone());
        let menu = MenuFlyout::new("backup-menu")
            .placement(FlyoutPlacementMode::BottomEdgeAlignedRight)
            .item(MenuFlyoutItem::new("Show in folder").icon(glyphs::FOLDER_OPEN).disabled(!is_there).on_click(move |_, cx| show.update(cx, |this, cx| this.show_backup(&file, cx))))
            .item(MenuFlyoutItem::new("Remove from this list").icon(glyphs::CANCEL).on_click(move |_, cx| forget.update(cx, |this, cx| this.forget_backup(gone.clone(), cx))));
        let menu = menu.target(|flyout, _, _| {
            let flyout = flyout.clone();
            look::plain_icon_button("backup-more", glyphs::MORE, "More").on_click(move |_, window, cx| flyout.show(window, cx))
        });
        let line = card(cx).id(("backup", i)).min_h(px(68.)).pl(px(16.)).pr(px(8.)).py(px(8.)).flex().items_center().gap(px(8.));
        line.child(div().mr(px(12.)).child(icon(glyphs::PACKAGE, 20.))).child(look::two_lines(name, about, cx)).child(restore).child(menu).into_any_element()
    }

    fn show_backup(&mut self, file: &std::path::Path, cx: &mut Context<Self>) {
        if let Some(path) = file.to_str().and_then(rules::WinPath::parse) {
            self.show_item(&rules::Item::File(path), cx);
        }
    }

    fn forget_backup(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.backups.recent.retain(|(r, _)| r.file != file);
        self.work(cx, move |work| work.shelf.drop_backup(&file), |_, (), _| {});
        cx.notify();
    }

    pub fn read_backups(&mut self, cx: &mut Context<Self>) {
        self.work(cx, |work| work.shelf.backups(), |this, recent, cx| {
            this.backups.recent = recent;
            cx.notify();
        });
    }

    // Making a backup

    /// Opens the page to choose from, with these apps ticked, or all that came later
    /// than Windows.
    pub fn start_backup(&mut self, ids: Option<HashSet<String>>, cx: &mut Context<Self>) {
        if !self.backups.packing.as_ref().is_some_and(Packing::is_at_work) {
            let picked = ids.unwrap_or_else(|| self.apps.all.iter().filter(|a| a.origin != Origin::Preinstalled).map(|a| a.id.clone()).collect());
            self.backups.packing = Some(Packing::new(picked));
            self.apps.needle = SharedString::default();
            self.apps.is_choosing = false;
            self.apps.picked.clear();
            let apps = self.listed.clone();
            self.work(
                cx,
                move |work| [false, true].map(|copies| work.ways_back(&apps, copies)),
                |this, ways, cx| {
                    if let Some(packing) = &mut this.backups.packing {
                        packing.ways = ways;
                    }
                    cx.notify();
                },
            );
        }
        self.go(Route::BackUp, cx);
    }

    /// Asks where to, and makes the file there.
    fn back_up(&mut self, cx: &mut Context<Self>) {
        let Some(packing) = &self.backups.packing else { return };
        let names: Vec<&str> = self.apps.all.iter().filter(|a| packing.picked.contains(&a.id)).map(|a| a.name.as_str()).collect();
        if names.is_empty() {
            return;
        }
        let answer = cx.prompt_for_new_path(&backup::usual_folder(), Some(&backup::usual_name(&names)));
        cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            _ = this.update(cx, |this, cx| match answer {
                Ok(Some(file)) => this.back_up_to(file, cx),
                Ok(None) => {}
                Err(why) => this.tell(false, "Windows did not ask where to save it", sentence(&why.to_string()), cx),
            });
        })
        .detach();
    }

    fn back_up_to(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        // Without its ending, nobody could open it. Windows has not asked about the other
        // name, so nothing may be there.
        let whole = file.with_added_extension(backup::END);
        let file = if file.extension().is_some_and(|e| e.eq_ignore_ascii_case(backup::END)) || whole.exists() { file } else { whole };
        let Some(packing) = self.backups.packing.as_mut().filter(|p| !p.is_at_work()) else { return };
        let apps: Vec<Listed> = self.listed.iter().filter(|l| packing.picked.contains(&l.app.id)).cloned().collect();
        packing.apps = apps.iter().map(|l| (l.app.id.clone(), l.app.name.clone())).collect();
        packing.stage = Stage::AtWork(Making::Looking { done: 0, of: apps.len() });
        packing.stop = Arc::default();
        self.notice = None;
        let (choices, stop) = (packing.choices, packing.stop.clone());
        cx.notify();
        self.work_on(
            cx,
            move |work, tell| {
                let seldom = Seldom::new();
                work.back_up(&apps, choices, &file, &stop, &|step| {
                    if seldom.is_time() {
                        tell(step);
                    }
                })
            },
            |this, step, cx| {
                if let Some(packing) = &mut this.backups.packing {
                    packing.stage = Stage::AtWork(step);
                    cx.notify();
                }
            },
            |this, result, cx| {
                let is_elsewhere = this.route != Route::BackUp;
                let stage = match result {
                    Ok(made) => {
                        if is_elsewhere {
                            this.tell(true, "Your backup is ready", format!("“{}” has {}.", file_name(&made.note.file), words::count_and_size(made.note.apps, "app", made.note.bytes)), cx);
                        }
                        Stage::Done(Box::new(made))
                    }
                    Err(why) if why == STOPPED => Stage::Choosing,
                    Err(why) => {
                        if is_elsewhere {
                            this.tell(false, "There is no backup", sentence(&why), cx);
                        }
                        Stage::Failed(sentence(&why))
                    }
                };
                if let Some(packing) = &mut this.backups.packing {
                    packing.stage = stage;
                }
                this.read_backups(cx);
                cx.notify();
            },
        );
    }

    fn with_packing(&mut self, change: impl FnOnce(&mut Packing), cx: &mut Context<Self>) {
        if let Some(packing) = &mut self.backups.packing {
            change(packing);
        }
        cx.notify();
    }

    pub fn back_up_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(packing) = self.backups.packing.take() else { return div().into_any_element() };
        let head = self.crumbs("Backup and restore", "Back up".into(), window, cx);
        let again = |name: &'static str, cx: &mut Context<Self>| {
            let this = cx.entity();
            Button::new("again").accent().content(name).on_click(move |_, _, cx| this.update(cx, |this, cx| this.with_packing(|p| p.stage = Stage::Choosing, cx))).into_any_element()
        };
        let rest = match &packing.stage {
            Stage::Choosing => self.choosing(&packing, window, cx),
            Stage::AtWork(making) => look::centred(self.packing(&packing, making, cx)).into_any_element(),
            Stage::Done(made) => self.packed(&packing, made, window, cx),
            Stage::Failed(why) => {
                let sign = icon(look::warning(), 40.).foreground(sign_color(Mood::Careful, cx)).into_any_element();
                let button = again("Try again", cx);
                look::centred(message(sign, "There is no backup", why.clone(), vec![button], cx)).into_any_element()
            }
        };
        self.backups.packing = Some(packing);
        div().size_full().flex().flex_col().child(head).child(rest).into_any_element()
    }

    fn choosing(&self, packing: &Packing, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let switch = |id: &'static str, is_on: bool, name: &'static str, act: fn(&mut Choices, bool), cx: &mut Context<Self>| {
            let this = cx.entity();
            look::switch(id).is_on(is_on).accessibility_label(name).on_change(move |on, _, cx| this.update(cx, |this, cx| this.with_packing(|p| act(&mut p.choices, on), cx)))
        };
        let data = switch("data", packing.choices.data, "Settings and sign-ins", |c, on| c.data = on, cx);
        let own = switch("own", packing.choices.own, "Files I made with them", |c, on| c.own = on, cx);
        let copies = switch("copies", packing.choices.copies, "Copies of the apps", |c, on| c.copies = on, cx);
        let what = vec![
            setting(glyphs::CONTACT, "Settings and sign-ins", "Everything the apps keep about you. Without the cache, which they make again.", data, cx),
            setting(glyphs::PICTURE, "Files I made with them", "Such as saved games and recordings in your own folders", own, cx),
            setting(glyphs::ALL_APPS, "Copies of the apps", "Also of those that OCD can install again. Needs no internet later, but makes the file larger.", copies, cx),
        ];
        let is_narrow = Self::width(window) == Width::Narrow;
        let needle = self.apps.needle.trim().to_lowercase();
        let mut shown: Vec<&engine::App> = self.apps.all.iter().filter(|a| needle.is_empty() || a.fits(&needle)).collect();
        shown.sort_by_key(|a| a.name.to_lowercase());
        let (last, first): (Vec<&engine::App>, Vec<&engine::App>) = shown.into_iter().partition(|a| a.origin == Origin::Preinstalled);
        let mut content = div().flex().flex_col().gap(px(24.)).child(part("What goes into the file", what, cx));
        for (name, apps) in [("Your apps", first), ("Came with Windows or the PC", last)] {
            if apps.is_empty() {
                continue;
            }
            let ids: Vec<String> = apps.iter().map(|a| a.id.clone()).collect();
            let ticked = ids.iter().filter(|id| packing.picked.contains(*id)).count();
            let state = match ticked {
                0 => ToggleState::Unchecked,
                n if n == ids.len() => ToggleState::Checked,
                _ => ToggleState::Indeterminate,
            };
            let this = cx.entity();
            let all = CheckBox::new(name).checked(state).accessibility_label(format!("All of “{name}”")).on_change(move |_, _, cx| {
                let ids = ids.clone();
                this.update(cx, |this, cx| {
                    this.with_packing(
                        |p| {
                            if state == ToggleState::Checked {
                                ids.iter().for_each(|id| _ = p.picked.remove(id));
                            } else {
                                p.picked.extend(ids);
                            }
                        },
                        cx,
                    )
                })
            });
            let head = div().mb(px(4.)).pl(px(16.)).flex().items_center().gap(px(16.)).child(tick_box(all)).child(look::section(name, cx)).child(caption(format!("{ticked} of {}", apps.len()), cx));
            let rows: Vec<AnyElement> = apps.iter().enumerate().map(|(i, app)| self.app_line((name, i), app, packing, is_narrow, cx)).collect();
            content = content.child(div().flex().flex_col().gap(px(4.)).child(head).children(rows));
        }
        let page = div().flex_1().min_h_0().w_full().flex().flex_col().child(self.scrolling("back-up", content, window));
        let picked: Vec<&engine::App> = self.apps.all.iter().filter(|a| packing.picked.contains(&a.id)).collect();
        let bytes: u64 = picked.iter().map(|a| packing.bytes(a)).sum();
        let head = match (picked.len(), bytes) {
            (0, _) => "Nothing is ticked".into(),
            (n, 0) => words::count(n, "app"),
            (n, _) => format!("{}, up to {}", words::count(n, "app"), words::size(bytes)),
        };
        let (go, leave) = (cx.entity(), cx.entity());
        let go = Button::new("back-up").accent().disabled(picked.is_empty()).content("Back up").on_click(move |_, _, cx| go.update(cx, |this, cx| this.back_up(cx)));
        let leave = Button::new("leave").content("Cancel").on_click(move |_, _, cx| leave.update(cx, |this, cx| this.go_back(cx)));
        let foot = Self::foot(window, cx).child(Self::foot_text(head, "Close open apps first. Files that are in use cannot always be read.", cx)).child(go).child(leave);
        page.child(foot).into_any_element()
    }

    fn app_line(&self, id: (&'static str, usize), app: &engine::App, packing: &Packing, is_narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let is_ticked = packing.picked.contains(&app.id);
        let turn = |this: &mut Shell, id: &str, cx: &mut Context<Shell>| {
            this.with_packing(
                |p| {
                    if !p.picked.remove(id) {
                        p.picked.insert(id.into());
                    }
                },
                cx,
            )
        };
        let (of_box, of_row) = (app.id.clone(), app.id.clone());
        let tick = CheckBox::new("tick").checked(is_ticked).accessibility_label(app.name.clone()).on_change(move |_, _, cx| this.update(cx, |this, cx| turn(this, &of_box, cx)));
        let about = way_text(packing.way(&app.id), app, packing.choices.data && app.data.is_some_and(|b| b > 0));
        let bytes = packing.bytes(app);
        let line = Line {
            id,
            is_ticked,
            sign: tick_box(tick).into_any_element(),
            logo: logo(self.apps.logos.get(&app.id), 32., cx),
            text: look::two_lines(app.name.clone(), about, cx),
            button: None,
            state: if bytes == 0 { String::new() } else { words::size(bytes) },
        };
        line.draw(is_narrow, move |this, cx| turn(this, &of_row, cx), cx)
    }

    fn packing(&self, packing: &Packing, making: &Making, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let is_stopping = packing.stop.load(Ordering::Relaxed);
        let stop = Button::new("stop").content(if is_stopping { "Stopping" } else { "Stop" }).disabled(is_stopping).on_click(move |_, _, cx| {
            this.update(cx, |this, cx| this.with_packing(|p| p.stop.store(true, Ordering::Relaxed), cx))
        });
        let (head, about, done, of) = match making {
            Making::Looking { done, of } => ("Looking for what belongs to each app".to_string(), format!("{done} of {}", words::count(*of, "app")), *done as f64, *of as f64),
            Making::Saving { app, bytes, of } => {
                let name = packing.apps.get(*app).map_or("your apps", |(_, name)| name);
                (format!("Backing up {name}"), format!("{} of {}", words::size(*bytes), words::size(*of)), *bytes as f64, *of as f64)
            }
        };
        div()
            .w(px(398.))
            .max_w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(20.))
            .child(subtitle(head, cx).text_center())
            .child(ProgressBar::new("packed").w_full().range(0., of.max(1.)).value(done).accessibility_label("Backing up"))
            .child(body(about, cx).quietly(cx))
            .child(stop)
            .child(caption("You can go on with other things in the meantime.", cx))
    }

    /// The file is there. What could not be read is told by app.
    fn packed(&self, packing: &Packing, made: &Made, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (show, done, file) = (cx.entity(), cx.entity(), made.note.file.clone());
        let show = Button::new("show").accent().content("Show in folder").on_click(move |_, _, cx| show.update(cx, |this, cx| this.show_backup(&file, cx)));
        let done = Button::new("done").content("Done").on_click(move |_, _, cx| done.update(cx, |this, cx| this.go_back(cx)));
        let sign = icon(glyphs::COMPLETED, 40.).foreground(sign_color(Mood::Good, cx)).into_any_element();
        let secret = if packing.choices.data { " Your sign-ins are in it and it has no password, so keep it to yourself." } else { "" };
        let text = format!(
            "“{}” has {}. Put it on another drive or in the cloud before you install Windows again. To restore it, open it with OCD.{secret}",
            file_name(&made.note.file),
            words::count_and_size(made.note.apps, "app", made.note.bytes)
        );
        let main = message(sign, "Your backup is ready", text, vec![show.into_any_element(), done.into_any_element()], cx);
        if made.missed.is_empty() {
            return look::centred(main).into_any_element();
        }
        let mut cards: Vec<AnyElement> = Vec::new();
        for (i, (id, name)) in packing.apps.iter().enumerate() {
            let all: Vec<_> = made.missed.iter().filter(|m| m.app == i).collect();
            let Some(first) = all.first() else { continue };
            let one = first.path.rsplit('\\').next().unwrap_or_default();
            let about = if all.len() == 1 { format!("{one}. {}", first.why) } else { format!("{}, such as {one}. {}", words::count(all.len(), "file"), first.why) };
            let line = card(cx).id(("missed", i)).min_h(px(68.)).px(px(16.)).py(px(8.)).flex().items_center().gap(px(16.));
            cards.push(line.child(logo(self.apps.logos.get(id), 32., cx)).child(look::two_lines(name.clone(), about, cx)).into_any_element());
        }
        let content = div().pt(px(48.)).flex().flex_col().gap(px(48.)).child(div().flex().justify_center().child(main)).child(part("Not in the backup", cards, cx));
        self.scrolling("packed", content, window)
    }

    // Restoring one

    pub fn choose_backup(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            _ = this.update(cx, |this, cx| match answer {
                Ok(Some(files)) => {
                    if let Some(file) = files.into_iter().next() {
                        this.open_backup(file, cx);
                    }
                }
                Ok(None) => {}
                Err(why) => this.tell(false, "Windows did not ask for a file", sentence(&why.to_string()), cx),
            });
        })
        .detach();
    }

    /// Opens the page with what is in this file.
    pub fn open_backup(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        if self.backups.unpacking.as_ref().is_some_and(|u| u.is_at_work) {
            return self.go(Route::Restore, cx);
        }
        self.work(
            cx,
            move |work| {
                let mut opened = backup::open(&file);
                let logos = opened.iter_mut().flat_map(|o| std::mem::take(&mut o.logos)).map(|p| p.and_then(Logo::from_picture)).collect::<Vec<_>>();
                if let Ok(o) = &opened {
                    work.shelf.note_backup(Recent { file, made: o.made, pc: o.pc.clone(), apps: o.apps.len(), bytes: o.bytes });
                }
                (opened, logos)
            },
            |this, (opened, logos), cx| {
                this.flows += 1;
                this.backups.unpacking = Some(Unpacking::new(opened, logos, this.flows));
                this.read_backups(cx);
                this.go(Route::Restore, cx);
            },
        );
    }

    fn with_unpacking(&mut self, change: impl FnOnce(&mut Unpacking), cx: &mut Context<Self>) {
        if let Some(unpacking) = &mut self.backups.unpacking {
            change(unpacking);
        }
        cx.notify();
    }

    fn restore_ticked(&mut self, cx: &mut Context<Self>) {
        let Some(unpacking) = self.backups.unpacking.as_mut().filter(|u| !u.is_at_work) else { return };
        let wishes: Vec<Wish> = unpacking.ticked().into_iter().map(|i| unpacking.wish(i)).collect();
        let Ok(opened) = &unpacking.opened else { return };
        let file = opened.file.clone();
        wishes.iter().for_each(|w| unpacking.rows[w.app] = Row::Waiting);
        (unpacking.is_at_work, unpacking.stop) = (true, Arc::default());
        let (stop, number) = (unpacking.stop.clone(), unpacking.number);
        self.notice = None;
        cx.notify();
        self.work_on(
            cx,
            move |work, tell| {
                let seldom = Seldom::new();
                work.restore(&file, &wishes, &stop, &|i, step| {
                    // A file is often there in less time than the window needs to say so.
                    if !matches!(step, Restoring::Copying { .. }) || seldom.is_time() {
                        tell((i, step));
                    }
                })
            },
            move |this, (i, step), cx| {
                let row = match step {
                    // It can be ticked again.
                    Restoring::Ended(Ended::Stopped) => Row::Ticked(true),
                    Restoring::Ended(ended) => Row::Ended(ended),
                    step => Row::At(step),
                };
                if let Some(unpacking) = this.backups.unpacking.as_mut().filter(|u| u.number == number) {
                    unpacking.rows[i] = row;
                    cx.notify();
                }
            },
            move |this, result, cx| {
                if let Some(unpacking) = this.backups.unpacking.as_mut().filter(|u| u.number == number) {
                    unpacking.is_at_work = false;
                    if result.is_err() {
                        unpacking.rows.iter_mut().filter(|r| **r == Row::Waiting).for_each(|r| *r = Row::Ticked(true));
                    }
                }
                if let Err(why) = result {
                    this.tell(false, "Nothing was restored", sentence(&why), cx);
                } else if this.route != Route::Restore {
                    this.tell(true, "The restore has ended", "Open Backup and restore to see how it went.", cx);
                }
                this.read_apps(cx);
                this.read_kept(cx);
                cx.notify();
            },
        );
    }

    fn tick_saved(&mut self, i: usize, cx: &mut Context<Self>) {
        self.with_unpacking(
            |u| {
                let is_free = !u.is_at_work && u.brings(i);
                if let Some(row) = u.rows.get_mut(i).filter(|_| is_free) {
                    match row {
                        Row::Ticked(on) => *on = !*on,
                        Row::Ended(Ended::Failed(_)) => *row = Row::Ticked(true),
                        _ => {}
                    }
                }
            },
            cx,
        );
    }

    pub fn restore_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(unpacking) = self.backups.unpacking.take() else { return div().into_any_element() };
        let head = self.crumbs("Backup and restore", "Restore".into(), window, cx);
        let rest = match &unpacking.opened {
            Ok(opened) => self.opened(&unpacking, opened, window, cx),
            Err(why) => {
                let this = cx.entity();
                let sign = icon(look::warning(), 40.).foreground(sign_color(Mood::Careful, cx)).into_any_element();
                let other = Button::new("other").accent().content("Choose another file").on_click(move |_, _, cx| this.update(cx, |this, cx| this.choose_backup(cx)));
                look::centred(message(sign, "The backup cannot be opened", why.clone(), vec![other.into_any_element()], cx)).into_any_element()
            }
        };
        self.backups.unpacking = Some(unpacking);
        div().size_full().flex().flex_col().child(head).child(rest).into_any_element()
    }

    fn opened(&self, unpacking: &Unpacking, opened: &Opened, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let pc = if opened.pc.is_empty() { String::new() } else { format!(" on {}", opened.pc) };
        let here = match opened.here.iter().filter(|h| **h).count() {
            0 => String::new(),
            n if n == opened.apps.len() => " All of them are on this PC already.".into(),
            1 => " 1 of them is on this PC already.".into(),
            n => format!(" {n} of them are on this PC already."),
        };
        let intro = format!("“{}” has {}. Made {}{pc}.{here}", opened.name, words::count_and_size(opened.apps.len(), "app", opened.bytes), sentence_day(opened.made));
        let mut content = div().flex().flex_col().gap(px(24.)).child(body(intro, cx).quietly(cx));
        if !opened.is_same_windows {
            let text = "Windows locks saved passwords to the PC they were made on, so some apps ask you to sign in again. The file can also bring programs with it. Restore it only if you or somebody you trust has made it.";
            content = content.child(InfoBar::new("other-windows").title("This backup is from another Windows").message(text).closable(false));
        }
        let switch = |i: usize, name: &'static str, cx: &mut Context<Self>| {
            let this = cx.entity();
            look::switch(name).is_on(unpacking.wants[i]).disabled(unpacking.is_at_work).accessibility_label(name).on_change(move |on, _, cx| this.update(cx, |this, cx| this.with_unpacking(|u| u.wants[i] = on, cx)))
        };
        let mut what = Vec::new();
        if opened.apps.iter().zip(&opened.here).any(|(a, is_here)| a.is_easy() && !is_here) {
            what.push(setting(glyphs::ALL_APPS, "The apps", "Only those that are not on this PC", switch(0, "The apps", cx), cx));
        }
        if opened.apps.iter().any(|a| a.has_data) {
            what.push(setting(glyphs::CONTACT, "Settings and sign-ins", "What an app keeps here now goes to the leftover trash, so you can undo it in the history", switch(1, "Settings and sign-ins", cx), cx));
        }
        if opened.apps.iter().any(|a| a.has_own) {
            what.push(setting(glyphs::PICTURE, "Files I made with them", "Files that are here already stay as they are", switch(2, "Files I made with them", cx), cx));
        }
        if !what.is_empty() {
            content = content.child(part("What comes back", what, cx));
        }
        let is_narrow = Self::width(window) == Width::Narrow;
        let rows: Vec<AnyElement> = (0..opened.apps.len()).map(|i| self.saved_line(i, unpacking, opened, is_narrow, cx)).collect();
        content = content.child(div().flex().flex_col().gap(px(4.)).child(div().mb(px(4.)).child(look::section("Apps in this backup", cx))).children(rows));
        let page = div().flex_1().min_h_0().w_full().flex().flex_col().child(self.scrolling("restore", content, window));
        page.child(self.restore_foot(unpacking, window, cx)).into_any_element()
    }

    fn saved_line(&self, i: usize, unpacking: &Unpacking, opened: &Opened, is_narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let (app, is_here, row) = (&opened.apps[i], opened.here[i], &unpacking.rows[i]);
        let (planned, [program, data, _]) = (&app.app, unpacking.wants);
        let brings = unpacking.brings(i);
        let needs_help = !is_here && !app.is_easy();
        let odd = planned.odd_package().filter(|_| program && !is_here && !app.has_program).map(|p| format!(", as {p}")).unwrap_or_default();
        let idle = || match (is_here, program) {
            (true, _) if data && app.has_data => "Is on this PC already. Its settings are replaced.".to_string(),
            (true, _) if brings => "Is on this PC already. Only your files come back.".into(),
            (true, _) => "Is on this PC already, and there is nothing else to bring back".into(),
            (false, _) if needs_help && brings => format!("Its settings come back. {}.", help(planned).0),
            (false, _) if needs_help => format!("{}.", help(planned).0),
            (false, false) if brings => "Without the app itself".into(),
            (false, false) => "Nothing else is in the backup".into(),
            (false, true) if app.has_program => "The app itself is in the backup".into(),
            (false, true) if matches!(planned.again, Some(Again::Store(_))) => "Comes from the Store".into(),
            (false, true) => format!("OCD installs its newest version{odd}"),
        };
        let stayed = |brought: &Brought| match brought.stayed.as_slice() {
            [] => String::new(),
            [(what, why)] => format!(" {what} did not come back. {}", why.sentence()),
            [(what, why), more @ ..] => format!(" {} did not come back, such as {what}. {}", words::count(more.len() + 1, "thing"), why.sentence()),
        };
        let (about, is_bad, state) = match row {
            Row::Ticked(_) => {
                let bytes = unpacking.bytes(i);
                (idle(), false, if bytes == 0 || !brings { String::new() } else { words::size(bytes) })
            }
            Row::Waiting => (idle(), false, "Waiting".into()),
            Row::At(Restoring::Copying { bytes, of }) => (idle(), false, format!("Copying, {} %", (bytes * 100).checked_div(*of).unwrap_or(0))),
            Row::At(Restoring::Installing(step)) => (idle(), false, step_text(*step)),
            Row::At(Restoring::Ended(ended)) | Row::Ended(ended) => match ended {
                Ended::Done { needs_restart: true, brought } => (format!("Works after Windows has restarted.{}", stayed(brought)), false, "Is back".into()),
                Ended::Done { brought, .. } => (stayed(brought).trim().to_string(), false, "Is back".into()),
                Ended::SettingsOnly { brought } => (format!("{}.{}", help(planned).0, stayed(brought)), false, "Settings are back".into()),
                Ended::Failed(why) => (why.clone(), true, "Not restored".into()),
                Ended::Stopped => (idle(), false, String::new()),
            },
        };
        let is_ticked = brings && matches!(row, Row::Ticked(true) | Row::Waiting | Row::At(_));
        let sign = match row {
            Row::At(_) => ProgressRing::new("restoring").size(px(20.)).accessibility_label(format!("Restoring {}", planned.name)).into_any_element(),
            Row::Ended(Ended::Done { .. } | Ended::SettingsOnly { .. }) => icon(glyphs::COMPLETED, 20.).foreground(sign_color(Mood::Good, cx)).into_any_element(),
            _ => {
                let this = cx.entity();
                let tick = CheckBox::new("tick").checked(is_ticked).disabled(unpacking.is_at_work || !brings).accessibility_label(planned.name.clone());
                tick_box(tick.on_change(move |_, _, cx| this.update(cx, |this, cx| this.tick_saved(i, cx)))).into_any_element()
            }
        };
        // The Store may want to ask something that only its own window can.
        let button = match (row, &planned.again) {
            (Row::Ended(Ended::Failed(_)), Some(Again::Store(family))) => Some(("Open Store", run::store_page(family))),
            _ if needs_help => help(planned).1,
            _ => None,
        };
        let button = button.map(|(name, address)| {
            let (this, shown) = (cx.entity(), address.clone());
            let button = Button::new("get").content(name).accessibility_label(format!("{name} for {}", planned.name));
            // A file can say anything, so one can see first where it leads.
            button.on_click(move |_, _, cx| this.update(cx, |this, cx| this.open_address(address.clone(), name, cx))).tool_tip("where", ToolTip::new(shown)).into_any_element()
        });
        let picture = unpacking.logos.get(i).and_then(Option::as_ref);
        let line = Line { id: ("saved", i), is_ticked, sign, logo: logo(picture, 32., cx), text: two_problems(planned.name.clone(), about, is_bad, cx), button, state };
        line.draw(is_narrow, move |this, cx| this.tick_saved(i, cx), cx)
    }

    fn restore_foot(&self, unpacking: &Unpacking, window: &Window, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let count = |is: fn(&Row) -> bool| unpacking.rows.iter().filter(|r| is(r)).count();
        let bar = Self::foot(window, cx);
        if unpacking.is_at_work {
            let is_stopping = unpacking.stop.load(Ordering::Relaxed);
            let stop = Button::new("stop").content(if is_stopping { "Stopping" } else { "Stop" }).disabled(is_stopping);
            let stop = stop.on_click(move |_, _, cx| this.update(cx, |this, cx| this.with_unpacking(|u| u.stop.store(true, Ordering::Relaxed), cx)));
            let left = count(|r| matches!(r, Row::Waiting | Row::At(_)));
            return bar.child(Self::foot_text(format!("Restoring, {left} to go"), "You can go on with other things in the meantime.", cx)).child(stop);
        }
        let ticked = unpacking.ticked();
        let bytes: u64 = ticked.iter().map(|i| unpacking.bytes(*i)).sum();
        let done = count(|r| matches!(r, Row::Ended(Ended::Done { .. } | Ended::SettingsOnly { .. })));
        let failed = count(|r| matches!(r, Row::Ended(Ended::Failed(_))));
        let is_over = ticked.is_empty() && done + failed > 0;
        let restored = |n: usize| format!("{} restored", words::count(n, "app"));
        let (head, about) = match (ticked.len(), done, failed) {
            (0, 0, 0) => ("Nothing is ticked".into(), "Tick what should come back"),
            (0, n, 0) => (restored(n), "You find them in the Start menu. The settings from before are in the history."),
            (0, n, f) => (format!("{}, {f} not", restored(n)), "The reason is below each name"),
            (n, ..) => (words::count_and_size(n, "app", bytes), "One after the other. The licences of their makers apply."),
        };
        let go = cx.entity();
        let go = Button::new("restore").accent().disabled(ticked.is_empty()).content("Restore").on_click(move |_, _, cx| go.update(cx, |this, cx| this.restore_ticked(cx)));
        let leave = Button::new("leave").content(if is_over { "Done" } else { "Cancel" }).on_click(move |_, _, cx| this.update(cx, |this, cx| this.go_back(cx)));
        bar.child(Self::foot_text(head, about, cx)).when(!is_over, |b| b.child(go)).child(leave)
    }
}

/// So that a wrong file says the same everywhere.
#[cfg(feature = "show")]
pub fn unreadable() -> Unpacking {
    Unpacking::new(Err(backup::NOT_A_BACKUP.into()), vec![], 0)
}
