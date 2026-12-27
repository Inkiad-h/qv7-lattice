//! Runs an app's own uninstaller and waits until it is really finished.
use crate::list::Again;
use catcher::NAME;
use remove::Problem;
use rules::WinPath;
use std::collections::HashMap;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use win::{Folders, Installed, Key, Source, processes};
use winget::{Ended, Step, Wanted, Winget};
use windows::Management::Deployment::PackageManager;
use windows::core::HSTRING;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, HANDLE, POINT, WAIT_OBJECT_0};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessId, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowThreadProcessId, SPI_GETSCREENREADER, SW_SHOWNORMAL, SystemParametersInfoW, WindowFromPoint};

/// How an uninstall ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Gone,
    StillInstalled,
    /// Its uninstaller does not exist any more.
    NoUninstaller,
    NeedsRestart,
    Stopped,
}

/// What Windows Installer says when only a restart is missing.
const RESTART: [u32; 2] = [3010, 1641];
const LOOK: Duration = Duration::from_millis(200);
/// Uninstallers start a copy of themselves and end. This is how long the copy may
/// need to show up.
const COPY: Duration = Duration::from_secs(3);
/// After the app is gone, another installer somewhere may still be at work. It is
/// most likely not ours.
const OTHERS: Duration = Duration::from_secs(60);
/// Some uninstallers never end after their work, for example because they show a last
/// page. When no file of the app has gone for this long, that is not waited for.
const CALM: Duration = Duration::from_secs(30);

/// A program that we started.
pub struct Started(HANDLE);

// The handle can be used from any thread.
unsafe impl Send for Started {}

impl Drop for Started {
    fn drop(&mut self) {
        // SAFETY: we own this handle, and nobody uses it after this.
        unsafe { CloseHandle(self.0) };
    }
}

impl Started {
    #[cfg(test)]
    pub fn this() -> Started {
        // SAFETY: opens this very process, with the right to ask for its number.
        Started(unsafe { windows_sys::Win32::System::Threading::OpenProcess(0x1000, 0, std::process::id()) })
    }

    pub fn id(&self) -> u32 {
        // SAFETY: the handle is open.
        unsafe { GetProcessId(self.0) }
    }

    /// The number it ended with, or nothing while it runs.
    pub fn ended(&self) -> Option<u32> {
        let mut code = 0;
        // SAFETY: the handle is open.
        unsafe { (WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 && GetExitCodeProcess(self.0, &mut code) != 0).then_some(code) }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Windows wants every thread that opens something to sign in first.
struct Shell(bool);

impl Shell {
    fn enter() -> Shell {
        // SAFETY: what succeeds here is undone when this is dropped.
        Shell(unsafe { CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) } >= 0)
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: goes with the call above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn open(verb: Option<&str>, file: &str, words: &str, folder: Option<&Path>) -> Result<Option<Started>, Problem> {
    let (file, words, verb) = (wide(file), wide(words), verb.map(wide));
    let folder = folder.and_then(|f| f.to_str()).map(wide);
    let _shell = Shell::enter();
    // SAFETY: all texts end with zero and outlive the call.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ref().map_or(null(), |v| v.as_ptr());
        info.lpFile = file.as_ptr();
        info.lpParameters = words.as_ptr();
        info.lpDirectory = folder.as_ref().map_or(null(), |f| f.as_ptr());
        info.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut info) == 0 {
            // The user said no to Windows' question.
            return Err(match GetLastError() {
                ERROR_CANCELLED => Problem::NeedsAdmin,
                code => Problem::from_code(code),
            });
        }
        Ok((info.hProcess != null_mut()).then_some(Started(info.hProcess)))
    }
}

/// Starts a program. Windows asks for permission first if it needs that.
pub fn start(program: &Path, words: &str) -> Result<Option<Started>, Problem> {
    open(None, program.to_str().ok_or(Problem::Gone)?, words, program.parent())
}

/// Starts it as administrator, after Windows has asked.
pub fn start_as_admin(program: &Path, words: &str) -> Result<Option<Started>, Problem> {
    open(Some("runas"), program.to_str().ok_or(Problem::Gone)?, words, program.parent())
}

/// Opens a folder, a page or an address, as a double click would.
pub fn show(what: &str) -> Result<(), Problem> {
    open(None, what, "", None).map(drop)
}

/// Opens the folder around this and marks it.
pub fn show_in_folder(path: &WinPath) -> Result<(), Problem> {
    open(None, "explorer.exe", &format!("/select,\"{path}\""), None).map(drop)
}

/// True as long as Windows lists the app.
pub fn is_listed(app: &Installed) -> bool {
    match &app.source {
        Source::Desktop { key, .. } => Key::open(key).is_ok_and(|k| k.text("", "DisplayName").is_some()),
        Source::Store { family } => !packages_of(family).is_empty(),
    }
}

/// The full names of a Store app's packages for this user.
fn packages_of(family: &str) -> Vec<String> {
    let list = || -> windows::core::Result<Vec<String>> {
        let found = PackageManager::new()?.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))?;
        found.into_iter().map(|p| Ok(p.Id()?.FullName()?.to_string())).collect()
    };
    list().unwrap_or_default()
}

