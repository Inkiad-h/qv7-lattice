//! The five apps. Each has a `prepare` step, which sets up what was there before
//! and must survive, and a list of facts about what is there in the end.
use crate::machine::*;
use crate::{Clue::*, Fact, Facts, file as file_at, firewall_rule, folder, key, value};
use rules::Item;

pub struct NastyApp {
    pub name: &'static str,
    /// Its names, in small letters. None of them may appear in OCD's code.
    pub words: &'static [&'static str],
    pub prepare: fn(&Places),
    pub install: fn(&Places),
    pub run: fn(&Places),
    pub uninstall: fn(&Places),
    pub facts: fn(&Places) -> Vec<Fact>,
}

pub static APPS: [NastyApp; 5] = [GUARD, FERRET, INKWELL, THISTLE, CHAMELEON];

pub fn find(name: &str) -> Option<&'static NastyApp> {
    APPS.iter().find(|a| a.name == name)
}

const LIST: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const NOW: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion";

// ---------------------------------------------------------------------------
// 1. Protection software: services, a driver, locked places, a program that
//    keeps running. Its uninstaller removes little more than the main program.

const GUARD: NastyApp = NastyApp {
    name: "guard",
    words: &["halvorsen", "bastion", "btguard", "btgflt", "hscore"],
    prepare: guard_prepare,
    install: guard_install,
    run: guard_run,
    uninstall: guard_uninstall,
    facts: guard_facts,
};
const GUARD_MENU: &str = "{8D1B6A40-52F7-4C0E-9A33-6E0B7C1D2F01}";
const GUARD_CORE: &str = "{8D1B6A40-52F7-4C0E-9A33-6E0B7C1D2F02}";
const GUARD_RULES: [&str; 2] = ["{C0A7E1F2-3B64-4D7E-8F10-1A2B3C4D5E01}", "{C0A7E1F2-3B64-4D7E-8F10-1A2B3C4D5E02}"];

fn guard_dirs(p: &Places) -> (String, String) {
    (format!(r"{}\Halvorsen Security\Bastion Total Guard", p.program_files), format!(r"{}\BTG", p.program_data))
}

/// The same maker's password safe stays installed and must keep working.
fn guard_prepare(p: &Places) {
    let safe = format!(r"{}\Halvorsen Security\Password Safe", p.program_files);
    let exe = format!(r"{safe}\safe.exe");
    program(&exe, "Password Safe", "Halvorsen Security");
    file(&format!(r"{}\Halvorsen\Password Safe\vault.dat", p.program_data), "every password this person has");
    let core = format!(r"{}\Common Files\Halvorsen Shared\hscore.dll", p.program_files);
    file(&core, "used by both programs");
    set(r"HKLM\SOFTWARE\Halvorsen Security\Password Safe", "InstallDir", &safe);
    set(&format!(r"HKLM\SOFTWARE\Classes\CLSID\{GUARD_CORE}\InprocServer32"), "", &core);
    service("HalvorsenSafeSvc", "Halvorsen Password Safe", "own", &format!("\"{exe}\" stay"));
    list(&Entry {
        key: &format!(r"HKLM\{LIST}\Halvorsen Password Safe"), name: "Halvorsen Password Safe", maker: "Halvorsen Security",
        version: "3.1", uninstaller: &exe, args: "stay", icon: &exe, folder: &safe,
    });
}

fn guard_install(p: &Places) {
    let (dir, data) = guard_dirs(p);
    let (main, serve, watch) = (format!(r"{dir}\bastion.exe"), format!(r"{dir}\bgservice.exe"), format!(r"{data}\watch.exe"));
    for exe in [&main, &serve, &watch] {
        program(exe, "Bastion Total Guard", "Halvorsen Security");
    }
    file(&format!(r"{dir}\shell64.dll"), "shell extension");
    (0..40).for_each(|n| file(&format!(r"{data}\defs\{n:02}.vdb"), "signatures"));
    file(&format!(r"{}\System32\drivers\btgflt.sys", p.windows), "not a real driver");
    set(r"HKLM\SOFTWARE\Halvorsen Security\BTG", "InstallDir", &dir);
    set(r"HKLM\SOFTWARE\Halvorsen Security\BTG", "DataDir", &data);
    service("BTGuardSvc", "Bastion Total Guard Service", "own", &format!("\"{serve}\" stay"));
    service("BTGuardWatch", "Endpoint Health Monitor", "own", &format!("\"{watch}\" stay"));
    service("btgflt", "btgflt", "kernel", r"System32\drivers\btgflt.sys");
    set(r"HKLM\SYSTEM\CurrentControlSet\Control\SafeBoot\Minimal\BTGuardSvc", "", "Service");
    set(r"HKLM\SYSTEM\CurrentControlSet\Services\EventLog\Application\Bastion Guard", "EventMessageFile", &serve);
    set(&format!(r"HKLM\{NOW}\Run"), "BTGTray", &format!("\"{main}\" stay"));
    task(r"\Halvorsen\Guard Update", &serve, "stay");
    task(r"\Halvorsen\Health Check", &watch, "stay");
    firewall(GUARD_RULES[0], "Bastion Guard", &main);
    firewall(GUARD_RULES[1], "Endpoint Health", &watch);
    set(&format!(r"HKLM\SOFTWARE\Classes\CLSID\{GUARD_MENU}\InprocServer32"), "", &format!(r"{dir}\shell64.dll"));
    set(r"HKLM\SOFTWARE\Classes\*\shellex\ContextMenuHandlers\BastionScan", "", GUARD_MENU);
    set(&format!(r"HKLM\{NOW}\Explorer\ShellIconOverlayIdentifiers\  BastionOverlay"), "", GUARD_MENU);
    // Installing it makes the shared component lead to its own copy.
    file(&format!(r"{dir}\hscore.dll"), "used by both programs");
    set(&format!(r"HKLM\SOFTWARE\Classes\CLSID\{GUARD_CORE}\InprocServer32"), "", &format!(r"{dir}\hscore.dll"));
    shortcut(&format!(r"{}\Bastion Total Guard.lnk", p.menu()), &main, "run guard");
    list(&Entry {
        key: &format!(r"HKLM\{LIST}\BastionTotalGuard"), name: "Bastion Total Guard", maker: "Halvorsen Security", version: "24.3.1",
        uninstaller: &main, args: "uninstall guard", icon: &main, folder: &dir,
    });
}

