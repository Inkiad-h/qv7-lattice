//! The list of apps that somebody takes to a new PC. It is a file of the user's own,
//! so what comes back from it is read as if a stranger had written it.
use crate::app::Origin;
use crate::list::{Again, Listed};
use crate::updates;
use crate::when::{self, Day};
use rules::Hive;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use win::{Key, Source};

const FORMAT: &str = "OCD list of apps";
const VERSION: u32 = 1;
/// A list of a thousand apps has a quarter of this.
const LONGEST: u64 = 1 << 20;
const MOST: usize = 5000;
/// Longer names are cut, and longer addresses are not taken.
const NAME: usize = 120;
const ADDRESS: usize = 300;

/// What somebody reads when it does not work.
pub const NOT_A_LIST: &str = "This file is not a list of apps, or it is damaged.";

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    /// Seconds since 1970.
    made: u64,
    apps: Vec<Planned>,
}

/// An app of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Planned {
    pub name: String,
    pub maker: String,
    pub origin: Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
    /// The page of its maker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
}

impl Planned {
    /// True when OCD can do it without the user.
    pub fn is_easy(&self) -> bool {
        matches!(self.again, Some(Again::Winget(_) | Again::Store(_)))
    }

    /// The package, when its name does not sound like the app. Whoever made the list
    /// could have written one name and meant another.
    pub fn odd_package(&self) -> Option<&str> {
        let Some(Again::Winget(package)) = &self.again else { return None };
        // The Store gives its apps numbers.
        let bare = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let small = bare(package);
        // `7-Zip` is `7zip.7zip`, and R is `RProject.R`.
        let sounds_alike = words(&self.name).map(|w| bare(&w)).any(|w| match w.chars().count() {
            0 => false,
            1 => package.split('.').any(|part| bare(part) == w),
            _ => small.contains(&w),
        });
        (package.contains('.') && !sounds_alike).then_some(package.as_str())
    }
}

/// A list that was read, compared with what is on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    pub name: String,
    /// How many there are in it, and how many of them are here already.
    pub all: usize,
    pub here: usize,
    pub easy: Vec<Planned>,
    pub yourself: Vec<Planned>,
}

/// The words of a name without versions and what is in brackets.
fn words(name: &str) -> impl Iterator<Item = String> {
    let mut depth = 0;
    let plain: String = name
        .chars()
        .filter(|c| {
            depth += i32::from(matches!(c, '(' | '['));
            let is_out = depth == 0;
            depth -= i32::from(matches!(c, ')' | ']') && depth > 0);
            is_out
        })
        .collect();
    let is_version = |w: &str| w.contains('.') && w.trim_start_matches(['v', 'V']).chars().all(|c| c.is_ascii_digit() || c == '.');
    let all: Vec<String> = plain.split_whitespace().filter(|w| !is_version(w)).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|w| !w.is_empty()).collect();
    all.into_iter()
}

fn same_name(name: &str) -> String {
    words(name).collect::<Vec<_>>().join(" ")
}

/// Addresses are opened with a double click's power, so only pages may pass.
fn is_page(address: &str) -> bool {
    let small = address.to_lowercase();
    let rest = small.strip_prefix("https://").or_else(|| small.strip_prefix("http://"));
    address.len() <= ADDRESS && rest.is_some_and(|r| r.starts_with(|c: char| c.is_ascii_alphanumeric())) && !address.chars().any(|c| c.is_whitespace() || c.is_control() || "\"<>\\^`{|}@".contains(c))
}

fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && !name.starts_with('-') && name.chars().all(|c| c.is_alphanumeric() || "._-+".contains(c))
}

/// One line, not too long, and nothing that writes backwards.
fn tidy(text: &str) -> String {
    let is_hidden = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    text.chars().filter(|c| !is_hidden(*c)).take(NAME).collect::<String>().trim().to_string()
}