fn remove_package(family: &str) -> Result<End, String> {
    let names = packages_of(family);
    if names.is_empty() {
        return Ok(End::Gone);
    }
    for name in names {
        let work = || -> windows::core::Result<String> {
            let result = PackageManager::new()?.RemovePackageAsync(&HSTRING::from(name.as_str()))?.join()?;
            Ok(result.ErrorText()?.to_string())
        };
        match work() {
            Ok(text) if text.is_empty() => {}
            Ok(text) => return Err(text),
            Err(problem) => return Err(problem.message()),
        }
    }
    Ok(if packages_of(family).is_empty() { End::Gone } else { End::StillInstalled })
}

/// Programs that only pass the request on to a store that is open already.
fn hands_over(uninstall: &str) -> bool {
    let text = uninstall.to_lowercase();
    ["steam://", "com.epicgames.launcher://", "/command=uninstall"].iter().any(|w| text.contains(w))
}

/// False for programs that an uninstaller only opens, such as the browser with a
/// page that asks why. They can stay open for hours.
fn is_part_of_it(file: &WinPath, uninstaller: Option<&WinPath>, app: &Installed, folders: &Folders) -> bool {
    let own = app.app.folders.iter().chain(&folders.places.temp).any(|f| file.is_inside(f));
    let beside = uninstaller.and_then(WinPath::parent).is_some_and(|f| file.is_inside(&f));
    let of_windows = folders.places.windows.iter().any(|f| file.is_inside(f)) && !file.name().eq_ignore_ascii_case("explorer.exe");
    own || beside || of_windows
}

/// Everything that was started by something in `family`, and still runs. A number
/// can be used again, so the name must fit as well.
fn with_children(family: &mut HashMap<u32, String>, is_part: &dyn Fn(&processes::Process) -> bool) -> bool {
    let all = processes::list();
    loop {
        let new: Vec<_> = all.iter().filter(|p| family.contains_key(&p.parent) && !family.contains_key(&p.id)).map(|p| (p.id, p.name.clone())).collect();
        if new.is_empty() {
            break;
        }
        family.extend(new);
    }
    all.iter().any(|p| family.get(&p.id).is_some_and(|name| *name == p.name) && is_part(p))
}

/// The command that Windows Settings would start.
fn command_of(app: &Installed, folders: &Folders) -> Option<(WinPath, String)> {
    let Source::Desktop { uninstall, msi_product, .. } = &app.source else { return None };
    if let Some(code) = msi_product {
        return folders.split_command(&format!("msiexec.exe /x {code}"), false);
    }
    // For `rundll32.exe foo.dll` the file that matters is `foo.dll`.
    let real = folders.program_in(uninstall, app.is_32_bit())?;
    let command = folders.split_command(uninstall, app.is_32_bit())?;
    let is_there = |p: &WinPath| Path::new(p.as_str()).is_file();
    (is_there(&real) && is_there(&command.0)).then_some(command)
}

