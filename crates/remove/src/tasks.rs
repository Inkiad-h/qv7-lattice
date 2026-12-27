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

/// The rights without those that are only there because of the folder.
fn own_rights(all: &str) -> String {
    let mut out = String::new();
    let mut rest = all;
    while let Some((before, from)) = rest.split_once('(') {
        let Some((entry, after)) = from.split_once(')') else { return all.into() };
        let is_from_folder = entry.split(';').nth(1).is_some_and(|flags| flags.as_bytes().chunks(2).any(|flag| flag == b"ID"));
        out.push_str(before);
        if !is_from_folder {
            out.push_str(&format!("({entry})"));
        }
        rest = after;
    }
    out + rest
}

#[test]
fn rights_from_the_folder_are_left_out() {
    assert_eq!(own_rights("D:(A;;FX;;;SY)(A;ID;0x1f019f;;;BA)(A;OICIID;FA;;;SY)(A;;FR;;;LA)"), "D:(A;;FX;;;SY)(A;;FR;;;LA)");
    assert_eq!((own_rights("D:P(A;;FA;;;BA)"), own_rights(""), own_rights("D:(A;")), ("D:P(A;;FA;;;BA)".into(), String::new(), "D:(A;".into()));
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
            // Windows adds what comes from the folder by itself, and refuses it here.
            let own = own_rights(&task.rights);
            for rights in [&own, &task.rights].into_iter().filter(|r| !r.is_empty()) {
                if made.GetSecurityDescriptor(WHO_MAY).is_ok_and(|now| now.to_string() == task.rights) {
                    break;
                }
                let _ = made.SetSecurityDescriptor(&BSTR::from(rights.as_str()), TASK_DONT_ADD_PRINCIPAL_ACE.0);
            }
            Ok(())
        }
    })
}

#[test]
#[ignore = "makes a task, so only for machines that are thrown away"]
fn probe_rights() {
    assert!(std::env::var_os("GITHUB_ACTIONS").is_some(), "only for machines that are thrown away");
    let xml = |who: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?><Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><RegistrationInfo /><Triggers /><Principals><Principal id="Author">{who}<RunLevel>HighestAvailable</RunLevel></Principal></Principals><Settings><Enabled>true</Enabled></Settings><Actions Context="Author"><Exec><Command>C:\Zorblax\zorblax.exe</Command></Exec></Actions></Task>"#
        )
    };
    let me = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap(), std::env::var("USERNAME").unwrap());
    let people = [("system", "<UserId>S-1-5-18</UserId>".to_string(), 5), ("me", format!("<UserId>{me}</UserId><LogonType>InteractiveToken</LogonType>"), 3)];
    for (name, who, sign_in) in people {
        for (at, rights) in ["", "D:(A;;FX;;;SY)", "D:(A;;FX;;;SY)(A;;FR;;;LA)", "D:(A;;FR;;;LA)(A;;FX;;;SY)", "D:(A;;FRFX;;;SY)", "D:AI(A;;FX;;;SY)(A;;FR;;;LA)", "D:P(A;;FX;;;SY)(A;;FA;;;BA)", "D:(A;;FX;;;AU)", "D:(A;;FXFR;;;AU)"].iter().enumerate() {
            for how in ["with it", "afterwards", "afterwards, flag 16"] {
                let path = format!("\\zorblax-{name}-{at}");
                let answer = with_service(|service| unsafe {
                    let (root, none) = (service.GetFolder(&BSTR::from(r"\"))?, VARIANT::default());
                    let first = if how == "with it" && !rights.is_empty() { VARIANT::from(*rights) } else { VARIANT::default() };
                    let made = root.RegisterTask(&BSTR::from(path.as_str()), &BSTR::from(xml(&who).as_str()), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_TYPE(sign_in), &first)?;
                    let set = match how {
                        "afterwards" => Some(made.SetSecurityDescriptor(&BSTR::from(*rights), 0)),
                        "afterwards, flag 16" => Some(made.SetSecurityDescriptor(&BSTR::from(*rights), TASK_DONT_ADD_PRINCIPAL_ACE.0)),
                        _ => None,
                    };
                    let now = made.GetSecurityDescriptor(WHO_MAY)?.to_string();
                    let anew = root.GetTask(&BSTR::from(path.as_str()))?.GetSecurityDescriptor(WHO_MAY)?.to_string();
                    let noted = made.Xml()?.to_string().contains("SecurityDescriptor");
                    root.DeleteTask(&BSTR::from(path.as_str()), 0)?;
                    Ok(format!("set {set:?}, now {now}, read anew {}, in its xml {noted}", if anew == now { "same".into() } else { anew }))
                });
                println!("{name} | {rights} | {how}: {answer:?}");
            }
        }
    }
}
