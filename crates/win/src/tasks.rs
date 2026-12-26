//! Scheduled tasks. Their files and registry keys are closed to normal
//! programs, so this asks Windows' task service.
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface, Result};

pub struct Task {
    /// The full path in the task list, such as `\Foo\Update`.
    pub path: String,
    /// The programs it starts, as written.
    pub programs: Vec<String>,
}

const MICROSOFT: &str = r"\Microsoft";

fn details(task: &IRegisteredTask) -> Result<Task> {
    // SAFETY: plain COM calls on objects we own. All of them only read.
    unsafe {
        let actions = task.Definition()?.Actions()?;
        let mut count = 0;
        actions.Count(&mut count)?;
        let mut programs = Vec::new();
        for i in 1..=count {
            let Ok(run) = actions.get_Item(i)?.cast::<IExecAction>() else { continue };
            let (mut program, mut rest) = (BSTR::new(), BSTR::new());
            run.Path(&mut program)?;
            let _ = run.Arguments(&mut rest);
            // As one command line, because the program may only start another.
            let program = program.to_string();
            programs.push(format!("\"{}\" {rest}", program.trim().trim_matches('"')));
        }
        Ok(Task { path: task.Path()?.to_string(), programs })
    }
}

fn walk(folder: &ITaskFolder, each: &mut dyn FnMut(&IRegisteredTask)) -> Result<()> {
    // SAFETY: plain COM calls on objects we own. All of them only read.
    unsafe {
        let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0)?;
        for i in 1..=tasks.Count()? {
            let Ok(task) = tasks.get_Item(&VARIANT::from(i)) else { continue };
            each(&task);
        }
        let folders = folder.GetFolders(0)?;
        for i in 1..=folders.Count()? {
            let inner = folders.get_Item(&VARIANT::from(i))?;
            // Read separately, because they take most of the time.
            if inner.Path()?.to_string().eq_ignore_ascii_case(MICROSOFT) {
                continue;
            }
            let _ = walk(&inner, each);
        }
    }
    Ok(())
}

/// Goes through the tasks from this folder on. False when that was not possible.
fn each_task(from: &str, each: &mut dyn FnMut(&IRegisteredTask)) -> bool {
    // SAFETY: COM is started and stopped on this same thread, and every object
    // is gone before it stops.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return false;
        }
        let mut run = || -> Result<()> {
            let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let none = VARIANT::default();
            service.Connect(&none, &none, &none, &none)?;
            walk(&service.GetFolder(&BSTR::from(from))?, each)
        };
        let worked = run().is_ok();
        CoUninitialize();
        worked
    }
}

/// Every task this user may see: either those filed under Microsoft's name, which
/// are mostly Windows' own, or all others.
pub fn read(among_windows: bool) -> Vec<Task> {
    let mut out = Vec::new();
    each_task(if among_windows { MICROSOFT } else { r"\" }, &mut |task| out.extend(details(task)));
    out
}

/// Only the names, which is much faster, and not those under Microsoft's name.
/// Nothing when they could not be read.
pub fn names() -> Option<Vec<String>> {
    let mut out = Vec::new();
    // SAFETY: a plain COM call that only reads.
    let worked = each_task(r"\", &mut |task| out.extend(unsafe { task.Path() }.map(|p| p.to_string())));
    worked.then_some(out)
}
