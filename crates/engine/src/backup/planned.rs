//! What a backup says about an app, and how the app comes back. It is a file of the
//! user's own, so what comes from it is read as if a stranger had written it.
use crate::app::Origin;
use crate::list::{Again, Listed};
use rules::Hive;
use serde::{Deserialize, Serialize};
use win::{Key, Source};

/// Longer names are cut, and longer addresses are not taken.
const NAME: usize = 120;
const ADDRESS: usize = 300;

/// An app that somebody takes along.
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

    /// The package, when its name does not sound like the app. Whoever made the file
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

pub(super) fn same_name(name: &str) -> String {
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
pub fn tidy(text: &str) -> String {
    let is_hidden = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    text.chars().filter(|c| !is_hidden(*c)).take(NAME).collect::<String>().trim().to_string()
}

impl Planned {
    pub(super) fn of(app: &Listed, name: Option<&String>) -> Planned {
        let page = || {
            let Source::Desktop { key, .. } = &app.installed.source else { return None };
            let entry = Key::open(key).ok()?;
            ["URLInfoAbout", "HelpLink"].iter().filter_map(|n| entry.text("", n)).map(|p| p.trim().to_string()).find(|p| is_page(p))
        };
        // Many apps from a website are in winget too.
        let again = app.again.clone().or_else(|| name.cloned().map(Again::Winget));
        let website = if again.is_none() { page() } else { None };
        Planned { name: app.app.name.clone(), maker: app.app.maker.clone(), origin: app.app.origin, again, website }
    }

    /// What is left of it when nothing in it is believed.
    pub(super) fn checked(self) -> Option<Planned> {
        let again = self.again.filter(|a| match a {
            Again::Winget(name) | Again::Store(name) => is_plain(name),
            Again::Steam(_) => true,
        });
        let one = Planned { name: tidy(&self.name), maker: tidy(&self.maker), origin: self.origin, again, website: self.website.filter(|w| is_page(w)) };
        (!one.name.is_empty()).then_some(one)
    }
}

/// Where such a file is best kept.
pub fn usual_folder() -> std::path::PathBuf {
    let folder = |name: &str| Key::open_at(Hive::User, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders").ok().and_then(|k| k.text("", name));
    folder("Personal").map(Into::into).filter(|p: &std::path::PathBuf| p.is_dir()).unwrap_or_else(|| std::env::var_os("USERPROFILE").unwrap_or_default().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(name: &str, again: Option<Again>, website: Option<&str>) -> Planned {
        Planned { name: name.into(), maker: "Maker".into(), origin: Origin::Unknown, again, website: website.map(Into::into) }
    }

    #[test]
    fn a_stranger_is_not_believed() {
        let winget = |p: &str| Some(Again::Winget(p.into()));
        let bad = vec![
            planned("A", winget("--override x"), Some("file:///C:/Windows/System32/calc.exe")),
            planned("B", winget("X.Y & calc"), Some("ms-settings:privacy")),
            planned("C", Some(Again::Store("a/../b".into())), Some("https://good.example@bad.example/")),
            planned("\u{202E}\n", None, None),
            planned("D\u{202E}\r\nE", None, Some("https://paper.example/lamp?x=1&y=2")),
        ];
        let out: Vec<Planned> = bad.into_iter().filter_map(Planned::checked).collect();
        assert!(!out.iter().any(Planned::is_easy));
        assert_eq!(out.iter().map(|a| (a.name.as_str(), a.website.as_deref())).collect::<Vec<_>>(), [("A", None), ("B", None), ("C", None), ("DE", Some("https://paper.example/lamp?x=1&y=2"))]);
        assert_eq!(planned("Mozilla Firefox (x64 de)", winget("Mozilla.Firefox.de"), None).odd_package(), None);
        assert_eq!(planned("Mozilla Firefox", winget("Nasty.Thing"), None).odd_package(), Some("Nasty.Thing"));
        for (name, package) in [("7-Zip 26.06 (x64)", "7zip.7zip"), ("Node.js", "OpenJS.NodeJS.22"), ("R for Windows 4.6.2", "RProject.R"), ("Notepad++ (64-bit x64)", "Notepad++.Notepad++")] {
            assert_eq!(planned(name, winget(package), None).odd_package(), None, "{name}");
        }
        assert_eq!(planned("R", winget("Nasty.Rat"), None).odd_package(), Some("Nasty.Rat"));
        assert!(!is_page("https://") && !is_page("http:///x") && is_page("HTTP://www.example.com/"));
    }
}
