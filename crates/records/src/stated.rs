//! What an app's own files say about where it keeps its data.
use crate::bytes::Bytes;
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Place {
    Roaming,
    Local,
    LocalLow,
    /// The user's own folder.
    Home,
}

/// A folder below one of the user's data places, such as `Publisher\App`.
pub type Stated = (Place, String);

const MAX_TEXT: usize = 16 << 20;

/// Accepts only a simple folder name. A stated name is untrusted, and one like
/// `..\..\Windows` must never become a path.
fn simple_name(name: &str) -> Option<&str> {
    let name = name.trim();
    let odd = |c: char| c < ' ' || r#"<>:"|?*\/"#.contains(c);
    (!name.is_empty() && name.len() <= 200 && !name.contains(odd) && !name.ends_with('.')).then_some(name)
}

fn text_at<'a>(json: &'a Value, key: &str) -> Option<&'a str> {
    json.get(key)?.as_str().and_then(simple_name)
}

/// `package.json` of an Electron app. Electron names the data folder after
/// `productName`, or `name` when there is none.
pub fn electron(package: &[u8]) -> Vec<Stated> {
    let Ok(json) = serde_json::from_slice::<Value>(package) else { return vec![] };
    if let Some(name) = text_at(&json, "productName") {
        return vec![(Place::Roaming, name.into())];
    }
    // A scoped name such as `@company/app` becomes two folders.
    let Some(name) = json.get("name").and_then(Value::as_str) else { return vec![] };
    let parts: Option<Vec<&str>> = name.split('/').map(simple_name).collect();
    parts.filter(|p| p.len() <= 2).map(|p| (Place::Roaming, p.join("\\"))).into_iter().collect()
}

/// Reads one file from the top folder of an `app.asar` archive.
pub fn from_asar(mut archive: impl Read + Seek, name: &str) -> Option<Vec<u8>> {
    let mut head = [0; 16];
    archive.read_exact(&mut head).ok()?;
    let b = Bytes(&head);
    let (header_size, json_size) = (b.u32(4)? as u64, b.u32(12)? as usize);
    if b.u32(0)? != 4 || json_size > 4 * MAX_TEXT || json_size as u64 > header_size {
        return None;
    }
    let mut json = Vec::new();
    archive.by_ref().take(json_size as u64).read_to_end(&mut json).ok()?;
    let json: Value = serde_json::from_slice(&json).ok()?;
    let file = json.get("files")?.get(name)?;
    let size = file.get("size")?.as_u64().filter(|s| *s <= MAX_TEXT as u64)?;
    let offset: u64 = file.get("offset")?.as_str()?.parse().ok()?;
    archive.seek(SeekFrom::Start((8 + header_size).checked_add(offset)?)).ok()?;
    let mut out = Vec::new();
    archive.take(size).read_to_end(&mut out).ok()?;
    (out.len() as u64 == size).then_some(out)
}

/// `app-update.yml` of an Electron app: where its updater keeps downloads.
pub fn electron_updater(yaml: &str) -> Vec<Stated> {
    let line = yaml.lines().find_map(|l| l.strip_prefix("updaterCacheDirName:"));
    let name = line.map(|l| l.trim().trim_matches(['"', '\'']));
    name.and_then(simple_name).map(|n| (Place::Local, n.to_string())).into_iter().collect()
}

/// `product.json` of Visual Studio Code and the editors made from it.
pub fn code_editor(product: &[u8]) -> Vec<Stated> {
    let Ok(json) = serde_json::from_slice::<Value>(product) else { return vec![] };
    let home = text_at(&json, "dataFolderName").map(|n| (Place::Home, n.to_string()));
    // Without this field it is some other program's file of the same name.
    let Some(home) = home else { return vec![] };
    let roaming = text_at(&json, "nameShort").map(|n| (Place::Roaming, n.to_string()));
    // Newer versions keep what all their profiles share beside it.
    let shared = Some((Place::Home, format!("{}-shared", home.1)));
    [Some(home), shared, roaming].into_iter().flatten().collect()
}

/// `product-info.json` of a JetBrains program.
pub fn jetbrains(info: &[u8]) -> Vec<Stated> {
    let Ok(json) = serde_json::from_slice::<Value>(info) else { return vec![] };
    let Some(name) = text_at(&json, "dataDirectoryName") else { return vec![] };
    let vendor = text_at(&json, "productVendor").unwrap_or("JetBrains");
    [Place::Roaming, Place::Local].map(|place| (place, format!(r"{vendor}\{name}"))).into()
}

/// `app.info` of a Unity game: company on the first line, product on the second.
pub fn unity(info: &str) -> Vec<Stated> {
    let mut lines = info.trim_start_matches('\u{feff}').lines();
    match (lines.next().and_then(simple_name), lines.next().and_then(simple_name)) {
        (Some(company), Some(product)) => vec![(Place::LocalLow, format!(r"{company}\{product}"))],
        _ => vec![],
    }
}

/// The manifest with which a program offers itself to browser extensions.
pub fn browser_host(manifest: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(manifest).ok()?.get("path")?.as_str().map(str::to_string)
}

