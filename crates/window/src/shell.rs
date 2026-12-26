//! The frame around all pages: title bar, navigation and the way back.
use crate::look::{self, color};
use crate::state::*;
use engine::{App as Installed, app};
use gpui::{AnyElement, App, Context, ElementId, Entity, IntoElement, Render, SharedString, Window, div, prelude::*, px};
use gpui_winui::icons::glyphs;
use gpui_winui::theme::keys;
use gpui_winui::{
    AutoSuggestBox, NavigationView, NavigationViewItem, NavigationViewItemInfoBadge, RequestedTheme, SETTINGS_ITEM_KEY, TitleBar,
    set_requested_theme,
};

/// How much room there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Width {
    Narrow,
    Medium,
    Wide,
}

pub struct Shell {
    pub route: Route,
    pub back: Vec<Route>,
    pub nav_open: Option<bool>,
    pub apps: Apps,
    pub waiting: Vec<Waiting>,
    pub history: Vec<Entry>,
    pub settings: Settings,
    pub flow: Option<Flow>,
    pub over: Option<Over>,
    pub scroll: gpui_winui::ScrollViewHandle,
}

impl Shell {
    pub fn new(cx: &mut Context<Self>) -> Shell {
        let _ = cx;
        Shell {
            route: Route::Apps,
            back: vec![],
            nav_open: None,
            apps: Apps::default(),
            waiting: vec![],
            history: vec![],
            settings: Settings::default(),
            flow: None,
            over: None,
            scroll: gpui_winui::ScrollViewHandle::new(),
        }
    }

    pub fn width(window: &Window) -> Width {
        match f32::from(window.viewport_size().width) {
            w if w >= 1008. => Width::Wide,
            w if w > 640. => Width::Medium,
            _ => Width::Narrow,
        }
    }

    pub fn edge(window: &Window) -> f32 {
        if Self::width(window) == Width::Narrow { look::NARROW_EDGE } else { look::EDGE }
    }

    pub fn go(&mut self, route: Route, cx: &mut Context<Self>) {
        if route != self.route {
            self.back.push(self.route);
            self.route = route;
        }
        self.over = None;
        self.apps.open = None;
        self.scroll.set_offset(Default::default());
        cx.notify();
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        if self.route == Route::Apps && self.apps.open.is_some() {
            self.apps.open = None;
        } else if let Some(route) = self.back.pop() {
            self.route = route;
            self.scroll.set_offset(Default::default());
        }
        cx.notify();
    }

    pub fn show_over(&mut self, over: Option<Over>, cx: &mut Context<Self>) {
        self.over = over;
        cx.notify();
    }

