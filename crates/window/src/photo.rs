//! Takes a picture of our own window, for GitHub.
use crate::sample::{self, SCREENS};
use crate::shell::Shell;
use crate::state::Theme;
use gpui::{App, Entity, WindowHandle, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, PW_RENDERFULLCONTENT};

pub fn hwnd(window: &gpui::Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

/// The window as Windows shows it, in red, green, blue and alpha.
fn take(window: HWND) -> Option<image::RgbaImage> {
    let mut rect = RECT::default();
    // SAFETY: the window is ours and open. Everything made here is deleted again,
    // and the buffer has four bytes for each point of the picture.
    unsafe {
        GetWindowRect(window, &mut rect);
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let screen = GetDC(std::ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap);
        let ok = PrintWindow(window, memory, PW_RENDERFULLCONTENT) != 0;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut data = vec![0u8; (width * height * 4).max(0) as usize];
        let lines = GetDIBits(memory, bitmap, 0, height as u32, data.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        if !ok || lines == 0 {
            return None;
        }
        data.chunks_exact_mut(4).for_each(|p| (p[0], p[2], p[3]) = (p[2], p[0], 255));
        image::RgbaImage::from_raw(width as u32, height as u32, data)
    }
}

/// Goes through all screens, or those whose name starts with one of `only`.
pub fn run(root: WindowHandle<gpui_winui::Root>, shell: Entity<Shell>, folder: PathBuf, only: Vec<String>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let _ = std::fs::create_dir_all(&folder);
        let mut failed = 0;
        for (name, (width, height), is_dark) in SCREENS {
            if !only.is_empty() && !only.iter().any(|o| name.starts_with(o.as_str())) {
                continue;
            }
            let _ = root.update(cx, |_, window, cx| {
                window.resize(size(px(*width), px(*height)));
                shell.update(cx, |shell, cx| {
                    shell.settings.theme = if *is_dark { Theme::Dark } else { Theme::Light };
                    shell.use_theme(cx);
                    sample::show(name, shell, cx);
                });
            });
            // Long enough for everything that moves to arrive.
            cx.background_executor().timer(Duration::from_millis(900)).await;
            let picture = root.update(cx, |_, window, _| hwnd(window).and_then(take)).ok().flatten();
            let path: &Path = &folder.join(format!("{name}.png"));
            let is_ok = picture.is_some_and(|p| p.save(path).is_ok());
            println!("{name}: {}", if is_ok { "ok" } else { "no picture" });
            failed += i32::from(!is_ok);
        }
        std::process::exit(failed.min(1));
    })
    .detach();
}
