//! Leftovers, History, Settings and the first page.
use crate::look::{self, body, caption, card, icon, logo, message, Quiet as _, title, two_lines};
use crate::shell::{Shell, Width};
use crate::state::*;
use engine::{Day, when, words};
use gpui::{AnyElement, App, Context, Div, IntoElement, SharedString, Window, div, prelude::*, px};
use gpui_winui::common::overlay::FlyoutPlacementMode;
use gpui_winui::icons::{Glyph, glyphs};
use gpui_winui::{Button, ComboBox, ContentDialog, ContentDialogButton, ContentDialogResult, MenuFlyout, MenuFlyoutItem};

pub fn sentence_day(seconds: u64) -> String {
    let day = Day::of(seconds);
    if day == Day::today() { format!("today at {}", when::clock(seconds)) } else { day.near() }
}

/// A line of the settings: sign, name, explanation and something to choose.
pub fn setting(glyph: Glyph, name: &'static str, about: &'static str, control: impl IntoElement, cx: &App) -> AnyElement {
    card(cx).id(name).min_h(px(68.)).px(px(16.)).py(px(8.)).flex().items_center().gap(px(20.)).child(icon(glyph, 20.)).child(two_lines(name, about, cx)).child(div().flex_none().child(control)).into_any_element()
}

pub fn part(name: &'static str, cards: Vec<AnyElement>, cx: &App) -> Div {
    div().flex().flex_col().gap(px(4.)).child(div().mb(px(4.)).child(look::section(name, cx))).children(cards)
}

