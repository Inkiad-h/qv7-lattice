//! The real window with made-up apps, for working on the design. There is no engine
//! behind it, so nothing on this PC can change. `design.ps1` starts it again after
//! every change, and it comes back on the same page and in the same place.
use crate::sample::{self, SCREENS, SMALL_SCREENS};
use crate::shell::Shell;
use crate::small::Small;
use crate::state::Theme;
use crate::{open_small, place};
use engine::keep::Place;
use gpui::{App, AppContext, Entity, WindowHandle, px, size};
use gpui_winui::Root;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// Where the window was before the program was built again.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Last {
    screen: String,
    /// Not kept: it always starts light, and F9 is only for a look at the dark.
    #[serde(skip)]
    is_dark: bool,
    pub place: Option<Place>,
}

impl Last {
    pub fn read(file: &Path) -> Last {
        std::fs::read(file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
    }

    fn save(&self, file: &Path) {
        // Only a comfort, so a failure does not matter.
        _ = serde_json::to_vec(self).map(|raw| std::fs::write(file, raw));
    }
}

fn names() -> Vec<&'static str> {
    SCREENS.iter().map(|s| s.0).chain(SMALL_SCREENS.iter().map(|s| s.0)).collect()
}

struct Live {
    root: WindowHandle<Root>,
    shell: Entity<Shell>,
    last: Last,
    small: Option<WindowHandle<Root>>,
}

type Shared = Rc<RefCell<Live>>;

/// Shows the chosen page. The large window only gets another size when the user
/// goes to another page, not after it was built again.
fn show(live: &Shared, resizes: bool, cx: &mut App) {
    let (root, shell, last, old) = {
        let mut live = live.borrow_mut();
        (live.root, live.shell.clone(), live.last.clone(), live.small.take())
    };
    if let Some(old) = old {
        _ = old.update(cx, |_, window, _| window.remove_window());
    }
    let name = last.screen.as_str();
    println!("{name}{}", if last.is_dark { ", dark" } else { "" });
    let theme = if last.is_dark { Theme::Dark } else { Theme::Light };
    gpui_winui::text::set_text_scale(sample::text_scale(name));
    if SMALL_SCREENS.iter().any(|s| s.0 == name) {
        let small = cx.new(|cx| {
            let mut small = Small::default();
            sample::show_small(name, &mut small);
            small.settings.theme = theme;
            small.use_theme(cx);
            small
        });
        let (opened, live) = (open_small(cx, small), live.clone());
        cx.spawn(async move |_| {
            if let Ok(window) = opened.await {
                live.borrow_mut().small = Some(window);
            }
        })
        .detach();
        return;
    }
    let wanted = SCREENS.iter().find(|s| s.0 == name).map(|s| s.1);
    _ = root.update(cx, |_, window, cx| {
        window.set_window_title(&format!("OCD {name}"));
        if let Some((width, height)) = wanted.filter(|_| resizes) {
            window.resize(size(px(width), px(height)));
        }
        shell.update(cx, |shell, cx| {
            shell.settings.theme = theme;
            shell.use_theme(cx);
            sample::show(name, shell, cx);
        });
        window.refresh();
    });
}

/// `screen` is the start of a name. Without one, it goes on where it was.
pub fn run(root: WindowHandle<Root>, shell: Entity<Shell>, file: &Path, screen: Option<String>, cx: &mut App) {
    let mut last = Last::read(file);
    let is_new = screen.is_some() || !names().contains(&last.screen.as_str());
    if is_new {
        let wanted = screen.unwrap_or_default();
        let found = names().into_iter().find(|n| n.starts_with(&wanted)).unwrap_or(names()[0]);
        last.screen = found.into();
    }
    shell.update(cx, |shell, cx| shell.watch_keys(cx));
    let live = Rc::new(RefCell::new(Live { root, shell, last, small: None }));
    show(&live, is_new, cx);

    let pressed = live.clone();
    cx.observe_keystrokes(move |event, _, cx| {
        let all = names();
        let step = match event.keystroke.key.as_str() {
            "f7" => all.len() - 1,
            "f8" => 1,
            "f9" => 0,
            _ => return,
        };
        let live = pressed.clone();
        // The window that heard the key is busy until this is over.
        cx.defer(move |cx| {
            {
                let last = &mut live.borrow_mut().last;
                let at = all.iter().position(|n| *n == last.screen).unwrap_or(0);
                last.screen = all[(at + step) % all.len()].into();
                last.is_dark = if step == 0 { !last.is_dark } else { last.is_dark };
            }
            show(&live, step != 0, cx);
        });
    })
    .detach();

    // It is ended from outside, so it notes all the time where it is.
    let file = file.to_path_buf();
    cx.spawn(async move |cx| {
        let mut saved = Last::default();
        loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let Ok(place) = root.update(cx, |_, window, _| place::now(window)) else { return };
            let mut live = live.borrow_mut();
            live.last.place = Some(place);
            if live.last != saved {
                saved = live.last.clone();
                saved.save(&file);
            }
        }
    })
    .detach();
}
