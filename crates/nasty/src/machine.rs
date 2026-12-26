//! What the made-up apps do to the machine. A step that fails is printed and
//! skipped. The lab then sees that the thing is not there and says so.
use rules::Hive;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use windows_sys::Win32::System::LibraryLoader::{BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW};
use windows_sys::Win32::System::Registry::*;

pub const FIREWALL: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
const NO_WINDOW: u32 = 0x0800_0000;

pub struct Places {
    pub program_files: String,
    pub program_files_32: String,
    pub program_data: String,
    pub roaming: String,
    pub local: String,
    pub profile: String,
    pub windows: String,
}

impl Places {
    pub fn find() -> Places {
        let get = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        Places {
            program_files: get("ProgramFiles"),
            program_files_32: get("ProgramFiles(x86)"),
            program_data: get("ProgramData"),
            roaming: get("APPDATA"),
            local: get("LOCALAPPDATA"),
            profile: get("USERPROFILE"),
            windows: get("SystemRoot"),
        }
    }

    pub fn menu(&self) -> String {
        format!(r"{}\Microsoft\Windows\Start Menu\Programs", self.program_data)
    }

    pub fn own_menu(&self) -> String {
        format!(r"{}\Microsoft\Windows\Start Menu\Programs", self.roaming)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn check<T, E: std::fmt::Display>(what: &str, result: Result<T, E>) {
    if let Err(problem) = result {
        eprintln!("did not work: {what}: {problem}");
    }
}

pub fn file(path: &str, text: &str) {
    if let Some(folder) = Path::new(path).parent() {
        check(path, std::fs::create_dir_all(folder));
    }
    check(path, std::fs::write(path, text));
}

pub fn delete_file(path: &str) {
    check(path, std::fs::remove_file(path));
}

/// Deletes after this program has ended, because it cannot delete itself.
pub fn delete_later(folder: &str) {
    let command = format!("/C ping -n 5 127.0.0.1 >nul & rd /s /q \"{folder}\"");
    check(folder, Command::new("cmd").raw_arg(command).creation_flags(NO_WINDOW).spawn());
}

pub fn run(program: &str, args: &str) {
    match Command::new(program).raw_arg(args).creation_flags(NO_WINDOW).output() {
        Ok(out) if out.status.success() => {}
        Ok(out) => eprintln!("did not work: {program} {args}: {}{}", String::from_utf8_lossy(&out.stdout).trim(), String::from_utf8_lossy(&out.stderr).trim()),
        Err(problem) => eprintln!("did not work: {program} {args}: {problem}"),
    }
}

pub fn power_shell(script: &str) {
    match Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script]).creation_flags(NO_WINDOW).output() {
        Ok(out) if out.stderr.is_empty() => {}
        Ok(out) => eprintln!("did not work: {script}: {}", String::from_utf8_lossy(&out.stderr)),
        Err(problem) => eprintln!("did not work: PowerShell: {problem}"),
    }
}

/// Splits `HKLM\Software\Foo`.
pub fn split(key: &str) -> (Hive, &str) {
    match key.split_once('\\') {
        Some(("HKLM", rest)) => (Hive::Machine, rest),
        Some(("HKCU", rest)) => (Hive::User, rest),
        _ => panic!("not a key: {key}"),
    }
}

