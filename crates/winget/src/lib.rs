//! Winget, Microsoft's own package manager, through the interface that it offers to
//! other programs. Its command line speaks the language of Windows, so its tables
//! cannot be read safely.
//!
//! Everything in here takes its time, and some of it needs the internet.
#[allow(warnings, clippy::all)]
mod com;

use com::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CLSCTX_ALLOW_LOWER_TRUST_REGISTRATION, CLSCTX_LOCAL_SERVER, CoCreateInstance, CoIncrementMTAUsage};
use windows_core::{GUID, HRESULT, HSTRING, IUnknown, Interface, RuntimeType};
use windows_future::{AsyncStatus, IAsyncOperation, IAsyncOperationWithProgress};

// Winget runs in a program of its own, where its classes have these numbers.
const MANAGER: GUID = GUID::from_u128(0xC53A4F16_787E_42A4_B304_29EFFB4BF597);
const FIND: GUID = GUID::from_u128(0x572DED96_9C60_4526_8F92_EE7D91D38C1A);
const COMPOSITE: GUID = GUID::from_u128(0x526534B8_7E46_47C8_8416_B1685C327D37);
const INSTALL: GUID = GUID::from_u128(0x1095F097_EB96_453B_B4E6_1613637F3B14);
const FILTER: GUID = GUID::from_u128(0xD02C9DAF_99DC_429C_B503_4E504E4AB000);

const NOT_HERE: &str = "Winget is not on this PC. It comes with App Installer from the Microsoft Store.";
/// Its description must lie beside this program, see `build.rs`.
const NOT_WHOLE: &str = "A file of this program is missing. Please install it again.";
const NO_ANSWER: &str = "Winget does not answer. Please try it again later.";
/// The list of all packages is loaded from the internet now and then.
const LONGEST_LOOK: Duration = Duration::from_secs(120);
const PAUSE: Duration = Duration::from_millis(60);

/// An installed app that has a newer version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newer {
    /// The name of the package, such as `Maker.App`.
    pub package: String,
    pub name: String,
    pub from: String,
    pub to: String,
    /// The app's keys in the list of installed apps and its family names, in small letters.
    pub keys: Vec<String>,
}

/// What to install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted<'a> {
    /// By the name of the package. The Store's own packages have numbers without a dot.
    Package(&'a str),
    /// A Store app, by its family name.
    Family(&'a str),
}

impl Wanted<'_> {
    fn is_in_store(self) -> bool {
        match self {
            Wanted::Package(name) => !name.contains('.'),
            Wanted::Family(_) => true,
        }
    }
}

/// How far an installation is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Waiting,
    /// From 0 to 1.
    Downloading(f32),
    Installing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Done,
    NeedsRestart,
}

pub struct Winget {
    manager: PackageManager,
}

fn make<T: Interface>(class: &GUID) -> windows_core::Result<T> {
    // SAFETY: a plain call. The result knows its own interface.
    unsafe { CoCreateInstance(class, None, CLSCTX_LOCAL_SERVER | CLSCTX_ALLOW_LOWER_TRUST_REGISTRATION) }
}

fn sentence(error: &windows_core::Error) -> String {
    format!("Winget could not do it. {}", code(error.code()))
}

fn code(code: HRESULT) -> String {
    let text = code.message();
    if text.is_empty() { format!("Its number for this is {:#010X}.", code.0) } else { format!("{} ({:#010X})", text.trim_end_matches('.'), code.0) }
}

/// Waits for an answer, but not forever.
fn wait<T: RuntimeType + 'static>(answer: windows_core::Result<IAsyncOperation<T>>) -> Result<T, String> {
    let answer = answer.map_err(|e| sentence(&e))?;
    let start = Instant::now();
    loop {
        match answer.Status().map_err(|e| sentence(&e))? {
            AsyncStatus::Started if start.elapsed() > LONGEST_LOOK => {
                _ = answer.Cancel();
                return Err(NO_ANSWER.into());
            }
            AsyncStatus::Started => std::thread::sleep(PAUSE),
            _ => return answer.GetResults().map_err(|e| sentence(&e)),
        }
    }
}

impl Winget {
    pub fn open() -> Result<Winget, String> {
        // SAFETY: from now on every thread of this program may use such objects. It is
        // never taken back.
        static READY: std::sync::Once = std::sync::Once::new();
        READY.call_once(|| _ = unsafe { CoIncrementMTAUsage() });
        let is_missing = |e: &windows_core::Error| matches!(e.code().0 as u32, 0x8004_0154 | 0x8007_3D54);
        make(&MANAGER).map(|manager| Winget { manager }).map_err(|e| match is_missing(&e) {
            // Winget is there, but Windows does not know how to pass our calls on.
            true if make::<IUnknown>(&MANAGER).is_ok() => NOT_WHOLE.into(),
            true => NOT_HERE.into(),
            false => sentence(&e),
        })
    }

