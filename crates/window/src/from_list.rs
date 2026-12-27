//! A list of apps, saved on one PC and installed on another.
use crate::jobs::Works;
use crate::look::{self, body, caption, card, color, icon, logo, message, Quiet as _, strong, tick_box};
use crate::newer::{step_text, two_problems};
use crate::shell::{Shell, Width};
use crate::state::*;
use engine::carry::{self, Carried, Planned};
use engine::updates::{Ended, STOPPED, Step};
use engine::{Again, List, Origin, run, words};
use gpui::{AnyElement, Context, Div, IntoElement, PathPromptOptions, Window, div, prelude::*, px};
use gpui_winui::icons::glyphs;
use gpui_winui::theme::keys;
use gpui_winui::{Button, CheckBox, ProgressRing, ToolTip, ToolTipExt};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The page "Install from a list".
pub struct Plan {
    /// Or why it cannot be read.
    pub list: Result<Carried, String>,
    /// By place in the list of easy ones.
    pub doing: Vec<Doing>,
    pub is_at_work: bool,
    pub stop: Arc<AtomicBool>,
    /// News for an earlier list is ignored.
    pub number: u64,
}

impl Plan {
    pub fn new(list: Result<Carried, String>, number: u64) -> Plan {
        let doing = list.iter().flat_map(|l| &l.easy).map(|_| Doing::Ticked(true)).collect();
        Plan { list, doing, is_at_work: false, stop: Default::default(), number }
    }

    fn ticked(&self) -> Vec<usize> {
        (0..self.doing.len()).filter(|i| self.doing[*i] == Doing::Ticked(true)).collect()
    }
}

/// What to press when OCD cannot do it, and what is behind it.
fn help(app: &Planned) -> (&'static str, Option<(&'static str, String)>) {
    match (&app.again, app.origin, &app.website) {
        (Some(Again::Steam(number)), ..) => ("Install it in Steam", Some(("Open Steam", format!("steam://install/{number}")))),
        (_, Origin::Steam, _) => ("Install it in Steam", Some(("Open Steam", "steam://open/games".into()))),
        (_, Origin::Epic, _) => ("Install it in Epic", Some(("Open Epic", "com.epicgames.launcher://store".into()))),
        (_, Origin::Website, Some(page)) => ("It came from a website. OCD remembers the address, but does not open it by itself.", Some(("Open website", page.clone()))),
        (_, _, Some(page)) => ("OCD does not know where it came from. This is the page of its maker.", Some(("Open website", page.clone()))),
        (_, Origin::Website, None) => ("It came from a website or a file. Its address is not known.", None),
        _ => ("OCD does not know where it came from.", None),
    }
}

