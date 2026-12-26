use crate::{Item, RegPath, Veto, WinPath};

/// Windows' own folders on this PC. Filled in by the caller, because their
/// real places differ per PC and can be moved by the user.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub windows: Vec<WinPath>,
    /// Program Files, 64 and 32 bit.
    pub program_files: Vec<WinPath>,
    pub common_files: Vec<WinPath>,
    pub program_data: Vec<WinPath>,
    /// The folder that holds all user profiles.
    pub users: Vec<WinPath>,
    /// This user's own folder.
    pub profile: Vec<WinPath>,
    /// AppData Roaming, Local and LocalLow.
    pub app_data: Vec<WinPath>,
    pub temp: Vec<WinPath>,
    /// Documents, Desktop, Downloads, Pictures, Saved Games and so on.
    pub user_content: Vec<WinPath>,
    pub desktops: Vec<WinPath>,
    /// Start menus and the taskbar's pins. Only shortcuts live here.
    pub shortcuts: Vec<WinPath>,
}

/// Folders directly inside a shared place that belong to nobody in particular.
const SHARED_FOLDERS: &[&str] = &[
    ".CACHE", ".CONFIG", ".DOCKER", ".GNUPG", ".LOCAL", ".SSH", "ACTIVEXINSTALLERBROKER", "APPDATA", "APPLICATION DATA",
    "COMMON FILES", "COMMS", "CONNECTEDDEVICESPLATFORM", "CRASHDUMPS", "D3DSCACHE", "DIAGNOSTICS",
    "INSTALLSHIELD INSTALLATION INFORMATION", "INTERNET EXPLORER",
    "MICROSOFT", "MICROSOFT ONEDRIVE", "MODIFIABLEWINDOWSAPPS", "MOZILLA", "NPM", "NPM-CACHE", "NUGET", "ONEDRIVE",
    "PACKAGE CACHE", "PACKAGES", "PEERDISTREPUB", "PIP", "PLACEHOLDERTILELOGOFOLDER", "PROGRAMS", "PUBLISHERS", "REGID.1991-06.COM.MICROSOFT",
    "SOFTWAREDISTRIBUTION", "SSH", "TEMP", "TEMPLATES", "USOPRIVATE", "USOSHARED", "VIRTUALSTORE", "WINDOWS DEFENDER",
    "WINDOWS NT", "WINDOWS MAIL", "WINDOWS MEDIA PLAYER", "WINDOWS PHOTO VIEWER", "WINDOWS SECURITY", "WINDOWS SIDEBAR",
    "WINDOWSAPPS", "WINDOWSPOWERSHELL",
];

/// Folders of developer tools and package managers, in which people install
/// more programs that have no entry of their own.
const TOOL_FOLDERS: &[&str] = &[
    ".BUN", ".CARGO", ".CONDA", ".DENO", ".DOTNET", ".GEM", ".GRADLE", ".M2", ".NVM", ".PYENV", ".RUSTUP", ".VOLTA", "ANACONDA3",
    "CHOCOLATEY", "COMPOSER", "GO", "GOPATH", "MINICONDA3", "MSYS64", "PNPM", "PORTABLEAPPS", "SCOOP", "YARN",
];

/// Folders directly on a drive that are never one app's own.
const DRIVE_FOLDERS: &[&str] = &[
    "$RECYCLE.BIN", "$WINDOWS.~BT", "$WINDOWS.~WS", "BOOT", "DOCUMENTS AND SETTINGS", "EFI", "PERFLOGS", "PROGRAM FILES",
    "PROGRAM FILES (X86)", "PROGRAMDATA", "RECOVERY", "SYSTEM VOLUME INFORMATION", "USERS", "WINDOWS", "WINDOWS.OLD",
];

/// Parts of `Software` that no single app owns.
const SHARED_KEYS: &[&str] = &[
    "CLASSES", "CLIENTS", "INTEL", "MICROSOFT", "MOZILLA", "ODBC", "OEM", "OPENSSH", "PARTNER", "POLICIES",
    "REGISTEREDAPPLICATIONS", "SETUP", "WINDOWS", "WOW6432NODE",
];

