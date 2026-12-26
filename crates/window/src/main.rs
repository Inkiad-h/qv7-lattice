//! The window of OCD.
#![cfg_attr(not(feature = "show"), windows_subsystem = "windows")]
mod act;
mod apps_page;
mod badge;
mod flow_page;
mod jobs;
mod look;
mod other_pages;
#[cfg(feature = "show")]
mod photo;
#[cfg(feature = "show")]
mod sample;
mod shell;
mod state;

use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui_winui::{SystemBackdrop, WinUiRoot};
use shell::Shell;

fn main() {
    #[cfg(feature = "show")]
    engine::when::pretend(sample::NOW);
    gpui_platform::application().run(|cx: &mut App| {
        gpui_winui::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1120.), px(740.)), cx))),
            window_min_size: Some(size(px(500.), px(500.))),
            titlebar: Some(TitlebarOptions { title: Some(engine::NAME.into()), appears_transparent: true, ..Default::default() }),
            // It is shown when its first picture is ready, so that nothing flashes.
            show: false,
            ..Default::default()
        };
        let shell = cx.new(Shell::new);
        let content = shell.clone();
        let opened = WinUiRoot::open_window(options, SystemBackdrop::Mica, cx, move |_, _| content);
        cx.spawn(async move |cx| {
            let Ok(root) = opened.await else { return };
            let _ = root.update(cx, |_, window, _| window.activate_window());
            let _ = cx.update(|cx| ready(root, shell, cx));
        })
        .detach();
    });
}

#[cfg(feature = "show")]
fn ready(root: gpui::WindowHandle<gpui_winui::Root>, shell: gpui::Entity<Shell>, cx: &mut App) {
    let mut args = std::env::args().skip(1);
    let folder = args.next().unwrap_or_else(|| "pictures".into());
    photo::run(root, shell, folder.into(), args.collect(), cx);
}

#[cfg(not(feature = "show"))]
fn ready(_root: gpui::WindowHandle<gpui_winui::Root>, shell: gpui::Entity<Shell>, cx: &mut App) {
    shell.update(cx, |shell, cx| shell.begin(engine::Work::new(), cx));
}