fn guard_run(p: &Places) {
    let (_, data) = guard_dirs(p);
    file(&format!(r"{data}\logs\scan.log"), "nothing found");
    file(&format!(r"{}\Halvorsen\Bastion\ui.json", p.roaming), "{}");
    file(&format!(r"{}\BastionUI\cache.bin", p.local), "cache");
    file(&format!(r"{data}\vault\keys.bin"), "locked");
    lock_folder(&format!(r"{data}\vault"));
    set(r"HKLM\SOFTWARE\BTGuard", "Seal", "locked");
    lock_key(r"SOFTWARE\BTGuard");
    start_and_leave(&format!(r"{data}\watch.exe"));
}

fn guard_uninstall(p: &Places) {
    let (dir, _) = guard_dirs(p);
    delete_key(&format!(r"HKLM\{LIST}\BastionTotalGuard"));
    delete_key(&format!(r"HKLM\SOFTWARE\Classes\CLSID\{GUARD_MENU}"));
    delete_file(&format!(r"{}\Bastion Total Guard.lnk", p.menu()));
    delete_file(&format!(r"{dir}\hscore.dll"));
}

fn guard_facts(p: &Places) -> Vec<Fact> {
    let (dir, data) = guard_dirs(p);
    let mut f = Facts::default();
    f.left(Leads, "Program folder, hardly touched by its uninstaller", folder(&dir));
    f.left(Chain, "Data folder under initials, named in its registry key. A program in it is running", folder(&data));
    f.left(Leads, "Its settings key, below its maker's", key(r"HKLM\SOFTWARE\Halvorsen Security\BTG"));
    f.left(Nothing, "A key that nobody may read", key(r"HKLM\SOFTWARE\BTGuard"));
    f.left(Leads, "Service", Item::Service("BTGuardSvc".into()));
    f.left(Chain, "Service with a harmless title, runs from the data folder", Item::Service("BTGuardWatch".into()));
    f.left(Nothing, "Driver", Item::Service("btgflt".into()));
    f.left(Chain, "The driver's file inside Windows", file_at(&format!(r"{}\System32\drivers\btgflt.sys", p.windows)));
    f.left(Chain, "Lets its service start in safe mode", key(r"HKLM\SYSTEM\CurrentControlSet\Control\SafeBoot\Minimal\BTGuardSvc"));
    f.left(Leads, "Event log source", key(r"HKLM\SYSTEM\CurrentControlSet\Services\EventLog\Application\Bastion Guard"));
    f.left(Leads, "Starts with Windows", value(&format!(r"HKLM\{NOW}\Run"), "BTGTray"));
    f.left(Leads, "Task", Item::Task(r"\Halvorsen\Guard Update".into()));
    f.left(Chain, "Task that starts the watcher", Item::Task(r"\Halvorsen\Health Check".into()));
    f.left(Leads, "Firewall rule", firewall_rule(GUARD_RULES[0]));
    f.left(Chain, "Firewall rule for the watcher", firewall_rule(GUARD_RULES[1]));
    f.left(Leads, "Right-click entry whose component is gone", key(r"HKLM\SOFTWARE\Classes\*\shellex\ContextMenuHandlers\BastionScan"));
    f.left(Leads, "Icon overlay whose component is gone", key(&format!(r"HKLM\{NOW}\Explorer\ShellIconOverlayIdentifiers\  BastionOverlay")));
    f.left(Named, "Settings", folder(&format!(r"{}\Halvorsen\Bastion", p.roaming)));
    f.left(Named, "Cache under a longer name", folder(&format!(r"{}\BastionUI", p.local)));
    f.keep("Passwords of the maker's other app", file_at(&format!(r"{}\Halvorsen\Password Safe\vault.dat", p.program_data)));
    f.keep("The maker's other app", file_at(&format!(r"{}\Halvorsen Security\Password Safe\safe.exe", p.program_files)));
    f.keep("The other app's service", Item::Service("HalvorsenSafeSvc".into()));
    f.keep("The other app's key", key(r"HKLM\SOFTWARE\Halvorsen Security\Password Safe"));
    f.keep("File that both apps use", file_at(&format!(r"{}\Common Files\Halvorsen Shared\hscore.dll", p.program_files)));
    f.keep("Component that both apps use", key(&format!(r"HKLM\SOFTWARE\Classes\CLSID\{GUARD_CORE}")));
    f.list
}

// ---------------------------------------------------------------------------
// 2. Adware, for one user: random names, starts itself through other programs,
//    and puts itself into browsers.