/// Keys an app may own inside Windows' part of the registry. `+` stands for
/// exactly one name. Everything not listed here is refused.
const OWN_KEYS: &[&str] = &[
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\UNINSTALL\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\APP PATHS\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\NOTIFICATIONS\SETTINGS\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\PUSHNOTIFICATIONS\BACKUP\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\AUTOPLAYHANDLERS\HANDLERS\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\CAPABILITYACCESSMANAGER\CONSENTSTORE\+\NONPACKAGED\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\WINDOWS ERROR REPORTING\LOCALDUMPS\+",
    r"SOFTWARE\MICROSOFT\WINDOWS NT\CURRENTVERSION\IMAGE FILE EXECUTION OPTIONS\+",
    r"SOFTWARE\MICROSOFT\RADAR\HEAPLEAKDETECTION\DIAGNOSEDAPPLICATIONS\+",
    r"SOFTWARE\MICROSOFT\TRACING\+",
    r"SOFTWARE\MICROSOFT\MEDIAPLAYER\SHIMINCLUSIONLIST\+",
    r"SOFTWARE\MICROSOFT\DIRECTINPUT\+",
    r"SOFTWARE\MICROSOFT\DIRECT3D\MOSTRECENTAPPLICATION",
    r"SOFTWARE\MICROSOFT\OFFICE\+\ADDINS\+",
    r"SOFTWARE\CLASSES\CLSID\+",
    r"SOFTWARE\CLASSES\APPID\+",
    r"SOFTWARE\CLASSES\TYPELIB\+",
    r"SOFTWARE\CLASSES\INTERFACE\+",
    r"SOFTWARE\CLASSES\APPLICATIONS\+",
    r"SOFTWARE\CLASSES\APPUSERMODELID\+",
    r"SOFTWARE\CLASSES\SYSTEMFILEASSOCIATIONS\+\SHELL\+",
    r"SOFTWARE\CLASSES\SYSTEMFILEASSOCIATIONS\+\SHELLEX\+",
    r"SOFTWARE\CLASSES\VIRTUALSTORE\MACHINE\SOFTWARE\+",
    r"SOFTWARE\CLIENTS\+\+",
    r"SOFTWARE\CLASSES\+\SHELL\+",
    r"SOFTWARE\CLASSES\+\BACKGROUND\SHELL\+",
    r"SOFTWARE\CLASSES\+\SHELLEX\+",
    r"SOFTWARE\CLASSES\+\SHELLEX\CONTEXTMENUHANDLERS\+",
    r"SOFTWARE\CLASSES\+\SHELLEX\PROPERTYSHEETHANDLERS\+",
    r"SOFTWARE\CLASSES\+\SHELLEX\DRAGDROPHANDLERS\+",
    r"SOFTWARE\CLASSES\+\SHELLEX\COPYHOOKHANDLERS\+",
    r"SOFTWARE\CLASSES\+\BACKGROUND\SHELLEX\CONTEXTMENUHANDLERS\+",
    r"SYSTEM\CURRENTCONTROLSET\SERVICES\EVENTLOG\+\+",
    r"CONSOLE\+",
    r"CONTROL PANEL\NOTIFYICONSETTINGS\+",
];

/// Lists where one app may own a single value, but never the whole key.
const OWN_VALUES: &[&str] = &[
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\RUN",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\RUNONCE",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\STARTUPAPPROVED\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\SHELL EXTENSIONS\APPROVED",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\SHAREDDLLS",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\INSTALLER\FOLDERS",
    r"SOFTWARE\MICROSOFT\WINDOWS NT\CURRENTVERSION\APPCOMPATFLAGS\LAYERS",
    r"SOFTWARE\MICROSOFT\WINDOWS NT\CURRENTVERSION\APPCOMPATFLAGS\COMPATIBILITY ASSISTANT\STORE",
    r"SOFTWARE\MICROSOFT\WINDOWS NT\CURRENTVERSION\APPCOMPATFLAGS\COMPATIBILITY ASSISTANT\PERSISTED",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\USERASSIST\+\COUNT",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\SEARCH\JUMPLISTDATA",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\FEATUREUSAGE\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\FILEEXTS\+\OPENWITHPROGIDS",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\AUTOPLAYHANDLERS\EVENTHANDLERS\+",
    r"SOFTWARE\MICROSOFT\DIRECTX\USERGPUPREFERENCES",
    r"SOFTWARE\MICROSOFT\INTERNET EXPLORER\MAIN\FEATURECONTROL\+",
    r"SOFTWARE\REGISTEREDAPPLICATIONS",
    r"SOFTWARE\CLASSES\+\OPENWITHPROGIDS",
    r"SOFTWARE\CLASSES\LOCAL SETTINGS\SOFTWARE\MICROSOFT\WINDOWS\SHELL\MUICACHE",
    r"SYSTEM\CURRENTCONTROLSET\SERVICES\SHAREDACCESS\PARAMETERS\FIREWALLPOLICY\FIREWALLRULES",
];