    /// The installed apps and winget's own packages, joined.
    fn catalog(&self, source: PredefinedPackageCatalog, behaviour: CompositeSearchBehavior) -> Result<PackageCatalog, String> {
        let joined = || {
            let source = self.manager.GetPredefinedPackageCatalog(source)?;
            // The user has agreed by turning this on, or by installing from it.
            _ = source.SetAcceptSourceAgreements(true);
            let options: CreateCompositePackageCatalogOptions = make(&COMPOSITE)?;
            options.Catalogs()?.Append(&source)?;
            options.SetCompositeSearchBehavior(behaviour)?;
            self.manager.CreateCompositePackageCatalog(&options)
        };
        let result = wait(joined().and_then(|c| c.ConnectAsync()))?;
        match result.Status() {
            Ok(ConnectResultStatus::Ok) => result.PackageCatalog().map_err(|e| sentence(&e)),
            _ => Err(format!("Winget could not load its list. {}", result.ExtendedErrorCode().map(code).unwrap_or_default()).trim_end().into()),
        }
    }

    /// All packages in there, or only the one that is wanted.
    fn find(catalog: &PackageCatalog, wanted: Option<Wanted>) -> Result<Vec<CatalogPackage>, String> {
        let options = || {
            let options: FindPackagesOptions = make(&FIND)?;
            if let Some(wanted) = wanted {
                let (field, name) = match wanted {
                    Wanted::Package(name) => (PackageMatchField::Id, name),
                    Wanted::Family(name) => (PackageMatchField::PackageFamilyName, name),
                };
                let filter: PackageMatchFilter = make(&FILTER)?;
                filter.SetField(field)?;
                filter.SetOption(PackageFieldMatchOption::EqualsCaseInsensitive)?;
                filter.SetValue(&HSTRING::from(name))?;
                options.Filters()?.Append(&filter)?;
            }
            catalog.FindPackagesAsync(&options)
        };
        let found = wait(options())?;
        if found.Status() != Ok(FindPackagesResultStatus::Ok) {
            return Err(format!("Winget could not look for apps. {}", found.ExtendedErrorCode().map(code).unwrap_or_default()).trim_end().into());
        }
        let matches = found.Matches().map_err(|e| sentence(&e))?;
        // One at a time, because the whole list cannot cross over at once.
        let count = matches.Size().unwrap_or(0);
        Ok((0..count).filter_map(|i| matches.GetAt(i).and_then(|m| m.CatalogPackage()).ok()).collect())
    }

    /// Installed apps that winget could install: its name for each, and their keys. The
    /// comparison happens on this PC.
    pub fn known(&self) -> Result<Vec<(String, Vec<String>)>, String> {
        let catalog = self.catalog(PredefinedPackageCatalog::OpenWindowsCatalog, CompositeSearchBehavior::LocalCatalogs)?;
        let read = |package: CatalogPackage| -> windows_core::Result<(String, Vec<String>)> {
            // Without a version there, it is only here.
            package.DefaultInstallVersion()?;
            Ok((package.Id()?.to_string(), keys_of(&package.InstalledVersion()?)?))
        };
        Ok(Self::find(&catalog, None)?.into_iter().filter_map(|p| read(p).ok()).collect())
    }

    /// Installed apps that have a newer version. `go_on` can end it.
    pub fn newer(&self, go_on: &dyn Fn() -> bool) -> Result<Vec<Newer>, String> {
        let catalog = self.catalog(PredefinedPackageCatalog::OpenWindowsCatalog, CompositeSearchBehavior::LocalCatalogs)?;
        let mut out = Vec::new();
        for package in Self::find(&catalog, None)? {
            if !go_on() {
                break;
            }
            // One that cannot be read is no reason to miss the others.
            if package.IsUpdateAvailable() == Ok(true) {
                out.extend(newer_of(&package).ok());
            }
        }
        out.retain(|n| !n.keys.is_empty() && n.from != n.to);
        Ok(out)
    }

    /// The page on which the maker tells what is new, if there is one.
    pub fn news(&self, package: &str) -> Result<Option<String>, String> {
        let one = self.one(Wanted::Package(package), CompositeSearchBehavior::RemotePackagesFromRemoteCatalogs)?;
        let page = one.DefaultInstallVersion().and_then(|v| v.GetCatalogPackageMetadata()).and_then(|m| m.ReleaseNotesUrl());
        Ok(page.ok().map(|p| p.to_string()).filter(|p| p.starts_with("https://")))
    }

    fn one(&self, wanted: Wanted, behaviour: CompositeSearchBehavior) -> Result<CatalogPackage, String> {
        let is_in_store = wanted.is_in_store();
        let source = if is_in_store { PredefinedPackageCatalog::MicrosoftStore } else { PredefinedPackageCatalog::OpenWindowsCatalog };
        let catalog = self.catalog(source, behaviour)?;
        Self::find(&catalog, Some(wanted))?.into_iter().next().ok_or_else(|| if is_in_store { "The Store does not have it any more.".into() } else { "Winget does not have it any more.".into() })
    }

