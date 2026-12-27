//! Programs that are running now.
use rules::WinPath;
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, UNICODE_STRING};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
use windows_sys::Win32::System::Threading::{OpenMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};

pub struct Process {
    pub id: u32,
    pub parent: u32,
    pub name: String,
}

pub fn list() -> Vec<Process> {
    let mut out = Vec::new();
    // SAFETY: `entry` says its own size, and the handle is closed at the end.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut more = Process32FirstW(all, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            out.push(Process { id: entry.th32ProcessID, parent: entry.th32ParentProcessID, name });
            more = Process32NextW(all, &mut entry) != 0;
        }
        CloseHandle(all);
    }
    out
}

pub fn file_of(id: u32) -> Option<WinPath> {
    // SAFETY: the length matches the buffer, and the handle is closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process.is_null() {
            return None;
        }
        let (mut buffer, mut len) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        // It is told the way it was started, and that can be `C:\Users\JOHNSM~1`.
        let told = ok.then(|| String::from_utf16_lossy(&buffer[..len as usize]))?;
        crate::folders::full_path(&told).or_else(|| WinPath::parse(&told))
    }
}

/// A running program, with the data folders its command line names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Running {
    pub file: WinPath,
    pub data: Vec<WinPath>,
}

fn command_line(id: u32) -> Option<String> {
    // SAFETY: the call says how much it needs, and the text it describes lies
    // inside `buffer`, which is checked before it is read.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process.is_null() {
            return None;
        }
        let mut buffer = vec![0u64; 8 << 10];
        let mut used = 0;
        let size = size_of_val(buffer.as_slice()) as u32;
        let status = NtQueryInformationProcess(process, ProcessCommandLineInformation, buffer.as_mut_ptr().cast(), size, &mut used);
        CloseHandle(process);
        if status != 0 {
            return None;
        }
        let text = buffer.as_ptr().cast::<UNICODE_STRING>().read();
        let (start, len) = ((text.Buffer as usize).checked_sub(buffer.as_ptr() as usize)?, text.Length as usize);
        if !start.is_multiple_of(2) || start + len > size as usize {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(text.Buffer, len / 2)))
    }
}

