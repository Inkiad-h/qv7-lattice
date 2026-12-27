//! The frame around all pages: title bar, navigation and the way back.
use crate::look::{self, color};
use crate::state::*;
use engine::{Again, App as Installed, Listed, Work, app};
use gpui::{AnyElement, App, Context, ElementId, Entity, IntoElement, MouseButton, NavigationDirection, Render, SharedString, Window, div, prelude::*, px};
use gpui_winui::icons::glyphs;
use gpui_winui::theme::keys;
use gpui_winui::{
    AutoSuggestBox, InfoBar, InfoBarSeverity, NavigationView, NavigationViewItem, NavigationViewItemInfoBadge, RequestedTheme, SETTINGS_ITEM_KEY, TitleBar,
    set_requested_theme,
};

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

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
    /// Newest first.
    pub history: Vec<Past>,
    pub settings: Settings,
    pub flow: Option<Flow>,
    pub notice: Option<Notice>,
    /// Nothing while the window only shows made-up apps.
    pub work: Option<Arc<Work>>,
    /// The apps with what is needed to work with them.
    pub listed: Arc<Vec<Listed>>,
    pub sources: Arc<HashMap<String, Again>>,
    /// How many flows there were so far.
    pub flows: u64,
    pub is_reading: bool,
    pub is_undoing: bool,
    pub is_resetting: bool,
    pub news: News,
    pub backups: crate::backup_page::Backups,
    pub over: Option<Over>,
    /// The small window with an app that does not exist.
    pub preview: Option<gpui::WindowHandle<gpui_winui::Root>>,
    pub scroll: gpui_winui::ScrollViewHandle,
    /// The search takes the cursor the next time it is drawn.
    pub wants_search: Rc<Cell<bool>>,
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
            notice: None,
            work: None,
            listed: Arc::default(),
            sources: Arc::default(),
            flows: 0,
            is_reading: false,
            is_undoing: false,
            is_resetting: false,
            news: News::default(),
            backups: Default::default(),
            over: None,
            preview: None,
            scroll: gpui_winui::ScrollViewHandle::new(),
            wants_search: Rc::default(),
        }
    }

    pub fn width(window: &Window) -> Width {
        // Large text needs the room of a narrower window.
        match f32::from(window.viewport_size().width) / look::growth() {
            w if w >= 1008. => Width::Wide,
            w if w > 640. => Width::Medium,
            _ => Width::Narrow,
        }
    }

    pub fn edge(window: &Window) -> f32 {
        if Self::width(window) == Width::Narrow { look::NARROW_EDGE } else { look::EDGE }
    }

    pub fn go(&mut self, route: Route, cx: &mut Context<Self>) {
        self.leave_search();
        if route != self.route {
            self.back.push(self.route);
            self.route = route;
        }
        (self.over, self.notice) = (None, None);
        self.apps.open = None;
        self.scroll.set_offset(Default::default());
        cx.notify();
    }

    /// What was searched while choosing for a backup is over with that page.
    fn leave_search(&mut self) {
        if self.route == Route::BackUp {
            self.apps.needle = SharedString::default();
        }
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        self.leave_search();
        if self.route == Route::Apps && self.apps.open.is_some() {
            self.apps.open = None;
        } else if self.route == Route::Flow {
            // What was found is on the Leftovers page. An uninstaller that is still
            // open is not waited for any more.
            if let Some(flow) = &self.flow {
                flow.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.leave_flow(cx);
        } else if let Some(route) = self.back.pop() {
            (self.route, self.notice) = (route, None);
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
        let has_update = |a: &Installed| self.settings.looks_for_updates && self.news.known.shown(&apps.all).any(|(_, b)| b.id == a.id);
        let is_shown = |a: &&Installed| {
            let in_view = match apps.view {
                View::All => true,
                View::Unused => a.is_big_and_unused(),
                View::Preinstalled => a.origin == engine::Origin::Preinstalled && a.loss.is_some(),
                View::Updates => has_update(a),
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
            .focus_request(self.wants_search.clone())
            .on_text_changed(move |text, _, _, cx| {
                let text = text.clone();
                this.update(cx, |this, cx| {
                    if this.apps.needle != text {
                        this.apps.needle = text;
                        // There one searches in the apps too.
                        if !matches!(this.route, Route::Apps | Route::BackUp) {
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
        let bar = TitleBar::new("title")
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
        // It gives the bar its height. What belongs into it lies above it.
        bar.content(div())
    }

    /// The search in the middle of the window, whatever else is in the title bar.
    fn search_in_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.route == Route::Welcome || Self::width(window) == Width::Narrow {
            return None;
        }
        let room = f32::from(window.viewport_size().width);
        let width = (room - 2. * 172.).min(360.);
        Some(div().absolute().top(px(8.)).left(px((room - width) / 2.)).occlude().child(self.search(cx, Some(width))))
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
            Route::Backup | Route::BackUp | Route::Restore => "backup",
            Route::About => "about",
            Route::Settings => SETTINGS_ITEM_KEY,
            _ => "apps",
        };
        let mut view = NavigationView::new("nav")
            .open_pane_length(240.)
            .pane_toggle_button_visible(false)
            .back_button_visible(gpui_winui::NavigationViewBackButtonVisible::Collapsed)
            .settings_visible(true)
            .menu_items([item("apps", "Apps", glyphs::CHECK_LIST), leftovers, item("history", "History", glyphs::HISTORY), item("backup", "Backup and restore", glyphs::SAVE)])
            .footer_menu_items([item("about", "About", glyphs::INFO)])
            .selected(Some(key))
            .on_item_invoked(move |event, window, cx| {
                let route = match event.key.as_ref() {
                    "apps" => Route::Apps,
                    "leftovers" => Route::Leftovers,
                    "history" => Route::History,
                    "backup" => Route::Backup,
                    "about" => Route::About,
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
    pub fn head(&self, name: impl Into<SharedString>, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        div().flex_none().px(px(Self::edge(window))).pt(px(24.)).pb(px(12.)).child(look::title(name, cx)).children(self.notice_bar(cx))
    }

    /// What there is to tell, below the title of any page.
    pub fn notice_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = self.notice.as_ref()?;
        let this = cx.entity();
        let bar = InfoBar::new("notice")
            .severity(if notice.is_good { InfoBarSeverity::Success } else { InfoBarSeverity::Warning })
            .title(notice.title.clone())
            .message(notice.text.clone())
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| {
                    this.notice = None;
                    cx.notify();
                })
            });
        Some(div().pt(px(12.)).child(bar).into_any_element())
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.route {
            Route::Apps => self.apps_page(window, cx),
            Route::Leftovers => self.leftovers_page(window, cx),
            Route::History => self.history_page(window, cx),
            Route::Settings => self.settings_page(window, cx),
            Route::About => self.about_page(window, cx),
            Route::Backup => self.backup_page(window, cx),
            Route::BackUp => self.back_up_page(window, cx),
            Route::Restore => self.restore_page(window, cx),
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
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|this, _, _, cx| {
                if this.route != Route::Welcome {
                    this.go_back(cx);
                }
            }))
            .child(self.title_bar(window, cx))
            .child(div().flex_1().min_h_0().child(main))
            .children(self.search_in_bar(window, cx))
            .children(self.dialogs(cx))
    }
}
