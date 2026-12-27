//! The Apps page: the list with its four views, and what one app is.
use crate::look::{self, body, caption, card, color, divider, icon, icon_and_text, icon_button, logo, message, plain_icon_button, Quiet as _, say, strong, tick_box, two_lines};
use crate::shell::{Shell, Width};
use crate::state::*;
use engine::app::Order;
use engine::{App as Installed, Origin, words};
use gpui::{AnyElement, App, Context, Div, IntoElement, SharedString, Window, div, prelude::*, px};
use gpui_winui::common::overlay::FlyoutPlacementMode;
use gpui_winui::icons::{Glyph, glyphs};
use gpui_winui::text::TypeRamp;
use gpui_winui::theme::{Thickness, keys};
use gpui_winui::{
    Button, CheckBox, DropDownButton, Flyout, HyperlinkButton, InfoBar, InfoBarSeverity, ListView, MenuFlyout, MenuFlyoutItem, MenuFlyoutSeparator,
    ProgressRing, SelectionMode, SelectorBar, SelectorBarItem, ToggleMenuFlyoutItem, ToolTip, ToolTipExt,
};
use std::collections::HashSet;
use std::rc::Rc;

/// The columns behind the name.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Source,
    Installed,
    Used,
    Size,
    Data,
}

impl Column {
    fn width(self) -> f32 {
        let drawn = match self {
            Column::Source => 112.,
            Column::Installed | Column::Used => 112.,
            Column::Size | Column::Data => 96.,
        };
        drawn * look::growth()
    }

    /// Numbers stand below each other on the right.
    fn is_amount(self) -> bool {
        matches!(self, Column::Size | Column::Data)
    }

    fn head(self) -> (&'static str, Order) {
        match self {
            Column::Source => ("Source", Order::Source),
            Column::Installed => ("Installed", Order::Installed),
            Column::Used => ("Last used", Order::Used),
            Column::Size => ("Size", Order::Size),
            Column::Data => ("Data", Order::Data),
        }
    }

    fn text(self, app: &Installed) -> String {
        match self {
            Column::Source => app.origin.name().into(),
            Column::Installed => app.installed.map(|d| d.short()).unwrap_or_default(),
            Column::Used => app.used.map(|d| d.ago()).unwrap_or_default(),
            Column::Size => app.size.map(words::size).unwrap_or_default(),
            Column::Data => app.data.map(words::data).unwrap_or_default(),
        }
    }
}

/// How a screen reader reads a row.
fn spoken(app: &Installed) -> SharedString {
    let size = app.size.map(words::size);
    let data = app.data.filter(|b| *b > 0).map(|b| format!("{} of data", words::size(b)));
    let day = app.installed.map(|d| format!("installed {}", d.long()));
    let parts = [Some(app.name.clone()), Some(app.maker.clone()).filter(|m| !m.is_empty()), Some(app.origin.name().into()), day, size, data];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ").into()
}