/// Uninstalls this app with its own uninstaller, and waits. The error is a
/// sentence of Windows.
pub fn uninstall(app: &Installed, folders: &Folders, stop: &AtomicBool) -> Result<End, String> {
    let uninstall = match &app.source {
        Source::Store { family } => return remove_package(family),
        Source::Desktop { uninstall, .. } => uninstall,
    };
    let Some((program, words)) = command_of(app, folders) else {
        return Ok(if is_listed(app) { End::NoUninstaller } else { End::Gone });
    };
    let started = match start(Path::new(program.as_str()), &words) {
        Ok(started) => started,
        // The user said no.
        Err(Problem::NeedsAdmin) => return Ok(End::StillInstalled),
        Err(problem) => return Err(problem.sentence()),
    };
    let is_part = |p: &processes::Process| processes::file_of(p.id).is_none_or(|file| is_part_of_it(&file, Some(&program), app, folders));
    Ok(wait(app, started, hands_over(uninstall), &is_part, stop))
}

fn wait(app: &Installed, started: Option<Started>, is_passed_on: bool, is_part: &dyn Fn(&processes::Process) -> bool, stop: &AtomicBool) -> End {
    let mut family: HashMap<u32, String> = HashMap::new();
    if let Some(one) = &started {
        let id = one.id();
        family.extend(processes::list().into_iter().find(|p| p.id == id).map(|p| (id, p.name)));
        // It may have ended already, but its children know its number.
        family.entry(id).or_default();
    }
    let itself = format!("{NAME}-window.exe").to_lowercase();
    let (mut last_seen, mut gone_since, mut code) = (Instant::now(), None, None);
    let (mut files, mut looked, mut calm_since) = (0, None::<Instant>, Instant::now());
    loop {
        if stop.load(Ordering::Relaxed) {
            return End::Stopped;
        }
        code = code.or_else(|| started.as_ref()?.ended());
        let is_own = with_children(&mut family, is_part) || (started.is_some() && code.is_none());
        let is_other = !is_own && processes::installer_at_work(&[], &itself);
        if is_own || is_other {
            last_seen = Instant::now();
        }
        let is_quiet = last_seen.elapsed() > COPY;
        if is_listed(app) {
            gone_since = None;
            if is_quiet && !is_passed_on {
                return if code.is_some_and(|c| RESTART.contains(&c)) { End::NeedsRestart } else { End::StillInstalled };
            }
        } else {
            let since = *gone_since.get_or_insert_with(Instant::now);
            let is_late = since.elapsed() > OTHERS;
            if is_late && looked.is_none_or(|t| t.elapsed() > CALM / 3) {
                let now = crate::measure::files(&app.app.folders);
                if now != files || looked.is_none() {
                    (files, calm_since) = (now, Instant::now());
                }
                looked = Some(Instant::now());
            }
            let is_calm = looked.is_some() && calm_since.elapsed() > CALM;
            if is_quiet || (is_late && (!is_own || is_calm)) {
                return if code.is_some_and(|c| RESTART.contains(&c)) { End::NeedsRestart } else { End::Gone };
            }
        }
        std::thread::sleep(LOOK);
    }
}

/// True for apps that can go without their own uninstaller. Windows keeps its own
/// books about the others, and those would be wrong afterwards.
pub fn can_go_without(app: &Installed) -> bool {
    matches!(app.source, Source::Desktop { msi_product: None, .. })
}

/// Installs it from where it came. Winget works without a window, so this waits for it.
/// The others open their own. The error is a sentence.
pub fn install(again: &Again, stop: &AtomicBool, tell: &dyn Fn(Step)) -> Result<Ended, String> {
    let show = |address: String| show(&address).map(|()| Ended::Done).map_err(|p| p.sentence());
    match again {
        Again::Steam(number) => show(format!("steam://install/{number}")),
        Again::Store(family) => show(store_page(family)),
        Again::Winget(package) => Winget::open()?.install(Wanted::Package(package), stop, tell),
    }
}