fn root(hive: Hive) -> HKEY {
    if hive == Hive::Machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

fn set_raw(key: &str, name: &str, kind: u32, data: &[u8]) {
    let (hive, path) = split(key);
    // SAFETY: all texts end with zero and the length matches the data.
    let result = unsafe { RegSetKeyValueW(root(hive), wide(path).as_ptr(), wide(name).as_ptr(), kind, data.as_ptr().cast(), data.len() as u32) };
    if result != 0 {
        eprintln!("did not work: {key} : {name}: error {result}");
    }
}

/// Sets a text and makes the key when needed. An empty name is the default value.
pub fn set(key: &str, name: &str, text: &str) {
    let bytes: Vec<u8> = wide(text).iter().flat_map(|u| u.to_le_bytes()).collect();
    set_raw(key, name, REG_SZ, &bytes);
}

pub fn set_number(key: &str, name: &str, number: u32) {
    set_raw(key, name, REG_DWORD, &number.to_le_bytes());
}

pub fn delete_key(key: &str) {
    let (hive, path) = split(key);
    // SAFETY: the text ends with zero.
    let result = unsafe { RegDeleteTreeW(root(hive), wide(path).as_ptr()) };
    if result != 0 {
        eprintln!("did not work: delete {key}: error {result}");
    }
}

/// An entry in the list of installed apps.
pub struct Entry<'a> {
    pub key: &'a str,
    pub name: &'a str,
    pub maker: &'a str,
    pub version: &'a str,
    /// The program that uninstalls, and what it is told.
    pub uninstaller: &'a str,
    pub args: &'a str,
    pub icon: &'a str,
    /// Empty when the installer did not say. Many do not.
    pub folder: &'a str,
}

pub fn list(e: &Entry) {
    let command = format!("\"{}\" {}", e.uninstaller, e.args);
    let texts = [
        ("DisplayName", e.name), ("Publisher", e.maker), ("DisplayVersion", e.version), ("UninstallString", &command),
        ("QuietUninstallString", &command), ("DisplayIcon", e.icon), ("InstallLocation", e.folder),
    ];
    texts.iter().filter(|(_, text)| !text.is_empty()).for_each(|(name, text)| set(e.key, name, text));
}

/// `kind` is `own` for a program and `kernel` for a driver. Nothing is started.
pub fn service(name: &str, title: &str, kind: &str, command: &str) {
    let command = command.replace('"', "\\\"");
    run("sc.exe", &format!("create {name} type= {kind} start= demand binPath= \"{command}\" DisplayName= \"{title}\""));
}

pub fn task(name: &str, program: &str, args: &str) {
    run("schtasks.exe", &format!("/create /f /sc onlogon /tn \"{name}\" /tr \"\\\"{program}\\\" {args}\""));
}

pub fn firewall(id: &str, name: &str, program: &str) {
    set(&format!(r"HKLM\{FIREWALL}"), id, &format!("v2.31|Action=Allow|Active=TRUE|Dir=In|App={program}|Name={name}|"));
}

pub fn shortcut(link: &str, target: &str, args: &str) {
    if let Some(folder) = Path::new(link).parent() {
        check(link, std::fs::create_dir_all(folder));
    }
    let text = |t: &str| t.replace('\'', "''");
    power_shell(&format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.Arguments='{}';$s.Save()",
        text(link), text(target), text(args)
    ));
}

/// Adds the identity (AppUserModelID) that modern installers give a shortcut.
/// Layout: MS-SHLLINK 2.5.7 and MS-PROPSTORE.
pub fn give_identity(link: &str, id: &str) {
    let text: Vec<u8> = wide(id).iter().flat_map(|u| u.to_le_bytes()).collect();
    let mut value = (17 + text.len() as u32).to_le_bytes().to_vec();
    value.extend(5u32.to_le_bytes());
    value.extend([0, 0x1F, 0, 0, 0]);
    value.extend((text.len() as u32 / 2).to_le_bytes());
    value.extend(text);
    let mut storage = (28 + value.len() as u32).to_le_bytes().to_vec();
    storage.extend(b"1SPS\x55\x28\x4C\x9F\x79\x9F\x39\x4B\xA8\xD0\xE1\xD4\x2D\xE1\xD5\xF3");
    storage.extend(value);
    storage.extend([0; 4]);
    let mut block = (12 + storage.len() as u32).to_le_bytes().to_vec();
    block.extend(0xA000_0009u32.to_le_bytes());
    block.extend(storage);
    block.extend([0; 4]);
    match std::fs::read(link) {
        Ok(mut file) if file.ends_with(&[0; 4]) => {
            file.truncate(file.len() - 4);
            file.extend(block);
            file.extend([0; 4]);
            check(link, std::fs::write(link, file));
        }
        _ => eprintln!("did not work: identity for {link}"),
    }
}