/// Entries inside Windows' own places that an app may have, but only when the
/// entry itself leads to the app. A name or an installer's list is not enough.
const LENT_KEYS: &[&str] = &[
    r"SYSTEM\CURRENTCONTROLSET\CONTROL\SAFEBOOT\+\+",
    r"SOFTWARE\CLIENTS\+",
    r"SOFTWARE\CLASSES\MIME\DATABASE\CONTENT TYPE\+",
    r"SOFTWARE\ODBC\ODBC.INI\+",
    r"SOFTWARE\ODBC\ODBCINST.INI\+",
    r"SOFTWARE\MICROSOFT\EDGE\NATIVEMESSAGINGHOSTS\+",
    r"SOFTWARE\MICROSOFT\INTERNET EXPLORER\LOW RIGHTS\ELEVATIONPOLICY\+",
    r"SOFTWARE\MICROSOFT\INTERNET EXPLORER\SEARCHSCOPES\+",
    r"SOFTWARE\MICROSOFT\ACTIVE SETUP\INSTALLED COMPONENTS\+",
    r"SOFTWARE\MICROSOFT\SYSTEMCERTIFICATES\ROOT\CERTIFICATES\+",
    r"SOFTWARE\MICROSOFT\SYSTEMCERTIFICATES\TRUSTEDPUBLISHER\CERTIFICATES\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\SHELL\ASSOCIATIONS\URLASSOCIATIONS\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\SETUP\PNPLOCKDOWNFILES\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\AUTHENTICATION\CREDENTIAL PROVIDERS\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\+\NAMESPACE\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\BROWSER HELPER OBJECTS\+",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\SHELLICONOVERLAYIDENTIFIERS\+",
    // What Windows keeps about the helper packages that some apps bring.
    r"SOFTWARE\CLASSES\LOCAL SETTINGS\SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\APPCONTAINER\STORAGE\+",
    r"SOFTWARE\CLASSES\PACKAGEDCOM\CLASSINDEX\+",
];
const LENT_VALUES: &[&str] = &[
    r"ENVIRONMENT",
    r"SYSTEM\CURRENTCONTROLSET\CONTROL\SESSION MANAGER\ENVIRONMENT",
    r"SOFTWARE\MICROSOFT\WINDOWS\HELP",
    r"SOFTWARE\MICROSOFT\WINDOWS\HTML HELP",
    r"SOFTWARE\MICROSOFT\WINDOWS NT\CURRENTVERSION\FONTS",
    r"SOFTWARE\MICROSOFT\WINDOWS\CURRENTVERSION\EXPLORER\SHELLEXECUTEHOOKS",
    r"SOFTWARE\ODBC\ODBC.INI\ODBC DATA SOURCES",
    r"SOFTWARE\ODBC\ODBCINST.INI\ODBC DRIVERS",
];
/// Names in those places that are Windows' own.
const NEVER_LENT: &[&str] = &[
    "COMSPEC", "DRIVERDATA", "HTTP", "HTTPS", "MAILTO", "NUMBER_OF_PROCESSORS", "ODBC CORE", "ODBC DATA SOURCES", "ODBC DRIVERS", "ODBC FILE DSN",
    "ODBC TRANSLATORS", "ONEDRIVE", "OS", "PATH", "PATHEXT", "PSMODULEPATH", "SYSTEMROOT", "TEMP", "TMP", "USERNAME", "WINDIR",
    // A package manager's.
    "CHOCOLATEYINSTALL", "CHOCOLATEYLASTPATHUPDATE", "CHOCOLATEYTOOLSLOCATION",
    // The usual kinds of programs, such as browsers and mail programs.
    "CALENDAR", "CONTACTS", "IM", "INTERNET CALL", "JAVAVM", "MAIL", "MEDIA", "NEWS", "STARTMENUINTERNET",
];

