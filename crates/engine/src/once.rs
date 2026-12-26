//! Keeps the window single. A second start only tells the first one what to show.
use crate::keep::Shelf;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use win::wait::{Event, OnlyOne};

const WISH: &str = "show.txt";

fn call_name() -> String {
    format!(r"Local\{}-window-call", catcher::NAME)
}

/// Held by the first window as long as it is open.
pub struct First {
    _name: OnlyOne,
    call: HANDLE,
    wish: Option<PathBuf>,
}

// The handle can be used from any thread.
unsafe impl Send for First {}

impl Drop for First {
    fn drop(&mut self) {
        // SAFETY: we own this handle, and nobody uses it after this.
        unsafe { CloseHandle(self.call) };
    }
}

/// Nothing when there is a window already. It then comes to the front and shows
/// these reviews.
pub fn first(shelf: Option<&Shelf>, reviews: &[PathBuf]) -> Option<First> {
    let wish = shelf.map(|s| s.folder().join(WISH));
    let Some(name) = OnlyOne::new(&format!(r"Local\{}-window", catcher::NAME)) else {
        if let Some(wish) = &wish {
            let lines: Vec<String> = reviews.iter().map(|r| r.display().to_string()).collect();
            // Without it, the other window only comes to the front.
            _ = std::fs::write(wish, lines.join("\n"));
        }
        // SAFETY: only gives away our own right to come to the front.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        Event::set_named(&call_name());
        return None;
    };
    let text: Vec<u16> = call_name().encode_utf16().chain([0]).collect();
    // SAFETY: the name ends with zero and outlives the call.
    let call = unsafe { CreateEventW(std::ptr::null(), 0, 0, text.as_ptr()) };
    (!call.is_null()).then_some(First { _name: name, call, wish })
}

impl First {
    /// Waits until somebody starts the window again. Gives the reviews to show.
    pub fn wait(&self) -> Vec<PathBuf> {
        // SAFETY: the handle is open as long as we are.
        unsafe { WaitForSingleObject(self.call, INFINITE) };
        let text = self.wish.as_ref().and_then(|w| std::fs::read_to_string(w).ok()).unwrap_or_default();
        self.wish.as_ref().map(std::fs::remove_file);
        text.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()
    }
}