/// Nobody may look inside, not even an administrator. Protection programs do this.
pub fn lock_folder(folder: &str) {
    run("icacls.exe", &format!("\"{folder}\" /deny *S-1-1-0:(OI)(CI)F"));
}

pub fn lock_key(path: &str) {
    power_shell(&format!(
        "$k=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('{path}','ReadWriteSubTree','ChangePermissions,ReadPermissions');\
         $a=$k.GetAccessControl();$e=New-Object System.Security.Principal.SecurityIdentifier('S-1-1-0');\
         $a.AddAccessRule((New-Object System.Security.AccessControl.RegistryAccessRule($e,'FullControl','Deny')));$k.SetAccessControl($a)"
    ));
}

pub fn hide(path: &str) {
    run("attrib.exe", &format!("+h +s +r \"{path}\""));
}

/// Starts a copy that keeps running and holds its own file.
pub fn start_and_leave(program: &str) {
    check(program, Command::new(program).arg("stay").creation_flags(NO_WINDOW).spawn());
}

/// Copies this program and gives the copy a product name, as a real app has.
pub fn program(path: &str, product: &str, maker: &str) {
    if let Some(folder) = Path::new(path).parent() {
        check(path, std::fs::create_dir_all(folder));
    }
    check(path, std::env::current_exe().and_then(|own| std::fs::copy(own, path)));
    let data = version_block(product, maker);
    // SAFETY: texts end with zero, small numbers stand for the kind and name of
    // a resource, and the data outlives the calls.
    let ok = unsafe {
        let file = BeginUpdateResourceW(wide(path).as_ptr(), 0);
        const VERSION: *const u16 = 16 as _;
        !file.is_null()
            && UpdateResourceW(file, VERSION, 1 as _, 0x0409, data.as_ptr().cast(), data.len() as u32) != 0
            && EndUpdateResourceW(file, 0) != 0
    };
    if !ok {
        eprintln!("did not work: version of {path}: {}", std::io::Error::last_os_error());
    }
}

/// One part of a version resource: sizes, a name, a value and inner parts.
fn block(name: &str, is_text: bool, value: &[u8], inner: &[Vec<u8>]) -> Vec<u8> {
    let pad = |out: &mut Vec<u8>| out.resize(out.len().next_multiple_of(4), 0);
    let mut out = vec![0; 6];
    out.extend(wide(name).iter().flat_map(|u| u.to_le_bytes()));
    pad(&mut out);
    out.extend(value);
    for part in inner {
        pad(&mut out);
        out.extend(part);
    }
    let value_len = if is_text { value.len() / 2 } else { value.len() } as u16;
    let len = out.len() as u16;
    out[..2].copy_from_slice(&len.to_le_bytes());
    out[2..4].copy_from_slice(&value_len.to_le_bytes());
    out[4..6].copy_from_slice(&u16::from(is_text).to_le_bytes());
    out
}

fn version_block(product: &str, maker: &str) -> Vec<u8> {
    let numbers: [u32; 13] = [0xFEEF_04BD, 0x1_0000, 0x1_0000, 0, 0x1_0000, 0, 0x3F, 0, 0x4_0004, 1, 0, 0, 0];
    let numbers: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    let text = |name: &str, text: &str| block(name, true, &wide(text).iter().flat_map(|u| u.to_le_bytes()).collect::<Vec<_>>(), &[]);
    let texts = [text("CompanyName", maker), text("FileDescription", product), text("ProductName", product), text("ProductVersion", "1.0")];
    let table = block("StringFileInfo", true, &[], &[block("040904B0", true, &[], &texts)]);
    let languages = block("VarFileInfo", true, &[], &[block("Translation", false, &[0x09, 0x04, 0xB0, 0x04], &[])]);
    block("VS_VERSION_INFO", false, &numbers, &[table, languages])
}