impl Shell {
    pub fn leftovers_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let waiting = self.waiting.iter().enumerate().map(|(i, w)| {
            let this = this.clone();
            let about = format!("{}. Uninstalled {}", words::count_and_size(w.items, "leftover", w.bytes), sentence_day(w.since));
            let review = Button::new("review").content("Review").accessibility_label(format!("Review the leftovers of {}", w.app));
            let review = review.on_click(move |_, _, cx| this.update(cx, |this, cx| this.open_waiting(i, cx)));
            card(cx).id(("waiting", i)).min_h(px(68.)).px(px(16.)).flex().items_center().gap(px(16.)).child(logo(self.apps.logos.get(&w.id), 32., cx)).child(two_lines(w.app.clone(), about, cx)).child(review).into_any_element()
        });
        let waiting: Vec<AnyElement> = waiting.collect();
        let look_now = Button::new("look").content("Look now").on_click({
            let this = this.clone();
            move |_, _, cx| this.update(cx, |this, cx| this.look_for_older(cx))
        });
        let older = setting(
            glyphs::BROOM,
            "Look for leftovers of apps that are already gone",
            "Compares folders, links and entries with every app on this PC. Nothing is removed yet.",
            look_now,
            cx,
        );
        let older = part("Older apps", vec![older], cx);
        let head = self.head("Leftovers", window, cx);
        let content = if waiting.is_empty() {
            let sign = icon(glyphs::COMPLETED, 40.).into_any_element();
            let text = "When you uninstall an app and it leaves something behind, it shows up here.";
            div().flex().flex_col().gap(px(56.)).child(div().pt(px(120.)).flex().justify_center().child(message(sign, "Nothing is waiting", text, vec![], cx))).child(older)
        } else {
            div().flex().flex_col().gap(px(24.)).child(part("Waiting for you", waiting, cx)).child(older)
        };
        let content = self.scrolling("leftovers", content, window);
        div().size_full().flex().flex_col().child(head).child(content).into_any_element()
    }

    pub fn history_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let head = self.head("History", window, cx);
        if self.history.is_empty() {
            let sign = icon(glyphs::HISTORY, 40.).into_any_element();
            let text = if self.settings.deletes { "Everything that OCD removes is listed here." } else { "Everything that OCD removes is listed here, and can be brought back." };
            return div().size_full().flex().flex_col().child(head).child(look::centred(message(sign, "Nothing was removed yet", text, vec![], cx))).into_any_element();
        }
        let this = cx.entity();
        let kept: u64 = self.history.iter().filter(|e| e.fate == Fate::Kept).map(|e| e.bytes).sum();
        let size = if kept == 0 { "empty".into() } else { words::size(kept) };
        let intro = if self.settings.deletes {
            format!("Leftover trash: {size}. What OCD removes now is permanently deleted.")
        } else {
            format!("Leftover trash: {size}, kept for {} days. Undo brings back leftovers and settings, Install again the app.", self.settings.days)
        };
        let free = Button::new("free").content("Empty leftover trash").disabled(kept == 0).on_click({
            let this = this.clone();
            move |_, _, cx| this.update(cx, |this, cx| this.show_over(Some(Over::FreeSpace), cx))
        });
        let top = div().flex().items_center().justify_between().gap(px(12.)).child(body(intro, cx).flex_1().min_w_0().quietly(cx)).child(free);

        let today = Day::today();
        let group = |e: &Past| match today.0 - Day::of(e.number).0 {
            ..=0 => "Today",
            1..=30 => "This month",
            _ => "Older",
        };
        let mut content = div().flex().flex_col().gap(px(20.)).child(top);
        for name in ["Today", "This month", "Older"] {
            let cards: Vec<AnyElement> = self.history.iter().enumerate().filter(|(_, e)| group(e) == name).map(|(i, e)| self.entry(i, e, cx)).collect();
            if !cards.is_empty() {
                content = content.child(part(name, cards, cx));
            }
        }
        let content = self.scrolling("history", content, window);
        div().size_full().flex().flex_col().child(head).child(content).into_any_element()
    }

    fn entry(&self, i: usize, e: &Past, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let what = match e {
            _ if e.is_reset => format!("Settings, sign-ins and cache, {}", words::size(e.bytes)),
            _ if e.is_restore => format!("Settings from before the backup, {}", words::size(e.bytes)),
            _ => words::count_and_size(e.items, "leftover", e.bytes),
        };
        let stayed = match e.stayed {
            0 => String::new(),
            1 => " 1 of them stayed.".into(),
            n => format!(" {n} of them stayed."),
        };
        let today = Day::today();
        let (fate, word) = match e.fate {
            // Some of it needs permission to go, so it waits for the next time.
            Fate::Kept if e.until(self.settings.days) < today => ("Can still be undone".into(), None),
            Fate::Kept => (format!("Can be undone until {}", e.until(self.settings.days).long()), None),
            Fate::BroughtBack(day) => (format!("Brought back {}", day.near()), Some("Brought back")),
            Fate::Deleted(day) => (format!("Permanently deleted {}", day.near()), Some("Permanently deleted")),
        };
        let about = format!("{what}.{stayed} {fate}");
        let name = match e {
            _ if e.is_reset => format!("{}, reset", e.app),
            _ if e.is_restore => format!("{}, restored", e.app),
            _ => e.app.clone(),
        };
        let mut line = card(cx).id(("entry", i)).min_h(px(68.)).pl(px(16.)).pr(px(8.)).flex().items_center().gap(px(8.)).child(div().mr(px(8.)).child(logo(self.apps.logos.get(&e.app_id), 32., cx))).child(two_lines(name, about, cx));
        let number = e.number;
        if let Some(word) = word {
            line = line.child(caption(word, cx).flex_none());
        } else {
            if e.again.is_some() && !e.is_reset && !e.is_restore {
                let (this, app) = (this.clone(), e.app_id.clone());
                let again = Button::new("install").content("Install again").accessibility_label(format!("Install {} again", e.app));
                line = line.child(again.on_click(move |_, _, cx| this.update(cx, |this, cx| this.install_again(&app, cx))));
            }
            let (this, undo) = (this.clone(), Button::new("undo").disabled(self.is_undoing).content("Undo").accessibility_label(format!("Undo for {}", e.app)));
            line = line.child(undo.on_click(move |_, _, cx| this.update(cx, |this, cx| this.undo(number, cx))));
        }
        let menu = MenuFlyout::new("entry-menu").placement(FlyoutPlacementMode::BottomEdgeAlignedRight);
        let menu = if word.is_some() {
            menu.item(MenuFlyoutItem::new("Remove from this list").icon(glyphs::CANCEL).on_click(move |_, cx| this.update(cx, |this, cx| this.forget_entry(number, cx))))
        } else {
            menu.item(MenuFlyoutItem::new("Permanently delete").icon(glyphs::DELETE).on_click(move |_, cx| this.update(cx, |this, cx| this.delete_for_good(vec![number], cx))))
        };
        line.child(menu.target(|flyout, _, _| {
            let flyout = flyout.clone();
            look::plain_icon_button("entry-more", glyphs::MORE, "More").on_click(move |_, window, cx| flyout.show(window, cx))
        }))
        .into_any_element()
    }

    pub fn settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let s = self.settings.clone();
        let change = |cx: &mut Context<Self>, act: fn(&mut Settings, usize)| {
            let this = cx.entity();
            move |to: usize, cx: &mut App| {
                this.update(cx, |this, cx| {
                    let before = this.settings.clone();
                    act(&mut this.settings, to);
                    this.settings_changed(before, cx);
                })
            }
        };
        let switch = |id: &'static str, is_on: bool, name: &'static str, act: fn(&mut Settings, usize), cx: &mut Context<Self>| {
            let set = change(cx, act);
            look::switch(id).is_on(is_on).accessibility_label(name).on_change(move |on, _, cx| set(usize::from(on), cx))
        };
        let choice = |id: &'static str, items: &[&'static str], at: usize, name: &'static str, act: fn(&mut Settings, usize), cx: &mut Context<Self>| {
            let set = change(cx, act);
            ComboBox::new(id).items(items.iter().copied()).selected_index(Some(at)).width(200. + 80. * (look::growth() - 1.)).accessibility_label(name).on_selection_changed(move |to, _, cx| if let Some(to) = to { set(to, cx) })
        };
        const DAYS: [u32; 3] = [7, 30, 90];
        const SPACE: [Option<u32>; 4] = [Some(1), Some(5), Some(20), None];
        const THEMES: [Theme; 3] = [Theme::Windows, Theme::Light, Theme::Dark];
        let notice = switch("notice", s.notices, "Notice when I uninstall an app", |s, on| s.notices = on == 1, cx);
        let asks = choice("asks", &["Small window", "Notification"], usize::from(!s.asks_in_window), "How OCD asks", |s, to| s.asks_in_window = to == 0, cx);
        let keep = switch("keep", s.keeps_settings, "Keep my settings and sign-ins", |s, on| s.keeps_settings = on == 1, cx);
        let deletes = switch("deletes", s.deletes, "Permanently delete", |s, on| s.deletes = on == 1, cx);
        let days = choice("days", &["7 days", "30 days", "90 days"], DAYS.iter().position(|d| *d == s.days).unwrap_or(1), "Keep leftover trash for", |s, to| s.days = DAYS[to], cx).disabled(s.deletes);
        let space = choice("space", &["1 GB", "5 GB", "20 GB", "No limit"], SPACE.iter().position(|g| *g == s.gigabytes).unwrap_or(1), "Leftover trash limit", |s, to| s.gigabytes = SPACE[to], cx).disabled(s.deletes);
        let theme = choice("theme", &["Use Windows setting", "Light", "Dark"], THEMES.iter().position(|t| *t == s.theme).unwrap_or(0), "Theme", |s, to| s.theme = THEMES[to], cx);
        let updates = switch("updates", s.looks_for_updates, "Look for app updates", |s, on| s.looks_for_updates = on == 1, cx);
        let preview = cx.entity();
        let preview = Button::new("preview").content("Show preview").on_click(move |_, _, cx| preview.update(cx, |this, cx| this.show_preview(cx)));
        // Beside each other they leave too little room for the words.
        let is_narrow = Self::width(window) == Width::Narrow;
        let asks = div().flex().items_center().gap(px(8.)).when(is_narrow, |d| d.flex_col().items_end()).child(preview).child(asks);
        let leave = cx.entity();
        let quit = Button::new("quit").content("Quit").accessibility_label("Quit OCD").on_click(move |_, window, cx| leave.update(cx, |this, cx| this.quit(window, cx)));
        let quit_about = if s.notices {
            "Also stops what runs in the background, until you open OCD again or restart Windows"
        } else {
            "Closes everything. Nothing of OCD keeps running."
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(part("Closing", vec![setting(glyphs::POWER_BUTTON, "Quit OCD", quit_about, quit, cx)], cx))
            .child(part(
                "Uninstall checker",
                vec![
                    setting(glyphs::VIEW, "Notice when I uninstall an app", "Works for Windows Settings and other tools too. OCD then starts with Windows and waits quietly.", notice, cx),
                    setting(glyphs::RINGER, "How OCD asks", "Only when something was left behind", asks, cx),
                ],
                cx,
            ))
            .child(part(
                "Your apps",
                vec![
                    setting(glyphs::SYNC, "Look for app updates", "Once a day, through winget. Needs the internet.", updates, cx),
                ],
                cx,
            ))
            .child(part(
                "Removing",
                vec![
                    setting(glyphs::CONTACT, "Keep my settings and sign-ins", "For apps you may install again. You can still change this for each app.", keep, cx),
                    setting(glyphs::DELETE, "Permanently delete", "Leftovers skip the leftover trash and are gone at once. You cannot undo it.", deletes, cx),
                    setting(glyphs::UNDO, "Keep leftover trash for", "Until then you can undo. After that it is permanently deleted.", days, cx),
                    setting(glyphs::HARD_DRIVE, "Leftover trash limit", "The oldest items go first when it gets full", space, cx),
                ],
                cx,
            ))
            .child(part("Look", vec![setting(glyphs::PERSONALIZE, "Theme", "", theme, cx)], cx));
        let head = self.head("Settings", window, cx);
        let content = self.scrolling("settings", content, window);
        div().size_full().flex().flex_col().child(head).child(content).into_any_element()
    }

    pub fn welcome_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (this, start) = (cx.entity(), cx.entity());
        let switch = look::switch("notice").is_on(self.settings.notices).accessibility_label("Notice when I uninstall an app").on_change(move |on, _, cx| {
            this.update(cx, |this, cx| {
                this.settings.notices = on;
                cx.notify();
            })
        });
        let text = "OCD finds what apps leave on your PC after they are gone, and shows it to you before anything is removed.";
        let question = setting(glyphs::VIEW, "Notice when I uninstall an app", "OCD starts with Windows, waits quietly, and asks if something was left behind.", switch, cx);
        let content = div()
            .w(px(520.))
            .max_w_full()
            .px(px(16.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(24.))
            .child(crate::badge::badge(64.))
            .child(title("Uninstall apps. Leave nothing behind.", cx).text_center())
            .child(body(text, cx).max_w(px(480.)).text_center().quietly(cx))
            .child(div().w_full().child(question))
            .child(Button::new("start").accent().content("Start").on_click(move |_, _, cx| start.update(cx, |this, cx| this.start(cx))))
            .child(caption("You can change this in Settings at any time.", cx));
        look::centred(content).into_any_element()
    }

    /// Questions that cover the whole window. There are only two.
    pub fn dialogs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let this = cx.entity();
        let picked: Vec<_> = self.apps.all.iter().filter(|a| self.apps.picked.contains(&a.id)).collect();
        let ids: Vec<String> = picked.iter().map(|a| a.id.clone()).collect();
        let head = match picked.as_slice() {
            [one] => format!("Uninstall {}?", one.name),
            many => format!("Uninstall {}?", words::count(many.len(), "app")),
        };
        let text = if picked.len() == 1 { "Its own uninstaller runs first. After that you see what it left behind." } else { "Their uninstallers run one after the other. After that you see what all of them left behind." };
        let row = |a: &&engine::App| div().id(SharedString::from(a.id.clone())).flex().items_center().gap(px(12.)).child(logo(self.apps.logos.get(&a.id), 24., cx)).child(body(a.name.clone(), cx).truncate());
        let names = gpui_winui::ScrollView::new("names").max_h(px(240.)).child(div().flex().flex_col().gap(px(12.)).children(picked.iter().map(row)));
        let go = this.clone();
        let several = ContentDialog::new("several")
            .open(self.over == Some(Over::ConfirmSeveral))
            .title(head)
            .content(div().flex().flex_col().gap(px(20.)).child(body(text, cx)).child(names))
            .primary_button_text("Uninstall")
            .close_button_text("Cancel")
            .default_button(ContentDialogButton::Primary)
            .on_result(move |result, _, cx| {
                let ids = ids.clone();
                go.update(cx, |this, cx| {
                    this.show_over(None, cx);
                    if result == ContentDialogResult::Primary {
                        this.uninstall(ids, cx);
                    }
                })
            });
        let kept: Vec<&Past> = self.history.iter().filter(|e| e.fate == Fate::Kept).collect();
        let (numbers, bytes): (Vec<u64>, u64) = (kept.iter().map(|e| e.number).collect(), kept.iter().map(|e| e.bytes).sum());
        let text = format!("The leftovers of {}, {}, will be permanently deleted. After that you cannot bring them back.", words::count(kept.len(), "app"), words::size(bytes));
        let free = ContentDialog::new("free-space")
            .open(self.over == Some(Over::FreeSpace))
            .title("Empty the leftover trash?")
            .content(body(text, cx))
            .primary_button_text("Empty")
            .close_button_text("Keep them")
            .default_button(ContentDialogButton::Close)
            .on_result(move |result, _, cx| {
                let numbers = numbers.clone();
                this.update(cx, |this, cx| {
                    this.show_over(None, cx);
                    if result == ContentDialogResult::Primary {
                        this.delete_for_good(numbers, cx);
                    }
                })
            });
        vec![several.into_any_element(), free.into_any_element()]
    }
}
