//! From "Uninstall" to "it is gone": what happens, the review and how it ended.
use crate::look::{self, Mood, body, caption, card, color, icon, logo, message, Quiet as _, strong, subtitle, tick_box, two_lines};
use crate::shell::Shell;
use crate::state::*;
use engine::review::Tick;
use engine::{Group, Line, Section, Sort, words};
use gpui::{AnyElement, App, Context, Div, IntoElement, SharedString, Window, div, prelude::*, px};
use gpui_winui::common::overlay::FlyoutPlacementMode;
use gpui_winui::icons::{Glyph, glyphs};
use gpui_winui::text::TypeRamp;
use gpui_winui::theme::keys;
use gpui_winui::{Button, CheckBox, Flyout, ProgressBar, ProgressRing, ToggleState};
use rules::Item;

pub fn sort_glyph(sort: Sort) -> Glyph {
    match sort {
        Sort::Program => glyphs::FOLDER,
        Sort::Settings => glyphs::SETTINGS,
        Sort::Cache => glyphs::DOCUMENT,
        Sort::Shortcuts | Sort::DeadLinks => glyphs::LINK,
        Sort::Startup => glyphs::POWER_BUTTON,
        Sort::Entries => glyphs::BULLETED_LIST,
        Sort::Traces => glyphs::HISTORY,
    }
}

fn item_glyph(line: &Line) -> Glyph {
    match line.item {
        Item::Folder(_) if line.sort != Sort::Shortcuts => glyphs::FOLDER,
        Item::File(_) if line.sort != Sort::Shortcuts && line.sort != Sort::Startup => glyphs::DOCUMENT,
        _ => sort_glyph(line.sort),
    }
}

fn state_of(tick: Tick) -> ToggleState {
    match tick {
        Tick::All => ToggleState::Checked,
        Tick::Some => ToggleState::Indeterminate,
        Tick::None => ToggleState::Unchecked,
    }
}

fn size_text(bytes: u64) -> String {
    if bytes == 0 { String::new() } else { words::size(bytes) }
}

impl Flow {
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.sections.iter().enumerate().filter(|(i, _)| !self.gone.contains_key(i)).flat_map(|(_, s)| s.offered())
    }

    /// How many are ticked, and how much space that is.
    pub fn total(&self) -> (usize, u64) {
        self.choice.total(self.lines())
    }
}

impl Shell {
    /// The title of a page that lies behind another one.
    pub fn crumbs(&self, from: &'static str, name: SharedString, window: &Window, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        // The bar of WinUI has only small letters, and this is the title of the page.
        let back = div()
            .id("crumb")
            .role(gpui::Role::Link)
            .aria_label(format!("Back to {from}"))
            .quietly(cx)
            .hover(|s| s.text_color(color(keys::TEXT_FILL_COLOR_PRIMARY_BRUSH, cx)))
            .on_click(move |_, _, cx| this.update(cx, |this, cx| this.go_back(cx)))
            .child(from);
        let line = look::font(div(), TypeRamp::Title, cx).flex().items_center().gap(px(12.));
        let line = line.child(back).child(icon(glyphs::CHEVRON_RIGHT, 14.).foreground(sign_color(Mood::Plain, cx))).child(look::title(name, cx));
        div().flex_none().px(px(Self::edge(window))).pt(px(24.)).pb(px(12.)).child(line).children(self.notice_bar(cx))
    }