impl Planned {
    fn of(app: &Listed, names: &HashMap<String, String>) -> Planned {
        let page = || {
            let Source::Desktop { key, .. } = &app.installed.source else { return None };
            let entry = Key::open(key).ok()?;
            ["URLInfoAbout", "HelpLink"].iter().filter_map(|n| entry.text("", n)).map(|p| p.trim().to_string()).find(|p| is_page(p))
        };
        // Many apps from a website are in winget too.
        let again = app.again.clone().or_else(|| names.get(&app.app.id).cloned().map(Again::Winget));
        let website = if again.is_none() { page() } else { None };
        Planned { name: app.app.name.clone(), maker: app.app.maker.clone(), origin: app.app.origin, again, website }
    }

    /// What is left of it when nothing in it is believed.
    fn checked(self) -> Option<Planned> {
        let again = self.again.filter(|a| match a {
            Again::Winget(name) | Again::Store(name) => is_plain(name),
            Again::Steam(_) => true,
        });
        let one = Planned { name: tidy(&self.name), maker: tidy(&self.maker), origin: self.origin, again, website: self.website.filter(|w| is_page(w)) };
        (!one.name.is_empty()).then_some(one)
    }
}

/// Such as "My apps, 27 December".
pub fn usual_name() -> String {
    format!("My apps, {}.json", Day::today().in_year())
}

/// Where such a file is best kept.
pub fn usual_folder() -> std::path::PathBuf {
    let folder = |name: &str| Key::open_at(Hive::User, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders").ok().and_then(|k| k.text("", name));
    folder("Personal").map(Into::into).filter(|p: &std::path::PathBuf| p.is_dir()).unwrap_or_else(|| std::env::var_os("USERPROFILE").unwrap_or_default().into())
}

/// Writes the apps that somebody has chosen, not those that came with the PC. Tells how
/// many there are.
pub fn save(file: &Path, all: &[Listed]) -> Result<usize, String> {
    let names = updates::winget_names(all);
    let mut apps: Vec<Planned> = all.iter().filter(|l| l.app.origin != Origin::Preinstalled).map(|l| Planned::of(l, &names)).collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    let count = apps.len();
    let list = File { format: FORMAT.into(), version: VERSION, made: when::now(), apps };
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    std::fs::write(file, text).map_err(|e| remove::Problem::from(e).sentence())?;
    Ok(count)
}

/// Reads such a file. The error is a sentence.
pub fn read(file: &Path, all: &[Listed]) -> Result<Carried, String> {
    let mut text = Vec::new();
    let opened = std::fs::File::open(file).map_err(|e| remove::Problem::from(e).sentence())?;
    opened.take(LONGEST + 1).read_to_end(&mut text).map_err(|e| remove::Problem::from(e).sentence())?;
    if text.len() as u64 > LONGEST {
        return Err(NOT_A_LIST.into());
    }
    let list: File = serde_json::from_slice(text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&text)).map_err(|_| NOT_A_LIST)?;
    if list.format != FORMAT || list.apps.len() > MOST {
        return Err(NOT_A_LIST.into());
    }
    if list.version > VERSION {
        return Err("This list was made by a newer OCD.".into());
    }
    let name = tidy(&file.file_stem().unwrap_or_default().to_string_lossy());
    Ok(compare(name, list.apps, all))
}