impl Shell {
    /// Asks where to, and writes the list there.
    pub fn save_list(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_new_path(&carry::usual_folder(), Some(&carry::usual_name()));
        cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            _ = this.update(cx, |this, cx| match answer {
                Ok(Some(file)) => this.save_list_as(file, cx),
                Ok(None) => {}
                Err(why) => this.tell(false, "Windows did not ask where to save it", crate::act::sentence(&why.to_string()), cx),
            });
        })
        .detach();
    }

    fn save_list_as(&mut self, file: std::path::PathBuf, cx: &mut Context<Self>) {
        // Without an ending, nobody would find it again. Windows has not asked about
        // the other name, so nothing may be there.
        let whole = file.with_added_extension("json");
        let file = if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) || whole.exists() { file } else { whole };
        let all = self.listed.clone();
        self.work(
            cx,
            move |_| carry::save(&file, &all).map(|n| (n, file.file_name().unwrap_or_default().to_string_lossy().into_owned())),
            |this, result, cx| match result {
                Ok((count, name)) => this.tell(true, "The list is saved", format!("“{name}” has {}. Take it to the other PC, and choose Install from a list there.", words::count(count, "app")), cx),
                Err(why) => this.tell(false, "The list could not be saved", crate::act::sentence(&why), cx),
            },
        );
    }

    /// Asks for a file, and opens the page with what is in it.
    pub fn choose_list(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            _ = this.update(cx, |this, cx| match answer {
                Ok(Some(files)) => {
                    if let Some(file) = files.into_iter().next() {
                        this.open_list(file, cx);
                    }
                }
                Ok(None) => {}
                Err(why) => this.tell(false, "Windows did not ask for a file", crate::act::sentence(&why.to_string()), cx),
            });
        })
        .detach();
    }

    fn open_list(&mut self, file: std::path::PathBuf, cx: &mut Context<Self>) {
        self.work(
            cx,
            // What is here must be true now, because it decides what is installed.
            move |_| carry::read(&file, &List::read().apps),
            |this, list, cx| {
                this.flows += 1;
                this.plan = Some(Plan::new(list, this.flows));
                this.go(Route::FromList, cx);
            },
        );
    }

    fn install_ticked(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.as_mut().filter(|p| !p.is_at_work) else { return };
        let Ok(list) = &plan.list else { return };
        let wanted: Vec<(usize, Again)> = plan.ticked().into_iter().filter_map(|i| Some((i, list.easy.get(i)?.again.clone()?))).collect();
        wanted.iter().for_each(|(i, _)| plan.doing[*i] = Doing::At(Step::Waiting));
        (plan.is_at_work, plan.stop) = (true, Arc::default());
        let (stop, number) = (plan.stop.clone(), plan.number);
        cx.notify();
        self.work_on(
            cx,
            move |_, tell| {
                for (i, again) in &wanted {
                    let doing = if stop.load(Ordering::Relaxed) { Err(STOPPED.to_string()) } else { run::install_quietly(again, &stop, &|step| tell((*i, Doing::At(step)))) };
                    let doing = match doing {
                        Ok(how) => Doing::Done { needs_restart: how == Ended::NeedsRestart },
                        // It can be ticked again.
                        Err(why) if why == STOPPED => Doing::Ticked(true),
                        Err(why) => Doing::Failed(crate::act::sentence(&why)),
                    };
                    tell((*i, doing));
                }
            },
            move |this, (i, doing), cx| {
                if let Some(plan) = this.plan.as_mut().filter(|p| p.number == number) {
                    plan.doing[i] = doing;
                    cx.notify();
                }
            },
            move |this, (), cx| {
                if let Some(plan) = this.plan.as_mut().filter(|p| p.number == number) {
                    plan.is_at_work = false;
                }
                this.read_apps(cx);
                cx.notify();
            },
        );
    }

    fn tick_plan(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(plan) = self.plan.as_mut().filter(|p| !p.is_at_work)
            && let Some(doing) = plan.doing.get_mut(i)
        {
            *doing = match doing {
                Doing::Ticked(on) => Doing::Ticked(!*on),
                Doing::Failed(_) => Doing::Ticked(true),
                _ => return,
            };
            cx.notify();
        }
    }

    fn open_address(&mut self, address: String, name: &'static str, cx: &mut Context<Self>) {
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

    pub fn list_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(plan) = self.plan.take() else { return div().into_any_element() };
        let head = self.crumbs("Apps", "Install from a list".into(), window, cx);
        let rest = match &plan.list {
            Ok(list) => self.planned(&plan, list, window, cx),
            Err(why) => {
                let this = cx.entity();
                let sign = icon(look::warning(), 40.).foreground(gpui_winui::active_theme(cx).color(keys::SYSTEM_FILL_COLOR_CAUTION_BRUSH));
                let other = Button::new("other").accent().content("Choose another file").on_click(move |_, _, cx| this.update(cx, |this, cx| this.choose_list(cx)));
                look::centred(message(sign.into_any_element(), "The list cannot be read", why.clone(), vec![other.into_any_element()], cx)).into_any_element()
            }
        };
        self.plan = Some(plan);
        div().size_full().flex().flex_col().child(head).child(rest).into_any_element()
    }

    fn planned(&self, plan: &Plan, list: &Carried, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let here = match list.here {
            0 => "None of them is here yet.".into(),
            n if n == list.all => "All of them are already here.".into(),
            1 => "1 of them is already here.".into(),
            n => format!("{n} of them are already here."),
        };
        let intro = body(format!("“{}” has {}. {here}", list.name, words::count(list.all, "app")), cx).quietly(cx);
        let is_narrow = Self::width(window) == Width::Narrow;
        let mut content = div().flex().flex_col().gap(px(16.)).child(intro);
        if !list.easy.is_empty() {
            let rows: Vec<AnyElement> = list.easy.iter().zip(&plan.doing).enumerate().map(|(i, (app, doing))| self.planned_row(i, app, doing, plan.is_at_work, is_narrow, cx)).collect();
            content = content.child(div().flex().flex_col().gap(px(4.)).child(div().mb(px(4.)).child(look::section("OCD can install these", cx))).children(rows));
        }
        if !list.yourself.is_empty() {
            let cards: Vec<AnyElement> = list.yourself.iter().enumerate().map(|(i, app)| self.planned_card(i, app, cx)).collect();
            content = content.child(div().flex().flex_col().gap(px(4.)).child(div().mb(px(4.)).child(look::section("Get these yourself", cx))).children(cards));
        }
        let page = div().flex_1().min_h_0().w_full().flex().flex_col().child(self.scrolling("from-list", content, window));
        page.child(self.plan_foot(plan, window, cx)).into_any_element()
    }

    fn plan_foot(&self, plan: &Plan, window: &Window, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let ticked = plan.ticked().len();
        let done = plan.doing.iter().filter(|d| matches!(d, Doing::Done { .. })).count();
        let failed = plan.doing.iter().filter(|d| matches!(d, Doing::Failed(_))).count();
        let waits = plan.doing.iter().filter(|d| matches!(d, Doing::At(_))).count();
        let bar = div().flex_none().min_h(px(68.)).px(px(Self::edge(window))).py(px(12.)).flex().items_center().gap(px(8.)).border_t_1().border_color(color(keys::DIVIDER_STROKE_COLOR_DEFAULT_BRUSH, cx));
        let text = |head: String, about: &'static str, cx: &mut Context<Self>| div().flex_1().min_w_0().child(strong(head, cx)).child(caption(about, cx));
        let leave = this.clone();
        let leave = |name: &'static str| Button::new("leave").content(name).on_click(move |_, _, cx| leave.update(cx, |this, cx| this.go_back(cx)));
        if plan.is_at_work {
            let is_stopping = plan.stop.load(Ordering::Relaxed);
            let stop = Button::new("stop").content(if is_stopping { "Stopping" } else { "Stop" }).disabled(is_stopping).on_click(move |_, _, cx| {
                this.update(cx, |this, cx| {
                    if let Some(plan) = &this.plan {
                        plan.stop.store(true, Ordering::Relaxed);
                    }
                    cx.notify();
                })
            });
            let head = format!("Installing, {waits} to go");
            return bar.child(text(head, "You can go on with other things in the meantime.", cx)).child(stop);
        }
        let restart = plan.doing.iter().any(|d| *d == Doing::Done { needs_restart: true });
        let (head, about) = match (ticked, done, failed) {
            (0, 0, 0) => ("Nothing is ticked".into(), "What OCD cannot install has a button of its own"),
            (0, n, 0) if restart => (format!("{} installed", words::count(n, "app")), "Windows has to restart before all of it works"),
            (0, n, 0) => (format!("{} installed", words::count(n, "app")), "You find them in the Start menu"),
            (0, n, f) => (format!("{} installed, {f} not", words::count(n, "app")), "The reason is below each name"),
            (n, ..) => (format!("{} ticked", words::count(n, "app")), "They are installed one after the other. The licences of their makers apply."),
        };
        let go = Button::new("install").accent().disabled(ticked == 0).content(format!("Install {}", words::count(ticked, "app")));
        let go = go.on_click(move |_, _, cx| this.update(cx, |this, cx| this.install_ticked(cx)));
        let is_over = ticked == 0 && done + failed > 0;
        bar.child(text(head, about, cx)).when(!is_over, |b| b.child(go)).child(leave(if is_over { "Done" } else { "Cancel" }))
    }

    /// Looks like a row of the list of apps in which several can be ticked.
    fn planned_row(&self, i: usize, app: &Planned, doing: &Doing, is_at_work: bool, is_narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let is_ticked = matches!(doing, Doing::Ticked(true) | Doing::At(_));
        let (fill, over) = (keys::LIST_VIEW_ITEM_BACKGROUND_SELECTED, keys::LIST_VIEW_ITEM_BACKGROUND_SELECTED_POINTER_OVER);
        let odd = app.odd_package().map(|p| format!("As {p}"));
        let about = [Some(app.maker.clone()).filter(|m| !m.is_empty()), odd].into_iter().flatten().collect::<Vec<_>>().join(". ");
        let (about, is_bad) = if let Doing::Failed(why) = doing { (why.to_string(), true) } else { (about, false) };
        let sign = match doing {
            Doing::At(step) if *step != Step::Waiting => ProgressRing::new("installing").size(px(20.)).accessibility_label(format!("Installing {}", app.name)).into_any_element(),
            Doing::Done { .. } => icon(glyphs::COMPLETED, 20.).foreground(gpui_winui::active_theme(cx).color(keys::SYSTEM_FILL_COLOR_SUCCESS_BRUSH)).into_any_element(),
            _ => {
                let this = this.clone();
                let tick = CheckBox::new("tick").checked(is_ticked).disabled(is_at_work).accessibility_label(app.name.clone());
                tick_box(tick.on_change(move |_, _, cx| this.update(cx, |this, cx| this.tick_plan(i, cx)))).into_any_element()
            }
        };
        let source = if matches!(&app.again, Some(Again::Winget(p)) if p.contains('.')) { "Winget" } else { "Store" };
        let at = match doing {
            Doing::At(step) => step_text(*step),
            Doing::Done { .. } => "Installed".into(),
            Doing::Failed(_) => "Not installed".into(),
            Doing::Ticked(_) => source.into(),
        };
        let mark = div().w(px(3.)).h(px(16.)).rounded(px(1.5)).bg(color(keys::ACCENT_FILL_COLOR_DEFAULT_BRUSH, cx));
        let mark = div().absolute().left_0().top_0().bottom_0().flex().items_center().child(mark);
        div()
            .id(("planned", i))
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
            .on_click(move |_, _, cx| this.update(cx, |this, cx| this.tick_plan(i, cx)))
            .child(div().w(px(20.)).flex_none().flex().justify_center().on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(sign))
            .child(logo(self.apps.logos.get(&app.name), 32., cx))
            .child(two_problems(app.name.clone(), about, is_bad, cx))
            .children(match (doing, &app.again) {
                // The Store may want to ask something that only its own window can.
                (Doing::Failed(_), Some(Again::Store(family))) => {
                    let (this, page) = (cx.entity(), run::store_page(family));
                    Some(Self::link("open-store", "Open Store", move |cx| this.update(cx, |this, cx| this.open_address(page.clone(), "Open Store", cx))))
                }
                _ => None,
            })
            .child(body(at, cx).w(px(if is_narrow { 96. } else { 224. })).flex_none().quietly(cx))
            .into_any_element()
    }

    fn planned_card(&self, i: usize, app: &Planned, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let (about, button) = help(app);
        let button = button.map(|(name, address)| {
            let shown = address.clone();
            let button = Button::new("get").content(name).accessibility_label(format!("{name} for {}", app.name));
            // A file can say anything, so one can see first where it leads.
            button.on_click(move |_, _, cx| this.update(cx, |this, cx| this.open_address(address.clone(), name, cx))).tool_tip("where", ToolTip::new(shown))
        });
        card(cx).id(("yourself", i)).min_h(px(68.)).px(px(16.)).py(px(8.)).flex().items_center().gap(px(16.)).child(logo(self.apps.logos.get(&app.name), 32., cx)).child(look::two_lines(app.name.clone(), about, cx)).children(button).into_any_element()
    }
}