/// Browsers and apps built like them say on their command line where their data is.
fn data_in(command: &str) -> Vec<WinPath> {
    let mut out = Vec::new();
    for flag in ["--user-data-dir=", "--database="] {
        for (at, _) in command.match_indices(flag) {
            let rest = &command[at + flag.len()..];
            let quoted = rest.strip_prefix('"').or_else(|| command[..at].ends_with('"').then_some(rest));
            let text = match quoted {
                Some(text) => text.split('"').next(),
                None => rest.split_whitespace().next(),
            };
            let Some(mut folder) = text.and_then(|t| WinPath::parse(&t.replace('/', r"\"))) else { continue };
            // These two are parts that the browser engine makes inside the app's own folder.
            while ["EBWebView", "Crashpad"].iter().any(|n| folder.name().eq_ignore_ascii_case(n)) {
                let Some(parent) = folder.parent() else { break };
                folder = parent;
            }
            out.push(folder);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// All running programs we may ask about.
pub fn running() -> Vec<Running> {
    const WEB_VIEW: &str = "msedgewebview2.exe";
    let all = list();
    let mut out: Vec<Running> = Vec::new();
    for p in &all {
        let Some(file) = file_of(p.id) else { continue };
        let command = command_line(p.id).unwrap_or_default();
        let data = data_in(&command);
        if !p.name.eq_ignore_ascii_case(WEB_VIEW) {
            out.push(Running { file, data });
            continue;
        }
        // The data belongs to the app that shows the web view.
        let mut owner = Some(p);
        for _ in 0..8 {
            owner = owner.filter(|o| o.name.eq_ignore_ascii_case(WEB_VIEW)).and_then(|o| all.iter().find(|a| a.id == o.parent)).or(owner);
        }
        out.push(Running { file, data: vec![] });
        // Windows uses process numbers again, so the name has to fit too.
        let named = |o: &&Process| !o.name.eq_ignore_ascii_case(WEB_VIEW) && command.contains(&format!("--webview-exe-name={}", o.name));
        let owner = owner.filter(named).and_then(|o| file_of(o.id));
        out.extend(owner.map(|file| Running { file, data }));
    }
    out.sort();
    out.dedup();
    out
}

/// True while Windows Installer is changing something.
fn msi_at_work() -> bool {
    // SAFETY: the name ends with zero, and the handle is closed again.
    unsafe {
        let name = crate::reg::wide(r"Global\_MSIExecute");
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        !handle.is_null() && CloseHandle(handle) != 0
    }
}

/// Names of programs that install, update or remove others.
fn is_installer_name(name: &str) -> bool {
    let name = name.to_lowercase();
    // Uninstallers copy themselves elsewhere, because they cannot delete a
    // running program: Au_.exe, Un_A.exe and Un.exe (NSIS), _iu14D2N.tmp (Inno Setup).
    let copies = name == "au_.exe" || name == "un.exe" || (name.starts_with("un_") && name.ends_with(".exe")) || (name.starts_with("_iu") && name.ends_with(".tmp"));
    // This one belongs to Windows and is often there without doing anything.
    copies || (["setup", "install", "unins"].iter().any(|w| name.contains(w)) && name != "trustedinstaller.exe")
}

/// True while an installer or uninstaller seems to be at work, or a program
/// runs from one of these folders. Deciding now could be too early.
pub fn installer_at_work(folders: &[WinPath], itself: &str) -> bool {
    msi_at_work()
        || list().iter().filter(|p| !p.name.eq_ignore_ascii_case(itself)).any(|p| {
            is_installer_name(&p.name) || (!folders.is_empty() && file_of(p.id).is_some_and(|f| folders.iter().any(|o| f.is_inside(o))))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_folders_on_a_command_line() {
        let one = |text: &str| data_in(text).iter().map(|p| p.as_str().to_string()).collect::<Vec<_>>();
        assert_eq!(one(r#"a.exe --type=x --user-data-dir="C:\Users\Ana\App Data\Foo" --y"#), [r"C:\Users\Ana\App Data\Foo"]);
        assert_eq!(one(r#"a.exe "--user-data-dir=C:\Users\Ana B\Foo\EBWebView" --y"#), [r"C:\Users\Ana B\Foo"]);
        assert_eq!(one(r"a.exe --database=C:\Foo\Crashpad --user-data-dir=C:\Foo"), [r"C:\Foo"]);
        assert!(one("a.exe --user-data-dir=").is_empty());
        assert!(one(r"a.exe --user-data-dir=..\x").is_empty());
    }

    #[test]
    fn installers_are_recognised() {
        for name in ["Au_.exe", "Un_A.exe", "Un.exe", "_iu14D2N.tmp", "unins000.exe", "FooSetup.exe", "Foo-installer.exe", "Uninstall Foo.exe"] {
            assert!(is_installer_name(name), "{name}");
        }
        for name in ["TrustedInstaller.exe", "explorer.exe", "msiexec.exe", "GoogleUpdate.exe", "unity.exe", "run.exe"] {
            assert!(!is_installer_name(name), "{name}");
        }
    }

    /// Uninstallers start a copy of themselves in the folder for temporary files, and
    /// for long user names Windows gives that folder with a short name.
    #[test]
    fn a_program_is_known_by_its_long_name() {
        let system = std::env::var("SystemRoot").unwrap();
        let folder = std::env::temp_dir().join(format!("ocd a long name {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(format!(r"{system}\System32\ping.exe"), folder.join("Un.exe")).unwrap();
        // The short name of the folder, or the same name where there are none.
        let long = crate::reg::wide(folder.to_str().unwrap());
        let mut short = [0u16; 1024];
        // SAFETY: the length matches the buffer.
        let len = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), 1024) } as usize;
        let short = std::path::PathBuf::from(String::from_utf16_lossy(&short[..len]));
        let mut one = std::process::Command::new(short.join("Un.exe")).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let file = file_of(one.id());
        _ = one.kill();
        _ = one.wait();
        _ = std::fs::remove_dir_all(&folder);
        let expected = crate::folders::full_path(std::env::temp_dir().to_str().unwrap()).unwrap();
        assert!(file.as_ref().is_some_and(|f| f.is_inside(&expected)), "{short:?} gave {file:?}, not in {expected}");
    }

    #[test]
    fn can_read_its_own_command_line() {
        assert!(command_line(std::process::id()).unwrap().contains("win-"));
    }
}