    /// Opens or closes one of the things that lie over the page.
    pub fn over_changed(this: &Entity<Self>, over: Over) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let this = this.clone();
        move |open, _, cx| {
            this.update(cx, |this, cx| {
                if open {
                    this.show_over(Some(over.clone()), cx);
                } else if this.over.as_ref() == Some(&over) {
                    this.show_over(None, cx);
                }
            })
        }
    }

    pub fn use_theme(&self, cx: &mut App) {
        let theme = match self.settings.theme {
            Theme::Windows => RequestedTheme::Default,
            Theme::Light => RequestedTheme::Light,
            Theme::Dark => RequestedTheme::Dark,
        };
        set_requested_theme(theme, cx);
    }

    /// The apps of the open view, in its order.
    pub fn shown_apps(&self) -> Vec<Installed> {
        let apps = &self.apps;
        let needle = apps.needle.trim().to_lowercase();
        let is_shown = |a: &&Installed| {
            let in_view = match apps.view {
                View::All => true,
                View::Unused => a.is_big_and_unused(),
                View::Preinstalled => a.origin == engine::Origin::Preinstalled && a.loss.is_some(),
                View::Updates => false,
            };
            in_view && (needle.is_empty() || a.fits(&needle)) && (apps.sources.is_empty() || apps.view == View::Preinstalled || apps.sources.contains(&a.origin))
        };
        let mut list: Vec<&Installed> = apps.all.iter().filter(is_shown).collect();
        match apps.view {
            View::Unused | View::Preinstalled if apps.order == app::Order::Name && !apps.backwards => app::sort(&mut list, app::Order::Size, true),
            _ => app::sort(&mut list, apps.order, apps.backwards),
        }
        list.into_iter().cloned().collect()
    }

    fn search(&self, cx: &mut Context<Self>, width: Option<f32>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let search = AutoSuggestBox::new("search")
            .text(self.apps.needle.clone())
            .placeholder("Search apps")
            .query_icon(glyphs::SEARCH)
            .accessibility_label("Search apps")
            .on_text_changed(move |text, _, _, cx| {
                let text = text.clone();
                this.update(cx, |this, cx| {
                    if this.apps.needle != text {
                        this.apps.needle = text;
                        if this.route != Route::Apps {
                            this.go(Route::Apps, cx);
                        }
                        cx.notify();
                    }
                })
            });
        match width {
            Some(width) => search.width(width),
            None => search,
        }
    }

    pub fn search_on_page(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let room = f32::from(window.viewport_size().width) - 2. * look::NARROW_EDGE;
        (Self::width(window) == Width::Narrow).then(|| div().mb(px(12.)).child(self.search(cx, Some(room))).into_any_element())
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let is_welcome = self.route == Route::Welcome;
        let has_back = !self.back.is_empty() || (self.apps.open.is_some() && Self::width(window) != Width::Wide);
        let (back, pane) = (this.clone(), this);
        let mut bar = TitleBar::new("title")
            .window_title_bar(true)
            .title(engine::NAME)
            .icon(crate::badge::badge(16.))
            .back_button_visible(has_back && !is_welcome)
            .pane_toggle_button_visible(!is_welcome)
            .on_back_requested(move |_, cx| back.update(cx, |this, cx| this.go_back(cx)))
            .on_pane_toggle_requested(move |window, cx| {
                let is_wide = Self::width(window) == Width::Wide;
                pane.update(cx, |this, cx| {
                    this.nav_open = Some(!this.nav_open.unwrap_or(is_wide));
                    cx.notify();
                })
            });
        if !is_welcome && Self::width(window) != Width::Narrow {
            bar = bar.content(self.search(cx, Some(360.)));
        }
        bar
    }

    fn navigation(&self, page: AnyElement, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, opened) = (cx.entity(), cx.entity());
        let item = |key: &'static str, name: &'static str, icon| NavigationViewItem::new(key, name).icon(icon);
        let mut leftovers = item("leftovers", "Leftovers", glyphs::BROOM);
        if !self.waiting.is_empty() {
            leftovers = leftovers
                .info_badge(NavigationViewItemInfoBadge::new(Some(self.waiting.len() as u32)))
                .accessibility_label(format!("Leftovers, {} waiting", engine::words::count(self.waiting.len(), "app")));
        }
        let route = if self.route == Route::Flow { self.flow.as_ref().map_or(Route::Apps, |f| f.from) } else { self.route };
        let key = match route {
            Route::Leftovers => "leftovers",
            Route::History => "history",
            Route::Settings | Route::FromList => SETTINGS_ITEM_KEY,
            _ => "apps",
        };
        let mut view = NavigationView::new("nav")
            .open_pane_length(240.)
            .pane_toggle_button_visible(false)
            .settings_visible(true)
            .menu_items([item("apps", "Apps", glyphs::CHECK_LIST), leftovers, item("history", "History", glyphs::HISTORY)])
            .selected(Some(key))
            .on_item_invoked(move |event, window, cx| {
                let route = match event.key.as_ref() {
                    "apps" => Route::Apps,
                    "leftovers" => Route::Leftovers,
                    "history" => Route::History,
                    _ => Route::Settings,
                };
                let is_wide = Self::width(window) == Width::Wide;
                this.update(cx, |this, cx| {
                    if !is_wide {
                        this.nav_open = None;
                    }
                    this.go(route, cx);
                })
            })
            .on_pane_open_change(move |open, _, cx| {
                opened.update(cx, |this, cx| {
                    this.nav_open = Some(open);
                    cx.notify();
                })
            })
            .content(page);
        if let Some(open) = self.nav_open {
            view = view.pane_open(open);
        }
        view
    }

    /// Everything on a page below its title, in one part that scrolls.
    pub fn scrolling(&self, id: &'static str, content: impl IntoElement, window: &Window) -> AnyElement {
        let edge = Self::edge(window);
        gpui_winui::ScrollView::new(id)
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .child(div().w_full().px(px(edge)).pb(px(24.)).child(content))
            .into_any_element()
    }

    /// The title at the top of a page.
    pub fn head(&self, name: impl Into<SharedString>, window: &Window, cx: &App) -> gpui::Div {
        div().flex_none().px(px(Self::edge(window))).pt(px(24.)).pb(px(8.)).child(look::title(name, cx))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.route {
            Route::Apps => self.apps_page(window, cx),
            Route::Leftovers => self.leftovers_page(window, cx),
            Route::History => self.history_page(window, cx),
            Route::Settings | Route::FromList => self.settings_page(window, cx),
            Route::Welcome => self.welcome_page(cx),
            Route::Flow => self.flow_page(window, cx),
        };
        let page = div().id(ElementId::Name(format!("{:?}", self.route).into())).size_full().flex().flex_col().child(page);
        let main = if self.route == Route::Welcome {
            page.bg(color(keys::LAYER_FILL_COLOR_DEFAULT_BRUSH, cx)).into_any_element()
        } else {
            self.navigation(page.into_any_element(), cx).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.title_bar(window, cx))
            .child(div().flex_1().min_h_0().child(main))
            .children(self.dialogs(cx))
    }
}
