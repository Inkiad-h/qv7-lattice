//! The view "Updates": newer versions that winget knows, one after the other.
use crate::jobs::Works;
use crate::look::{self, body, caption, card, color, icon, logo, message, quiet, two_lines};
use crate::shell::{Shell, Width};
use crate::state::*;
use engine::updates::{Ended, STOPPED, Step, Update, show_news};
use engine::{App as Installed, Day, Origin, when, words};
use gpui::{AnyElement, App, Context, Div, IntoElement, SharedString, Window, div, prelude::*, px};
use gpui_winui::common::overlay::FlyoutPlacementMode;
use gpui_winui::icons::{Glyph, glyphs};
use gpui_winui::theme::{ResourceKey, keys};
use gpui_winui::{Button, CheckBox, InfoBar, InfoBarAction, InfoBarSeverity, MenuFlyout, MenuFlyoutItem, MenuFlyoutSeparator, ProgressRing, ToggleState};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// After a look that failed, OCD waits this long before it looks again by itself.
const PATIENCE: Duration = Duration::from_secs(3600);

/// How far it is, in a few words.
pub fn step_text(step: Step) -> String {
    match step {
        Step::Waiting => "Waiting".into(),
        Step::Downloading(part) => format!("Downloading, {:.0} %", part * 100.),
        Step::Installing => "Installing".into(),
    }
}

fn big(glyph: Glyph, key: ResourceKey, cx: &App) -> AnyElement {
    icon(glyph, 40.).foreground(gpui_winui::active_theme(cx).color(key)).into_any_element()
}

/// How it got here, for the line below the name.
fn way(origin: Origin) -> &'static str {
    match origin {
        Origin::Winget => "Installed with winget",
        Origin::Website => "Installed from a website, also found in winget",
        _ => "Also found in winget",
    }
}

impl Shell {
    /// The updates that the user should see, for the apps that fit the search.
    pub fn shown_updates(&self) -> Vec<(Update, Installed)> {
        let shown = self.shown_apps();
        self.news.known.shown(&self.apps.all).filter(|(_, a)| shown.iter().any(|s| s.id == a.id)).map(|(u, a)| (u.clone(), a.clone())).collect()
    }

    pub fn count_updates(&self) -> usize {
        if self.settings.looks_for_updates { self.news.known.shown(&self.apps.all).count() } else { 0 }
    }

    /// Once a day, when the user has turned it on.
    pub fn look_if_due(&mut self, cx: &mut Context<Self>) {
        let is_calm = self.news.tried.is_none_or(|t| t.elapsed() > PATIENCE);
        if self.settings.looks_for_updates && self.apps.is_read && is_calm && !self.news.is_at_work && self.news.known.is_due() {
            self.look_for_updates(cx);
        }
    }

