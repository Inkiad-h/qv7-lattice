/// Names that say nothing about which app they belong to. Such a folder needs
/// proof for its exact path.
const GENERAL: &[&str] = &[
    "app", "apps", "application", "applications", "assets", "backup", "bin", "browser", "cache", "client", "common",
    "config", "crashes", "crashpad", "data", "default", "desktop", "dev", "download", "downloads", "electron", "files",
    "game", "games", "install", "installer", "java", "launcher", "lib", "local", "log", "logs", "main", "manager",
    "music", "node", "photos", "player", "plugins", "profile", "profiles", "program", "programs", "python", "runtime",
    "server", "service", "settings", "setup", "shared", "software", "system", "temp", "test", "tmp", "tool", "tools",
    "uninstall", "uninstaller", "update", "updater", "updates", "user", "users", "video", "web", "windows",
];

fn letters(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// True for names such as "Update" or "App" that many apps use.
pub fn is_general(name: &str) -> bool {
    let plain = letters(name);
    plain.chars().count() < 3 || plain.chars().all(|c| c.is_ascii_digit()) || GENERAL.contains(&plain.as_str())
}

/// The name without version, bits and edition words, so that two versions of
/// one app give the same text: "Foo 4.2 (64-bit)" and "Foo 5 Beta" become "foo".
pub fn name_without_version(name: &str) -> String {
    without(name, &[TECHNICAL, EDITIONS])
}

const TECHNICAL: &[&str] = &["x64", "x86", "arm64", "64bit", "32bit", "64", "32", "bit", "version", "user", "machine", "en", "us", "git"];
const EDITIONS: &[&str] = &[
    "beta", "alpha", "nightly", "preview", "insiders", "insider", "canary", "dev", "rc", "stable", "lts", "ltsc", "portable",
    "edition", "release", "build",
];

fn without(name: &str, extra: &[&[&str]]) -> String {
    let is_version = |w: &str| {
        let w = w.strip_prefix(['v', 'V']).unwrap_or(w);
        // "Krita 5.3 (git bd6e8d0)" names the exact state of its source code.
        let is_commit = w.len() >= 7 && w.chars().all(|c| c.is_ascii_hexdigit()) && w.contains(|c: char| c.is_ascii_digit());
        is_commit || w.starts_with(|c: char| c.is_ascii_digit())
    };
    let words: Vec<String> = name
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '-' | '_' | ','))
        .filter(|w| !w.is_empty() && !is_version(w) && !extra.iter().any(|list| list.contains(&w.to_lowercase().as_str())))
        .map(letters)
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() { letters(name) } else { words.join(" ") }
}

/// True when the names differ only in version, edition, case or punctuation.
pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (name_without_version(a), name_without_version(b));
    !a.is_empty() && a.replace(' ', "") == b.replace(' ', "")
}

/// True when the names are the same apart from version numbers. Unlike
/// `same_name`, "Foo Beta" is not "Foo".
pub fn exactly_named(folder: &str, app: &str) -> bool {
    let plain = |name| without(name, &[TECHNICAL]).replace(' ', "");
    !is_general(folder) && plain(folder) == plain(app)
}

/// "Mozilla Firefox" starts with "Mozilla", and "Google LLC" with "Google".
pub fn starts_with_name(text: &str, name: &str) -> bool {
    !is_general(name)
        && text.get(..name.len()).is_some_and(|t| t.eq_ignore_ascii_case(name))
        && text[name.len()..].starts_with([' ', ',', '.'])
}

/// True for a folder named after the maker, such as `Adobe`, and not after the app.
pub fn is_makers_name(folder: &str, app: &crate::App) -> bool {
    let is_makers = same_name(folder, &app.publisher) || starts_with_name(&app.publisher, folder) || starts_with_name(&app.name, folder);
    is_makers && !same_name(folder, &app.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_editions_are_one_app() {
        assert!(same_name("Blender 4.1", "blender 4.2 (64-bit)"));
        assert!(same_name("Foo Player", "FooPlayer Beta v2.0"));
        assert!(same_name("7-Zip 26.05 (x64)", "7-Zip 24.01"));
    }

    #[test]
    fn different_apps_stay_different() {
        assert!(!same_name("Paint.NET", "Paint"));
        assert!(!same_name("Steam", "SteamTools"));
        assert!(!same_name("Update", "Foo Update"));
        assert!(!same_name("2048", "1Password"));
    }

    #[test]
    fn maker_names() {
        assert!(starts_with_name("Mozilla Firefox", "Mozilla"));
        assert!(starts_with_name("Google LLC", "Google"));
        assert!(!starts_with_name("Googleplex", "Google"));
        assert!(!starts_with_name("Desktop Foo", "Desktop"));
        let app = |name: &str, publisher: &str| crate::App { name: name.into(), publisher: publisher.into(), ..Default::default() };
        assert!(is_makers_name("Adobe", &app("Adobe Photoshop 2026", "Adobe Inc.")));
        assert!(!is_makers_name("Blender", &app("Blender 5", "Blender")));
    }

    #[test]
    fn exact_names() {
        assert!(exactly_named("HandBrake", "HandBrake 1.11.2"));
        assert!(exactly_named("craft-anything", "Craft Anything"));
        assert!(exactly_named("krita", "Krita (x64) 5.3.4.1 (git bd6e8d0)"));
        assert!(!exactly_named("Facade", "Decade"));
        assert!(!exactly_named("Foo", "Foo Beta"));
        assert!(!exactly_named("Paint.NET", "Paint"));
        assert!(!exactly_named("Update", "Update"));
    }

    #[test]
    fn knows_general_names() {
        for name in ["Update", "app", "Electron", "Temp", "X", "2.0", "bin"] {
            assert!(is_general(name), "{name}");
        }
        for name in ["vlc", "Code", "Figma", "7-Zip"] {
            assert!(!is_general(name), "{name}");
        }
    }
}
