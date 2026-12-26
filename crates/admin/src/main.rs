//! Does what needs an administrator. The window starts it after Windows has asked
//! the user, and it ends together with the window. See `engine::admin`.
#![windows_subsystem = "windows"]
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut words = std::env::args().skip(1);
    match (words.next(), words.next()) {
        (Some(name), None) if engine::admin::serve(&name).is_ok() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