    /// Installs the newest version over the one that is there, without questions.
    pub fn update(&self, package: &str, stop: &AtomicBool, tell: &dyn Fn(Step)) -> Result<Ended, String> {
        let one = self.one(Wanted::Package(package), CompositeSearchBehavior::LocalCatalogs)?;
        let options = Self::quietly().map_err(|e| sentence(&e))?;
        follow(self.manager.UpgradePackageAsync(&one, &options), stop, tell)
    }

    pub fn install(&self, wanted: Wanted, stop: &AtomicBool, tell: &dyn Fn(Step)) -> Result<Ended, String> {
        let one = self.one(wanted, CompositeSearchBehavior::RemotePackagesFromRemoteCatalogs)?;
        let options = Self::quietly().map_err(|e| sentence(&e))?;
        follow(self.manager.InstallPackageAsync(&one, &options), stop, tell)
    }

    fn quietly() -> windows_core::Result<InstallOptions> {
        let options: InstallOptions = make(&INSTALL)?;
        options.SetPackageInstallMode(PackageInstallMode::Silent)?;
        // Older versions do not know this one.
        _ = options.SetAcceptPackageAgreements(true);
        Ok(options)
    }
}

fn keys_of(here: &PackageVersionInfo) -> windows_core::Result<Vec<String>> {
    let mut keys = Vec::new();
    for list in [here.ProductCodes(), here.PackageFamilyNames()].into_iter().flatten() {
        keys.extend((0..list.Size()?).filter_map(|i| list.GetAt(i).ok()).map(|k| k.to_string().to_lowercase()));
    }
    Ok(keys)
}

fn newer_of(package: &CatalogPackage) -> windows_core::Result<Newer> {
    let (here, there) = (package.InstalledVersion()?, package.DefaultInstallVersion()?);
    let keys = keys_of(&here)?;
    Ok(Newer { package: package.Id()?.to_string(), name: package.Name()?.to_string(), from: here.Version()?.to_string(), to: there.Version()?.to_string(), keys })
}

/// Waits for an installation. It can only be stopped before the installer runs,
/// because a half installed app is worse than an old one.
fn follow(work: windows_core::Result<IAsyncOperationWithProgress<InstallResult, InstallProgress>>, stop: &AtomicBool, tell: &dyn Fn(Step)) -> Result<Ended, String> {
    let work = work.map_err(|e| sentence(&e))?;
    let (send, steps) = std::sync::mpsc::channel();
    let send = std::sync::Mutex::new(send);
    let listener = windows_future::AsyncOperationProgressHandler::new(move |_, progress: windows_core::Ref<InstallProgress>| {
        let step = match progress.State {
            PackageInstallProgressState::Queued => Step::Waiting,
            PackageInstallProgressState::Downloading => Step::Downloading(progress.DownloadProgress.clamp(0., 1.) as f32),
            _ => Step::Installing,
        };
        if let Ok(send) = send.lock() {
            _ = send.send(step);
        }
        Ok(())
    });
    // Without it, one only sees less.
    _ = work.SetProgress(&listener);
    let mut last = Step::Waiting;
    tell(last);
    let mut is_stopped = false;
    while work.Status().map_err(|e| sentence(&e))? == AsyncStatus::Started {
        if let Some(step) = steps.try_iter().last()
            && step != last
        {
            last = step;
            tell(step);
        }
        if stop.load(Ordering::Relaxed) && !is_stopped && last != Step::Installing {
            is_stopped = true;
            _ = work.Cancel();
        }
        std::thread::sleep(PAUSE);
    }
    if work.Status() == Ok(AsyncStatus::Canceled) {
        return Err(STOPPED.into());
    }
    let result = work.GetResults().map_err(|e| sentence(&e))?;
    let more = || result.ExtendedErrorCode().map(code).unwrap_or_default();
    let installer = result.InstallerErrorCode().unwrap_or(0);
    let status = result.Status().map_err(|e| sentence(&e))?;
    Err(match status {
        InstallResultStatus::Ok => return Ok(if result.RebootRequired() == Ok(true) { Ended::NeedsRestart } else { Ended::Done }),
        InstallResultStatus::BlockedByPolicy => "The rules of this PC do not allow it.".into(),
        InstallResultStatus::DownloadError => format!("It could not be downloaded. {}", more()),
        // These numbers mean the same in most installers.
        InstallResultStatus::InstallError if matches!(installer, 1602 | 1223) => "It was cancelled.".into(),
        InstallResultStatus::InstallError if installer != 0 => format!("Its installer ended with the number {installer}."),
        InstallResultStatus::NoApplicableUpgrade | InstallResultStatus::NoApplicableInstallers => "There is no newer version for the way it was installed.".into(),
        _ => format!("Winget could not install it. {}", more()),
    })
}

pub const STOPPED: &str = "You stopped it.";
