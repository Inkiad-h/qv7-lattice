//! The small window at the bottom right. It asks about the leftovers of apps that
//! were uninstalled somewhere else, and removes them if the user wants that.
use crate::jobs::Works;
use crate::look::{self, Logo, body, caption, card, color, icon, logo, quiet, strong};
use crate::state::{Settings, Theme};
use crate::{badge, place};
use engine::work::{Removed, until};
use engine::{Again, Choice, Day, Left, Section, Sort, Work, picture, run, words};
use gpui::{AnyElement, App, Bounds, Context, Div, IntoElement, Pixels, Render, SharedString, Task, Window, canvas, div, prelude::*, px};
use gpui_winui::theme::keys;
use gpui_winui::{Button, HyperlinkButton, ProgressBar, RequestedTheme, TitleBar, set_requested_theme};
use rules::Item;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const WIDTH: f32 = 480.;
const EDGE: f32 = 12.;
const SECOND: Duration = Duration::from_secs(1);
/// How often to look whether another app has joined.
const LOOK: Duration = Duration::from_secs(4);
/// How long the last page stays.
const GOODBYE: u32 = 10;

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Ask,
    Removing { done: usize, of: usize },
    Done { items: usize, bytes: u64, until: Day },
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
    /// What could not go, by section.
    rest: Vec<(usize, Vec<Item>)>,
    undo: Vec<u64>,
    stop: Arc<AtomicBool>,
    is_hovered: bool,
    height: Pixels,
    clock: Option<Task<()>>,
}

impl Works for Small {
    fn engine(&self) -> Option<Arc<Work>> {
        self.work.clone()
    }

    fn broke(&mut self, cx: &mut Context<Self>) {
        let text = "OCD made a mistake and had to stop this. The leftovers wait in the OCD window.";
        self.page = Some(Page::Said { mood: look::Mood::Bad, head: "Something went wrong here".into(), text: text.into() });
        cx.notify();
    }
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

    fn take(&mut self, lefts: Vec<Left>, cx: &mut Context<Self>) {
        let ids: Vec<String> = lefts.iter().map(|l| l.section.id.clone()).collect();
        self.lefts.extend(lefts);
        self.sections = self.lefts.iter().map(|l| l.section.clone()).collect();
        self.choice = Choice::suggested(&self.sections, self.keeps_settings);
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
        let wanted = self.sections.iter().enumerate().map(|(i, s)| (i, self.choice.of(s))).filter(|(_, items)| !items.is_empty()).collect();
        self.remove(wanted, cx);
    }