/// Classes that describe every file or folder, and the file types that come
/// with Windows. An app may have put itself into one, but it is never the app's.
const SHARED_CLASSES: &[&str] = &[
    "*", "ALLFILESYSTEMOBJECTS", "ANIFILE", "APPID", "APPLICATIONS", "APPUSERMODELID", "AUDIOCD", "BATFILE", "CABFOLDER", "CATFILE",
    "CERFILE", "CHM.FILE", "CLSID", "CMDFILE", "COMFILE", "COMPRESSEDFOLDER", "CPLFILE", "CURFILE", "DESKTOPBACKGROUND", "DIRECTORY",
    "DLLFILE", "DRIVE", "DVD", "EMFFILE", "EVTFILE", "EVTXFILE", "EXEFILE", "FILE", "FOLDER", "FONFILE", "FTP", "GIFFILE", "HLPFILE",
    "HTAFILE", "HTMLFILE", "HTTP", "HTTPS", "ICOFILE", "INFFILE", "INIFILE", "INSTALLER", "INTERFACE", "INTERNETSHORTCUT", "JPEGFILE",
    "JSEFILE", "JSFILE", "LDAP", "LNKFILE", "LOCAL SETTINGS", "MAILTO", "MHTMLFILE", "MIME", "MSCFILE", "MSI.PACKAGE", "MSI.PATCH",
    "NETWORK", "OTFFILE", "PAINT.PICTURE", "PIFFILE", "PJPEGFILE", "PNGFILE", "PROTOCOLS", "RATFILE", "REGFILE", "RTFFILE", "SCRFILE",
    "SEARCH-MS", "SVGFILE", "SYSFILE", "SYSTEMFILEASSOCIATIONS", "THEMEFILE", "THEMEPACKFILE", "TIFFIMAGE.DOCUMENT", "TTCFILE",
    "TTFFILE", "TXTFILE", "TYPELIB", "UNKNOWN", "VBEFILE", "VBSFILE", "VIRTUALSTORE", "VXDFILE", "WINDOWS.ISOFILE", "WINDOWS.VHDFILE", "WMFFILE",
    "WSFFILE", "WSHFILE", "XHTMLFILE", "XMLFILE", "XSLFILE",
];

/// Those of them that are lists of everybody's entries.
const CLASS_LISTS: &[&str] = &[
    "APPID", "APPLICATIONS", "APPUSERMODELID", "CLSID", "INSTALLER", "INTERFACE", "LOCAL SETTINGS", "MIME", "PROTOCOLS",
    "SYSTEMFILEASSOCIATIONS", "TYPELIB", "VIRTUALSTORE",
];

/// What the common building blocks of programs keep for all of them together, such
/// as a list of fonts. Whoever needs it makes it again. A `*` stands for any end.
const MADE_AGAIN: &[&str] = &[
    ".DBUS-KEYRINGS", ".THUMBNAILS", "BABL-*", "FONTCONFIG", "GEGL-*", "RECENTLY-USED.XBEL", "SQUIRRELTEMP", "TOASTNOTIFICATIONMANAGERCOMPAT",
];
/// The same in the user's part of the registry: where Qt's file window was last.
const MADE_AGAIN_KEYS: &[&str] = &["QTPROJECT", "TROLLTECH"];

/// Lists inside `shellex` in which each app has its own entry.
const HANDLER_LISTS: &[&str] = &["CONTEXTMENUHANDLERS", "COPYHOOKHANDLERS", "DRAGDROPHANDLERS", "PROPERTYSHEETHANDLERS"];

/// What Windows itself does with files, folders and programs. An app may put its
/// own choice in the user's part of the registry. The machine-wide entry is the
/// one Windows falls back to, and without it nothing would open any more.
const WINDOWS_VERBS: &[&str] = &["EDIT", "EXPLORE", "FIND", "OPEN", "OPENAS", "OPENNEWWINDOW", "PRINT", "PRINTTO", "RUNAS", "RUNASUSER"];

fn starts_with_pattern(names: &[&str], pattern: &str) -> bool {
    let mut count = 0;
    pattern.split('\\').all(|want| {
        let got = names.get(count);
        count += 1;
        got.is_some_and(|name| want == "+" || *name == want)
    })
}

fn matches_pattern(names: &[&str], pattern: &str) -> bool {
    names.len() == pattern.split('\\').count() && starts_with_pattern(names, pattern)
}

fn listed(list: &[&str], name: &str) -> bool {
    list.iter().any(|n| n.eq_ignore_ascii_case(name))
}

impl Places {
    /// Every folder that many apps or the user rely on.
    fn roots(&self) -> impl Iterator<Item = &WinPath> {
        [
            &self.windows, &self.program_files, &self.common_files, &self.program_data, &self.users, &self.profile,
            &self.app_data, &self.temp, &self.user_content, &self.desktops, &self.shortcuts,
        ]
        .into_iter()
        .flatten()
    }

    fn is_in(list: &[WinPath], path: &WinPath) -> bool {
        list.iter().any(|root| path.is_inside(root))
    }

    /// True when the item affects every user of this PC.
    pub fn is_machine_wide(&self, item: &Item) -> bool {
        match item {
            Item::Folder(p) | Item::File(p) => !Self::is_in(&self.profile, p),
            Item::Key(k) | Item::Value(k, _) | Item::PathPart(k, _) => k.hive() == crate::Hive::Machine,
            Item::Service(_) | Item::Task(_) => true,
            // Each user has a list of their own.
            Item::Package(_) => false,
        }
    }