fn compare(name: String, apps: Vec<Planned>, all: &[Listed]) -> Carried {
    let names: HashSet<String> = all.iter().map(|l| same_name(&l.app.name)).collect();
    let is_here = |a: &Planned| (a.again.is_some() && all.iter().any(|l| l.again == a.again)) || names.contains(&same_name(&a.name));
    let mut out = Carried { name, ..Default::default() };
    for app in apps.into_iter().filter_map(Planned::checked) {
        if [&out.easy, &out.yourself].iter().any(|l| l.contains(&app)) {
            continue;
        }
        out.all += 1;
        match () {
            _ if is_here(&app) => out.here += 1,
            _ if app.is_easy() => out.easy.push(app),
            _ => out.yourself.push(app),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use win::Installed;

    fn planned(name: &str, again: Option<Again>, website: Option<&str>) -> Planned {
        Planned { name: name.into(), maker: "Maker".into(), origin: Origin::Unknown, again, website: website.map(Into::into) }
    }

    fn listed(name: &str, origin: Origin, again: Option<Again>) -> Listed {
        let installed = Installed { app: rules::App { id: name.into(), ..Default::default() }, source: Source::Store { family: "x".into() }, hidden: false, changed: 0, helper: false };
        Listed { app: App { id: name.into(), name: name.into(), origin, ..Default::default() }, installed, again, logo: None }
    }

    #[test]
    fn a_list_goes_to_another_pc() {
        let winget = |p: &str| Some(Again::Winget(p.into()));
        let old = [
            listed("Lamp 3.1 (x64)", Origin::Winget, winget("Paper.Lamp")),
            listed("Drawer", Origin::Winget, winget("Wood.Drawer")),
            listed("Racer", Origin::Steam, Some(Again::Steam(7))),
            listed("Came with it", Origin::Preinstalled, None),
        ];
        let file = std::env::temp_dir().join(format!("My apps {}.json", std::process::id()));
        assert_eq!(save(&file, &old), Ok(3));
        let there = read(&file, &[listed("Lamp 2.9 (x86)", Origin::Website, None)]).unwrap();
        assert_eq!((there.all, there.here), (3, 1));
        assert_eq!(there.easy.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Drawer"]);
        assert_eq!(there.yourself.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Racer"]);
        assert!(there.name.starts_with("My apps"));
        for bad in ["", "{}", "[1]", r#"{"format":"x","version":1,"made":1,"apps":[]}"#] {
            std::fs::write(&file, bad).unwrap();
            assert_eq!(read(&file, &[]), Err(NOT_A_LIST.into()), "{bad}");
        }
        std::fs::write(&file, vec![b' '; LONGEST as usize + 10]).unwrap();
        assert_eq!(read(&file, &[]), Err(NOT_A_LIST.into()));
        std::fs::remove_file(&file).unwrap();
        assert!(read(&file, &[]).is_err());
    }

    #[test]
    fn a_list_from_a_stranger_is_not_believed() {
        let winget = |p: &str| Some(Again::Winget(p.into()));
        let bad = vec![
            planned("A", winget("--override x"), Some("file:///C:/Windows/System32/calc.exe")),
            planned("B", winget("X.Y & calc"), Some("ms-settings:privacy")),
            planned("C", Some(Again::Store("a/../b".into())), Some("https://good.example@bad.example/")),
            planned("\u{202E}\n", None, None),
            planned("D\u{202E}\r\nE", None, Some("https://paper.example/lamp?x=1&y=2")),
        ];
        let out = compare("x".into(), bad, &[]);
        assert!(out.easy.is_empty());
        assert_eq!(out.yourself.iter().map(|a| (a.name.as_str(), a.website.as_deref())).collect::<Vec<_>>(), [("A", None), ("B", None), ("C", None), ("DE", Some("https://paper.example/lamp?x=1&y=2"))]);
        assert_eq!(planned("Mozilla Firefox (x64 de)", winget("Mozilla.Firefox.de"), None).odd_package(), None);
        assert_eq!(planned("Mozilla Firefox", winget("Nasty.Thing"), None).odd_package(), Some("Nasty.Thing"));
        for (name, package) in [("7-Zip 26.06 (x64)", "7zip.7zip"), ("Node.js", "OpenJS.NodeJS.22"), ("R for Windows 4.6.2", "RProject.R"), ("Notepad++ (64-bit x64)", "Notepad++.Notepad++")] {
            assert_eq!(planned(name, winget(package), None).odd_package(), None, "{name}");
        }
        assert_eq!(planned("R", winget("Nasty.Rat"), None).odd_package(), Some("Nasty.Rat"));
        assert!(!is_page("https://") && !is_page("http:///x") && is_page("HTTP://www.example.com/"));
    }

    #[test]
    fn names_of_files() {
        let name = usual_name();
        assert!(name.starts_with("My apps, ") && name.ends_with(".json") && !name.contains("20"), "{name}");
    }
}
