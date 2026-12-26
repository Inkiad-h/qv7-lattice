//! Takes away the small packages that normal apps register.
use crate::problem::Problem;
use windows::Management::Deployment::PackageManager;
use windows::core::{Error, HSTRING};

fn problem(e: Error) -> Problem {
    let code = e.code().0 as u32;
    // The usual numbers of Windows are inside these.
    if code >> 16 == 0x8007 { Problem::from_code(code & 0xFFFF) } else { Problem::Windows(code) }
}

/// Only for the user who runs this. Other users keep theirs.
pub fn delete(name: &str) -> Result<(), Problem> {
    let manager = PackageManager::new().map_err(problem)?;
    let result = manager.RemovePackageAsync(&HSTRING::from(name)).and_then(|work| work.join()).map_err(problem)?;
    match result.ExtendedErrorCode() {
        Ok(code) if code.is_err() => Err(problem(code.into())),
        _ => Ok(()),
    }
}