    /// A reason why this place must stay, whatever the evidence says.
    pub fn check(&self, item: &Item) -> Option<Veto> {
        match item {
            Item::Folder(p) => self.check_path(p, true),
            Item::File(p) => self.check_path(p, false),
            Item::Key(k) => check_key(k),
            Item::Value(k, _) => check_value(k),
            Item::PathPart(k, _) => {
                let names = k.plain_names();
                let known = [r"ENVIRONMENT", r"SYSTEM\CURRENTCONTROLSET\CONTROL\SESSION MANAGER\ENVIRONMENT"];
                (!known.iter().any(|p| matches_pattern(&names, p))).then_some(Veto::PartOfWindows)
            }
            Item::Service(name) | Item::Task(name) => {
                let windows = name.to_ascii_uppercase().starts_with(r"\MICROSOFT\WINDOWS\");
                (name.trim().is_empty() || windows).then_some(Veto::PartOfWindows)
            }
            // Windows signs its own parts with this.
            Item::Package(name) => (!name.contains('_') || name.to_ascii_lowercase().ends_with("_cw5n1h2txyewy")).then_some(Veto::PartOfWindows),
        }
    }

    fn check_path(&self, path: &WinPath, is_folder: bool) -> Option<Veto> {
        // The folder is one of the shared places, or one of them is inside it.
        if path.is_drive() || self.roots().any(|root| root.is_same_or_inside(path)) {
            return Some(Veto::SharedPlace);
        }
        let ends_with = |end: &str| path.key().ends_with(end);
        let is_shortcut = !is_folder && (ends_with(".LNK") || ends_with(".URL"));
        if Self::is_in(&self.shortcuts, path) {
            return (!is_folder && !is_shortcut).then_some(Veto::PartOfWindows);
        }
        if is_shortcut && self.desktops.iter().any(|d| path.parent().as_ref() == Some(d)) {
            return None;
        }
        if Self::is_in(&self.windows, path) {
            return Some(Veto::PartOfWindows);
        }
        // Another person's profile. Our own is inside "users" too.
        if Self::is_in(&self.users, path) && !Self::is_in(&self.profile, path) && !Self::is_in(&self.user_content, path) {
            return Some(Veto::OtherUser);
        }
        if Self::is_in(&self.user_content, path) {
            return Some(Veto::UserFolder);
        }
        let parent = path.parent()?;
        if parent.is_drive() && listed(DRIVE_FOLDERS, path.name()) {
            return Some(Veto::PartOfWindows);
        }
        // Many apps have a folder in these, as on Linux.
        let is_shared_dot = |p: &WinPath| [r".local\bin", r".local\share", r".local\state"].iter().any(|n| p.join(n).as_ref() == Some(path));
        if self.profile.iter().any(is_shared_dot) {
            return Some(Veto::SharedPlace);
        }
        let shared_parents = [&self.app_data, &self.program_data, &self.program_files, &self.common_files, &self.profile];
        for root in shared_parents.into_iter().flatten() {
            if parent == *root && listed(SHARED_FOLDERS, path.name()) {
                return Some(Veto::SharedPlace);
            }
            // Windows' own data, such as AppData\Roaming\Microsoft\Windows, and
            // Store apps, which only Windows may change.
            for inner in [r"Microsoft\Windows", r"Microsoft\Windows NT", r"Microsoft\Protect", r"Microsoft\Crypto", "WindowsApps"] {
                if root.join(inner).is_some_and(|w| path.is_same_or_inside(&w)) {
                    return Some(Veto::PartOfWindows);
                }
            }
        }
        None
    }

    /// True for a single entry inside Windows' own places that may be an app's,
    /// if it leads to the app.
    pub fn can_be_lent(&self, item: &Item) -> bool {
        let fits = |list: &[&str], key: &RegPath| list.iter().any(|p| matches_pattern(&key.plain_names(), p));
        match item {
            // Links such as `im:` are a list of their own.
            Item::Key(key) => fits(LENT_KEYS, key) && (!listed(NEVER_LENT, key.name()) || (key.name().eq_ignore_ascii_case("im") && !fits(&[r"SOFTWARE\CLIENTS\+"], key))),
            Item::Value(key, name) => fits(LENT_VALUES, key) && !name.is_empty() && !listed(NEVER_LENT, name),
            // Some apps hide their task among Windows' own.
            Item::Task(name) => !name.trim().is_empty(),
            Item::File(path) => self.windows.iter().any(|windows| {
                let above = path.parent();
                (above.as_ref() == Some(windows) && path.key().ends_with(".INI"))
                    || ["System32", "SysWOW64", r"System32\drivers", "Fonts"].iter().any(|below| above.is_some() && windows.join(below) == above)
            }),
            _ => false,
        }
    }

    /// True for a file directly in the folder where Windows loads drivers from.
    pub fn is_driver(&self, path: &WinPath) -> bool {
        self.windows.iter().any(|w| w.join(r"System32\drivers") == path.parent()) && path.key().ends_with(".SYS")
    }

    /// True for folders such as `.cargo\bin`, where other tools live too.
    pub fn holds_other_tools(&self, path: &WinPath) -> bool {
        path.names().any(|name| listed(TOOL_FOLDERS, name))
    }

    /// True for a place in which people make nothing themselves: the data folders of
    /// programs, their hidden folders in the user's own, and `Software`.
    pub fn is_for_programs(&self, item: &Item) -> bool {
        match item {
            Item::Folder(path) => {
                let places = [&self.app_data, &self.program_data, &self.program_files, &self.common_files, &self.temp];
                let mut dots = self.profile.iter().filter_map(|home| path.first_step_inside(home));
                places.into_iter().any(|list| Self::is_in(list, path)) || dots.any(|first| first.name().starts_with('.'))
            }
            Item::Key(key) => matches!(key.plain_names().as_slice(), ["SOFTWARE", vendor, ..] if !SHARED_KEYS.contains(vendor) || *vendor == "MOZILLA"),
            _ => false,
        }
    }

    pub(crate) fn is_among_programs(&self, item: &Item) -> bool {
        item.path().is_some_and(|p| Self::is_in(&self.program_files, p) || Self::is_in(&self.common_files, p))
    }

    /// True for something directly in the folder for temporary files.
    pub fn is_temporary(&self, item: &Item) -> bool {
        item.path().and_then(WinPath::parent).is_some_and(|above| self.temp.contains(&above))
    }

    /// True for what any program makes again when it is missing.
    pub fn is_made_again(&self, item: &Item) -> bool {
        match item {
            Item::Folder(path) | Item::File(path) => {
                let name = path.name().to_uppercase();
                let fits = |want: &&str| want.strip_suffix('*').map_or(name == **want, |start| name.starts_with(start));
                let is_there = path.parent().is_some_and(|above| {
                    self.app_data.contains(&above) || self.profile.contains(&above) || self.profile.iter().any(|home| home.join(".cache").as_ref() == Some(&above))
                });
                is_there && MADE_AGAIN.iter().any(fits)
            }
            Item::Key(key) => key.hive() == crate::Hive::User && matches!(key.plain_names().as_slice(), ["SOFTWARE", name] if MADE_AGAIN_KEYS.contains(name)),
            _ => false,
        }
    }

    /// True for the key of a file extension such as `Classes\.foo`, for its list of
    /// programs, and for the entry that says which file type it is.
    pub fn is_part_of_extension(item: &Item) -> bool {
        let is_end = |name: &str| name.starts_with('.') && name.len() > 1;
        match item {
            Item::Key(key) => matches!(key.plain_names().as_slice(), ["SOFTWARE", "CLASSES", end] | ["SOFTWARE", "CLASSES", end, "OPENWITHPROGIDS"] if is_end(end)),
            Item::Value(key, name) => name.is_empty() && matches!(key.plain_names().as_slice(), ["SOFTWARE", "CLASSES", end] if is_end(end)),
            _ => false,
        }
    }

    /// True for `.foo` itself and for everything in it.
    pub fn is_in_extension(item: &Item) -> bool {
        let names = item.reg().map(RegPath::plain_names).unwrap_or_default();
        matches!(names.as_slice(), ["SOFTWARE", "CLASSES", end, ..] if end.starts_with('.') && end.len() > 1)
    }

    /// True for a place in a file extension that only one app can have, such as its
    /// usual file type or its preview. Whoever takes it pushes another one out.
    pub fn is_slot(item: &Item) -> bool {
        let is_number = |name: &str| name.starts_with('{');
        match item {
            Item::Value(..) => Self::is_part_of_extension(item),
            Item::Key(key) => match key.plain_names().as_slice() {
                ["SOFTWARE", "CLASSES", end, "SHELLEX", id] | ["SOFTWARE", "CLASSES", "SYSTEMFILEASSOCIATIONS", end, "SHELLEX", id] => end.starts_with('.') && is_number(id),
                _ => false,
            },
            _ => false,
        }
    }

    /// True for a name in one of the lists of file types, link types, default apps
    /// and policies. An empty one is of no use to anybody.
    pub fn is_entry(item: &Item) -> bool {
        let Item::Key(key) = item else { return false };
        let is_kind = |name: &str| listed(NEVER_LENT, name) || (listed(SHARED_CLASSES, name) && !name.eq_ignore_ascii_case("ftp"));
        match key.plain_names().as_slice() {
            ["SOFTWARE", "CLASSES", "IM" | "MAILTO"] | ["SOFTWARE", "POLICIES", _] => true,
            // What one user has set for a class that everybody shares.
            ["SOFTWARE", "CLASSES", name] if key.hive() == crate::Hive::User && listed(SHARED_CLASSES, name) => !listed(CLASS_LISTS, name),
            // `.foo\OpenWithList` and the like. Windows only cares about what is in them.
            ["SOFTWARE", "CLASSES", end, _] if end.starts_with('.') => true,
            // A component of which only the number is left.
            ["SOFTWARE", "CLASSES", "APPID" | "CLSID" | "INTERFACE" | "TYPELIB", number] => number.starts_with('{'),
            ["SOFTWARE", "CLASSES" | "CLIENTS", name] => !is_kind(name),
            ["SOFTWARE", "CLIENTS", _, _] | ["SOFTWARE", "CLASSES", "MIME", "DATABASE", "CONTENT TYPE", _] => true,
            ["SOFTWARE", "MICROSOFT", "WINDOWS", "SHELL", "ASSOCIATIONS", "URLASSOCIATIONS", _] => true,
            _ => false,
        }
    }

    /// True for a class that describes all files or folders, such as `Directory`.
    pub fn is_shared_class(name: &str) -> bool {
        listed(SHARED_CLASSES, name)
    }

    /// True for a folder directly inside a place such as AppData or Program Files,
    /// where publishers keep one folder for several products.
    pub(crate) fn is_first_level(&self, path: &WinPath) -> bool {
        let Some(parent) = path.parent() else { return true };
        parent.is_drive()
            || [&self.app_data, &self.program_data, &self.program_files, &self.common_files, &self.profile]
                .into_iter()
                .flatten()
                .any(|root| *root == parent)
    }
}

fn check_key(key: &RegPath) -> Option<Veto> {
    let names = key.plain_names();
    if let ["SOFTWARE", "CLASSES", class, "SHELL", verb, ..] = names.as_slice()
        && key.hive() == crate::Hive::Machine
        && SHARED_CLASSES.contains(class)
        && WINDOWS_VERBS.contains(verb)
    {
        return Some(Veto::PartOfWindows);
    }
    if names.len() >= 2 && names[names.len() - 2] == "SHELLEX" && HANDLER_LISTS.contains(&names[names.len() - 1]) {
        return Some(Veto::PartOfWindows);
    }
    if OWN_KEYS.iter().any(|p| starts_with_pattern(&names, p)) {
        return None;
    }
    match names.as_slice() {
        // An app's own file type or link type, but never a file extension.
        ["SOFTWARE", "CLASSES", class, ..] if !class.starts_with('.') && !SHARED_CLASSES.contains(class) => None,
        // Firefox and Thunderbird share the first level, but not the ones below.
        ["SOFTWARE", "MOZILLA", _, ..] => None,
        ["SOFTWARE", vendor, ..] if !SHARED_KEYS.contains(vendor) => None,
        _ => Some(Veto::PartOfWindows),
    }
}

fn check_value(key: &RegPath) -> Option<Veto> {
    let names = key.plain_names();
    if OWN_VALUES.iter().any(|p| matches_pattern(&names, p)) { None } else { check_key(key) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Hive;

    fn key(hive: Hive, path: &str) -> Option<Veto> {
        check_key(&RegPath::new(hive, path).unwrap())
    }

    #[test]
    fn whole_parts_of_the_registry_are_refused() {
        for path in [
            "Software", r"Software\Microsoft", r"Software\Classes", r"Software\WOW6432Node", r"Software\WOW6432Node\Microsoft",
            r"Software\Classes\CLSID", r"Software\Classes\WOW6432Node\CLSID", r"Software\Classes\*", r"Software\Classes\.txt",
            r"Software\Classes\Directory\shell", r"Software\Classes\exefile", r"Software\Policies\Foo", r"Software\Clients\Mail",
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall", r"Software\Microsoft\Windows\CurrentVersion\Run",
            r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", r"SYSTEM\CurrentControlSet\Services", "SYSTEM", "Environment",
            r"SYSTEM\CurrentControlSet\Services\EventLog\Application", r"SECURITY\Policy", r"SOFTWARE\Microsoft\Cryptography",
            r"Software\Mozilla", r"Software\Classes\jpegfile", r"Software\Classes\Directory\shellex\ContextMenuHandlers",
            r"Software\Classes\AppUserModelId", r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers\Handlers",
            r"Software\Classes\VirtualStore", r"Software\Classes\VirtualStore\MACHINE\SOFTWARE",
        ] {
            assert_eq!(key(Hive::Machine, path), Some(Veto::PartOfWindows), "{path}");
            assert_eq!(key(Hive::User, path), Some(Veto::PartOfWindows), "{path}");
        }
    }

    #[test]
    fn windows_own_verbs_stay_but_the_users_choice_may_go() {
        for path in [r"Software\Classes\exefile\shell\open", r"Software\Classes\Folder\shell\open\command", r"Software\Classes\http\shell\open"] {
            assert_eq!(key(Hive::Machine, path), Some(Veto::PartOfWindows), "{path}");
            assert_eq!(key(Hive::User, path), None, "{path}");
        }
        assert_eq!(key(Hive::Machine, r"Software\Classes\Folder\shell\Foo"), None);
    }

    #[test]
    fn an_apps_own_parts_are_allowed() {
        for path in [
            r"Software\Foo", r"Software\WOW6432Node\Foo\Bar", r"Software\Classes\Foo.Document", r"Software\Classes\foo",
            r"Software\Classes\CLSID\{1}", r"Software\Classes\WOW6432Node\CLSID\{1}", r"Software\Classes\Applications\foo.exe",
            r"Software\Classes\*\shell\OpenWithFoo", r"Software\Classes\Directory\Background\shell\Foo",
            r"Software\Mozilla\Thunderbird", r"Software\Classes\SystemFileAssociations\.jpg\shell\Foo",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers\Handlers\FooPlay",
            r"Software\Classes\*\shellex\ContextMenuHandlers\Foo", r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Foo",
        ] {
            assert_eq!(key(Hive::Machine, path), None, "{path}");
        }
    }

    #[test]
    fn windows_lends_single_entries_only() {
        let places = Places { windows: vec![WinPath::parse(r"C:\Windows").unwrap()], ..Default::default() };
        let key = |path| Item::Key(RegPath::new(Hive::Machine, path).unwrap());
        let value = |path, name: &str| Item::Value(RegPath::new(Hive::Machine, path).unwrap(), name.into());
        let file = |path| Item::File(WinPath::parse(path).unwrap());
        let environment = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
        for item in [
            key(r"SYSTEM\CurrentControlSet\Control\SafeBoot\Minimal\FooSvc"), key(r"SOFTWARE\WOW6432Node\ODBC\ODBC.INI\Foo"),
            value(environment, "FOO_HOME"), value(r"SOFTWARE\ODBC\ODBC.INI\ODBC Data Sources", "Foo"), file(r"C:\Windows\foo.ini"),
            file(r"C:\Windows\System32\drivers\foo.sys"), Item::Task(r"\Microsoft\Windows\Foo\Sync".into()),
        ] {
            assert!(places.can_be_lent(&item) && places.check(&item) == Some(Veto::PartOfWindows), "{item}");
        }
        for item in [
            key(r"SYSTEM\CurrentControlSet\Control\SafeBoot\Minimal"), key(r"SOFTWARE\ODBC\ODBC.INI\ODBC Data Sources"), key(environment),
            key(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Setup\PnpLockdownFiles"),
            value(environment, "Path"), value(environment, "ComSpec"), file(r"C:\Windows\explorer.exe"),
            file(r"C:\Windows\System32\config\SAM"), Item::Folder(WinPath::parse(r"C:\Windows\System32\Foo").unwrap()),
        ] {
            assert!(!places.can_be_lent(&item), "{item}");
        }
    }

    #[test]
    fn single_values_are_allowed_only_in_known_lists() {
        let value = |path| check_value(&RegPath::new(Hive::User, path).unwrap());
        assert_eq!(value(r"Software\Microsoft\Windows\CurrentVersion\Run"), None);
        assert_eq!(value(r"Software\Classes\.txt\OpenWithProgids"), None);
        assert_eq!(value(r"Software\Classes\.txt"), Some(Veto::PartOfWindows));
        assert_eq!(value(r"Software\Microsoft\Windows\CurrentVersion\Policies\System"), Some(Veto::PartOfWindows));
    }
}
