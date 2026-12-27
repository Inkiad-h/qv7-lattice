//! The small window at the bottom right. It asks about the leftovers of apps that
//! were uninstalled somewhere else, and removes them if the user wants that.
use crate::jobs::Works;
use crate::look::{self, Logo, body, card, color, icon, logo, Quiet as _};
use crate::state::{Settings, Theme};
use crate::{badge, place};
use engine::review::Tick;
use engine::work::{Removed, until};
use engine::{Again, Choice, Day, Group, Left, Line, Section, Sort, Work, picture, run, words};
use gpui::{AnyElement, App, Bounds, Context, Div, IntoElement, Pixels, Render, SharedString, Task, Window, canvas, div, prelude::*, px};
use gpui_winui::icons::glyphs;
use gpui_winui::theme::keys;
use gpui_winui::{Button, CheckBox, HyperlinkButton, ProgressBar, RequestedTheme, TitleBar, ToggleState, set_requested_theme};
use rules::Item;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const WIDTH: f32 = 480.;
const EDGE: f32 = 12.;
const SECOND: Duration = Duration::from_secs(1);
/// How often to look whether another app has joined.
const LOOK: Duration = Duration::from_secs(4);
/// While something is removed or brought back. Quitting waits for that.
static IS_AT_WORK: AtomicBool = AtomicBool::new(false);
/// How long the last page stays.
const GOODBYE: u32 = 10;

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Ask,
    Removing { done: usize, of: usize },
    Done { items: usize, bytes: u64, until: Option<Day> },
    SomeStayed { gone: usize, of: usize, bytes: u64, why: SharedString },
    /// Brought back, or put off until the next restart.
    Said { mood: look::Mood, head: SharedString, text: SharedString },
}

#[derive(Default)]
pub struct Small {
    pub work: Option<Arc<Work>>,
    pub lefts: Vec<Left>,
    pub sections: Vec<Section>,
    pub logos: HashMap<String, Logo>,
    pub choice: Choice,
    pub keeps_settings: bool,
    pub settings: Settings,
    pub page: Option<Page>,
    /// It only shows how OCD asks, with an app that does not exist.
    pub is_preview: bool,
    /// What could not go, by section.
    rest: Vec<(usize, Vec<Item>)>,
    undo: Vec<u64>,
    stop: Arc<AtomicBool>,
    /// How often a key was pressed.
    keys: u32,
    height: Pixels,
    clock: Option<Task<()>>,
}

/// Ends this program when the user quits OCD. What it asked about waits on the
/// Leftovers page.
#[cfg_attr(feature = "show", expect(dead_code))]
pub fn listen_for_quit() {
    let Some(stop) = win::wait::Event::new(Some(&engine::watching::small_stop())) else { return };
    std::thread::spawn(move || {
        while !stop.wait(Duration::from_secs(3600)) {}
        while IS_AT_WORK.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
        std::process::exit(0);
    });
}

impl Works for Small {
    fn engine(&self) -> Option<Arc<Work>> {
        self.work.clone()
    }

    fn broke(&mut self, cx: &mut Context<Self>) {
        IS_AT_WORK.store(false, Ordering::SeqCst);
        let text = "OCD made a mistake and had to stop this. The leftovers wait in the OCD window.";
        self.page = Some(Page::Said { mood: look::Mood::Bad, head: "Something went wrong here".into(), text: text.into() });
        cx.notify();
    }
}

/// An app that does not exist.
fn example() -> Section {
    let line = |sort: Sort, n: usize, bytes: u64| Line {
        item: Item::Folder(rules::WinPath::parse(&format!(r"C:\Example\{}\{n}", sort.name())).expect("a plain path")),
        sort,
        name: format!("{} {n}", sort.name()),
        why: String::new(),
        signs: vec![],
        bytes,
        ticked: true,
        may_go: true,
        can_come_back: true,
    };
    let group = |sort, n: usize, bytes: u64| Group { sort, lines: (0..n).map(|i| line(sort, i, bytes / n as u64)).collect() };
    let safe = vec![group(Sort::Program, 14, 180 << 20), group(Sort::Settings, 5, 42 << 20), group(Sort::Shortcuts, 3, 0)];
    Section { id: "example".into(), app: "Example app".into(), safe, ..Default::default() }
}

