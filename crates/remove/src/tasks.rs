//! Deletes scheduled tasks and makes them again, with Windows' task service.
use crate::problem::Problem;
use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Result as Answer};

/// A task as Windows describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub xml: String,
    /// Who may do what with it. Empty when unreadable.
    pub rights: String,
    /// How it signs in when it runs, as Windows' own number.
    pub sign_in: i32,
}

/// Numbers of Windows' answers for "not found" and "not allowed".
const NOT_FOUND: [i32; 2] = [0x8007_0002_u32 as i32, 0x8007_0003_u32 as i32];
const REFUSED: i32 = 0x8007_0005_u32 as i32;
const EXISTS: i32 = 0x8007_00B7_u32 as i32;
const WHO_MAY: i32 = 4;

fn problem(e: windows::core::Error) -> Problem {
    match e.code().0 {
        code if NOT_FOUND.contains(&code) => Problem::Gone,
        REFUSED => Problem::NotAllowed,
        EXISTS => Problem::Taken,
        code => Problem::Windows(code as u32),
    }
}

fn with_service<T>(work: impl FnOnce(&ITaskService) -> Answer<T>) -> Result<T, Problem> {
    // SAFETY: COM is started and stopped on this same thread, and every object is
    // gone before it stops.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(problem)?;
        let run = || -> Answer<T> {
            let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let none = VARIANT::default();
            service.Connect(&none, &none, &none, &none)?;
            work(&service)
        };
        let out = run().map_err(problem);
        CoUninitialize();
        out
    }
}

/// `\Foo\Update` is `Update` in `\Foo`.
fn split(path: &str) -> (&str, &str) {
    match path.rsplit_once('\\') {
        Some(("", name)) => (r"\", name),
        Some(parts) => parts,
        None => (r"\", path),
    }
}

pub fn read(path: &str) -> Result<Task, Problem> {
    let (folder, name) = split(path);
    with_service(|service| {
        // SAFETY: plain COM calls on objects we own. All of them only read.
        unsafe {
            let task = service.GetFolder(&BSTR::from(folder))?.GetTask(&BSTR::from(name))?;
            let mut sign_in = TASK_LOGON_NONE;
            task.Definition()?.Principal()?.LogonType(&mut sign_in)?;
            let rights = task.GetSecurityDescriptor(WHO_MAY).map(|t| t.to_string()).unwrap_or_default();
            Ok(Task { xml: task.Xml()?.to_string(), rights, sign_in: sign_in.0 })
        }
    })
}

/// Also deletes the folders in the task list that are empty without it.
pub fn delete(path: &str) -> Result<(), Problem> {
    let (mut folder, name) = split(path);
    with_service(|service| {
        // SAFETY: plain COM calls on objects we own.
        unsafe {
            service.GetFolder(&BSTR::from(folder))?.DeleteTask(&BSTR::from(name), 0)?;
            while folder != r"\" && !folder.to_ascii_lowercase().starts_with(r"\microsoft") {
                let this = service.GetFolder(&BSTR::from(folder))?;
                if this.GetTasks(TASK_ENUM_HIDDEN.0)?.Count()? > 0 || this.GetFolders(0)?.Count()? > 0 {
                    break;
                }
                let (above, name) = split(folder);
                if service.GetFolder(&BSTR::from(above))?.DeleteFolder(&BSTR::from(name), 0).is_err() {
                    break;
                }
                folder = above;
            }
            Ok(())
        }
    })
}

pub fn create(path: &str, task: &Task) -> Result<(), Problem> {
    if read(path).is_ok() {
        return Ok(());
    }
    if task.sign_in == TASK_LOGON_PASSWORD.0 {
        return Err(Problem::NeedsPassword);
    }
    let (folder, _) = split(path);
    with_service(|service| {
        // SAFETY: plain COM calls on objects we own.
        unsafe {
            let (root, none) = (service.GetFolder(&BSTR::from(r"\"))?, VARIANT::default());
            // It may be there already. If it is missing, the next step says so.
            let _ = root.CreateFolder(&BSTR::from(folder), &none);
            let made = root.RegisterTask(&BSTR::from(path), &BSTR::from(task.xml.as_str()), TASK_CREATE.0, &none, &none, TASK_LOGON_TYPE(task.sign_in), &none)?;
            // Set afterwards, because otherwise Windows also writes them into the task.
            if !task.rights.is_empty() && made.GetSecurityDescriptor(WHO_MAY).is_ok_and(|now| now.to_string() != task.rights) {
                let _ = made.SetSecurityDescriptor(&BSTR::from(task.rights.as_str()), TASK_DONT_ADD_PRINCIPAL_ACE.0);
            }
            Ok(())
        }
    })
}