    fn remove(&mut self, wanted: Vec<(usize, Vec<Item>)>, cx: &mut Context<Self>) {
        let of = wanted.iter().map(|(_, items)| items.len()).sum();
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
        let (gone, bytes) = out.iter().fold((0, 0), |(n, b), (_, r)| (n + r.gone, b + r.bytes));
        let why = out.iter().flat_map(|(_, r)| &r.stayed).map(|(_, problem)| problem.sentence()).next();
        self.undo.extend(out.iter().filter_map(|(_, r)| r.number));
        self.rest = out.into_iter().filter(|(_, r)| !r.rest.is_empty()).map(|(i, r)| (i, r.rest)).collect();
        if self.rest.is_empty() {
            self.page = Some(Page::Done { items: gone, bytes, until: until(self.settings.days) });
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
            let mut left = GOODBYE;
            while left > 0 {
                cx.background_executor().timer(SECOND).await;
                let Ok(is_hovered) = this.update(cx, |this, _| this.is_hovered) else { return };
                if !is_hovered {
                    left -= 1;
                }
            }
            cx.update(|cx| cx.quit());
        }));
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        self.clock = None;
        let numbers = std::mem::take(&mut self.undo);
        self.work(
            cx,
            move |work| numbers.into_iter().rev().map(|n| work.undo(n)).find_map(|r| match r {
                Ok(stayed) => stayed.first().map(|(item, problem)| format!("{item}. {}", problem.sentence())),
                Err(problem) => Some(problem.sentence()),
            }),
            |this, problem, cx| {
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
        self.work(
            cx,
            move |work| work.remove_later(&lefts, &rest),
            |this, result, cx| {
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

    /// One or two buttons that share the width.
    fn buttons(all: Vec<Button>) -> Div {
        div().mt(px(8.)).flex().gap(px(8.)).children(all.into_iter().map(|b| div().flex_1().min_w_0().child(b.w_full())))
    }

    fn name(&self) -> String {
        match self.sections.as_slice() {
            [one] => one.app.clone(),
            many => words::count(many.len(), "app"),
        }
    }

    fn asking(&self, cx: &mut Context<Self>) -> Div {
        let lines = || self.sections.iter().flat_map(Section::offered);
        let (count, bytes) = self.choice.total(lines());
        let all = lines().count();
        let days = self.settings.days;
        let about = match count {
            0 if lines().any(|l| l.ticked) => "Only its settings and sign-ins are left, and they stay.".into(),
            0 => format!("{}. OCD is not sure about them, so please look first.", items(all)),
            _ if bytes == 0 => format!("{}. You can undo this for {days} days.", items(count)),
            _ => format!("{}, {}. You can undo this for {days} days.", items(count), words::size(bytes)),
        };
        let head = look::subtitle(format!("{} left something behind", self.name()), cx);
        let mut out = div().flex().flex_col().gap(px(12.));
        if let [one] = self.sections.as_slice() {
            let text = div().flex_1().min_w_0().child(head).child(body(about, cx).text_color(quiet(cx)));
            out = out.child(div().flex().items_center().gap(px(16.)).child(logo(self.logos.get(&one.id), 48., cx)).child(text));
            if one.offered().any(|l| l.sort == Sort::Settings) {
                out = out.child(self.keep_card(one, cx));
            }
        } else {
            let row = |s: &Section| {
                let (n, bytes) = self.choice.total(s.offered());
                let what = if n == 0 { "Look first".into() } else { words::count_and_size(n, "leftover", bytes) };
                div().id(SharedString::from(s.id.clone())).h(px(40.)).flex().items_center().gap(px(12.)).child(logo(self.logos.get(&s.id), 24., cx)).child(body(s.app.clone(), cx).flex_1().min_w_0().truncate()).child(caption(what, cx).flex_none())
            };
            let list = gpui_winui::ScrollView::new("apps").max_h(px(200.)).w_full().child(div().px(px(16.)).py(px(4.)).children(self.sections.iter().map(row)));
            out = out.child(div().child(head).child(body(about, cx).text_color(quiet(cx)))).child(card(cx).child(list));
        }
        let this = cx.entity();
        let link = HyperlinkButton::new("all").content("See all leftovers").on_click(move |_, _, cx| this.update(cx, |this, cx| this.show_all(cx)));
        let go = match count {
            0 => Self::act(cx, "look", "See leftovers", Self::show_all),
            n => Self::act(cx, "remove", format!("Remove {}", words::count(n, "leftover")), Self::remove_ticked),
        };
        // Closing it means the same. They wait on their page.
        out.child(div().flex().ml(px(-12.)).child(link)).child(Self::buttons(vec![go.accent(), Self::act(cx, "later", "Not now", |_, cx| cx.quit())]))
    }

    fn keep_card(&self, one: &Section, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let switch = look::switch("keep").is_on(self.keeps_settings).accessibility_label("Keep my settings and sign-ins").on_change(move |on, _, cx| {
            this.update(cx, |this, cx| {
                this.keeps_settings = on;
                this.choice.keep_settings(&this.sections, on);
                cx.notify();
            })
        });
        let text = look::two_lines("Keep my settings and sign-ins", format!("Choose this if you want to install {} again", one.app), cx);
        card(cx).min_h(px(68.)).px(px(16.)).flex().items_center().gap(px(16.)).child(text).child(switch).into_any_element()
    }

    fn ending(&self, sign: look::Mood, head: SharedString, text: SharedString, cx: &App) -> Div {
        let sign = icon(sign.glyph(), 28.).foreground(crate::flow_page::sign_color(sign, cx));
        let text = div().flex_1().min_w_0().child(strong(head, cx).text_size(px(16.)).line_height(px(24.))).child(body(text, cx).text_color(quiet(cx)));
        div().flex().gap(px(16.)).child(div().flex_none().pt(px(4.)).child(sign)).child(text)
    }

    fn page(&self, cx: &mut Context<Self>) -> Div {
        let close = |cx: &mut Context<Self>, name: &'static str| Self::act(cx, "close", name, |_, cx| cx.quit());
        match self.page.clone().unwrap_or(Page::Ask) {
            Page::Ask => self.asking(cx),
            Page::Removing { done, of } => {
                let bar = ProgressBar::new("removed").w_full().range(0., of.max(1) as f64).value(done as f64).accessibility_label("Removing");
                let is_stopping = self.stop.load(Ordering::Relaxed);
                let stop = Self::act(cx, "stop", "Stop", |this, cx| {
                    this.stop.store(true, Ordering::Relaxed);
                    cx.notify();
                });
                let head = look::subtitle(format!("Removing {}", words::count(of, "leftover")), cx);
                div().flex().flex_col().gap(px(12.)).child(head).child(bar).child(body(format!("{done} of {of}"), cx).text_color(quiet(cx))).child(Self::buttons(vec![stop.disabled(is_stopping)]))
            }
            Page::Done { items, bytes, until } => {
                let size = if bytes == 0 { String::new() } else { format!(", {}", words::size(bytes)) };
                let head = format!("{} removed{size}", words::count(items, "leftover"));
                let text = format!("Until {}, Undo brings them back, but not the app itself.", until.long());
                let buttons = vec![close(cx, "Done").accent(), Self::act(cx, "undo", "Undo", Self::undo)];
                self.ending(look::Mood::Good, head.into(), text.into(), cx).flex_col().child(Self::buttons(buttons))
            }
            Page::SomeStayed { gone, of, bytes: _, why } => {
                let left = of - gone;
                let text = format!("{why} {} at the next restart.", if left == 1 { "It can go".to_string() } else { format!("The other {left} can go") });
                let this = cx.entity();
                let link = HyperlinkButton::new("see").content(format!("See the {}", items(left))).on_click(move |_, _, cx| this.update(cx, |this, cx| this.show_all(cx)));
                let buttons = vec![Self::act(cx, "restart", "Remove at next restart", Self::at_restart).accent(), close(cx, "Close")];
                let top = self.ending(look::Mood::Careful, format!("{gone} of {} removed", words::count(of, "leftover")).into(), text.into(), cx);
                div().flex().flex_col().gap(px(4.)).child(top).child(div().flex().ml(px(32.)).child(link)).child(Self::buttons(buttons))
            }
            Page::Said { mood, head, text } => {
                let top = self.ending(mood, head, text, cx);
                div().flex().flex_col().gap(px(12.)).child(top).child(Self::buttons(vec![close(cx, "Close").accent()]))
            }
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
        let content = self.page(cx);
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
        let hovered = Rc::new(cx.entity());
        div().size_full().bg(color(keys::LAYER_FILL_COLOR_DEFAULT_BRUSH, cx)).child(
            div()
                .id("small")
                .relative()
                .w_full()
                .on_hover(move |is_hovered, _, cx| hovered.update(cx, |this, _| this.is_hovered = *is_hovered))
                .child(TitleBar::new("small-title").window_title_bar(true).title(engine::NAME).icon(badge::badge(16.)))
                .child(div().px(px(24.)).pt(px(12.)).pb(px(24.)).child(content))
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