/// Shows a notification like the real one, about an app that does not exist.
pub fn preview_notification() {
    std::thread::spawn(|| _ = engine::notify::ask("Example app left something behind", "This is only a preview. A real one tells how much was left, and removes nothing until you say so."));
}

fn items(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

impl Small {
    /// Asks about these. Other apps may join later.
    pub fn ask(&mut self, work: Arc<Work>, lefts: Vec<Left>, cx: &mut Context<Self>) {
        self.settings = work.shelf.settings();
        self.keeps_settings = self.settings.keeps_settings;
        self.work = Some(work);
        self.page = Some(Page::Ask);
        self.take(lefts, cx);
        self.look_for_more(cx);
    }

    /// Goes on with what waited for the restart.
    pub fn go_on(&mut self, work: Arc<Work>, lefts: Vec<Left>, wanted: Vec<(usize, Vec<Item>)>, cx: &mut Context<Self>) {
        self.settings = work.shelf.settings();
        self.work = Some(work);
        self.take(lefts, cx);
        self.remove(wanted, cx);
    }

    /// How the window looks when an app has left something behind.
    pub fn preview(settings: Settings) -> Small {
        let sections = vec![example()];
        let choice = Choice::suggested(&sections, settings.keeps_settings);
        Small { sections, choice, keeps_settings: settings.keeps_settings, settings, page: Some(Page::Ask), is_preview: true, ..Small::default() }
    }

    fn take(&mut self, lefts: Vec<Left>, cx: &mut Context<Self>) {
        let ids: Vec<String> = lefts.iter().map(|l| l.section.id.clone()).collect();
        let new: Vec<Section> = lefts.iter().map(|l| l.section.clone()).collect();
        self.lefts.extend(lefts);
        // What the user has chosen for the others stays as it is.
        self.choice.ticked.extend(Choice::suggested(&new, self.keeps_settings).ticked);
        self.sections.extend(new);
        self.work(
            cx,
            move |work| ids.into_iter().filter_map(|id| Some((id.clone(), Logo::from_picture(picture::kept(&id, &work.shelf)?)?))).collect::<Vec<_>>(),
            |this, logos, cx| {
                this.logos.extend(logos);
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Another app that is uninstalled in the meantime joins this window.
    fn look_for_more(&mut self, cx: &mut Context<Self>) {
        let newest = self.lefts.iter().map(|l| l.made).max().unwrap_or(0);
        self.clock = Some(cx.spawn(async move |this, cx| {
            let mut newest = newest;
            loop {
                cx.background_executor().timer(LOOK).await;
                let Ok(Some(work)) = this.update(cx, |this, _| this.work.clone().filter(|_| this.page == Some(Page::Ask))) else { return };
                let more: Vec<Left> = cx.background_executor().spawn(async move { work.waiting().into_iter().filter(|l| l.made > newest).collect() }).await;
                newest = more.iter().map(|l| l.made).max().unwrap_or(newest);
                let is_open = this.update(cx, |this, cx| {
                    if !more.is_empty() && this.page == Some(Page::Ask) {
                        this.take(more, cx);
                    }
                });
                if is_open.is_err() {
                    return;
                }
            }
        }));
    }

    fn remove_ticked(&mut self, cx: &mut Context<Self>) {
        if self.is_preview {
            let text = "This app does not exist, so nothing was removed. With a real one, its leftovers would go now.";
            self.page = Some(Page::Said { mood: look::Mood::Good, head: "That was the preview".into(), text: text.into() });
            return cx.notify();
        }
        let wanted = self.sections.iter().enumerate().map(|(i, s)| (i, self.choice.of(s))).filter(|(_, items)| !items.is_empty()).collect();
        self.remove(wanted, cx);
    }

    fn remove(&mut self, wanted: Vec<(usize, Vec<Item>)>, cx: &mut Context<Self>) {
        let of = wanted.iter().map(|(_, items)| items.len()).sum();
        IS_AT_WORK.store(self.work.is_some(), Ordering::SeqCst);
        self.page = Some(Page::Removing { done: 0, of });
        self.clock = None;
        self.stop = Arc::default();
        cx.notify();
        let (lefts, stop) = (self.lefts.clone(), self.stop.clone());
        self.work_on(
            cx,
            move |work, tell| {
                let sources: HashMap<String, Again> = work.shelf.sources();
                work.remove_many(&lefts, wanted, &sources, &stop, &|n| tell(n))
            },
            move |this, done, cx| {
                this.page = Some(Page::Removing { done, of });
                cx.notify();
            },
            move |this, out, cx| this.removed(of, out, cx),
        );
    }

    fn removed(&mut self, of: usize, out: Vec<(usize, Removed)>, cx: &mut Context<Self>) {
        IS_AT_WORK.store(false, Ordering::SeqCst);
        let (gone, bytes) = out.iter().fold((0, 0), |(n, b), (_, r)| (n + r.gone, b + r.bytes));
        let why = out.iter().flat_map(|(_, r)| &r.stayed).map(|(_, problem)| problem.sentence()).next();
        self.undo.extend(out.iter().filter_map(|(_, r)| r.number));
        self.rest = out.into_iter().filter(|(_, r)| !r.rest.is_empty()).map(|(i, r)| (i, r.rest)).collect();
        if self.rest.is_empty() {
            self.page = Some(Page::Done { items: gone, bytes, until: (!self.undo.is_empty()).then(|| until(self.settings.days)) });
            self.say_goodbye(cx);
        } else {
            let why = why.unwrap_or_else(|| "You stopped it.".into());
            self.page = Some(Page::SomeStayed { gone, of, bytes, why: why.into() });
        }
        cx.notify();
    }

    /// Closes the window by itself. The time stops while somebody looks at it.
    fn say_goodbye(&mut self, cx: &mut Context<Self>) {
        if self.work.is_none() || run::is_read_aloud() {
            return;
        }
        self.clock = Some(cx.spawn(async move |this, cx| {
            let (mut left, mut known) = (GOODBYE, 0);
            while left > 0 {
                cx.background_executor().timer(SECOND).await;
                let Ok(keys) = this.update(cx, |this, _| this.keys) else { return };
                if keys != known {
                    (left, known) = (GOODBYE, keys);
                } else if !run::is_pointed_at() {
                    left -= 1;
                }
            }
            cx.update(|cx| cx.quit());
        }));
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        self.clock = None;
        let numbers = std::mem::take(&mut self.undo);
        IS_AT_WORK.store(self.work.is_some(), Ordering::SeqCst);
        self.work(
            cx,
            move |work| numbers.into_iter().rev().map(|n| work.undo(n)).find_map(|r| match r {
                Ok(stayed) => stayed.first().map(|(item, problem)| format!("{item}. {}", problem.sentence())),
                Err(problem) => Some(problem.sentence()),
            }),
            |this, problem, cx| {
                IS_AT_WORK.store(false, Ordering::SeqCst);
                this.page = Some(match problem {
                    None => Page::Said { mood: look::Mood::Good, head: "The leftovers are back".into(), text: "Everything is where it was before.".into() },
                    Some(why) => Page::Said { mood: look::Mood::Careful, head: "Not everything came back".into(), text: format!("{why} The history in OCD has more.").into() },
                });
                this.say_goodbye(cx);
                cx.notify();
            },
        );
    }

    fn at_restart(&mut self, cx: &mut Context<Self>) {
        let (lefts, rest) = (self.lefts.clone(), self.rest.clone());
        IS_AT_WORK.store(self.work.is_some(), Ordering::SeqCst);
        self.work(
            cx,
            move |work| work.remove_later(&lefts, &rest),
            |this, result, cx| {
                IS_AT_WORK.store(false, Ordering::SeqCst);
                this.page = Some(match result {
                    Ok(()) => Page::Said { mood: look::Mood::Good, head: "They go after the next restart".into(), text: "OCD removes them when you sign in again.".into() },
                    Err(problem) => Page::Said { mood: look::Mood::Careful, head: "This could not be noted".into(), text: problem.sentence().into() },
                });
                this.say_goodbye(cx);
                cx.notify();
            },
        );
    }

    /// Opens the large window at the review of these apps.
    fn show_all(&mut self, cx: &mut Context<Self>) {
        if self.is_preview {
            let text = "With a real app, OCD would open now and show you every leftover.";
            self.page = Some(Page::Said { mood: look::Mood::Good, head: "That was the preview".into(), text: text.into() });
            return cx.notify();
        }
        let mut files: Vec<_> = self.lefts.iter().map(|l| l.file().to_path_buf()).collect();
        files.dedup();
        let started = std::env::current_exe().and_then(|p| std::process::Command::new(p).arg("--show").args(files).spawn());
        if started.is_ok() {
            cx.quit();
        }
    }

    fn act(cx: &mut Context<Self>, id: &'static str, text: impl Into<SharedString>, act: fn(&mut Small, &mut Context<Small>)) -> Button {
        let this = cx.entity();
        Button::new(id).content(text.into()).on_click(move |_, _, cx| this.update(cx, act))
    }

    /// Closes this window. A preview belongs to the large one, which stays.
    fn leave(&self, id: &'static str, text: &'static str) -> Button {
        let is_preview = self.is_preview;
        Button::new(id).content(text).on_click(move |_, window, cx| if is_preview { window.remove_window() } else { cx.quit() })
    }

    /// One or two buttons that share the width of the strip below. Large text
    /// needs the whole width for each.
    fn buttons(all: Vec<Button>, cx: &App) -> Div {
        let is_large = look::growth() > 1.1;
        div()
            .px(px(24.))
            .py(px(16.))
            .flex()
            .when(is_large, |d| d.flex_col())
            .gap(px(8.))
            .bg(color(keys::LAYER_FILL_COLOR_DEFAULT_BRUSH, cx))
            .border_t_1()
            .border_color(color(keys::CARD_STROKE_COLOR_DEFAULT_BRUSH, cx))
            .children(all.into_iter().map(|b| if is_large { div().w_full() } else { div().flex_1().min_w_0() }.child(b.w_full())))
    }

    /// A picture of 48 by 48, a title, and a sentence.
    fn head(sign: Option<AnyElement>, head: impl Into<SharedString>, text: impl Into<SharedString>, cx: &App) -> Div {
        let text = div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(look::subtitle(head, cx)).child(body(text, cx).quietly(cx));
        div().flex().items_center().gap(px(16.)).children(sign.map(|s| div().flex_none().child(s))).child(text)
    }

    /// The logo when it is about one app.
    fn logo(&self, cx: &App) -> Option<AnyElement> {
        let [one] = self.sections.as_slice() else { return None };
        Some(logo(self.logos.get(&one.id), 48., cx).into_any_element())
    }

    fn name(&self) -> String {
        match self.sections.as_slice() {
            [one] => one.app.clone(),
            many => words::count(many.len(), "app"),
        }
    }

    fn asking(&self, cx: &mut Context<Self>) -> (Div, Vec<Button>) {
        let lines = || self.sections.iter().flat_map(Section::offered);
        let (count, bytes) = self.choice.total(lines());
        let all = lines().count();
        let undo = if self.settings.deletes { "They are permanently deleted, you cannot undo this.".to_string() } else { format!("You can undo this for {} days.", self.settings.days) };
        let could_go = Choice::suggested(&self.sections, self.keeps_settings).total(lines()).0;
        let about = match count {
            0 if could_go > 0 => "Nothing is ticked.".into(),
            0 if lines().any(|l| l.ticked) => "Only its settings and sign-ins are left, and they stay.".into(),
            0 => format!("{}. OCD is not sure about them, so please look first.", items(all)),
            _ if bytes == 0 => format!("{}. {undo}", items(count)),
            _ => format!("{}, {}. {undo}", items(count), words::size(bytes)),
        };
        let mut out = div().flex().flex_col().gap(px(16.)).child(Self::head(self.logo(cx), format!("{} left something behind", self.name()), about, cx));
        if let [one] = self.sections.as_slice() {
            if one.offered().any(|l| l.sort == Sort::Settings) {
                out = out.child(self.keep_card(cx));
            }
        } else {
            let rows: Vec<Div> = self.sections.iter().enumerate().map(|(n, s)| self.row(n, s, cx)).collect();
            out = out.child(gpui_winui::ScrollView::new("apps").max_h(px(240.)).w_full().child(div().children(rows)));
        }
        let this = cx.entity();
        let link = HyperlinkButton::new("all").content("See all leftovers").on_click(move |_, _, cx| this.update(cx, |this, cx| this.show_all(cx)));
        let go = if count == 0 {
            Self::act(cx, "look", "See leftovers", Self::show_all)
        } else {
            let text = format!("Remove {}", words::count(count, "leftover"));
            let go = Self::act(cx, "remove", text.clone(), Self::remove_ticked);
            let needs_admin = lines().any(|l| self.choice.has(l) && engine::needs_admin(&l.item));
            if needs_admin { go.content(look::icon_and_text(glyphs::SHIELD, text.clone())).accessibility_label(text) } else { go }
        };
        // Closing it means the same. They wait on their page.
        let later = self.leave("later", "Not now");
        (out.child(div().flex().ml(px(-12.)).child(link)), vec![go.accent(), later])
    }

    /// One of several apps, which can stay out of it.
    fn row(&self, number: usize, section: &Section, cx: &mut Context<Self>) -> Div {
        let alone = std::slice::from_ref(section);
        let could_go = Choice::suggested(alone, self.keeps_settings);
        let (n, bytes) = could_go.total(section.offered());
        let what = if n == 0 { "Look first. OCD is not sure about them.".into() } else { words::count_and_size(n, "leftover", bytes) };
        let state = self.choice.state(section.offered().filter(|l| could_go.has(l)));
        let this = cx.entity();
        let tick = CheckBox::new(("app", number)).checked(if state == Tick::All { ToggleState::Checked } else { ToggleState::Unchecked }).disabled(n == 0);
        let tick = tick.accessibility_label(section.app.clone()).accessibility_description(what.clone()).on_change(move |on, _, cx| {
            this.update(cx, |this, cx| {
                if on == ToggleState::Checked {
                    this.choice.ticked.extend(could_go.ticked.iter().cloned());
                } else {
                    could_go.ticked.iter().for_each(|i| _ = this.choice.ticked.remove(i));
                }
                cx.notify();
            });
        });
        let text = look::two_lines(section.app.clone(), what, cx);
        div().h(look::tall(48., 2.)).flex().items_center().gap(px(12.)).child(logo(self.logos.get(&section.id), 32., cx)).child(text).child(div().flex_none().w(px(20.)).child(tick))
    }

    fn keep_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let switch = look::switch("keep").is_on(self.keeps_settings).accessibility_label("Keep my settings and sign-ins").on_change(move |on, _, cx| {
            this.update(cx, |this, cx| {
                this.keeps_settings = on;
                this.choice.keep_settings(&this.sections, on);
                cx.notify();
            })
        });
        let text = div().flex_1().min_w_0().child(body("Keep my settings and sign-ins", cx)).child(look::caption("If you want to install it again", cx));
        card(cx).min_h(px(68.)).px(px(16.)).py(px(12.)).flex().items_center().gap(px(16.)).child(icon(glyphs::CONTACT, 20.)).child(text).child(switch).into_any_element()
    }

    fn sign(mood: look::Mood, cx: &App) -> Option<AnyElement> {
        Some(icon(mood.glyph(), 48.).foreground(crate::flow_page::sign_color(mood, cx)).into_any_element())
    }

    /// What is on the page, and the buttons below it.
    fn page(&self, cx: &mut Context<Self>) -> (Div, Vec<Button>) {
        let close = |name: &'static str| self.leave("close", name);
        match self.page.clone().unwrap_or(Page::Ask) {
            Page::Ask => self.asking(cx),
            Page::Removing { done, of } => {
                let bar = ProgressBar::new("removed").w_full().range(0., of.max(1) as f64).value(done as f64).accessibility_label("Removing");
                let is_stopping = self.stop.load(Ordering::Relaxed);
                let stop = Self::act(cx, "stop", "Stop", |this, cx| {
                    this.stop.store(true, Ordering::Relaxed);
                    cx.notify();
                });
                let head = Self::head(self.logo(cx), format!("Removing {}", words::count(of, "leftover")), format!("{done} of {of}"), cx);
                (div().flex().flex_col().gap(px(16.)).child(head).child(bar), vec![stop.disabled(is_stopping)])
            }
            Page::Done { items, bytes, until } => {
                let size = if bytes == 0 { String::new() } else { format!(", {}", words::size(bytes)) };
                let (are, apps) = if self.sections.len() == 1 { ("is", "the app itself") } else { ("are", "the apps themselves") };
                let count = words::count(items, "leftover");
                let (text, buttons) = match until {
                    Some(until) => (
                        format!("{count} removed{size}. Until {}, Undo brings them back, but not {apps}.", until.long()),
                        vec![close("Done").accent(), Self::act(cx, "undo", "Undo", Self::undo)],
                    ),
                    None => (format!("{count} permanently deleted{size}."), vec![close("Done").accent()]),
                };
                (Self::head(Self::sign(look::Mood::Good, cx), format!("{} {are} gone", self.name()), text, cx), buttons)
            }
            Page::SomeStayed { gone, of, bytes: _, why } => {
                let left = of - gone;
                let text = format!("{why} {} can go at the next restart.", if left == 1 { "It" } else { "They" });
                let this = cx.entity();
                let link = HyperlinkButton::new("see").content(format!("See the {}", items(left))).on_click(move |_, _, cx| this.update(cx, |this, cx| this.show_all(cx)));
                let buttons = vec![Self::act(cx, "restart", "Remove at next restart", Self::at_restart).accent(), close("Close")];
                let head = Self::head(Self::sign(look::Mood::Careful, cx), format!("{gone} of {} removed", words::count(of, "leftover")), text, cx);
                (div().flex().flex_col().gap(px(16.)).child(head).child(div().flex().ml(px(-12.)).child(link)), buttons)
            }
            Page::Said { mood, head, text } => (Self::head(Self::sign(mood, cx), head, text, cx), vec![close("Close").accent()]),
        }
    }

    pub fn use_theme(&self, cx: &mut App) {
        set_requested_theme(
            match self.settings.theme {
                Theme::Windows => RequestedTheme::Default,
                Theme::Light => RequestedTheme::Light,
                Theme::Dark => RequestedTheme::Dark,
            },
            cx,
        );
    }
}

impl Render for Small {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (content, buttons) = self.page(cx);
        let this = cx.entity();
        // The window is as high as what is in it.
        let measure = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, (), window, cx| {
                let height = bounds.size.height;
                this.update(cx, |this, _| {
                    if (this.height - height).abs() > px(0.5) {
                        this.height = height;
                        window.on_next_frame(move |window, cx| place::put_in_corner(window, WIDTH, f32::from(height), EDGE, cx));
                    }
                })
            },
        );
        let this = cx.entity();
        div().size_full().child(
            div()
                .id("small")
                .relative()
                .w_full()
                .capture_key_down(move |_, _, cx| this.update(cx, |this, _| this.keys += 1))
                .child(TitleBar::new("small-title").window_title_bar(true).title(engine::NAME).icon(badge::badge(16.)))
                .child(div().px(px(24.)).pt(px(12.)).pb(px(24.)).child(content))
                .child(Self::buttons(buttons, cx))
                .child(measure.absolute().inset_0()),
        )
    }
}

/// Without a window: waits until nothing fills the screen, then asks with a
/// notification if the user prefers that. True when the small window is wanted.
pub fn ask_first(settings: &Settings, lefts: &[Left]) -> bool {
    while !run::may_appear() {
        std::thread::sleep(LOOK);
    }
    if settings.asks_in_window {
        return true;
    }
    let count: usize = lefts.iter().map(Left::count).sum();
    let bytes: u64 = lefts.iter().map(Left::bytes).sum();
    let name = lefts.first().filter(|_| lefts.len() == 1).map_or_else(|| words::count(lefts.len(), "app"), |l| l.section.app.clone());
    let size = if bytes == 0 { String::new() } else { format!(", {}", words::size(bytes)) };
    let text = format!("{}{size}. Nothing is removed until you say so.", items(count));
    // Windows may not show it, for example because the user has turned that off. The
    // leftovers wait on their page then.
    engine::notify::ask(&format!("{name} left something behind"), &text).unwrap_or(false)
}
