//! Reads this PC: installed apps, what they registered and what they left.
//!
//! Nothing in this crate can change a file, a registry key or a setting.
mod apps;
mod chain;
mod claims;
mod corners;
pub mod folders;
mod look;
mod naming;
pub mod older;
mod pc;
mod photo;
pub mod processes;
mod reg;
mod registrations;
mod start_menu;
mod tasks;
mod version;
pub mod wait;

pub use apps::{Installed, STORE_KEY, Source, UNINSTALL_KEYS, installed, installed_in};
pub use claims::Engine;
pub use folders::{Folders, full_path};
pub use look::Size;
pub use pc::{Found, Known, Pc};
pub use photo::{Before, Photo, Shot};
pub use reg::{Data, Key, Problem};
pub use chain::Related;
pub use registrations::{Registration, is_history_list, links};

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8)
}

/// Splits the work over several threads and joins the results.
pub(crate) fn parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&[T]) -> Vec<R> + Sync) -> Vec<R> {
    let step = items.len().div_ceil(threads() * 8).max(1);
    let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..threads().min(items.len()) {
            s.spawn(|| {
                let mut mine = Vec::new();
                while let Some(part) = items.chunks(step).nth(next.fetch_add(1, Ordering::Relaxed)) {
                    mine.extend(work(part));
                }
                out.lock().unwrap_or_else(|e| e.into_inner()).extend(mine);
            });
        }
    });
    out.into_inner().unwrap_or_else(|e| e.into_inner())
}