    pub fn look_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.news.is_at_work || std::mem::replace(&mut self.news.is_looking, true) {
            return;
        }
        (self.news.problem, self.news.tried) = (None, Some(Instant::now()));
        self.news.doing.clear();
        cx.notify();
        let all = self.listed.clone();
        self.work(
            cx,
            move |work| work.look_for_updates(&all, &AtomicBool::new(false)),
            |this, result, cx| {
                this.news.is_looking = false;
                match result {
                    Ok(known) => this.news.known = known,
                    Err(why) => this.news.problem = Some(crate::act::sentence(&why)),
                }
                cx.notify();
            },
        );
    }

    /// From the page that asks whether to look at all.
    pub fn turn_updates_on(&mut self, cx: &mut Context<Self>) {
        let before = self.settings.clone();
        self.settings.looks_for_updates = true;
        self.settings_changed(before, cx);
    }

    fn change_known(&mut self, change: impl FnOnce(&engine::Work) -> engine::updates::Updates + Send + 'static, cx: &mut Context<Self>) {
        self.work(cx, change, |this, known, cx| {
            this.news.known = known;
            cx.notify();
        });
    }

    fn what_is_new(&mut self, update: Update, cx: &mut Context<Self>) {
        self.work(
            cx,
            move |_| show_news(&update),
            |this, result, cx| {
                if let Err(why) = result {
                    this.tell(false, "There is nothing to read", crate::act::sentence(&why), cx);
                }
            },
        );
    }

    /// Puts these into the row. They are updated one after the other.
    pub fn update_apps(&mut self, wanted: Vec<Update>, cx: &mut Context<Self>) {
        for one in wanted {
            let is_waiting = matches!(self.news.doing.get(&one.app_id), Some(Doing::At(_)));
            if !is_waiting {
                self.news.doing.insert(one.app_id.clone(), Doing::At(Step::Waiting));
                self.news.queue.push_back(one);
            }
        }
        self.notice = None;
        cx.notify();
        if !self.news.is_at_work {
            (self.news.done, self.news.needs_restart) = (0, false);
            self.next_update(cx);
        }
    }

    fn next_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = self.news.queue.pop_front() else {
            self.news.is_at_work = false;
            if self.news.done > 0 {
                let title = if self.news.done == 1 { "1 app is up to date again".into() } else { format!("{} apps are up to date again", self.news.done) };
                self.tell(true, title, if self.news.needs_restart { "Windows has to restart before all of it works." } else { "" }, cx);
            }
            self.read_apps(cx);
            cx.notify();
            return;
        };
        self.news.is_at_work = true;
        let stop = Arc::new(AtomicBool::new(false));
        self.news.now = Some((update.app_id.clone(), stop.clone()));
        let id = update.app_id.clone();
        let heard = id.clone();
        self.work_on(
            cx,
            move |work, tell| {
                let ended = work.update(&update, &stop, &|step| tell(step));
                (ended, work.shelf.updates())
            },
            move |this, step, cx| {
                this.news.doing.insert(heard.clone(), Doing::At(step));
                cx.notify();
            },
            move |this, (ended, known), cx| {
                (this.news.known, this.news.now) = (known, None);
                match ended {
                    Ok(how) => {
                        this.news.doing.remove(&id);
                        this.news.done += 1;
                        this.news.needs_restart |= how == Ended::NeedsRestart;
                    }
                    Err(why) if why == STOPPED => _ = this.news.doing.remove(&id),
                    Err(why) => _ = this.news.doing.insert(id, Doing::Failed(crate::act::sentence(&why))),
                }
                this.next_update(cx);
            },
        );
    }

    fn stop_update(&mut self, id: &str, cx: &mut Context<Self>) {
        match &self.news.now {
            Some((now, stop)) if now == id => stop.store(true, Ordering::Relaxed),
            _ => {
                self.news.queue.retain(|u| u.app_id != id);
                self.news.doing.remove(id);
            }
        }
        cx.notify();
    }

    pub fn update_picked(&mut self, cx: &mut Context<Self>) {
        let picked = std::mem::take(&mut self.apps.picked);
        let wanted = self.shown_updates().into_iter().map(|(u, _)| u).filter(|u| picked.contains(&u.app_id)).collect();
        self.choose_several(false, cx);
        self.update_apps(wanted, cx);
    }

    fn checked_text(&self) -> String {
        let day = match Day::of(self.news.known.looked) {
            day if day == Day::today() => format!("today at {}", when::clock(self.news.known.looked)),
            day => day.near(),
        };
        format!("Last checked {day}, through winget.")
    }

    pub fn updates_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        if !self.settings.looks_for_updates {
            let on = Button::new("turn-on").accent().content("Turn on").on_click(move |_, _, cx| this.update(cx, |this, cx| this.turn_updates_on(cx)));
            let text = "OCD asks winget, Microsoft’s own tool. For this, and for installing apps, it needs the internet.";
            return look::centred(message(big(glyphs::SYNC, keys::TEXT_FILL_COLOR_SECONDARY_BRUSH, cx), "Look for app updates?", text, vec![on.into_any_element()], cx)).into_any_element();
        }
        let shown = self.shown_updates();
        let is_new = self.news.known.looked == 0;
        let (check, all, again) = (this.clone(), this.clone(), this.clone());
        let check = Button::new("check").content("Check now").disabled(self.news.is_looking || self.news.is_at_work).on_click(move |_, _, cx| check.update(cx, |this, cx| this.look_for_updates(cx)));
        let problem = self.news.problem.clone().map(|text| {
            let action = InfoBarAction::button("Try again", move |_, cx| again.update(cx, |this, cx| this.look_for_updates(cx)));
            div().pb(px(12.)).child(InfoBar::new("no-updates").severity(InfoBarSeverity::Warning).title("OCD could not look for updates").message(text).closable(false).action(action))
        });
        if shown.is_empty() {
            let content = if self.news.is_looking || (is_new && self.news.problem.is_none()) {
                div().flex().flex_col().items_center().gap(px(16.)).child(ProgressRing::new("looking").accessibility_label("Looking for updates")).child(body("Looking for updates", cx).text_color(quiet(cx)))
            } else if self.news.known.shown(&self.apps.all).next().is_some() {
                message(big(glyphs::FILTER, keys::TEXT_FILL_COLOR_SECONDARY_BRUSH, cx), "No update fits", "Look for something else, or choose other sources.", vec![], cx)
            } else if is_new {
                message(big(glyphs::SYNC, keys::TEXT_FILL_COLOR_SECONDARY_BRUSH, cx), "Not checked yet", "", vec![], cx)
            } else {
                let left_out = self.left_out(cx).map(IntoElement::into_any_element);
                let good = big(glyphs::COMPLETED, keys::SYSTEM_FILL_COLOR_SUCCESS_BRUSH, cx);
                message(good, "Everything is up to date", self.checked_text(), [Some(check.into_any_element()), left_out].into_iter().flatten().collect(), cx)
            };
            let edge = px(Self::edge(window));
            return div().flex_1().min_h_0().flex().flex_col().child(div().px(edge).children(problem)).child(look::centred(content)).into_any_element();
        }
        let about = if self.news.is_looking { "Looking for updates".into() } else { self.checked_text() };
        let ring = self.news.is_looking.then(|| ProgressRing::new("looking").size(px(16.)).accessibility_label("Looking for updates"));
        let open: Vec<Update> = shown.iter().map(|(u, _)| u).filter(|u| !matches!(self.news.doing.get(&u.app_id), Some(Doing::At(_)))).cloned().collect();
        let text = if open.len() == 1 { "Update it".into() } else { format!("Update all {}", open.len()) };
        let every = Button::new("update-all").accent().disabled(open.is_empty() || self.news.is_looking).content(if open.is_empty() { "Updating".into() } else { SharedString::from(text) });
        let every = every.on_click(move |_, _, cx| all.update(cx, |this, cx| this.update_apps(open.clone(), cx)));
        let top = div()
            .min_h(px(32.))
            .mb(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .children(ring)
            .child(body(about, cx).flex_1().min_w_0().truncate().text_color(quiet(cx)))
            .when(!self.apps.is_choosing, |d| d.child(check).child(every));
        let foot = div().mt(px(12.)).flex().items_center().gap(px(8.)).child(caption("Store apps and games are updated by their own store.", cx)).children(self.left_out(cx));
        let is_narrow = Self::width(window) == Width::Narrow;
        let cards: Vec<AnyElement> = shown.iter().map(|(u, a)| self.update_card(u, a, is_narrow, cx)).collect();
        let content = div().flex().flex_col().children(problem).child(top).child(div().flex().flex_col().gap(px(4.)).children(cards)).child(foot);
        self.scrolling("updates", content, window)
    }

    /// The way back for what the user does not want to hear about.
    fn left_out(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let count = self.news.known.left_out();
        let this = cx.entity();
        let text = format!("Show {} that you left out", words::count(count, "app"));
        (count > 0).then(|| Self::link("left-out", text, move |cx| this.update(cx, |this, cx| this.change_known(|work| work.shelf.allow_all_updates(), cx))))
    }

    fn update_card(&self, update: &Update, app: &Installed, is_narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let doing = self.news.doing.get(&app.id);
        let versions = format!("{} to {}", update.from, update.to);
        let (about, is_bad) = match doing {
            Some(Doing::Failed(why)) => (why.to_string(), true),
            _ if is_narrow => (versions, false),
            _ => (format!("{versions}. {}", way(app.origin)), false),
        };
        let line = card(cx).id(SharedString::from(app.id.clone())).min_h(px(68.)).pl(px(16.)).pr(px(8.)).py(px(8.)).flex().items_center().gap(px(16.));
        let tick = self.apps.is_choosing.then(|| {
            let (this, id) = (this.clone(), app.id.clone());
            CheckBox::new("tick").checked(self.apps.picked.contains(&id)).accessibility_label(app.name.clone()).on_change(move |on, _, cx| {
                this.update(cx, |this, cx| {
                    if on == ToggleState::Checked { this.apps.picked.insert(id.clone()) } else { this.apps.picked.remove(&id) };
                    cx.notify();
                })
            })
        });
        let line = line.children(tick).child(logo(self.apps.logos.get(&app.id), 32., cx)).child(two_problems(app.name.clone(), about, is_bad, cx));
        if self.apps.is_choosing {
            return line.into_any_element();
        }
        if let Some(Doing::At(step)) = doing {
            let id = app.id.clone();
            let stop = Button::new("stop").content("Stop").disabled(*step == Step::Installing).accessibility_label(format!("Do not update {}", app.name));
            return line
                .child(ProgressRing::new("updating").size(px(16.)).accessibility_label(format!("Updating {}", app.name)))
                .child(body(step_text(*step), cx).flex_none().text_color(quiet(cx)))
                .child(stop.on_click(move |_, _, cx| this.update(cx, |this, cx| this.stop_update(&id, cx))))
                .into_any_element();
        }
        let word = if is_bad { "Try again" } else { "Update" };
        let (go, one) = (this.clone(), update.clone());
        let go = Button::new("update").content(word).accessibility_label(format!("{word}: {}", app.name)).on_click(move |_, _, cx| go.update(cx, |this, cx| this.update_apps(vec![one.clone()], cx)));
        let (skip, never, news) = (this.clone(), this.clone(), this);
        let (one, two, three) = (update.clone(), update.clone(), update.clone());
        let menu = MenuFlyout::new("update-menu")
            .placement(FlyoutPlacementMode::BottomEdgeAlignedRight)
            .open(self.over == Some(Over::UpdateMenu(app.id.clone())))
            .on_open_change(Self::over_changed(&cx.entity(), Over::UpdateMenu(app.id.clone())))
            .item(MenuFlyoutItem::new("Skip this version").on_click(move |_, cx| {
                let one = one.clone();
                skip.update(cx, |this, cx| this.change_known(move |work| work.shelf.skip_update(&one), cx))
            }))
            .item(MenuFlyoutItem::new("Never update this app").on_click(move |_, cx| {
                let two = two.clone();
                never.update(cx, |this, cx| this.change_known(move |work| work.shelf.never_update(&two), cx))
            }))
            .item(MenuFlyoutSeparator)
            .item(MenuFlyoutItem::new("What is new").icon(glyphs::OPEN_IN_NEW_WINDOW).on_click(move |_, cx| news.update(cx, |this, cx| this.what_is_new(three.clone(), cx))))
            .target(|flyout, _, _| {
                let flyout = flyout.clone();
                look::plain_icon_button("update-more", glyphs::MORE, "More").on_click(move |_, window, cx| flyout.show(window, cx))
            });
        line.child(div().flex_none().flex().items_center().gap(px(8.)).child(go).child(menu)).into_any_element()
    }
}

/// Like `two_lines`, but the second line can say what went wrong.
pub fn two_problems(name: impl Into<SharedString>, about: String, is_bad: bool, cx: &App) -> Div {
    if !is_bad {
        return two_lines(name, about, cx);
    }
    let about = caption(about, cx).text_color(color(keys::SYSTEM_FILL_COLOR_CRITICAL_BRUSH, cx));
    div().flex_1().min_w_0().child(body(name, cx).truncate()).child(about)
}
