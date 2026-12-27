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
            let register = |xml: &str, how: TASK_CREATION| root.RegisterTask(&BSTR::from(path), &BSTR::from(xml), how.0, &none, &none, TASK_LOGON_TYPE(task.sign_in), &none);
            let made = register(&task.xml, TASK_CREATE)?;
            // Set afterwards, because otherwise Windows also writes them into the task.
            // Windows does not change the rights of a task in its oldest format. So it
            // gets them in a newer one, and then its own text back.
            let newer = task.xml.replacen(OLDEST, NEWER, 1);
            if newer != task.xml && !has_rights(&made, &task.rights) {
                if let Ok(newer) = register(&newer, TASK_UPDATE) {
                    give_rights(&newer, &task.rights);
                }
                if register(&task.xml, TASK_UPDATE).is_err() {
                    // The right text matters more than the rights.
                    root.DeleteTask(&BSTR::from(path), 0)?;
                    register(&task.xml, TASK_CREATE)?;
                }
            } else {
                give_rights(&made, &task.rights);
            }
            Ok(())
        }
    })
}

const OLDEST: &str = r#"<Task version="1.1""#;
const NEWER: &str = r#"<Task version="1.2""#;

fn rights_now(task: &IRegisteredTask) -> String {
    // SAFETY: a plain COM call that only reads.
    unsafe { task.GetSecurityDescriptor(WHO_MAY) }.map(|t| t.to_string()).unwrap_or_default()
}

fn has_rights(task: &IRegisteredTask, wanted: &str) -> bool {
    wanted.is_empty() || rights_now(task) == wanted
}

/// The task has the plain rights that Windows gave it. Windows adds some entries by
/// itself: those of the folder, and at the end one for the account the task runs as.
/// So there are several ways to ask, and what comes out tells which one was right.
fn give_rights(task: &IRegisteredTask, wanted: &str) {
    let set = |rights: &str, how: i32| {
        // SAFETY: a plain COM call on a task that was just made.
        let answer = unsafe { task.SetSecurityDescriptor(&BSTR::from(rights), how) };
        if cfg!(test) || std::env::var_os("OCD_TIMES").is_some() {
            println!("    wanted {wanted}\n    {rights} with {how}: {answer:?}, now {}", rights_now(task));
        }
    };
    let mut own = own_rights(wanted);
    let has_folders = own != wanted;
    // Nothing from the folder means that the task is shut off from it. Windows does
    // not always say so itself.
    if !has_folders && let Some(rest) = own.strip_prefix("D:(") {
        own = format!("D:P({rest}");
    }
    // It is left out only where it is surely the one Windows adds: without the entry
    // that lets us in, there would be no second try.
    let adds_one = wanted.starts_with("D:(") && wanted.rfind('(').is_some_and(|at| {
        wanted[at..].starts_with("(A;;FR;;;") && (!has_folders || wanted.rfind(";ID;").is_some_and(|folder| folder < at))
    });
    let but_last = own.rfind('(').filter(|_| adds_one).map_or(own.as_str(), |at| &own[..at]);
    let ways = [(own.as_str(), TASK_DONT_ADD_PRINCIPAL_ACE.0), (but_last, 0)];
    let is_right = || has_rights(task, wanted);
    if is_right() || ways.iter().filter(|(rights, _)| rights.contains('(')).any(|(rights, how)| {
        set(rights, *how);
        is_right()
    }) {
        return;
    }
    // None gave the same text. This one has at least all that was the task's own.
    set(&own, TASK_DONT_ADD_PRINCIPAL_ACE.0);
}

