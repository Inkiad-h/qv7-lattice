//! The windows of OCD: the large one, and the small one that asks after an app was
//! uninstalled somewhere else.
#![cfg_attr(not(feature = "show"), windows_subsystem = "windows")]
mod about;
mod act;
mod apps_page;
mod backup_page;
mod badge;
mod flow_page;
mod jobs;
mod keys;
#[cfg(feature = "show")]
mod live;
mod look;
mod newer;
mod other_pages;
#[cfg(feature = "show")]
mod photo;
mod place;
#[cfg(feature = "show")]
mod sample;
mod shell;
mod small;
mod state;

use gpui::{App, AppContext, Bounds, Entity, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, px, size};
use gpui_winui::{Root, SystemBackdrop, WinUiRoot};
use shell::Shell;
use small::Small;

fn titlebar() -> Option<TitlebarOptions> {
    Some(TitlebarOptions { title: Some(engine::NAME.into()), appears_transparent: true, ..Default::default() })
}

/// While somebody works on the design with made-up apps.
fn is_live() -> bool {
    cfg!(feature = "show") && std::env::args().nth(1).is_some_and(|a| a == "live")
}

/// Opens the large window and then does something with it.
fn open_large(cx: &mut App, place: Option<engine::keep::Place>, then: impl FnOnce(WindowHandle<Root>, Entity<Shell>, &mut App) + 'static) {
    let options = WindowOptions {
        window_bounds: Some(place::where_it_was(place, cx).unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, size(px(1120.), px(740.)), cx)))),
        window_min_size: Some(size(px(500.), px(500.))),
        titlebar: titlebar(),
        // It is shown when its first picture is ready, so that nothing flashes. While
        // somebody works on the design, it must not take the keyboard instead.
        show: is_live(),
        focus: !is_live(),
        ..Default::default()
    };
    let shell = cx.new(Shell::new);
    let content = shell.clone();
    let opened = WinUiRoot::open_window(options, SystemBackdrop::Mica, cx, move |_, _| content);
    cx.spawn(async move |cx| {
        let Ok(root) = opened.await else { return };
        if !is_live() {
            let _ = root.update(cx, |_, window, _| window.activate_window());
        }
        cx.update(|cx| then(root, shell, cx));
    })
    .detach();
}

/// Opens the small window. It never takes the keyboard away from anybody.
fn open_small(cx: &mut App, small: Entity<Small>) -> gpui::Task<gpui::Result<WindowHandle<Root>>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(small::WIDTH), px(320.)), cx))),
        titlebar: titlebar(),
        focus: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    WinUiRoot::open_window(options, SystemBackdrop::Mica, cx, move |_, _| small)
}

#[cfg(feature = "show")]
fn main() {
    engine::when::pretend(sample::NOW);
    gpui_platform::application().run(|cx: &mut App| {
        gpui_winui::init(cx);
        let mut args = std::env::args().skip(1);
        let folder = args.next().unwrap_or_else(|| "pictures".into());
        if folder == "live" {
            let file = std::path::PathBuf::from(args.next().unwrap_or_else(|| "last.json".into()));
            cx.on_window_closed(|cx, _| if cx.windows().is_empty() { cx.quit() }).detach();
            return open_large(cx, live::Last::read(&file).place, move |root, shell, cx| live::run(root, shell, &file, args.next(), cx));
        }
        open_large(cx, None, move |root, shell, cx| photo::run(root, shell, folder.into(), args.collect(), cx));
    });
}

#[cfg(not(feature = "show"))]
fn main() {
    use std::path::PathBuf;
    use std::sync::Arc;
    engine::note_crashes();
    let mut args = std::env::args_os().skip(1);
    let task = args.next().unwrap_or_default();
    let files: Vec<PathBuf> = args.map(PathBuf::from).collect();
    let work = engine::Work::new();
    // `--open` comes with a backup that somebody has opened in Windows.
    if task == "--review" || task == "--after-restart" {
        let Some(work) = work.map(Arc::new) else { return };
        // The one that is open takes the new app in.
        let Some(_only) = win::wait::OnlyOne::new(&format!(r"Local\{}-small", engine::NAME)) else { return };
        small::listen_for_quit();
        let (lefts, wanted) = if task == "--review" {
            let lefts: Vec<engine::Left> = files.iter().flat_map(|f| work.of_file(f)).filter(|l| l.count() > 0).collect();
            (lefts, None)
        } else {
            let (lefts, wanted) = work.take_later();
            (lefts, Some(wanted))
        };
        if lefts.is_empty() {
            return;
        }
        if wanted.is_none() && !small::ask_first(&work.shelf.settings(), &lefts) {
            return;
        }
        if wanted.is_some() || work.shelf.settings().asks_in_window {
            return run_small(work, lefts, wanted);
        }
        // The notification was answered with "Review".
        return run_large(engine::Work::new(), files);
    }
    run_large(work, files);
}

#[cfg(not(feature = "show"))]
fn run_small(work: std::sync::Arc<engine::Work>, lefts: Vec<engine::Left>, wanted: Option<Vec<(usize, Vec<rules::Item>)>>) {
    gpui_platform::application().run(|cx: &mut App| {
        gpui_winui::init(cx);
        let small = cx.new(|cx| {
            let mut small = Small::default();
            match wanted {
                None => small.ask(work, lefts, cx),
                Some(wanted) => small.go_on(work, lefts, wanted, cx),
            }
            small.use_theme(cx);
            small
        });
        open_small(cx, small).detach();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}

#[cfg(not(feature = "show"))]
fn run_large(work: Option<engine::Work>, files: Vec<std::path::PathBuf>) {
    // A second window would only show the same.
    let Some(first) = engine::once::first(work.as_ref().map(|w| &w.shelf), &files) else { return };
    gpui_platform::application().run(|cx: &mut App| {
        gpui_winui::init(cx);
        let shelf = work.as_ref().map(|w| w.shelf.clone());
        open_large(cx, shelf.as_ref().and_then(|s| s.place()), move |root, shell, cx| {
            // A preview of the small window may close before.
            let large = root.window_id();
            cx.on_window_closed(move |cx, closed| if closed == large { cx.quit() }).detach();
            let _ = root.update(cx, |_, window, cx| {
                window.on_window_should_close(cx, move |window, _| {
                    if let Some(shelf) = &shelf {
                        shelf.save_place(place::now(window));
                    }
                    true
                })
            });
            shell.update(cx, |shell, cx| {
                shell.begin(work, cx);
                shell.watch_keys(cx);
            });
            let _ = root.update(cx, |_, window, cx| shell.update(cx, |shell, cx| shell.watch_window(window, cx)));
            shell.update(cx, |shell, cx| shell.show_files(files, cx));
            let (send, calls) = async_channel::unbounded();
            std::thread::spawn(move || while send.send_blocking(first.wait()).is_ok() {});
            cx.spawn(async move |cx| {
                while let Ok(files) = calls.recv().await {
                    let _ = root.update(cx, |_, window, cx| {
                        place::to_front(window);
                        shell.update(cx, |shell, cx| shell.show_files(files, cx));
                    });
                }
            })
            .detach();
        });
    });
}