/// The same, but Store apps come without the window of the Store too.
pub fn install_quietly(again: &Again, stop: &AtomicBool, tell: &dyn Fn(Step)) -> Result<Ended, String> {
    match again {
        Again::Store(family) => Winget::open()?.install(Wanted::Family(family), stop, tell),
        other => install(other, stop, tell),
    }
}

pub fn store_page(family: &str) -> String {
    format!("ms-windows-store://pdp/?PFN={family}")
}

/// False while a game, a film or a talk fills the screen.
pub fn may_appear() -> bool {
    let mut state = 0;
    // SAFETY: writes one number.
    let is_known = unsafe { SHQueryUserNotificationState(&mut state) } == 0;
    !is_known || !matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

/// True while the pointer is on a window of this program. A window is not told when
/// the pointer jumps out of it, so this asks Windows.
pub fn is_pointed_at() -> bool {
    let (mut at, mut owner) = (POINT { x: 0, y: 0 }, 0);
    // SAFETY: plain questions. A window that is gone has no owner.
    unsafe {
        GetCursorPos(&mut at) != 0 && GetWindowThreadProcessId(WindowFromPoint(at), &mut owner) != 0 && owner == std::process::id()
    }
}

/// True when a screen reader is on. Then nothing closes by itself.
pub fn is_read_aloud() -> bool {
    let mut is_on = 0i32;
    // SAFETY: the number has the size that this question asks for.
    let is_known = unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, (&raw mut is_on).cast(), 0) } != 0;
    is_known && is_on != 0
}

/// Restarts the PC, after the programs were asked to close.
pub fn restart() -> Result<(), Problem> {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    start(&Path::new(&system).join(r"System32\shutdown.exe"), "/r /t 0").map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rules::{App, Hive, RegPath};

    fn app(uninstall: &str) -> Installed {
        let key = RegPath::new(Hive::User, r"SOFTWARE\OCD test, there is no such app").unwrap();
        Installed { app: App { id: "x".into(), name: "X".into(), ..Default::default() }, source: Source::Desktop { key, uninstall: uninstall.into(), msi_product: None }, hidden: false, changed: 0, helper: false }
    }

    #[test]
    fn children_are_waited_for() {
        let start = Instant::now();
        // The first program ends at once, the second one a little later.
        let one = app(r#"cmd.exe /c start "" /b ping.exe -n 5 127.0.0.1"#);
        let end = uninstall(&one, &Folders::find(), &AtomicBool::new(false));
        assert_eq!(end, Ok(End::Gone));
        assert!(start.elapsed() > Duration::from_secs(4), "it did not wait: {:?}", start.elapsed());
    }

    #[test]
    fn a_missing_uninstaller() {
        let folders = Folders::find();
        assert_eq!(command_of(&app(r"C:\there is\no\unins000.exe /x"), &folders), None);
        assert!(hands_over(r#""C:\Steam\steam.exe" steam://uninstall/42"#) && !hands_over(r"C:\Steam\uninstall.exe"));
    }

    #[test]
    fn a_goodbye_page_is_not_waited_for() {
        let folders = Folders::find();
        let path = |p: &str| WinPath::parse(p).unwrap();
        let (mut one, uninstaller) = (app("x"), path(r"C:\ProgramData\Package Cache\{1}\setup.exe"));
        one.app.folders = vec![path(r"C:\Program Files\Foo")];
        let is_part = |p: &str| is_part_of_it(&path(p), Some(&uninstaller), &one, &folders);
        assert!(!is_part(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"));
        assert!(!is_part(&format!(r"{}\explorer.exe", folders.places.windows[0])));
        assert!(is_part(&format!(r"{}\System32\msiexec.exe", folders.places.windows[0])));
        assert!(is_part(r"C:\Program Files\Foo\bin\helper.exe") && is_part(uninstaller.as_str()));
        assert!(is_part(folders.places.temp[0].join("Au_.exe").unwrap().as_str()));
    }

    #[test]
    fn stopping_does_not_wait() {
        assert_eq!(wait(&app(""), None, false, &|_| true, &AtomicBool::new(true)), End::Stopped);
    }
}
