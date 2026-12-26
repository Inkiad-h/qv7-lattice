//! Asks Windows itself for what GPUI does not offer: where a window is, and that it
//! stays above the others.
use engine::keep::Place;
use gpui::{App, Bounds, WindowBounds, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The place of the last time, if a screen is still there.
pub fn where_it_was(place: Option<Place>, cx: &App) -> Option<WindowBounds> {
    let place = place?;
    let bounds = Bounds::new(point(px(place.x), px(place.y)), size(px(place.width.max(500.)), px(place.height.max(500.))));
    // The title bar must be where the pointer can reach it.
    let grip = point(bounds.center().x, bounds.origin.y + px(16.));
    let is_seen = cx.displays().iter().any(|d| d.bounds().contains(&grip));
    is_seen.then(|| if place.is_maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) })
}

pub fn now(window: &gpui::Window) -> Place {
    let (bounds, is_maximized) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
    };
    Place { x: bounds.origin.x.into(), y: bounds.origin.y.into(), width: bounds.size.width.into(), height: bounds.size.height.into(), is_maximized }
}

pub fn hwnd(window: &gpui::Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

/// The part of the first screen that the taskbar leaves free, in real points.
fn free_space() -> Option<RECT> {
    let mut space = RECT::default();
    // SAFETY: writes one rectangle.
    let is_known = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut space).cast(), 0) } != 0;
    is_known.then_some(space)
}

/// Puts the window at the bottom right, above all others, without taking the
/// keyboard. The size is that of the content, and like the edge it does not count
/// the scale of the screen.
pub fn put_in_corner(window: &gpui::Window, width: f32, height: f32, edge: f32, cx: &mut App) {
    let (Some(hwnd), scale) = (hwnd(window), window.scale_factor()) else { return };
    // Windows reports the new size while this runs, and GPUI only listens when it is
    // not busy with something of its own.
    let hwnd = hwnd as usize;
    cx.spawn(async move |_| move_to_corner(hwnd as HWND, scale, width, height, edge)).detach();
}

fn move_to_corner(hwnd: HWND, scale: f32, width: f32, height: f32, edge: f32) {
    let Some(space) = free_space() else { return };
    let real = |points: f32| (points * scale).round() as i32;
    let (mut outer, mut inner) = (RECT::default(), RECT::default());
    // SAFETY: both only write a rectangle. A window that is closed by now gives none.
    if unsafe { GetWindowRect(hwnd, &mut outer) == 0 || GetClientRect(hwnd, &mut inner) == 0 } {
        return;
    }
    // Windows counts its border, which nobody sees, on the left, right and below.
    let (more_w, more_h) = ((outer.right - outer.left) - inner.right, (outer.bottom - outer.top) - inner.bottom);
    let (w, h) = (real(width), real(height).min(space.bottom - space.top - 2 * real(edge)));
    // SAFETY: the window is ours. The number has the size that is told.
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, space.right - real(edge) - w - more_w / 2, space.bottom - real(edge) - h, w + more_w, h + more_h, SWP_NOACTIVATE);
        let round = DWMWCP_ROUND;
        // Windows 10 does not know this, and has no round corners.
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const round).cast(), size_of_val(&round) as u32);
    }
}

/// Brings the window to the front, also when it was made small.
pub fn to_front(window: &gpui::Window) {
    let Some(hwnd) = hwnd(window) else { return };
    // SAFETY: the window is ours and open.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}