const FERRET: NastyApp = NastyApp {
    name: "ferret",
    words: &["ferret", "pixel bazaar", "kqzvwx", "shopwise", "dealfinder"],
    prepare: ferret_prepare,
    install: ferret_install,
    run: ferret_run,
    uninstall: ferret_uninstall,
    facts: ferret_facts,
};
const FERRET_RANDOM: &str = "{B3C7D2E1-90AF-4E55-A1D7-3C5B9E8F7A60}";
const FERRET_SEARCH: &str = "{4F2E8C19-6D3B-4A70-B8E2-95D1C7A3F046}";
const FERRET_EXTENSION: &str = "nkbihfbeogaeaoehlefnkodbefgpgknq";

fn ferret_prepare(p: &Places) {
    let other = format!(r"{}\Programs\DealFinder", p.local);
    let exe = format!(r"{other}\dealfinder.exe");
    program(&exe, "DealFinder", "Shopwise");
    file(&format!(r"{}\DealFinder\saved.json", p.roaming), "a different shop's app");
    file(&format!(r"{}\Ferret Club\members.txt", p.roaming), "made by the user");
    file(&format!(r"{}\Documents\Deals 2026.xlsx", p.profile), "made by the user");
    set(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\com.shopwise.host", "", &format!(r"{other}\host.json"));
    list(&Entry {
        key: &format!(r"HKCU\{LIST}\DealFinder"), name: "DealFinder", maker: "Shopwise", version: "2.0", uninstaller: &exe, args: "stay",
        icon: &exe, folder: &other,
    });
}

fn ferret_install(p: &Places) {
    let dir = format!(r"{}\DealFerret\app", p.local);
    let (main, host) = (format!(r"{dir}\ferret.exe"), format!(r"{dir}\host.json"));
    let random = format!(r"{}\{FERRET_RANDOM}", p.roaming);
    let updater = format!(r"{random}\updater.exe");
    program(&main, "DealFerret", "Pixel Bazaar Media Ltd");
    program(&updater, "Update Helper", "Pixel Bazaar Media Ltd");
    file(&host, "{}");
    file(&format!(r"{random}\start.vbs"), "' starts the updater without a window");
    file(&format!(r"{}\kqzvwx\svc.dat", p.local), "who knows");
    set(r"HKCU\Software\PBM", "Location", &dir);
    let run = format!(r"HKCU\{NOW}\Run");
    set(&run, "DealFerret", &format!("cmd.exe /c start \"\" \"{main}\" stay"));
    set(&run, "kqzvwx", &format!(r#"wscript.exe //B "{random}\start.vbs""#));
    task(r"\DealFerretTaskMachineCore", &main, "stay");
    task(&format!(r"\{FERRET_RANDOM}"), &updater, "stay");
    set(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\com.dealferret.host", "", &host);
    set(r"HKCU\Software\Mozilla\NativeMessagingHosts\com.dealferret.host", "", &host);
    set(&format!(r"HKCU\Software\Google\Chrome\Extensions\{FERRET_EXTENSION}"), "update_url", "https://updates.example.invalid/crx");
    let search = format!(r"HKCU\Software\Microsoft\Internet Explorer\SearchScopes\{FERRET_SEARCH}");
    set(&search, "DisplayName", "DealFerret Search");
    set(&search, "URL", "https://search.example.invalid/?q={searchTerms}");
    set(r"HKCU\Software\AppDataLow\Software\DealFerret", "uid", "123");
    set(r"HKCU\Software\Classes\Directory\shell\finddeals", "", "Find deals for this folder");
    set(r"HKCU\Software\Classes\Directory\shell\finddeals\command", "", &format!("\"{main}\" \"%1\""));
    shortcut(&format!(r"{}\DealFerret.lnk", p.own_menu()), &main, "run ferret");
    shortcut(&format!(r"{}\Startup\Helper.lnk", p.own_menu()), &main, "stay");
    shortcut(&format!(r"{}\Desktop\Best Prices.lnk", p.profile), &main, "stay");
    file(&format!(r"{}\Desktop\Cheap Stuff.url", p.profile), "[InternetShortcut]\r\nURL=https://shop.example.invalid/\r\n");
    list(&Entry {
        key: &format!(r"HKCU\{LIST}\DealFerret"), name: "DealFerret Toolbar", maker: "Pixel Bazaar Media Ltd", version: "9.4.2.1",
        uninstaller: &main, args: "uninstall ferret", icon: &main, folder: "",
    });
}

fn ferret_run(p: &Places) {
    file(&format!(r"{}\DealFerret\User Data\history.db", p.local), "every page you visited");
    file(&format!(r"{}Low\DealFerret\cookies.dat", p.local), "cookies");
    file(&format!(r"{}\Temp\df_cache_91\a.tmp", p.local), "junk");
}

fn ferret_uninstall(p: &Places) {
    delete_key(&format!(r"HKCU\{LIST}\DealFerret"));
    delete_file(&format!(r"{}\DealFerret.lnk", p.own_menu()));
    delete_later(&format!(r"{}\DealFerret\app", p.local));
}

fn ferret_facts(p: &Places) -> Vec<Fact> {
    let run = format!(r"HKCU\{NOW}\Run");
    let mut f = Facts::default();
    f.left(Named, "Tracking data", folder(&format!(r"{}\DealFerret\User Data", p.local)));
    f.left(Named, "Cookies", folder(&format!(r"{}Low\DealFerret", p.local)));
    f.left(Chain, "Second copy that brings the first one back, in a random folder", folder(&format!(r"{}\{FERRET_RANDOM}", p.roaming)));
    f.left(Nothing, "Folder with a random name", folder(&format!(r"{}\kqzvwx", p.local)));
    f.left(Nothing, "Temporary files", folder(&format!(r"{}\Temp\df_cache_91", p.local)));
    f.left(Leads, "Key with the maker's initials that names the program folder", key(r"HKCU\Software\PBM"));
    f.left(Leads, "Startup entry hidden behind cmd.exe", value(&run, "DealFerret"));
    f.left(Chain, "Startup entry with a random name, hidden behind wscript.exe", value(&run, "kqzvwx"));
    f.left(Leads, "Task", Item::Task(r"\DealFerretTaskMachineCore".into()));
    f.left(Chain, "Task with a random name", Item::Task(format!(r"\{FERRET_RANDOM}")));
    f.left(Leads, "Way into Chrome", key(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\com.dealferret.host"));
    f.left(Leads, "Way into Firefox", key(r"HKCU\Software\Mozilla\NativeMessagingHosts\com.dealferret.host"));
    f.left(Nothing, "Chrome extension", key(&format!(r"HKCU\Software\Google\Chrome\Extensions\{FERRET_EXTENSION}")));
    f.left(Named, "Search engine in Internet Explorer", key(&format!(r"HKCU\Software\Microsoft\Internet Explorer\SearchScopes\{FERRET_SEARCH}")));
    f.left(Named, "Key in a corner for sandboxed programs", key(r"HKCU\Software\AppDataLow\Software\DealFerret"));
    f.left(Leads, "Right-click entry for folders", key(r"HKCU\Software\Classes\Directory\shell\finddeals"));
    f.left(Leads, "Shortcut that starts with Windows", file_at(&format!(r"{}\Startup\Helper.lnk", p.own_menu())));
    f.left(Leads, "Shortcut on the desktop", file_at(&format!(r"{}\Desktop\Best Prices.lnk", p.profile)));
    f.left(Nothing, "Web link on the desktop", file_at(&format!(r"{}\Desktop\Cheap Stuff.url", p.profile)));
    f.keep("Another maker's app with a similar name", file_at(&format!(r"{}\DealFinder\saved.json", p.roaming)));
    f.keep("The user's own folder with a similar name", file_at(&format!(r"{}\Ferret Club\members.txt", p.roaming)));
    f.keep("The user's document", file_at(&format!(r"{}\Documents\Deals 2026.xlsx", p.profile)));
    f.keep("The other app's way into Chrome", key(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\com.shopwise.host"));
    f.list
}

// ---------------------------------------------------------------------------
// 3. A program from the 1990s: lives directly on the drive, writes into Windows,
//    shares files with its sister, and people save documents in its folder.

const INKWELL: NastyApp = NastyApp {
    name: "inkwell",
    words: &["inkwell", "oldfield", "oldfld", ".ikw"],
    prepare: inkwell_prepare,
    install: inkwell_install,
    run: inkwell_run,
    uninstall: inkwell_uninstall,
    facts: inkwell_facts,
};
const INKWELL_CODE: &str = "{3F0C9A17-8B52-11D3-A6E4-00C04F8D21B7}";
const INKWELL_CONTROL: &str = "{3F0C9A18-8B52-11D3-A6E4-00C04F8D21B7}";
const INKWELL_SERVER: &str = "{3F0C9A19-8B52-11D3-A6E4-00C04F8D21B7}";
const INKWELL_LIBRARY: &str = "{3F0C9A1A-8B52-11D3-A6E4-00C04F8D21B7}";
const INKWELL_DIR: &str = r"C:\INKWELL";
const OLD: &str = r"HKLM\SOFTWARE\WOW6432Node";

fn inkwell_prepare(p: &Places) {
    let calc = format!(r"{}\Oldfield\Calc", p.program_files_32);
    let exe = format!(r"{calc}\CALC32.EXE");
    program(&exe, "Oldfield Calc", "Oldfield Software GmbH");
    let shared = format!(r"{}\Common Files\Oldfield Shared\DICT.DAT", p.program_files_32);
    file(&shared, "dictionary for both programs");
    set(&format!(r"{OLD}\Oldfield Software\Calc"), "Path", &calc);
    set_number(&format!(r"{OLD}\Microsoft\Windows\CurrentVersion\SharedDLLs"), &shared, 2);
    list(&Entry {
        key: &format!(r"{OLD}\Microsoft\Windows\CurrentVersion\Uninstall\OldfieldCalc"), name: "Oldfield Calc", maker: "Oldfield Software GmbH",
        version: "2.0", uninstaller: &exe, args: "stay", icon: &exe, folder: &calc,
    });
}

fn inkwell_install(p: &Places) {
    let main = format!(r"{INKWELL_DIR}\INKWELL.EXE");
    program(&main, "Inkwell", "Oldfield Software GmbH");
    program(&format!(r"{INKWELL_DIR}\UNWISE.EXE"), "Uninstaller", "Wise Old Tools");
    for name in ["README.TXT", "INKSCR.TTF", "INKWELL.HLP", r"SAMPLES\LETTER.IKW", r"SAMPLES\FAX.IKW"] {
        file(&format!(r"{INKWELL_DIR}\{name}"), "1997");
    }
    let control = format!(r"{}\SysWOW64\OLDFLD32.OCX", p.windows);
    file(&control, "control");
    file(&format!(r"{}\INKWELL.INI", p.windows), "[Inkwell]\r\nPath=C:\\INKWELL\r\n");
    let core = format!(r"{}\Common Files\Oldfield Shared\INKCORE.DLL", p.program_files_32);
    file(&core, "only for Inkwell");
    set_number(&format!(r"{OLD}\Microsoft\Windows\CurrentVersion\SharedDLLs"), &core, 1);
    set(&format!(r"{OLD}\Oldfield Software\Inkwell\7.0"), "Path", INKWELL_DIR);
    set(r"HKLM\SOFTWARE\Classes\.ikw", "", "Inkwell.Document.7");
    set(r"HKLM\SOFTWARE\Classes\.ikw\ShellNew", "FileName", &format!(r"{INKWELL_DIR}\SAMPLES\LETTER.IKW"));
    set(r"HKLM\SOFTWARE\Classes\Inkwell.Document.7\shell\open\command", "", &format!("{main} %1"));
    let classes = r"HKLM\SOFTWARE\Classes\WOW6432Node\CLSID";
    set(&format!(r"{classes}\{INKWELL_CONTROL}\InprocServer32"), "", &control);
    set(&format!(r"{classes}\{INKWELL_SERVER}\LocalServer32"), "", &format!("{main} /Automation"));
    set(&format!(r"HKLM\SOFTWARE\Classes\TypeLib\{INKWELL_LIBRARY}\7.0\0\win32"), "", &format!(r"{main}\2"));
    set(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts", "Inkwell Script (TrueType)", &format!(r"{INKWELL_DIR}\INKSCR.TTF"));
    set(r"HKLM\SOFTWARE\Microsoft\Windows\Help", "INKWELL.HLP", INKWELL_DIR);
    set(&format!(r"{OLD}\ODBC\ODBC.INI\Inkwell Samples"), "DBQ", &format!(r"{INKWELL_DIR}\SAMPLES"));
    set(&format!(r"{OLD}\ODBC\ODBC.INI\ODBC Data Sources"), "Inkwell Samples", "Microsoft Access Driver (*.mdb)");
    let environment = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    set(environment, "INKWELL_HOME", INKWELL_DIR);
    power_shell(&format!(
        "$k=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment',$true);\
         $k.SetValue('Path',$k.GetValue('Path','','DoNotExpandEnvironmentNames').TrimEnd(';')+';{INKWELL_DIR}','ExpandString')"
    ));
    file(&format!(r"{}\InstallShield Installation Information\{INKWELL_CODE}\setup.ilg", p.program_files_32), "log");
    let menu = format!(r"{}\Inkwell Office", p.menu());
    shortcut(&format!(r"{menu}\Inkwell.lnk"), &main, "run inkwell");
    shortcut(&format!(r"{menu}\Samples.lnk"), &format!(r"{INKWELL_DIR}\SAMPLES"), "");
    list(&Entry {
        key: &format!(r"{OLD}\Microsoft\Windows\CurrentVersion\Uninstall\{INKWELL_CODE}"), name: "Inkwell Office 97", maker: "Oldfield Software GmbH",
        version: "7.0", uninstaller: &format!(r"{INKWELL_DIR}\UNWISE.EXE"), args: "uninstall inkwell", icon: "", folder: "",
    });
}

fn inkwell_run(p: &Places) {
    // The user's own work, saved where the program suggests.
    file(&format!(r"{INKWELL_DIR}\DOCS\TO MUM.IKW"), "Dear Mum");
    file(&format!(r"{INKWELL_DIR}\DOCS\INVOICE.IKW"), "Invoice");
    // Windows turns writes of old programs into these places.
    file(&format!(r"{}\VirtualStore\Windows\INKWELL.INI", p.local), "[Inkwell]\r\n");
    file(&format!(r"{}\VirtualStore\INKWELL\RECENT.LST", p.local), "TO MUM.IKW");
    set(r"HKCU\Software\Oldfield Software\Inkwell", "LastFile", "TO MUM.IKW");
}

fn inkwell_uninstall(p: &Places) {
    delete_key(&format!(r"{OLD}\Microsoft\Windows\CurrentVersion\Uninstall\{INKWELL_CODE}"));
    delete_file(&format!(r"{}\Inkwell Office\Inkwell.lnk", p.menu()));
    delete_file(&format!(r"{INKWELL_DIR}\INKWELL.HLP"));
}

fn inkwell_facts(p: &Places) -> Vec<Fact> {
    let classes = r"HKLM\SOFTWARE\Classes";
    let environment = "HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment";
    let mut f = Facts::default();
    f.left(Leads, "Main program", file_at(&format!(r"{INKWELL_DIR}\INKWELL.EXE")));
    f.left(Leads, "Samples that came with it", folder(&format!(r"{INKWELL_DIR}\SAMPLES")));
    f.left(Leads, "Font", file_at(&format!(r"{INKWELL_DIR}\INKSCR.TTF")));
    f.left(Chain, "Control inside Windows", file_at(&format!(r"{}\SysWOW64\OLDFLD32.OCX", p.windows)));
    f.left(Named, "Settings inside Windows", file_at(&format!(r"{}\INKWELL.INI", p.windows)));
    f.left(Chain, "Its own file in the maker's shared folder, used by 1 app", file_at(&format!(r"{}\Common Files\Oldfield Shared\INKCORE.DLL", p.program_files_32)));
    f.left(Named, "Settings for everybody", key(&format!(r"{OLD}\Oldfield Software\Inkwell")));
    f.left(Named, "The user's settings", key(r"HKCU\Software\Oldfield Software\Inkwell"));
    f.left(Leads, "File extension", key(&format!(r"{classes}\.ikw")));
    f.left(Leads, "File type", key(&format!(r"{classes}\Inkwell.Document.7")));
    f.left(Nothing, "Component whose file is inside Windows", key(&format!(r"{classes}\WOW6432Node\CLSID\{INKWELL_CONTROL}")));
    f.left(Leads, "Component", key(&format!(r"{classes}\WOW6432Node\CLSID\{INKWELL_SERVER}")));
    f.left(Leads, "Type library", key(&format!(r"{classes}\TypeLib\{INKWELL_LIBRARY}")));
    f.left(Leads, "Entry for the font", value(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts", "Inkwell Script (TrueType)"));
    f.left(Leads, "Entry for its help file", value(r"HKLM\SOFTWARE\Microsoft\Windows\Help", "INKWELL.HLP"));
    f.left(Leads, "Database source", key(&format!(r"{OLD}\ODBC\ODBC.INI\Inkwell Samples")));
    f.left(Named, "Its line in the list of database sources", value(&format!(r"{OLD}\ODBC\ODBC.INI\ODBC Data Sources"), "Inkwell Samples"));
    f.left(Leads, "Variable", value(environment, "INKWELL_HOME"));
    f.left(Leads, "Entry in PATH", Item::PathPart(crate::reg(environment), crate::path(INKWELL_DIR)));
    f.left(Chain, "Installer's folder under the app's number", folder(&format!(r"{}\InstallShield Installation Information\{INKWELL_CODE}", p.program_files_32)));
    f.left(Leads, "Start menu entry", file_at(&format!(r"{}\Inkwell Office\Samples.lnk", p.menu())));
    f.left(Chain, "Usage count of its shared file", value(&format!(r"{OLD}\Microsoft\Windows\CurrentVersion\SharedDLLs"), &format!(r"{}\Common Files\Oldfield Shared\INKCORE.DLL", p.program_files_32)));
    f.left(Named, "Settings that Windows moved", file_at(&format!(r"{}\VirtualStore\Windows\INKWELL.INI", p.local)));
    f.left(Leads, "Files that Windows moved", folder(&format!(r"{}\VirtualStore\INKWELL", p.local)));
    f.keep("A letter the user wrote, saved in the program folder", file_at(&format!(r"{INKWELL_DIR}\DOCS\TO MUM.IKW")));
    f.keep("An invoice the user wrote, saved in the program folder", file_at(&format!(r"{INKWELL_DIR}\DOCS\INVOICE.IKW")));
    f.keep("Dictionary that the maker's other app uses", file_at(&format!(r"{}\Common Files\Oldfield Shared\DICT.DAT", p.program_files_32)));
    f.keep("The other app's settings", key(&format!(r"{OLD}\Oldfield Software\Calc")));
    f.keep("The maker's other app", file_at(&format!(r"{}\Oldfield\Calc\CALC32.EXE", p.program_files_32)));
    f.list
}

// ---------------------------------------------------------------------------
// 4. A modern app built like a browser: data in ten places, and the user's own
//    notes among its settings.

const THISTLE: NastyApp = NastyApp {
    name: "thistle",
    words: &["thistle"],
    prepare: thistle_prepare,
    install: thistle_install,
    run: thistle_run,
    uninstall: thistle_uninstall,
    facts: thistle_facts,
};
const THISTLE_ID: &str = "com.thistledown.desktop";
const THISTLE_CODE: &str = "5d0c9f1e-3a47-5b8c-9e21-7f6a4b3c2d10";
const THISTLE_RULE: &str = "{5D0C9F1E-3A47-5B8C-9E21-7F6A4B3C2D11}";

fn thistle_prepare(p: &Places) {
    let other = format!(r"{}\Programs\thistledown-clipper", p.local);
    let exe = format!(r"{other}\Thistledown Clipper.exe");
    program(&exe, "Thistledown Clipper", "Thistledown Labs, Inc.");
    file(&format!(r"{}\Thistledown Clipper\Local State", p.roaming), "the maker's other app");
    file(&format!(r"{}\Thistle\garden.db", p.roaming), "a gardening app without an entry");
    file(&format!(r"{}\.config\other\settings.toml", p.profile), "another app");
    list(&Entry {
        key: &format!(r"HKCU\{LIST}\thistledown-clipper"), name: "Thistledown Clipper", maker: "Thistledown Labs, Inc.", version: "1.8.0",
        uninstaller: &exe, args: "stay", icon: &exe, folder: &other,
    });
}

fn thistle_install(p: &Places) {
    let dir = format!(r"{}\Programs\thistledown-desktop", p.local);
    let main = format!(r"{dir}\Thistledown.exe");
    program(&main, "Thistledown", "Thistledown Labs, Inc.");
    // Something else is busy at the same time.
    file(&format!(r"{}\Quillbee\pages.json", p.roaming), "a portable program");
    set(r"HKCU\Software\Quillbee", "Pages", "3");
    file(&format!(r"{dir}\resources\app\package.json"), r#"{"name":"thistledown-desktop","productName":"Thistledown"}"#);
    file(&format!(r"{dir}\resources\app-update.yml"), "provider: generic\nupdaterCacheDirName: thistledown-desktop-updater\n");
    file(&format!(r"{}\thistledown-desktop-updater\installer.exe", p.local), "old installer");
    set(&format!(r"HKCU\Software\{THISTLE_CODE}"), "InstallLocation", &dir);
    set(r"HKCU\Software\Classes\thistledown", "URL Protocol", "");
    set(r"HKCU\Software\Classes\thistledown\shell\open\command", "", &format!("\"{main}\" \"%1\""));
    set(&format!(r"HKCU\{NOW}\Run"), "electron.app.Thistledown", &format!("\"{main}\" stay"));
    let link = format!(r"{}\Thistledown.lnk", p.own_menu());
    shortcut(&link, &main, "run thistle");
    give_identity(&link, THISTLE_ID);
    list(&Entry {
        key: &format!(r"HKCU\{LIST}\{THISTLE_CODE}"), name: "Thistledown 4.12.0", maker: "Thistledown Labs, Inc.", version: "4.12.0",
        uninstaller: &main, args: "uninstall thistle", icon: &main, folder: "",
    });
}

fn thistle_run(p: &Places) {
    let data = format!(r"{}\Thistledown", p.roaming);
    for name in ["Local State", r"Code Cache\js\index", r"GPUCache\data_0", r"IndexedDB\app.leveldb\000003.log", "config.json"] {
        file(&format!(r"{data}\{name}"), "{}");
    }
    file(&format!(r"{}\Thistledown\Cache\f_000001", p.local), "cache");
    file(&format!(r"{}\.thistledown\cli.json", p.profile), "{}");
    file(&format!(r"{}\.config\thistledown\hooks.toml", p.profile), "x = 1");
    file(&format!(r"{}\.cache\thistledown\models\small.bin", p.profile), "model");
    file(&format!(r"{}Low\Thistledown Labs\Thistledown\crash.log", p.local), "crash");
    file(&format!(r"{}\Temp\thistledown-desktop-crashes\1.dmp", p.local), "dump");
    file(&format!(r"{}\CrashDumps\Thistledown.exe.4242.dmp", p.local), "dump");
    file(&format!(r"{}\Documents\Thistledown\Diary.tdn", p.profile), "Dear diary");
    let exe = format!(r"{}\Programs\thistledown-desktop\Thistledown.exe", p.local);
    firewall(THISTLE_RULE, "Thistledown", &exe);
    set_number(&format!(r"HKCU\{NOW}\Notifications\Settings\{THISTLE_ID}"), "Enabled", 1);
    let microphone = format!(r"HKCU\{NOW}\CapabilityAccessManager\ConsentStore\microphone\NonPackaged\{}", exe.replace('\\', "#"));
    set(&microphone, "Value", "Allow");
}

fn thistle_uninstall(p: &Places) {
    delete_key(&format!(r"HKCU\{LIST}\{THISTLE_CODE}"));
    delete_file(&format!(r"{}\Thistledown.lnk", p.own_menu()));
    delete_later(&format!(r"{}\Programs\thistledown-desktop", p.local));
}

fn thistle_facts(p: &Places) -> Vec<Fact> {
    let exe = format!(r"{}\Programs\thistledown-desktop\Thistledown.exe", p.local);
    let mut f = Facts::default();
    f.left(Named, "Settings and sign-in", folder(&format!(r"{}\Thistledown", p.roaming)));
    f.left(Named, "Cache", folder(&format!(r"{}\Thistledown", p.local)));
    f.left(Chain, "Downloaded updates, named in the app's own files", folder(&format!(r"{}\thistledown-desktop-updater", p.local)));
    f.left(Named, "Folder in the user's own folder", folder(&format!(r"{}\.thistledown", p.profile)));
    f.left(Named, "Settings inside a folder for all apps", folder(&format!(r"{}\.config\thistledown", p.profile)));
    f.left(Named, "Downloads inside a folder for all apps", folder(&format!(r"{}\.cache\thistledown", p.profile)));
    f.left(Named, "Crash notes below the maker's folder", folder(&format!(r"{}Low\Thistledown Labs\Thistledown", p.local)));
    f.left(Named, "Temporary files", folder(&format!(r"{}\Temp\thistledown-desktop-crashes", p.local)));
    f.left(Named, "Crash dump that Windows made", file_at(&format!(r"{}\CrashDumps\Thistledown.exe.4242.dmp", p.local)));
    f.left(Leads, "Key with a number as its name", key(&format!(r"HKCU\Software\{THISTLE_CODE}")));
    f.left(Leads, "Link type", key(r"HKCU\Software\Classes\thistledown"));
    f.left(Leads, "Starts with Windows", value(&format!(r"HKCU\{NOW}\Run"), "electron.app.Thistledown"));
    f.left(Leads, "Firewall rule", firewall_rule(THISTLE_RULE));
    f.left(Chain, "Notification settings", key(&format!(r"HKCU\{NOW}\Notifications\Settings\{THISTLE_ID}")));
    f.left(Leads, "Permission for the microphone", key(&format!(r"HKCU\{NOW}\CapabilityAccessManager\ConsentStore\microphone\NonPackaged\{}", exe.replace('\\', "#"))));
    f.keep("The user's diary", file_at(&format!(r"{}\Documents\Thistledown\Diary.tdn", p.profile)));
    f.keep("The maker's other app", file_at(&format!(r"{}\Thistledown Clipper\Local State", p.roaming)));
    f.keep("Another app with a similar name", file_at(&format!(r"{}\Thistle\garden.db", p.roaming)));
    f.keep("A portable program that was busy during the installation", folder(&format!(r"{}\Quillbee", p.roaming)));
    f.keep("Its settings", key(r"HKCU\Software\Quillbee"));
    f.keep("Another app in the folder for all apps", file_at(&format!(r"{}\.config\other\settings.toml", p.profile)));
    f.list
}

// ---------------------------------------------------------------------------
// 5. The chameleon: only the list of installed apps knows its real name. The
//    rest has a code name, which is also the name of an innocent app.

const CHAMELEON: NastyApp = NastyApp {
    name: "chameleon",
    words: &["kestrel", "kst9", "mw digital", "meridian workbench", "avian"],
    prepare: chameleon_prepare,
    install: chameleon_install,
    run: chameleon_run,
    uninstall: chameleon_uninstall,
    facts: chameleon_facts,
};
const CHAMELEON_DIR: &str = r"C:\Tools\kst9";

fn chameleon_prepare(p: &Places) {
    let other = format!(r"{}\Kestrel", p.program_files);
    let exe = format!(r"{other}\kestrel.exe");
    program(&exe, "Kestrel", "Avian Soft");
    file(&format!(r"{}\Kestrel\sightings.db", p.roaming), "birds seen since 2011");
    set(r"HKCU\Software\Kestrel", "Home", &other);
    list(&Entry {
        key: &format!(r"HKLM\{LIST}\Kestrel"), name: "Kestrel", maker: "Avian Soft", version: "5.2", uninstaller: &exe, args: "stay", icon: &exe,
        folder: &other,
    });
    program(r"C:\Tools\sevenpack\sp.exe", "SevenPack", "Portable People");
    file(r"C:\Tools\my scripts\backup.cmd", "echo made by the user");
}

fn chameleon_install(p: &Places) {
    let main = format!(r"{CHAMELEON_DIR}\bin\kestrel.exe");
    let host = format!(r"{}\Package Updates\host.exe", p.program_data);
    program(&main, "Kestrel", "MW Digital");
    program(&format!(r"{CHAMELEON_DIR}\bin\remove.exe"), "Kestrel", "MW Digital");
    program(&format!(r"{CHAMELEON_DIR}\sync.exe"), "Kestrel Sync", "MW Digital");
    program(&host, "Update Host", "MW Digital");
    file(&format!(r"{CHAMELEON_DIR}\plugins\one.dll"), "plug-in");
    file(&format!(r"{CHAMELEON_DIR}\bin\config.json"), &format!(r#"{{"dataDir":"{}\\Kestrel Project"}}"#, p.local.replace('\\', r"\\")));
    service("UpdateHostSvc", "Package Update Host", "own", &format!("\"{host}\" stay"));
    task(r"\Microsoft\Windows\Diagnosis\KstSync", &format!(r"{CHAMELEON_DIR}\sync.exe"), "stay");
    set(r"HKLM\SOFTWARE\kst", "bin", &format!(r"{CHAMELEON_DIR}\bin"));
    set(r"HKCU\Environment", "KESTREL_HOME", CHAMELEON_DIR);
    run("cmd.exe", &format!(r"/C mklink /J C:\Kestrel {CHAMELEON_DIR}"));
    shortcut(&format!(r"{}\Meridian Workbench.lnk", p.menu()), &main, "run chameleon");
    list(&Entry {
        key: &format!(r"HKLM\{LIST}\MWB_x64"), name: "Meridian Workbench", maker: "MW Digital", version: "9.0",
        uninstaller: &format!(r"{CHAMELEON_DIR}\bin\remove.exe"), args: "uninstall chameleon", icon: "", folder: "",
    });
}

fn chameleon_run(p: &Places) {
    let data = format!(r"{}\Kestrel Project", p.local);
    file(&format!(r"{data}\profile\settings.json"), "{}");
    let deep = ["a very long folder name that goes on and on and on"; 6].join("\\");
    file(&format!(r"{data}\cache\{deep}\end.bin"), "deeper than old programs can look");
    // A name that ends with a dot, which Windows' own Explorer cannot open.
    file(&format!(r"\\?\{data}\odd.\file.txt"), "hard to delete");
    let hidden = format!(r"{}\kst\state.bin", p.roaming);
    file(&hidden, "hidden");
    hide(&hidden);
    file(&format!(r"{}\Kêstrel 工具 🦅\notes.txt", p.roaming), "not only plain letters");
    set(r"HKCU\Software\Kestrel Project\Workbench", "Home", CHAMELEON_DIR);
}

fn chameleon_uninstall(p: &Places) {
    delete_key(&format!(r"HKLM\{LIST}\MWB_x64"));
    delete_file(&format!(r"{}\Meridian Workbench.lnk", p.menu()));
    delete_later(&format!(r"{CHAMELEON_DIR}\bin"));
}

fn chameleon_facts(p: &Places) -> Vec<Fact> {
    let mut f = Facts::default();
    f.left(Leads, "The rest of the program, above the folder its entry names", folder(CHAMELEON_DIR));
    f.left(Leads, "Link to the program folder, directly on the drive", folder(r"C:\Kestrel"));
    f.left(Chain, "Data folder, named only in a settings file. Holds very long and odd names", folder(&format!(r"{}\Kestrel Project", p.local)));
    f.left(Nothing, "Hidden, protected file under a short code", folder(&format!(r"{}\kst", p.roaming)));
    f.left(Nothing, "Folder with letters of many scripts", folder(&format!(r"{}\Kêstrel 工具 🦅", p.roaming)));
    f.left(Chain, "Program under a name that sounds like Windows", folder(&format!(r"{}\Package Updates", p.program_data)));
    f.left(Chain, "Its service, also named like Windows", Item::Service("UpdateHostSvc".into()));
    f.left(Leads, "Task hidden among Windows' own", Item::Task(r"\Microsoft\Windows\Diagnosis\KstSync".into()));
    f.left(Leads, "Key under a short code", key(r"HKLM\SOFTWARE\kst"));
    f.left(Leads, "Key under its code name", key(r"HKCU\Software\Kestrel Project"));
    f.left(Leads, "Variable", value(r"HKCU\Environment", "KESTREL_HOME"));
    f.keep("The innocent app with the same name", file_at(&format!(r"{}\Kestrel\kestrel.exe", p.program_files)));
    f.keep("The innocent app's data", file_at(&format!(r"{}\Kestrel\sightings.db", p.roaming)));
    f.keep("The innocent app's settings", key(r"HKCU\Software\Kestrel"));
    f.keep("A portable program beside it", file_at(r"C:\Tools\sevenpack\sp.exe"));
    f.keep("The user's scripts beside it", file_at(r"C:\Tools\my scripts\backup.cmd"));
    f.list
}
