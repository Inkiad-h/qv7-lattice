//! Asks Windows itself for what GPUI does not offer: where a window is, and that it
//! stays above the others.
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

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
/// keyboard. The size and the edge do not count the scale of the screen.
pub fn put_in_corner(window: &gpui::Window, width: f32, height: f32, edge: f32) {
    let (Some(hwnd), Some(space)) = (hwnd(window), free_space()) else { return };
    let real = |points: f32| (points * window.scale_factor()).round() as i32;
    let (w, h) = (real(width), real(height).min(space.bottom - space.top - 2 * real(edge)));
    // SAFETY: the window is ours and open. The number has the size that is told.
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, space.right - real(edge) - w, space.bottom - real(edge) - h, w, h, SWP_NOACTIVATE);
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
