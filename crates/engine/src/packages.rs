//! What Windows knows about the Store apps of this user.
use crate::used;
use rules::{Hive, WinPath};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use win::{Data, Key};
use windows::ApplicationModel::{Package, PackageSignatureKind};
use windows::Management::Deployment::{PackageManager, PackageTypes};
use windows::core::HSTRING;

/// Which apps come with Windows or the PC, and are set up for every new user.
const FOR_EVERYBODY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Applications";
const FAMILIES: &str = r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Families";

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub name: String,
    pub maker: String,
    pub logo: Option<PathBuf>,
    /// Signed by the Store, and not by its maker.
    pub is_from_store: bool,
    /// Windows itself needs it.
    pub is_system: bool,
}

/// Without these, Windows loses things that nobody expects to be apps: the Store,
/// installing packages, and the page that shows whether the PC is protected.
const NEEDED: &[&str] = &[
    "Microsoft.WindowsStore", "Microsoft.StorePurchaseApp", "Microsoft.DesktopAppInstaller", "Microsoft.SecHealthUI", "Microsoft.Winget.Source",
    "Microsoft.Services.Store.Engagement", "Microsoft.ApplicationCompatibilityEnhancements",
];

pub fn is_needed(family: &str) -> bool {
    let name = family.split('_').next().unwrap_or(family);
    NEEDED.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// By family name, in small letters. Empty when Windows does not answer.
pub fn read() -> HashMap<String, Info> {
    let list = || -> windows::core::Result<HashMap<String, Info>> {
        let mut out = HashMap::new();
        // No name means the user who runs this. Main packages are the apps, and not
        // the languages and libraries that belong to them.
        for package in PackageManager::new()?.FindPackagesByUserSecurityIdWithPackageTypes(&HSTRING::new(), PackageTypes::Main)? {
            // One that cannot be read is only shown with less.
            if let Ok((family, info)) = info(&package) {
                out.insert(family, info);
            }
        }
        Ok(out)
    };
    list().unwrap_or_default()
}

fn info(package: &Package) -> windows::core::Result<(String, Info)> {
    let family = package.Id()?.FamilyName()?.to_string();
    let signature = package.SignatureKind().unwrap_or(PackageSignatureKind::None);
    let text = |t: windows::core::Result<HSTRING>| t.map(|t| t.to_string()).unwrap_or_default();
    let logo = package.Logo().ok().and_then(|address| {
        let path = address.Path().ok()?.to_string();
        Some(PathBuf::from(path.trim_start_matches('/').replace('/', "\\")))
    });
    let info = Info {
        name: text(package.DisplayName()),
        maker: text(package.PublisherDisplayName()),
        logo,
        is_from_store: signature == PackageSignatureKind::Store,
        is_system: signature == PackageSignatureKind::System || is_needed(&family),
    };
    Ok((family.to_lowercase(), info))
}

/// The family names, in small letters, of what came with Windows or the PC.
pub fn preinstalled() -> HashSet<String> {
    let names = Key::open_at(Hive::Machine, FOR_EVERYBODY).map(|k| k.names()).unwrap_or_default();
    names.iter().filter_map(|full| Some(format!("{}_{}", full.split('_').next()?, full.rsplit('_').next()?).to_lowercase())).collect()
}

/// When this family was installed or last updated, in seconds since 1970.
pub fn installed_at(family: &str) -> Option<u64> {
    let key = Key::open_at(Hive::User, &format!(r"{FAMILIES}\{family}")).ok()?;
    let time = |name: &String| match key.get(name, "InstallTime")? {
        Data::Other(raw) => used::seconds(u64::from_le_bytes(raw.try_into().ok()?)),
        _ => None,
    };
    key.names().iter().filter_map(time).max()
}

/// Of the files that show the same picture in several sizes, the best for a list.
/// `Logo.png` often is only there as `Logo.scale-200.png`.
pub fn best_picture(logo: &Path, folder: &WinPath) -> Option<PathBuf> {
    let logo = if logo.is_absolute() { logo.to_path_buf() } else { Path::new(folder.as_str()).join(logo) };
    let stem = logo.file_stem()?.to_str()?.to_lowercase();
    // The path may already name one of the sizes.
    let stem = stem.split(".scale-").next()?.split(".targetsize-").next()?.to_string();
    let files = std::fs::read_dir(logo.parent()?).ok()?.flatten().map(|e| e.path());
    let rate = |path: &PathBuf| {
        let name = path.file_name()?.to_str()?.to_lowercase();
        let rest = name.strip_prefix(&stem)?.strip_suffix(".png")?;
        rate(rest)
    };
    files.filter_map(|p| Some((rate(&p)?, p))).max_by_key(|(rate, _)| *rate).map(|(_, p)| p)
}

/// Higher is better: about 64 points wide, without a coloured plate, and not made
/// for high contrast.
fn rate(qualifiers: &str) -> Option<i32> {
    if !qualifiers.is_empty() && !qualifiers.starts_with(['.', '_']) {
        return None;
    }
    if qualifiers.contains("contrast-") {
        return Some(0);
    }
    let number = |name: &str| qualifiers.split(name).nth(1)?.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i32>().ok();
    let size = number("targetsize-").or(number("scale-").map(|s| s * 44 / 100)).unwrap_or(44);
    let fit = 200 - (size - 64).abs().min(150) - if size < 32 { 40 } else { 0 };
    Some(fit + if qualifiers.contains("altform-unplated") { 20 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_picture() {
        assert!(rate(".targetsize-64_altform-unplated") > rate(".targetsize-64"));
        assert!(rate(".scale-150") > rate(".scale-100") && rate(".scale-100") > rate(".targetsize-16"));
        assert!(rate(".targetsize-16") > rate(".contrast-black_targetsize-64"));
        assert_eq!(rate("wide.scale-200"), None, "that is another picture");
        assert!(rate("").is_some());
    }

    #[test]
    fn windows_answers() {
        println!("{} apps, {} came with Windows", read().len(), preinstalled().len());
    }
}