/// All full paths that a settings file of any kind names. Variables such as
/// `%APPDATA%` stay as they are.
pub fn paths_in(settings: &[u8]) -> Vec<String> {
    // Without its zeros, UTF-16 reads like plain text.
    let plain: Vec<u8> = settings.iter().copied().filter(|b| *b != 0).collect();
    let text = String::from_utf8_lossy(&plain);
    let is_end = |c: char| c < ' ' || r#""'<>|*?;,="#.contains(c);
    let mut out: Vec<String> = text.split(is_end).filter_map(path_in).take(500).collect();
    out.sort();
    out.dedup();
    out
}

fn path_in(text: &str) -> Option<String> {
    let is_slash = |rest: &str| rest.starts_with(['\\', '/']);
    let drive = text.match_indices(':').find_map(|(at, _)| {
        let before = &text[..at];
        let letter = before.chars().next_back().filter(char::is_ascii_alphabetic)?;
        let start = at - letter.len_utf8();
        // Not the last letter of a word, as in `https://`.
        let is_alone = !before[..start].ends_with(char::is_alphanumeric);
        (is_alone && is_slash(&text[at + 1..])).then_some(start)
    });
    let variable = || {
        let start = text.find('%')?;
        let (name, rest) = text[start + 1..].split_once('%')?;
        (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || "_()".contains(c)) && is_slash(rest)).then_some(start)
    };
    let path = text[drive.or_else(variable)?..].trim();
    // In JSON, every backslash is written twice.
    (path.len() <= 400).then(|| path.replace(r"\\", r"\"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    pub fn asar() -> Vec<u8> {
        let content = br#"{"name":"foo-app","productName":"Foo"}"#;
        let json = format!(r#"{{"files":{{"a.js":{{"size":3,"offset":"0"}},"package.json":{{"size":{},"offset":"3"}}}}}}"#, content.len());
        let padded = json.len().next_multiple_of(4) as u32;
        let mut out = Vec::new();
        for n in [4, padded + 8, padded + 4, json.len() as u32] {
            out.extend(n.to_le_bytes());
        }
        out.extend(json.as_bytes());
        out.resize(16 + padded as usize, 0);
        out.extend(b"abc");
        out.extend(content);
        out
    }

    #[test]
    fn electron_apps_name_their_folder() {
        let package = from_asar(Cursor::new(asar()), "package.json").unwrap();
        assert_eq!(electron(&package), [(Place::Roaming, "Foo".into())]);
        assert_eq!(electron(br#"{"name":"foo"}"#), [(Place::Roaming, "foo".into())]);
        assert_eq!(electron(br#"{"name":"@acme/desktop"}"#), [(Place::Roaming, r"@acme\desktop".into())]);
        assert_eq!(electron_updater("owner: acme\nupdaterCacheDirName: foo-updater\r\n"), [(Place::Local, "foo-updater".into())]);
    }

    #[test]
    fn other_kinds_of_app() {
        let code = code_editor(br#"{"nameShort":"Edit","dataFolderName":".edit"}"#);
        assert_eq!(code, [(Place::Home, ".edit".into()), (Place::Home, ".edit-shared".into()), (Place::Roaming, "Edit".into())]);
        assert_eq!(code_editor(br#"{"nameShort":"Edit"}"#), []);
        assert_eq!(jetbrains(br#"{"dataDirectoryName":"Idea2026.1","productVendor":"JetBrains"}"#).len(), 2);
        assert_eq!(unity("Acme\nSpace Game\n"), [(Place::LocalLow, r"Acme\Space Game".into())]);
        assert_eq!(unity("Acme"), []);
    }

    #[test]
    fn paths_in_settings_of_any_kind() {
        let find = |text: &str| paths_in(text.as_bytes());
        assert_eq!(find(r#"{"dir":"C:\\Users\\Ana\\AppData\\Local\\Foo Data","n":1}"#), [r"C:\Users\Ana\AppData\Local\Foo Data"]);
        assert_eq!(find("[a]\r\nData=%APPDATA%\\Foo\r\nx=y"), [r"%APPDATA%\Foo"]);
        assert_eq!(find("cache: D:/foo/cache\nurl: file:///C:/bar"), ["C:/bar", "D:/foo/cache"]);
        let wide: Vec<u8> = "Path=C:\\Foo".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(paths_in(&wide), [r"C:\Foo"]);
        for text in ["https://foo.example/a", "50% of 100%", "C:relative", "", "a:b", "%%\\x"] {
            assert_eq!(find(text), Vec::<String>::new(), "{text}");
        }
        assert_eq!(browser_host(br#"{"name":"a.b","path":"host.exe"}"#).unwrap(), "host.exe");
        assert_eq!(browser_host(b"{"), None);
    }

    #[test]
    fn a_stated_name_cannot_point_elsewhere() {
        for bad in ["..", "../..", r"..\\Windows", "C:", r"a\\b", "", " ", "a/b/c", "x.", "a\\u0000b"] {
            assert_eq!(electron(format!(r#"{{"name":"{bad}"}}"#).as_bytes()), [], "{bad}");
            assert_eq!(electron(format!(r#"{{"productName":"{bad}"}}"#).as_bytes()), [], "{bad}");
            assert_eq!(electron_updater(&format!("updaterCacheDirName: {bad}")), [], "{bad}");
        }
    }
}