    pub fn flow_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(flow) = self.flow.take() else { return div().into_any_element() };
        let from = match flow.from {
            Route::Leftovers => "Leftovers",
            Route::History => "History",
            _ => "Apps",
        };
        let head = self.crumbs(from, flow.name.clone(), window, cx);
        let rest = match &flow.stage {
            Stage::Review => self.review(&flow, window, cx),
            Stage::Queue => self.queue(&flow, window, cx),
            Stage::Looking { .. } if flow.is_older => look::centred(self.looking_for_older(cx)).into_any_element(),
            Stage::Saving | Stage::Uninstalling { .. } | Stage::Looking { .. } => look::centred(self.steps(&flow, cx)).into_any_element(),
            Stage::Removing { done, of } => look::centred(self.removing(*done, *of, cx)).into_any_element(),
            _ => look::centred(self.ending(&flow, cx)).into_any_element(),
        };
        self.flow = Some(flow);
        div().size_full().flex().flex_col().child(head).child(rest).into_any_element()
    }

    /// Saved, uninstalling, looking: one line for each.
    fn steps(&self, flow: &Flow, cx: &mut Context<Self>) -> Div {
        let (at, noted) = match flow.stage {
            Stage::Uninstalling { files, entries } => (1, Some((files, entries))),
            Stage::Looking { files, entries } => (2, Some((files, entries))),
            _ => (0, None),
        };
        let one = |i: usize, head: &'static str, about: String, cx: &App| {
            let sign = match i.cmp(&at) {
                std::cmp::Ordering::Less => icon(Mood::Good.glyph(), 20.).foreground(gpui_winui::active_theme(cx).color(keys::SYSTEM_FILL_COLOR_SUCCESS_BRUSH)).into_any_element(),
                std::cmp::Ordering::Equal => ProgressRing::new("working").size(px(20.)).accessibility_label(head).into_any_element(),
                std::cmp::Ordering::Greater => div().size(px(18.)).rounded_full().bg(color(keys::CONTROL_FILL_COLOR_DISABLED_BRUSH, cx)).border_1().border_color(color(keys::CONTROL_STROKE_COLOR_DEFAULT_BRUSH, cx)).into_any_element(),
            };
            let text = two_lines(head, about, cx).when(i > at, |d| d.quietly(cx));
            div().id(i).min_h(px(44.)).flex().items_center().gap(px(16.)).child(div().w(px(20.)).flex_none().flex().justify_center().child(sign)).child(text)
        };
        let saved = noted.map(|(files, entries)| {
            let entries = if entries == 1 { "1 entry in Windows".into() } else { format!("{entries} entries in Windows") };
            format!("{} and {entries}", words::count(files, "file"))
        });
        let several = flow.queue.len() > 1;
        let is_windows = flow.ids.first().is_some_and(|id| id.starts_with("store "));
        let running = if is_windows { ("Windows removes it", "This takes a few seconds.") } else { ("Its own uninstaller is open", "Follow the steps in its window. OCD waits until it is done.") };
        let steps = div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(one(0, "Saved a list of what belongs to it", saved.unwrap_or_else(|| "So that nothing is forgotten later".into()), cx))
            .child(one(1, running.0, if at == 1 { running.1.into() } else { String::new() }, cx))
            .child(one(2, "Look for what it left behind", String::new(), cx));
        let this = cx.entity();
        let cancel = Button::new("cancel").content("Cancel").on_click(move |_, _, cx| this.update(cx, |this, cx| this.stop(cx)));
        div()
            .w(px(396.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .when(!several, |d| d.child(div().flex().justify_center().child(logo(flow.ids.first().and_then(|id| self.apps.logos.get(id)), 64., cx))))
            .child(div().flex().justify_center().child(subtitle(format!("Uninstalling {}", flow.name), cx).text_center()))
            .child(steps)
            // From here on there is nothing to stop any more.
            .child(div().flex().justify_center().h(px(32.)).when(at < 2, |d| d.child(cancel)))
    }

    fn looking_for_older(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let cancel = Button::new("cancel").content("Cancel").on_click(move |_, _, cx| this.update(cx, |this, cx| this.stop(cx)));
        let ring = ProgressRing::new("looking").size(px(44.)).accessibility_label("Looking").into_any_element();
        message(ring, "Looking for leftovers of older apps", "OCD compares folders, links and entries with every app on this PC.", vec![cancel.into_any_element()], cx)
    }

    fn removing(&self, done: usize, of: usize, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let stop = Button::new("stop").content("Stop").on_click(move |_, _, cx| this.update(cx, |this, cx| this.stop(cx)));
        div()
            .w(px(398.))
            .max_w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(20.))
            .child(subtitle(format!("Removing {}", words::count(of, "leftover")), cx))
            .child(ProgressBar::new("removed").w_full().range(0., of.max(1) as f64).value(done as f64).accessibility_label("Removing"))
            .child(body(format!("{done} of {of}"), cx).quietly(cx))
            .child(stop)
    }

    fn queue(&self, flow: &Flow, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let done = flow.queue.iter().filter(|q| matches!(q.turn, Turn::Done { .. } | Turn::Failed(_))).count();
        let row = |app: &Queued| {
            let (about, state) = match &app.turn {
                Turn::Next => (String::new(), body("Next", cx).quietly(cx).into_any_element()),
                Turn::AtWork => {
                    let ring = ProgressRing::new("ring").size(px(16.)).accessibility_label("At work");
                    ("Follow the steps in its window".to_string(), div().flex().items_center().gap(px(8.)).child(ring).child(body("Uninstalling", cx)).into_any_element())
                }
                Turn::Done { found } => {
                    let found = if *found == 0 { "Uninstalled. Nothing was left".into() } else { format!("Uninstalled. {} found", words::count(*found, "leftover")) };
                    (found, sign_and_word(Mood::Good, "Done", cx))
                }
                Turn::Failed(why) => (why.to_string(), sign_and_word(Mood::Careful, "Not done", cx)),
            };
            card(cx).id(SharedString::from(app.id.clone())).h(look::tall(72., 2.)).px(px(16.)).flex().items_center().gap(px(16.)).child(logo(self.apps.logos.get(&app.id), 32., cx)).child(two_lines(app.name.clone(), about, cx)).child(state)
        };
        let this = cx.entity();
        let is_stopping = flow.stop.load(std::sync::atomic::Ordering::Relaxed);
        let stop = if flow.is_over {
            Button::new("done").accent().content("Done").on_click(move |_, _, cx| this.update(cx, |this, cx| this.leave_flow(cx)))
        } else {
            Button::new("stop").disabled(is_stopping).content("Stop after this app").on_click(move |_, _, cx| this.update(cx, |this, cx| this.stop(cx)))
        };
        let list = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().mb(px(8.)).child(body(format!("{done} of {} done", flow.queue.len()), cx).quietly(cx)))
            .children(flow.queue.iter().map(row))
            .child(div().mt(px(12.)).flex().child(stop));
        self.scrolling("queue", list, window)
    }

    fn ending(&self, flow: &Flow, cx: &mut Context<Self>) -> Div {
        let name = &flow.name;
        let shell = cx.entity();
        let button = |id: &'static str, text: &str, act: fn(&mut Shell, &mut Context<Shell>)| {
            let this = shell.clone();
            Button::new(id).content(text.to_string()).on_click(move |_, _, cx| this.update(cx, act))
        };
        let sign = |mood: Mood| icon(mood.glyph(), 44.).foreground(sign_color(mood, cx)).into_any_element();
        let several = flow.sections.len() > 1;
        let gone = if flow.is_older { "They are gone".into() } else if several { format!("{name} are gone") } else { format!("{name} is gone") };
        match &flow.stage {
            Stage::Done { items, bytes, until } => {
                let size = if *bytes == 0 { String::new() } else { format!(", {}", words::size(*bytes)) };
                let count = words::count(*items, "leftover");
                let Some(until) = until else {
                    let text = format!("{count} permanently deleted{size}.");
                    return message(sign(Mood::Good), gone, text, vec![button("done", "Done", Shell::close_ending).accent().into_any_element()], cx);
                };
                let text = format!("{count} removed{size}. Until {} you can undo this. Undo brings back the leftovers, not the app itself.", until.long());
                let this = cx.entity();
                let free = Shell::link("free", "Empty leftover trash", move |cx| this.update(cx, |this, cx| this.show_over(Some(Over::FreeSpace), cx)));
                let buttons = vec![
                    button("done", "Done", Shell::close_ending).accent().into_any_element(),
                    button("undo", "Undo", Shell::undo_last).disabled(self.is_undoing).into_any_element(),
                    free.into_any_element(),
                ];
                message(sign(Mood::Good), gone, text, buttons, cx)
            }
            Stage::SomeStayed { gone, of, until } => {
                let line = |s: &Stayed| {
                    let size = size_text(s.bytes);
                    card(cx).id(s.name.clone()).min_h(px(60.)).px(px(16.)).flex().items_center().gap(px(16.)).child(two_lines(s.name.clone(), s.why.clone(), cx)).when(!size.is_empty(), |d| d.child(body(size, cx).quietly(cx)))
                };
                let left = of.saturating_sub(*gone);
                let head = div().child(strong(format!("{} still here", if left == 1 { "1 item is".into() } else { format!("{left} items are") }), cx)).child(caption("Nothing is broken. They can go when nothing uses them any more.", cx));
                let list = gpui_winui::ScrollView::new("stayed").max_h(px(260.)).w_full().child(div().flex().flex_col().gap(px(4.)).children(flow.stayed.iter().map(line)));
                let text = until.filter(|_| *gone > 0).map(|day| format!("You can undo this until {}.", day.long())).unwrap_or_default();
                let buttons = vec![
                    button("restart", "Remove at next restart", Shell::remove_at_restart).accent().into_any_element(),
                    button("again", "Try again", Shell::try_removal_again).into_any_element(),
                    button("close", "Close", Shell::close_ending).into_any_element(),
                ];
                let top = message(sign(Mood::Careful), format!("{gone} of {} removed", words::count(*of, "leftover")), text, vec![], cx);
                let buttons = div().flex().flex_wrap().justify_center().gap(px(8.)).children(buttons);
                div().w(px(680.)).max_w_full().px(px(16.)).flex().flex_col().items_center().gap(px(24.)).child(top).child(div().w_full().flex().flex_col().gap(px(12.)).child(head).child(list)).child(buttons)
            }
            Stage::NeedsPermission { gone, left } => {
                let text = format!("{gone} are removed. Windows asks for permission before the other {left} can go, because all users of this PC share them.");
                let buttons = vec![
                    button("ask", "Ask again", Shell::try_removal_again).accent().into_any_element(),
                    button("keep", &format!("Keep the {left}"), Shell::keep_all).into_any_element(),
                ];
                message(sign(Mood::Careful), format!("{} {} your permission", words::count(*left, "leftover"), if *left == 1 { "needs" } else { "need" }), text, buttons, cx)
            }
            Stage::NothingLeft => {
                let text = if several { "Their uninstallers did a clean job. Nothing was left behind." } else { "Its uninstaller did a clean job. Nothing was left behind." };
                let (head, text) = if flow.is_older { ("Nothing was found".into(), "OCD found nothing of apps that are gone.") } else { (gone, text) };
                message(sign(Mood::Good), head, text, vec![button("done", "Done", Shell::leave_flow).accent().into_any_element()], cx)
            }
            Stage::StillInstalled => {
                let mut buttons = vec![
                    button("again", "Try again", Shell::try_uninstall_again).accent().into_any_element(),
                    button("close", "Close", Shell::leave_flow).into_any_element(),
                ];
                if self.can_go_without(flow) {
                    buttons.insert(1, button("without", "Remove without it", Shell::remove_without_uninstaller).into_any_element());
                }
                message(sign(Mood::Careful), format!("{name} is still installed"), "Its uninstaller closed before it was finished. OCD has not removed anything.", buttons, cx)
            }
            Stage::NoUninstaller => {
                let buttons = vec![
                    button("show", "Show what would go", Shell::remove_without_uninstaller).accent().into_any_element(),
                    button("close", "Close", Shell::leave_flow).into_any_element(),
                ];
                message(sign(Mood::Careful), "Its uninstaller is missing", format!("OCD can remove {name} without it. First you see everything that would go."), buttons, cx)
            }
            Stage::NeedsRestart => {
                let buttons = vec![
                    button("restart", "Restart now", Shell::restart_now).accent().into_any_element(),
                    button("later", "Later", Shell::leave_flow).into_any_element(),
                ];
                message(sign(Mood::Plain), "Restart to finish", format!("{name} needs a restart to go completely. OCD looks for leftovers after that."), buttons, cx)
            }
            Stage::Failed(why) => {
                let again = if flow.is_older { Shell::look_for_older } else { Shell::try_uninstall_again };
                let mut buttons = vec![
                    button("copy", "Copy details", Shell::copy_problem).into_any_element(),
                    button("close", "Close", Shell::leave_flow).into_any_element(),
                ];
                if flow.is_older || !flow.ids.is_empty() {
                    buttons.insert(0, button("again", "Try again", again).accent().into_any_element());
                }
                message(sign(Mood::Bad), "Something went wrong here", format!("{why} Nothing more was removed."), buttons, cx)
            }
            _ => div(),
        }
    }

    fn review(&self, flow: &Flow, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let several = flow.sections.len() > 1;
        let sure = flow.lines().filter(|l| l.ticked).count();
        // What only may belong to the app is not counted, unless there is nothing else.
        let (all, bytes) = flow.lines().filter(|l| l.ticked || sure == 0).fold((0, 0), |(n, b), l| (n + 1, b + l.bytes));
        let left = |verb: &str| format!("{verb} {} behind{}.", words::count(all, "item"), if bytes == 0 { String::new() } else { format!(", {}", words::size(bytes)) });
        let intro = match () {
            _ if flow.is_older => "No installed app uses these. OCD ticked only what it is sure about.".into(),
            _ if several && !flow.gone.is_empty() => format!("{} of {} are still there, {}. What OCD is sure about is ticked.", words::count(all, "item"), words::count(flow.sections.len() - flow.gone.len(), "app"), words::size(bytes)),
            _ if several => format!("All {} are uninstalled. {} What OCD is sure about is ticked.", words::count(flow.sections.len(), "app"), left("They left")),
            _ if flow.lefts.iter().any(|l| l.remains.is_installed) => format!("This is everything that belongs to {}. It is still installed.", flow.name),
            _ => format!("{} is uninstalled. {}", flow.name, left("It left")),
        };
        let mut content = div().flex().flex_col().gap(px(24.)).child(body(intro, cx).quietly(cx));
        if !several && !flow.is_older && flow.sections.iter().flat_map(|s| s.offered()).any(|l| l.sort == Sort::Settings) {
            content = content.child(self.keep_card(flow, cx));
        }
        for (i, section) in flow.sections.iter().enumerate() {
            content = content.child(self.section(flow, i, section, several, cx));
        }
        let (count, bytes) = flow.total();
        let this = cx.entity();
        let later = this.clone();
        let noun = |n: usize| words::count(n, "leftover");
        let text = match (count, several) {
            (0, _) => "Remove".into(),
            (n, true) if n > 1 => format!("Remove all {}", noun(n)),
            (n, _) => format!("Remove {}", noun(n)),
        };
        let needs_admin = flow.lines().any(|l| flow.choice.has(l) && engine::needs_admin(&l.item));
        let go = Button::new("remove").accent().disabled(count == 0);
        let go = if needs_admin { go.content(look::icon_and_text(glyphs::SHIELD, text.clone())).accessibility_label(text) } else { go.content(text) };
        let total = if count == 0 { "Nothing is ticked".into() } else { words::count_and_size(count, "leftover", bytes) };
        let bar = div()
            .flex_none()
            .min_h(px(68.))
            .px(px(Self::edge(window)))
            .py(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_t_1()
            .border_color(color(keys::DIVIDER_STROKE_COLOR_DEFAULT_BRUSH, cx))
            .child(div().flex_1().min_w_0().child(strong(total, cx)).child(caption(if self.settings.deletes { "Permanently deleted. You cannot undo this.".into() } else { format!("You can undo this for {} days", self.settings.days) }, cx)))
            .child(go.on_click(move |_, _, cx| this.update(cx, |this, cx| this.remove_ticked(None, cx))))
            .child(Button::new("keep-all").content(if flow.is_older { "Close" } else { "Keep all" }).on_click(move |_, _, cx| later.update(cx, |this, cx| this.keep_all(cx))));
        div().flex_1().min_h_0().w_full().flex().flex_col().child(self.scrolling("review", content, window)).child(bar).into_any_element()
    }

    fn keep_card(&self, flow: &Flow, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let switch = look::switch("keep").is_on(flow.keeps_settings).accessibility_label("Keep my settings and sign-ins");
        let switch = switch.on_change(move |on, _, cx| {
            this.update(cx, |this, cx| {
                if let Some(flow) = &mut this.flow {
                    flow.keeps_settings = on;
                    let Flow { choice, sections, .. } = flow;
                    choice.keep_settings(sections, on);
                }
                cx.notify();
            })
        });
        let text = two_lines("Keep my settings and sign-ins", format!("Choose this if you want to install {} again", flow.name), cx);
        card(cx).min_h(px(68.)).px(px(16.)).py(px(12.)).flex().items_center().gap(px(20.)).child(icon(glyphs::CONTACT, 20.)).child(text).child(switch)
    }

    /// What one app left. With several apps it has a heading and a button of its own.
    fn section(&self, flow: &Flow, i: usize, section: &Section, several: bool, cx: &mut Context<Self>) -> AnyElement {
        let (this, shower) = (cx.entity(), cx.entity());
        let mut out = div().id(("section", i)).flex().flex_col().gap(px(24.));
        if several {
            let (count, bytes) = flow.choice.total(section.offered());
            let (all, all_bytes) = section.offered().fold((0, 0), |(n, b), l| (n + 1, b + l.bytes));
            let heading = |about: String, button: AnyElement| {
                let name = div().flex_1().min_w_0().child(strong(section.app.clone(), cx)).child(caption(about, cx));
                div().flex().items_center().gap(px(16.)).child(logo(self.apps.logos.get(&section.id), 32., cx)).child(name).child(button)
            };
            if let Some((n, bytes)) = flow.gone.get(&i) {
                if flow.back.contains(&i) {
                    return out.child(heading("Brought back".into(), div().into_any_element())).into_any_element();
                }
                let can_undo = flow.lefts.is_empty() || flow.undo.get(&i).is_some_and(|numbers| !numbers.is_empty());
                let undo = Button::new("undo").disabled(self.is_undoing).content("Undo").accessibility_label(format!("Undo for {}", section.app));
                let undo = undo.on_click(move |_, _, cx| this.update(cx, |this, cx| this.undo_section(i, cx)));
                let size = if *bytes == 0 { String::new() } else { format!(", {}", words::size(*bytes)) };
                return out.child(heading(format!("{} removed{size}", words::count(*n, "leftover")), if can_undo { undo.into_any_element() } else { div().into_any_element() })).into_any_element();
            }
            let go = Button::new("remove-section").disabled(count == 0).content(format!("Remove {}", words::count(count, "leftover")));
            let go = go.accessibility_label(format!("Remove {} of {}", words::count(count, "leftover"), section.app));
            let _ = bytes;
            out = out.gap(px(12.)).child(heading(words::count_and_size(all, "leftover", all_bytes), go.on_click(move |_, _, cx| this.update(cx, |this, cx| this.remove_ticked(Some(i), cx))).into_any_element()));
        }
        if !section.safe.is_empty() {
            let lines = || section.safe.iter().flat_map(|g| &g.lines);
            let (all, all_bytes) = lines().fold((0, 0), |(n, b), l| (n + 1, b + l.bytes));
            let (count, bytes) = flow.choice.total(lines());
            let total = if count == all { words::count_and_size(all, "item", all_bytes) } else { format!("{count} of {}", words::count_and_size(all, "item", bytes)) };
            let about = if flow.is_older { "Ticked for you".into() } else { format!("Ticked for you. OCD is sure that these belong to {}.", section.app) };
            let groups = section.safe.iter().map(|g| self.group(flow, i, g, cx));
            let list = div().flex().flex_col().gap(px(4.)).children(groups);
            out = out.child(div().flex().flex_col().gap(px(12.)).when(!several, |d| d.child(heading(Mood::Good, "Safe to remove", about, total, cx))).child(list));
        }
        if !section.check.is_empty() {
            let bytes = section.check.iter().map(|l| l.bytes).sum();
            let about = if flow.is_older { "Their apps seem to be gone. Tick what you do not need." } else { "Probably from this app, but not certain. Tick what you do not need." };
            let list = div().flex().flex_col().gap(px(4.)).children(section.check.iter().map(|l| self.single(flow, i, l, cx)));
            let total = words::count_and_size(section.check.len(), "item", bytes);
            out = out.child(div().flex().flex_col().gap(px(12.)).when(!several, |d| d.child(heading(Mood::Careful, "Check first", about.into(), total, cx))).child(list));
        }
        if !section.yours.is_empty() {
            let bytes = section.yours.iter().map(|l| l.bytes).sum();
            let about = "OCD never removes these. Delete them yourself if you no longer need them.";
            let list = div().flex().flex_col().gap(px(4.)).children(section.yours.iter().map(|l| self.single(flow, i, l, cx)));
            out = out.child(div().flex().flex_col().gap(px(12.)).child(heading(Mood::Plain, "Your files stay", about.into(), size_text(bytes), cx)).child(list));
        }
        if !section.unknown.is_empty() {
            let count = section.unknown.len();
            let noun = if count == 1 { "1 item".into() } else { format!("{count} items") };
            let text = format!("{} {noun} whose owner is unknown", if flow.shows_unknown { "Hide" } else { "Show" });
            let link = Shell::link("unknown", text, move |cx| {
                shower.update(cx, |this, cx| {
                    if let Some(flow) = &mut this.flow {
                        flow.shows_unknown = !flow.shows_unknown;
                    }
                    cx.notify();
                })
            });
            out = out.child(div().flex().ml(px(-12.)).child(link));
            if flow.shows_unknown {
                out = out.child(div().flex().flex_col().gap(px(4.)).children(section.unknown.iter().map(|l| self.single(flow, i, l, cx))));
            }
        }
        out.into_any_element()
    }

    /// One kind of leftovers, which opens to show each of them.
    fn group(&self, flow: &Flow, section: usize, group: &Group, cx: &mut Context<Self>) -> AnyElement {
        let is_open = flow.open.contains(&(section, group.sort));
        let kept = flow.keeps_settings && group.sort == Sort::Settings && flow.choice.state(&group.lines) == Tick::None;
        let (ticker, opener, sort) = (cx.entity(), cx.entity(), group.sort);
        let state = flow.choice.state(&group.lines);
        let tick = CheckBox::new("all").checked(state_of(state)).accessibility_label(sort.name()).accessibility_description(group.about(kept));
        let tick = tick.on_change(move |_, _, cx| {
            ticker.update(cx, |this, cx| {
                if let Some(flow) = &mut this.flow {
                    let Flow { choice, sections, .. } = flow;
                    if let Some(group) = sections[section].safe.iter().find(|g| g.sort == sort) {
                        group.lines.iter().for_each(|l| choice.set(l, state != Tick::All));
                    }
                }
                cx.notify();
            })
        });
        let open = move |cx: &mut App| {
            opener.update(cx, |this, cx| {
                if let Some(flow) = &mut this.flow
                    && !flow.open.remove(&(section, sort))
                {
                    flow.open.insert((section, sort));
                }
                cx.notify();
            })
        };
        let by_button = open.clone();
        let chevron = look::plain_icon_button("open", if is_open { glyphs::CHEVRON_UP } else { glyphs::CHEVRON_DOWN }, format!("{} {}", if is_open { "Hide" } else { "Show" }, look::inside(sort.name())));
        let size = size_text(group.bytes());
        let head = div()
            .id("head")
            .min_h(look::tall(58., 2.))
            .py(px(8.))
            .pl(px(16.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .on_click(move |_, _, cx| open(cx))
            .child(tick_box(tick))
            .child(icon(sort_glyph(sort), 16.))
            .child(two_lines(sort.name(), group.about(kept), cx).ml(px(4.)))
            .when(!size.is_empty(), |d| d.child(body(size, cx).quietly(cx)))
            .child(chevron.on_click(move |_, _, cx| {
                cx.stop_propagation();
                by_button(cx)
            }));
        let lines = is_open.then(|| {
            div().children(group.lines.iter().map(|line| {
                let row = self.line(flow, section, line, false, cx).min_h(look::tall(52., 2.)).py(px(6.)).pl(px(48.)).pr(px(8.));
                row.border_t_1().border_color(color(keys::DIVIDER_STROKE_COLOR_DEFAULT_BRUSH, cx))
            }))
        });
        card(cx).id(sort.name()).child(head).children(lines).into_any_element()
    }

    fn single(&self, flow: &Flow, section: usize, line: &Line, cx: &mut Context<Self>) -> AnyElement {
        card(cx).child(self.line(flow, section, line, true, cx).min_h(look::tall(58., 2.)).py(px(8.)).pl(px(16.)).pr(px(8.))).into_any_element()
    }

    /// One leftover. A click on it tells why it is here.
    fn line(&self, flow: &Flow, section: usize, line: &Line, is_alone: bool, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let this = cx.entity();
        let over = Over::Why(section, line.item.clone());
        let (ticker, clicked) = (this.clone(), line.clone());
        let about = if line.can_come_back { line.why.clone() } else { format!("{} It cannot be brought back.", line.why) };
        let tick = line.may_go.then(|| {
            let tick = CheckBox::new("tick").checked(flow.choice.has(line)).accessibility_label(line.name.clone()).accessibility_description(about.clone());
            tick_box(tick.on_change(move |on, _, cx| {
                ticker.update(cx, |this, cx| {
                    if let Some(flow) = &mut this.flow {
                        flow.choice.set(&clicked, on == ToggleState::Checked);
                    }
                    cx.notify();
                })
            }))
        });
        let (signs, item, name) = (line.signs.clone(), line.item.clone(), line.item.to_string());
        let folder = this.clone();
        let why = Flyout::new("why")
            .placement(FlyoutPlacementMode::BottomEdgeAlignedRight)
            .open(self.over.as_ref() == Some(&over))
            .on_open_change(Self::over_changed(&this, over))
            .target(|flyout, _, _| {
                let flyout = flyout.clone();
                look::plain_icon_button("why-button", glyphs::MORE, "Why is this here?").on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    flyout.show(window, cx)
                })
            })
            .content(move |_, _, cx| {
                let sign = |(i, s): (usize, &engine::review::Sign)| {
                    let mood = if s.is_for { Mood::Good } else { Mood::Careful };
                    let glyph = if s.is_for { glyphs::COMPLETED } else { look::warning() };
                    div().id(i).flex().gap(px(12.)).child(div().pt(px(2.)).child(icon(glyph, 16.).foreground(sign_color(mood, cx)))).child(div().flex_1().min_w_0().child(body(s.text.clone(), cx)))
                };
                let place = item.path().cloned();
                let open = place.map(|_| {
                    let item = item.clone();
                    Button::new("open-folder").content(look::icon_and_text(glyphs::FOLDER_OPEN, "Open folder")).on_click(move |_, _, cx| folder.update(cx, |this, cx| this.show_item(&item, cx)))
                });
                div()
                    .w(px(288.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(strong("Why is this here?", cx))
                    .child(caption(name, cx))
                    .children(signs.iter().enumerate().map(sign))
                    .children(open.map(|b| div().mt(px(4.)).flex().child(b)))
            });
        let size = size_text(line.bytes);
        let _ = is_alone;
        div()
            .id(SharedString::from(line.item.to_string()))
            .flex()
            .items_center()
            .gap(px(12.))
            .children(tick)
            .child(icon(item_glyph(line), 16.))
            .child(two_lines(line.name.clone(), about, cx).ml(px(4.)))
            .when(!size.is_empty(), |d| d.child(body(size, cx).flex_none().quietly(cx)))
            .child(why)
    }
}

pub fn sign_color(mood: Mood, cx: &App) -> gpui_winui::theme::Color {
    gpui_winui::active_theme(cx).color(match mood {
        Mood::Good => keys::SYSTEM_FILL_COLOR_SUCCESS_BRUSH,
        Mood::Careful => keys::SYSTEM_FILL_COLOR_CAUTION_BRUSH,
        Mood::Bad => keys::SYSTEM_FILL_COLOR_CRITICAL_BRUSH,
        Mood::Plain => keys::TEXT_FILL_COLOR_SECONDARY_BRUSH,
    })
}

fn sign_and_word(mood: Mood, word: &'static str, cx: &App) -> AnyElement {
    div().flex().items_center().gap(px(8.)).child(icon(mood.glyph(), 16.).foreground(sign_color(mood, cx))).child(body(word, cx)).into_any_element()
}

fn heading(mood: Mood, name: &'static str, about: String, total: String, cx: &App) -> Div {
    // The user's own things have the colour of the user's own Windows.
    let (glyph, tint) = if mood == Mood::Plain { (glyphs::CONTACT, gpui_winui::active_theme(cx).color(keys::ACCENT_TEXT_FILL_COLOR_PRIMARY_BRUSH)) } else { (mood.glyph(), sign_color(mood, cx)) };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(icon(glyph, 16.).foreground(tint))
        .child(div().flex_1().min_w_0().child(look::section(name, cx)).child(caption(about, cx)))
        .child(caption(total, cx).flex_none())
}