fn row(app: &Installed, picture: Option<&look::Logo>, columns: &[Column], is_counted: (bool, bool), cx: &App) -> AnyElement {
    let cell = |column: &Column| {
        let base = div().w(px(column.width())).flex_none().truncate().quietly(cx);
        let base = if column.is_amount() { base.text_right() } else { base };
        let is_coming = match column {
            Column::Size => app.size.is_none() && !is_counted.0,
            Column::Data => app.data.is_none() && !is_counted.1,
            _ => false,
        };
        match column {
            // A grey block says that the size is still coming.
            _ if is_coming => base.flex().justify_end().child(
                div().w(px(56.)).h(px(12.)).rounded(px(4.)).bg(color(keys::CONTROL_FILL_COLOR_SECONDARY_BRUSH, cx)),
            ),
            _ => base.child(column.text(app)),
        }
    };
    let maker = look::font(div(), TypeRamp::Caption, cx).truncate().quietly(cx).child(app.maker.clone());
    div()
        .h(look::tall(56., 2.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(logo(picture, 32., cx))
        .child(div().flex_1().min_w_0().child(div().truncate().child(app.name.clone())).when(!app.maker.is_empty(), |d| d.child(maker)))
        .children(columns.iter().map(cell))
        .into_any_element()
}

impl Shell {
    pub fn app(&self, id: &str) -> Option<&Installed> {
        self.apps.all.iter().find(|a| a.id == id)
    }

    fn choose_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.apps.view = view;
        self.apps.open = None;
        self.apps.is_choosing = false;
        self.apps.picked.clear();
        cx.notify();
    }

    fn views(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let updates = match self.count_updates() {
            0 => "Updates".to_string(),
            n => format!("Updates ({n})"),
        };
        SelectorBar::new("views")
            .items(["All".to_string(), "Big and unused".into(), "Preinstalled".into(), updates].map(SelectorBarItem::new))
            .selected_index(VIEWS.iter().position(|v| *v == self.apps.view))
            .on_selection_changed(move |i, _, cx| this.update(cx, |this, cx| this.choose_view(VIEWS[i], cx)))
    }

    /// The filter, the button for several apps and the menu.
    fn tools(&self, shown: &[Installed], has_pane: bool, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let this = cx.entity();
        let bytes = |list: &[Installed]| list.iter().filter_map(|a| a.size).sum::<u64>();
        let total = |text: String| look::font(div(), TypeRamp::Body, cx).whitespace_nowrap().quietly(cx).child(say(text));
        let mut out: Vec<AnyElement> = Vec::new();
        if self.apps.is_choosing {
            let picked: Vec<Installed> = self.apps.all.iter().filter(|a| self.apps.picked.contains(&a.id)).cloned().collect();
            let text = if picked.is_empty() { "Nothing ticked yet".into() } else { words::count_and_size(picked.len(), "app", bytes(&picked)) };
            let (go, stop, keep) = (this.clone(), this.clone(), this);
            out.push(look::semibold(total(text)).mr(px(4.)).text_color(color(keys::TEXT_FILL_COLOR_PRIMARY_BRUSH, cx)).into_any_element());
            if self.apps.view == View::Updates {
                let start = Button::new("update-several").subtle().disabled(picked.is_empty()).content(icon_and_text(glyphs::DOWNLOAD, "Update"));
                out.push(start.on_click(move |_, _, cx| go.update(cx, |this, cx| this.update_picked(cx))).into_any_element());
            } else {
                let start = Button::new("uninstall-several").subtle().disabled(picked.is_empty()).content(icon_and_text(glyphs::DELETE, "Uninstall"));
                out.push(start.on_click(move |_, _, cx| go.update(cx, |this, cx| this.show_over(Some(Over::ConfirmSeveral), cx))).into_any_element());
                let start = Button::new("back-up-several").subtle().disabled(picked.is_empty()).content(icon_and_text(glyphs::SAVE, "Back up"));
                let ids: HashSet<String> = picked.iter().map(|a| a.id.clone()).collect();
                out.push(start.on_click(move |_, _, cx| keep.update(cx, |this, cx| this.start_backup(Some(ids.clone()), cx))).into_any_element());
            }
            let cancel = Button::new("stop-choosing").subtle().content(icon_and_text(glyphs::CANCEL, "Cancel"));
            out.push(cancel.on_click(move |_, _, cx| stop.update(cx, |this, cx| this.choose_several(false, cx))).into_any_element());
            return out;
        }
        let is_small = has_pane || Self::width(window) != Width::Wide;
        let is_updates = self.apps.view == View::Updates;
        if is_updates && !is_small && !shown.is_empty() {
            out.push(total(words::count(shown.len(), "update")).mr(px(4.)).into_any_element());
        }
        if !is_small && self.apps.is_read && !is_updates {
            let some = shown.len() < self.apps.all.len() && self.apps.view == View::All;
            let count = if some { format!("{} of {}", shown.len(), words::count(self.apps.all.len(), "app")) } else { words::count(shown.len(), "app") };
            let text = if bytes(shown) == 0 { count } else { format!("{count}, {}", words::size(bytes(shown))) };
            out.push(total(text).mr(px(4.)).into_any_element());
        }
        if self.apps.view != View::Preinstalled && (!is_updates || self.count_updates() > 0) {
            out.push(self.source_filter(is_small, cx));
        }
        let choose = this.clone();
        if !is_updates || !shown.is_empty() {
            out.push(icon_button("choose", glyphs::CHECK_LIST, "Choose several apps", move |_, cx| choose.update(cx, |this, cx| this.choose_several(true, cx))).into_any_element());
        }
        let again = this;
        let menu = MenuFlyout::new("list-menu")
            .placement(FlyoutPlacementMode::BottomEdgeAlignedRight)
            .item(
                MenuFlyoutItem::new("Read the list again")
                    .icon(glyphs::REFRESH)
                    .keyboard_accelerator_text("F5")
                    .on_click(move |_, cx| again.update(cx, |this, cx| this.read_apps_and_count(true, cx))),
            )
            .target(|flyout, _, _| {
                let flyout = flyout.clone();
                plain_icon_button("list-more", glyphs::MORE, "More").on_click(move |_, window, cx| flyout.show(window, cx))
            });
        out.push(menu.into_any_element());
        out
    }

    pub fn choose_several(&mut self, yes: bool, cx: &mut Context<Self>) {
        self.apps.is_choosing = yes;
        self.apps.picked.clear();
        self.apps.open = None;
        cx.notify();
    }

    fn source_filter(&self, is_small: bool, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let chosen = &self.apps.sources;
        let mut menu = MenuFlyout::new("sources").placement(FlyoutPlacementMode::BottomEdgeAlignedRight);
        for origin in Origin::ALL {
            let count = self.apps.all.iter().filter(|a| a.origin == origin).count();
            if count == 0 {
                continue;
            }
            let this = this.clone();
            let item = ToggleMenuFlyoutItem::new(origin.name()).keyboard_accelerator_text(count.to_string()).checked(chosen.contains(&origin));
            menu = menu.item(item.on_change(move |on, _, cx| {
                this.update(cx, |this, cx| {
                    if on { this.apps.sources.insert(origin) } else { this.apps.sources.remove(&origin) };
                    cx.notify();
                })
            }));
        }
        let all = this.clone();
        let show_all = MenuFlyoutItem::new("Show all sources").disabled(chosen.is_empty());
        menu = menu.item(MenuFlyoutSeparator).item(show_all.on_click(move |_, cx| {
            all.update(cx, |this, cx| {
                this.apps.sources.clear();
                cx.notify();
            })
        }));
        let text = match chosen.len() {
            0 => "All sources".into(),
            1 => chosen.first().map(|o| o.name()).unwrap_or_default().to_string(),
            n => format!("{n} sources"),
        };
        if is_small {
            let name = format!("Source: {text}");
            let is_on = !chosen.is_empty();
            let menu = menu.target(move |flyout, _, _| {
                let flyout = flyout.clone();
                let button = plain_icon_button("source-button", glyphs::FILTER, name);
                let button = if is_on { button.style(gpui_winui::ButtonStyle::Standard) } else { button };
                button.on_click(move |_, window, cx| flyout.show(window, cx))
            });
            return menu.into_any_element();
        }
        DropDownButton::new("source-button").content(icon_and_text(glyphs::FILTER, text.clone())).accessibility_label(format!("Source: {text}")).flyout(menu).into_any_element()
    }

    fn sort_by(&mut self, order: Order, cx: &mut Context<Self>) {
        if self.apps.order == order {
            self.apps.backwards = !self.apps.backwards;
        } else {
            self.apps.order = order;
            // Big and new first, that is what people look for.
            self.apps.backwards = matches!(order, Order::Size | Order::Data | Order::Installed);
        }
        cx.notify();
    }

    fn heads(&self, columns: &[Column], cx: &mut Context<Self>) -> Div {
        let (order, backwards) = match self.apps.view {
            View::Unused if self.apps.order == Order::Name && !self.apps.backwards => (Order::Size, true),
            _ => (self.apps.order, self.apps.backwards),
        };
        let head = |name: &'static str, by: Order, cx: &mut Context<Self>| {
            let this = cx.entity();
            let mark = (order == by).then(|| icon(if backwards { glyphs::CHEVRON_DOWN } else { glyphs::CHEVRON_UP }, 8.));
            let label = match (order == by, backwards) {
                (false, _) => format!("Sort by {}", name.to_lowercase()),
                (true, false) => format!("{name}, sorted upwards"),
                (true, true) => format!("{name}, sorted downwards"),
            };
            let text = look::font(div(), TypeRamp::Caption, cx).flex().items_center().gap(px(6.)).quietly(cx).child(name).children(mark);
            Button::new(name)
                .subtle()
                .padding(Thickness::new(8., 3., 8., 3.))
                .accessibility_label(label)
                .content(text.into_any_element())
                .on_click(move |_, _, cx| this.update(cx, |this, cx| this.sort_by(by, cx)))
        };
        let boxes = if self.apps.is_choosing { 36. } else { 0. };
        let mut line = div().h(look::tall(32., 1.)).flex_none().flex().items_center().gap(px(16.)).px(px(16.)).child(
            div().flex_1().min_w_0().flex().ml(px(boxes - 8.)).child(head("Name", Order::Name, cx)),
        );
        for column in columns {
            let (name, by) = column.head();
            let cell = div().w(px(column.width())).flex_none().flex();
            let cell = if column.is_amount() { cell.justify_end().mr(px(-8.)).ml(px(8.)) } else { cell.ml(px(-8.)).mr(px(8.)) };
            let cell = cell.child(head(name, by, cx));
            line = if *column == Column::Data {
                line.child(cell.id("data-head").tool_tip("data-about", ToolTip::new("Settings, sign-ins, cache and other files outside of the app's own folder")))
            } else {
                line.child(cell)
            };
        }
        line
    }

    fn list(&self, shown: Rc<Vec<Installed>>, columns: Vec<Column>, cx: &mut Context<Self>) -> AnyElement {
        let (names, rows) = (shown.clone(), shown.clone());
        let (logos, is_counted) = (Rc::new(self.apps.logos.clone()), (self.apps.is_measured, self.apps.is_data_measured));
        let this = cx.entity();
        let is_marked = |a: &Installed| {
            if self.apps.is_choosing { self.apps.picked.contains(&a.id) } else { self.apps.open.as_ref().is_some_and(|o| o.id == a.id) }
        };
        let selected: Vec<usize> = (0..shown.len()).filter(|i| is_marked(&shown[*i])).collect();
        let list = ListView::new("apps", shown.len(), move |i, _, cx| {
            // The list can be shorter than what is still being drawn.
            rows.get(i).map_or_else(|| div().into_any_element(), |app| row(app, logos.get(&app.id), &columns, is_counted, cx))
        })
        .item_label(move |i| names.get(i).map(spoken).unwrap_or_default())
        .accessibility_label("Installed apps")
        .item_padding(Thickness::new(13., 0., 20., 0.))
        .selection_mode(if self.apps.is_choosing { SelectionMode::Multiple } else { SelectionMode::Single })
        .selected(selected)
        .track_scroll(&self.apps.scroll);
        let list = list.on_selection_changed(move |event, _, cx| {
            let id = |i: &usize| shown.get(*i).map(|a| a.id.clone());
            let (added, removed): (Vec<String>, Vec<String>) = (event.added.iter().filter_map(id).collect(), event.removed.iter().filter_map(id).collect());
            this.update(cx, |this, cx| {
                if this.apps.is_choosing {
                    this.apps.picked.extend(added);
                    removed.iter().for_each(|id| _ = this.apps.picked.remove(id));
                } else if let Some(id) = added.first() {
                    this.open_app(id, cx);
                }
                cx.notify();
            })
        });
        list.w_full().flex_1().min_h_0().into_any_element()
    }

    /// One card for each preinstalled app, with what one would lose.
    fn preinstalled(&self, shown: &[Installed], window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if shown.is_empty() {
            let sign = icon(glyphs::COMPLETED, 40.).foreground(gpui_winui::active_theme(cx).color(keys::SYSTEM_FILL_COLOR_SUCCESS_BRUSH));
            return look::centred(message(sign.into_any_element(), "None of them are left", "Nothing that came with this PC can still be uninstalled.", vec![], cx)).into_any_element();
        }
        let mut cards = div().flex().flex_col().gap(px(4.)).child(
            div().mb(px(12.)).child(body("These came with Windows or with the PC. Apps that Windows needs are not in this list.", cx).quietly(cx)),
        );
        for app in shown {
            let (this, id) = (cx.entity(), app.id.clone());
            let about = [app.size.map(words::size), app.loss.clone().filter(|l| !l.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(". ");
            let about = if about.ends_with('.') || about.is_empty() { about } else { format!("{about}.") };
            let line = card(cx).id(SharedString::from(app.id.clone())).min_h(px(68.)).px(px(16.)).py(px(8.)).flex().items_center().gap(px(16.));
            let line = if self.apps.is_choosing {
                let (this, id) = (cx.entity(), id.clone());
                line.child(tick_box(CheckBox::new("tick").checked(self.apps.picked.contains(&id)).accessibility_label(app.name.clone()).on_change(move |on, _, cx| {
                    this.update(cx, |this, cx| {
                        if on == gpui_winui::ToggleState::Checked { this.apps.picked.insert(id.clone()) } else { this.apps.picked.remove(&id) };
                        cx.notify();
                    })
                })))
            } else {
                line
            };
            let line = line.child(logo(self.apps.logos.get(&app.id), 32., cx)).child(two_lines(app.name.clone(), about, cx));
            let button = Button::new("uninstall").content("Uninstall").accessibility_label(format!("Uninstall {}", app.name));
            cards = cards.child(line.when(!self.apps.is_choosing, |l| {
                l.child(button.on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        this.apps.picked = [id.clone()].into();
                        this.show_over(Some(Over::ConfirmSeveral), cx);
                    })
                }))
            }));
        }
        let cards = cards.child(div().mt(px(12.)).child(caption("Windows can bring some of them back with a big update.", cx)));
        self.scrolling("preinstalled", cards, window)
    }

    fn nothing_found(&self, cx: &mut Context<Self>) -> AnyElement {
        let sign = |glyph: Glyph| icon(glyph, 40.).foreground(gpui_winui::active_theme(cx).color(keys::TEXT_FILL_COLOR_SECONDARY_BRUSH)).into_any_element();
        let needle = self.apps.needle.trim();
        let content = if !needle.is_empty() {
            let this = cx.entity();
            let look_for = Button::new("look").content("Look for leftovers").on_click(move |_, _, cx| this.update(cx, |this, cx| this.look_for_older(cx)));
            let text = "It may already be gone from this PC. OCD can still look for what it left behind.";
            message(sign(glyphs::SEARCH), format!("No app matches “{needle}”"), text, vec![look_for.into_any_element()], cx)
        } else if self.apps.view == View::Unused {
            message(sign(glyphs::COMPLETED), "Nothing big is unused", "Every app over 500 MB was opened in the last 3 months, or OCD cannot tell.", vec![], cx)
        } else {
            message(sign(glyphs::FILTER), "No app is from there", "Choose other sources to see more.", vec![], cx)
        };
        look::centred(content).into_any_element()
    }

    pub fn apps_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = Self::width(window);
        let details = self.apps.open.clone().and_then(|d| Some((self.app(&d.id)?.clone(), d)));
        if let (Some((app, details)), true) = (&details, width != Width::Wide) {
            let content = div().w_full().pt(px(24.)).child(self.details(app, details, false, cx));
            return div().size_full().flex().flex_col().child(self.scrolling("details", content, window)).into_any_element();
        }
        let has_pane = details.is_some();
        let shown = Rc::new(self.shown_apps());
        let edge = Self::edge(window);
        let mut columns = vec![Column::Source, Column::Installed, Column::Size];
        if self.apps.view == View::Unused {
            columns[1] = Column::Used;
        } else if has_pane || width != Width::Wide {
            columns.remove(1);
        }
        if width == Width::Narrow {
            columns.retain(|c| *c == Column::Size);
        }
        // Beside the pane there is no room, and the pane says it too.
        let room = if width == Width::Wide { 1080. } else { 760. };
        if !has_pane && f32::from(window.viewport_size().width) / look::growth() >= room {
            columns.push(Column::Data);
        }
        let tools = self.tools(&shown, has_pane, window, cx);
        let is_tight = width == Width::Narrow;
        let bar = div().min_h(px(36.)).flex().flex_wrap().items_center().justify_between().when(!is_tight, |d| d.flex_nowrap()).child(self.views(cx)).child(
            div().flex().flex_none().items_center().gap(px(4.)).children(tools),
        );
        let head = div().flex_none().px(px(edge)).pt(px(24.)).child(look::title("Apps", cx)).children(self.notice_bar(cx)).child(div().mt(px(8.)).children(self.search_on_page(window, cx)).child(bar));
        let problem = self.apps.problem.clone().map(|text| {
            let bar = InfoBar::new("problem").severity(InfoBarSeverity::Warning).title("The list may be old").message(text).closable(false);
            div().px(px(edge)).pt(px(8.)).child(bar)
        });
        let rest = if !self.apps.is_read && self.apps.all.is_empty() {
            look::centred(ProgressRing::new("reading").accessibility_label("Looking for installed apps")).into_any_element()
        } else if self.apps.view == View::Preinstalled {
            div().flex_1().min_h_0().pt(px(12.)).flex().flex_col().child(self.preinstalled(&shown, window, cx)).into_any_element()
        } else if self.apps.view == View::Updates {
            div().flex_1().min_h_0().pt(px(12.)).flex().flex_col().child(self.updates_view(window, cx)).into_any_element()
        } else if shown.is_empty() {
            self.nothing_found(cx)
        } else {
            let note = (self.apps.view == View::Unused).then(|| {
                let text = "Over 500 MB, and not opened for 3 months or longer. “Last used” is an estimate, so OCD ticks nothing here.";
                div().pt(px(4.)).pb(px(4.)).child(body(text, cx).quietly(cx))
            });
            // The rows have an edge of their own.
            let list = div().flex_1().min_h_0().mx(px(-4.)).flex().flex_col().child(self.list(shown, columns.clone(), cx));
            div().flex_1().min_h_0().px(px(edge)).flex().flex_col().children(note).child(self.heads(&columns, cx)).child(list).into_any_element()
        };
        let list = div().flex_1().min_w_0().h_full().flex().flex_col().child(head).children(problem).child(rest);
        let mut page = div().size_full().flex().child(list);
        if let Some((app, details)) = details {
            let pane = gpui_winui::ScrollView::new("pane").size_full().child(div().p(px(24.)).child(self.details(&app, &details, true, cx)));
            page = page.child(div().w(px(336.)).flex_none().h_full().border_l_1().border_color(color(keys::DIVIDER_STROKE_COLOR_DEFAULT_BRUSH, cx)).child(pane));
        }
        page.into_any_element()
    }

    fn details(&self, app: &Installed, more: &Details, is_pane: bool, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let close = this.clone();
        let close = is_pane.then(|| {
            let button = Button::new("close-pane").subtle().padding(Thickness::new(10., 10., 10., 10.)).accessibility_label("Close").content(icon(glyphs::CHROME_CLOSE, 12.).into_any_element());
            button.on_click(move |_, _, cx| {
                close.update(cx, |this, cx| {
                    this.apps.open = None;
                    cx.notify();
                })
            })
        });
        let about = [Some(app.maker.clone()).filter(|m| !m.is_empty()), Some(format!("version {}", app.version)).filter(|_| !app.version.is_empty())];
        let about = about.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let top = div().flex().items_start().justify_between().child(logo(self.apps.logos.get(&app.id), 48., cx)).children(close);
        let name = div().child(look::subtitle(app.name.clone(), cx)).when(!about.is_empty(), |d| d.child(body(about, cx).quietly(cx)));

        let fact = |name: &'static str, value: String| {
            div().id(name).h(look::tall(28., 1.)).flex().items_center().justify_between().gap(px(12.)).child(body(name, cx).flex_none().quietly(cx)).child(body(value, cx).truncate())
        };
        let unknown = || "Not known".to_string();
        let facts = div()
            .child(fact("Source", app.origin.name().into()))
            .child(fact("Installed", app.installed.map_or_else(unknown, |d| d.long())))
            .child(fact("Last used", app.used.map_or_else(unknown, |d| d.ago())))
            .child(fact("Size", app.size.map_or_else(|| if self.apps.is_measured { unknown() } else { "Counting".into() }, words::size)))
            .child(fact("Settings and data", more.data.map_or_else(|| "Counting".into(), |b| if b == 0 { "None found".into() } else { words::size(b) })));

        let mut does: Vec<AnyElement> = Vec::new();
        for (i, start) in more.starts.iter().enumerate() {
            let (this, id) = (this.clone(), more.id.clone());
            let about = if more.starts.len() > 1 { start.name.clone() } else { "Each time you sign in".into() };
            let switch = look::switch(("start", i)).is_on(start.is_on).on_content("").off_content("").accessibility_label(format!("{} starts with Windows", app.name));
            let switch = switch.on_change(move |on, _, cx| this.update(cx, |this, cx| this.switch_start(&id, i, on, cx)));
            does.push(div().id(("starts", i)).flex().items_center().justify_between().gap(px(12.)).child(two_lines("Starts with Windows", about, cx)).child(div().w(px(40.)).flex_none().child(switch)).into_any_element());
        }
        if !more.services.is_empty() {
            let running = more.services.iter().filter(|(_, runs)| *runs).count();
            let count = words::count(more.services.len(), "service");
            let about = match running {
                0 => format!("{count}, not active now"),
                n if n == more.services.len() => format!("{count}, active now"),
                n => format!("{count}, {n} active now"),
            };
            does.push(div().id("runs").child(two_lines("Runs in the background", about, cx)).tool_tip("services", ToolTip::new(join(more.services.iter().map(|(name, _)| name.clone())))).into_any_element());
        }
        if !more.came_along.is_empty() {
            let one = |(name, bytes): &(String, u64)| if *bytes == 0 { name.clone() } else { format!("{name}, {}", words::size(*bytes)) };
            does.push(div().id("along").child(two_lines("Came along with it", join(more.came_along.iter().map(one)), cx)).into_any_element());
        }
        let does = (!does.is_empty()).then(|| {
            let list = div().flex().flex_col().gap(px(8.)).child(look::section("What it does on this PC", cx)).children(does);
            div().flex().flex_col().gap(px(12.)).child(divider(cx)).child(list)
        });
        let knows = more.is_well_known.then(|| {
            let text = "Its installer kept an exact list of what it added, so little will be left to guess.";
            let sign = icon(look::safe(), 16.).foreground(gpui_winui::active_theme(cx).color(keys::SYSTEM_FILL_COLOR_SUCCESS_BRUSH));
            let line = div().flex().gap(px(12.)).child(div().pt(px(2.)).child(sign)).child(div().flex_1().min_w_0().child(strong("OCD knows this app well", cx)).child(caption(text, cx)));
            div().flex().flex_col().gap(px(12.)).child(divider(cx)).child(line)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(!is_pane, |d| d.max_w(px(640.)))
            .child(top)
            .child(name)
            .child(self.main_buttons(app, more, cx))
            .child(divider(cx))
            .child(facts)
            .children(does)
            .children(knows)
    }

    fn main_buttons(&self, app: &Installed, more: &Details, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let name = app.name.clone();
        let (go, id) = (this.clone(), app.id.clone());
        let ask = Flyout::new("confirm")
            .placement(FlyoutPlacementMode::BottomEdgeAlignedLeft)
            .open(self.over == Some(Over::ConfirmUninstall))
            .on_open_change(Self::over_changed(&this, Over::ConfirmUninstall))
            .target(|flyout, _, _| {
                let flyout = flyout.clone();
                Button::new("uninstall").accent().w(px(120.)).content("Uninstall").on_click(move |_, window, cx| flyout.show(window, cx))
            })
            .content(move |_, _, cx| {
                let text = "Its own uninstaller opens first. After that, OCD shows you what it left behind. Nothing of that goes away without your yes.";
                let yes = Button::new("yes").accent().content("Uninstall").on_click(move |_, _, cx| go.update(cx, |this, cx| this.uninstall(vec![id.clone()], cx)));
                question(format!("Uninstall {name}?"), text.into(), yes, cx)
            });
        let change = this.clone();
        let change_id = app.id.clone();
        let change = more.can_change.then(|| {
            Button::new("change").w(px(120.)).content("Change").on_click(move |_, _, cx| change.update(cx, |this, cx| this.change_app(&change_id, cx)))
        });
        let mut menu = MenuFlyout::new("app-menu")
            .placement(FlyoutPlacementMode::BottomEdgeAlignedRight)
            .open(self.over == Some(Over::AppMenu))
            .on_open_change(Self::over_changed(&this, Over::AppMenu))
            .target(|flyout, _, _| {
                let flyout = flyout.clone();
                plain_icon_button("app-more", glyphs::MORE, "More").on_click(move |_, window, cx| flyout.show(window, cx))
            });
        let (reset, reset_id, reset_name) = (this.clone(), app.id.clone(), app.name.clone());
        let size = more.data.filter(|b| *b > 0);
        let undo = if self.settings.deletes { "They are permanently deleted, and you cannot undo this.".to_string() } else { format!("You can undo this for {} days.", self.settings.days) };
        // It opens from the menu, so what it points to cannot be seen.
        let reset = Flyout::new("reset")
            .placement(FlyoutPlacementMode::BottomEdgeAlignedLeft)
            .open(self.over == Some(Over::ConfirmReset))
            .on_open_change(Self::over_changed(&this, Over::ConfirmReset))
            .target(|_, _, _| div().w(px(1.)).h(px(32.)))
            .content(move |_, _, cx| {
                let size = size.map(|b| format!(", up to {}", words::size(b))).unwrap_or_default();
                let text = format!("The app stays, but starts like new. Its settings, sign-ins and cache go{size}. Your own files stay. {undo}");
                let (go, id) = (reset.clone(), reset_id.clone());
                let yes = Button::new("yes").accent().content("Reset").on_click(move |_, _, cx| go.update(cx, |this, cx| this.reset_app(&id, cx)));
                question(format!("Reset {reset_name}?"), text.into(), yes, cx)
            });
        let reset = div().absolute().left_0().top_0().child(reset);
        let (folder, copy, again, back_up, wants_reset) = (this.clone(), this.clone(), this.clone(), this.clone(), this);
        let (id_1, id_2, id_3, id_4) = (app.id.clone(), app.id.clone(), app.id.clone(), app.id.clone());
        menu = menu.item(MenuFlyoutItem::new("Open its folder").icon(glyphs::FOLDER_OPEN).on_click(move |_, cx| folder.update(cx, |this, cx| this.open_folder_of(&id_1, cx))));
        menu = menu.item(MenuFlyoutItem::new("Back up").icon(glyphs::SAVE).on_click(move |_, cx| back_up.update(cx, |this, cx| this.start_backup(Some([id_4.clone()].into()), cx))));
        if more.can_install_again {
            menu = menu.item(MenuFlyoutItem::new("Install again").icon(glyphs::DOWNLOAD).on_click(move |_, cx| again.update(cx, |this, cx| this.install_again(&id_2, cx))));
        }
        if more.can_reset {
            let item = MenuFlyoutItem::new("Reset").icon(glyphs::RESET_DRIVE).disabled(self.is_resetting);
            menu = menu.item(item.on_click(move |window, cx| {
                let this = wants_reset.clone();
                // Only after the menu has closed, because only one can be open.
                window.defer(cx, move |_, cx| this.update(cx, |this, cx| this.show_over(Some(Over::ConfirmReset), cx)));
            }));
        }
        menu = menu.item(MenuFlyoutSeparator).item(
            MenuFlyoutItem::new("Copy details").icon(glyphs::COPY).keyboard_accelerator_text("Ctrl+C").on_click(move |_, cx| copy.update(cx, |this, cx| this.copy_details(&id_3, cx))),
        );
        div().relative().flex().gap(px(8.)).child(reset).child(ask).children(change).child(menu)
    }

    pub fn link(id: &'static str, text: impl Into<SharedString>, on_click: impl Fn(&mut App) + 'static) -> HyperlinkButton {
        HyperlinkButton::new(id).content(text.into()).on_click(move |_, _, cx| on_click(cx))
    }
}

fn join(names: impl Iterator<Item = String>) -> String {
    let names: Vec<String> = names.collect();
    match names.len() {
        0..=3 => names.join(", "),
        n => format!("{} and {} more", names[..2].join(", "), n - 2),
    }
}

/// A question in a flyout: one sentence of explanation, one button.
pub fn question(head: String, text: SharedString, yes: Button, cx: &App) -> Div {
    div().w(px(264.)).flex().flex_col().gap(px(12.)).child(strong(head, cx)).child(body(text, cx)).child(div().mt(px(4.)).flex().child(yes))
}