#[test]
fn a_task_comes_back_with_its_rights() {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
    if !(is("GITHUB_ACTIONS", "true") && is("RUNNER_ENVIRONMENT", "github-hosted")) {
        println!("Skipped: it makes scheduled tasks, so only on a machine that is thrown away.");
        return;
    }
    let me = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap(), std::env::var("USERNAME").unwrap());
    let people = [("system", "<UserId>S-1-5-18</UserId>".to_string(), TASK_LOGON_SERVICE_ACCOUNT), ("me", format!("<UserId>{me}</UserId><LogonType>InteractiveToken</LogonType>"), TASK_LOGON_INTERACTIVE_TOKEN)];
    let all = ["", "D:(A;;FX;;;SY)", "D:(A;;FX;;;SY)(A;;FR;;;LA)", "D:(A;;FX;;;AU)", "D:(A;;FRFX;;;AU)", "D:P(A;;FX;;;SY)(A;;FA;;;BA)"];
    let mut wrong = Vec::new();
    for (name, who, sign_in) in people {
        for (at, rights) in all.iter().enumerate() {
            for (how, is_old) in [(0, false), (TASK_DONT_ADD_PRINCIPAL_ACE.0, false), (0, true)] {
                let path = format!("\\zorblax-{name}-{at}-{how}-{is_old}");
                let xml = format!(
                    r#"<?xml version="1.0" encoding="UTF-16"?><Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><RegistrationInfo /><Triggers /><Principals><Principal id="Author">{who}<RunLevel>HighestAvailable</RunLevel></Principal></Principals><Settings><Enabled>true</Enabled></Settings><Actions Context="Author"><Exec><Command>C:\Zorblax\zorblax.exe</Command></Exec></Actions></Task>"#
                );
                println!("{name}, {rights:?}, {how}, oldest format {is_old}");
                let made = with_service(|service| {
                    // SAFETY: plain COM calls on objects we own.
                    unsafe {
                        let (root, none) = (service.GetFolder(&BSTR::from(r"\"))?, VARIANT::default());
                        let made = root.RegisterTask(&BSTR::from(path.as_str()), &BSTR::from(xml.as_str()), TASK_CREATE.0, &none, &none, sign_in, &none)?;
                        if !rights.is_empty() {
                            made.SetSecurityDescriptor(&BSTR::from(*rights), how)?;
                        }
                        if is_old {
                            let xml = xml.replacen(NEWER, OLDEST, 1);
                            root.RegisterTask(&BSTR::from(path.as_str()), &BSTR::from(xml.as_str()), TASK_UPDATE.0, &none, &none, sign_in, &none)?;
                        }
                        Ok(())
                    }
                });
                let before = made.and_then(|()| read(&path));
                let after = before.clone().and_then(|task| {
                    println!("  was {}", task.rights);
                    delete(&path)?;
                    create(&path, &task)?;
                    read(&path)
                });
                println!("  is  {:?}", after.as_ref().map(|t| &t.rights));
                if before != after || before.is_err() {
                    wrong.push(path.clone());
                }
                let _ = delete(&path);
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
#[ignore = "makes a task, so only for machines that are thrown away"]
fn probe_old_format() {
    assert!(std::env::var_os("GITHUB_ACTIONS").is_some());
    let xml = |version: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?><Task version="{version}" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><RegistrationInfo/><Triggers></Triggers><Principals><Principal id="Author"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals><Settings><Priority>5</Priority></Settings><Actions Context="Author"><Exec><Command>C:\Zorblax\zorblax.exe</Command></Exec></Actions></Task>"#
        )
    };
    let all = [
        ("newer, set, both", vec![("1.2", 2), ("set", 0), ("1.1", 6)]),
        ("newer, set, update", vec![("1.2", 2), ("set", 0), ("1.1", 4)]),
        ("old, newer both, set, both", vec![("1.1", 2), ("1.2", 6), ("set", 0), ("1.1", 6)]),
        ("old, newer update, set, both", vec![("1.1", 2), ("1.2", 4), ("set", 0), ("1.1", 6)]),
        ("old, old again", vec![("1.1", 2), ("1.1", 4)]),
        ("old, set without own", vec![("1.1", 2), ("set", 16)]),
    ];
    for (at, (name, steps)) in all.into_iter().enumerate() {
        println!("P {name}");
        let path = format!("\\zorblax-old-{at}");
        for (what, how) in steps {
            let start = std::time::Instant::now();
            let answer = with_service(|service| unsafe {
                let (root, none) = (service.GetFolder(&BSTR::from(r"\"))?, VARIANT::default());
                if what == "set" {
                    root.GetTask(&BSTR::from(path.as_str()))?.SetSecurityDescriptor(&BSTR::from("D:(A;;FX;;;SY)"), how)
                } else {
                    root.RegisterTask(&BSTR::from(path.as_str()), &BSTR::from(xml(what).as_str()), how, &none, &none, TASK_LOGON_SERVICE_ACCOUNT, &none).map(|_| ())
                }
            });
            let now = read(&path);
            let job = format!(r"C:\Windows\Tasks\zorblax-old-{at}.job");
            println!("P   {what} {how}: {answer:?} in {:?}, now {:?}, version {:?}, job {}", start.elapsed(), now.as_ref().map(|t| &t.rights), now.as_ref().map(|t| t.xml.find("version=\"1.").and_then(|i| t.xml[i + 10..].find("<Task version=").map(|j| t.xml[i + 10 + j..].chars().take(19).collect::<String>()))), std::path::Path::new(&job).exists());
        }
    }
}
