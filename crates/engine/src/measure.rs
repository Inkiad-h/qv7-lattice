//! How much space folders take.
use rules::WinPath;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const LINK: u32 = 0x400;
/// Cloud files that are not on this PC.
const ELSEWHERE: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

/// The size of everything in these folders, without following links. Nothing if
/// it was stopped, or if none of them can be read.
pub fn folders(folders: &[WinPath], stop: &AtomicBool) -> Option<u64> {
    all(folders, stop).map(|(bytes, _)| bytes)
}

/// How many files there are in these folders.
pub fn files(folders: &[WinPath]) -> usize {
    all(folders, &AtomicBool::new(false)).map_or(0, |(_, files)| files)
}

fn all(folders: &[WinPath], stop: &AtomicBool) -> Option<(u64, usize)> {
    let outer = folders.iter().enumerate().filter(|(i, f)| !folders.iter().enumerate().any(|(j, o)| f.is_inside(o) || (*f == o && j < *i)));
    let mut todo: Vec<PathBuf> = outer.map(|(_, f)| PathBuf::from(f.as_str())).collect();
    let (mut bytes, mut files, mut is_any) = (0, 0, false);
    while let Some(folder) = todo.pop() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        is_any = true;
        // On Windows, the list of a folder already holds the sizes.
        for (entry, info) in entries.flatten().filter_map(|e| e.metadata().ok().map(|m| (e, m))) {
            match info.file_attributes() {
                a if a & LINK != 0 => {}
                _ if info.is_dir() => todo.push(entry.path()),
                a if a & ELSEWHERE != 0 => {}
                _ => (bytes, files) = (bytes + info.len(), files + 1),
            }
        }
    }
    is_any.then_some((bytes, files))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_counted_twice() {
        let root = std::env::temp_dir().join(format!("ocd-measure-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/one"), [0; 10]).unwrap();
        std::fs::write(root.join("a/b/two"), [0; 5]).unwrap();
        let path = |p: PathBuf| WinPath::parse(p.canonicalize().unwrap().to_str().unwrap().trim_start_matches(r"\\?\")).unwrap();
        let (a, b) = (path(root.join("a")), path(root.join("a/b")));
        let go = AtomicBool::new(false);
        assert_eq!(folders(&[b.clone(), a.clone(), a.clone()], &go), Some(15));
        assert_eq!(folders(std::slice::from_ref(&b), &go), Some(5));
        assert_eq!(folders(&[], &go), None);
        assert_eq!(folders(&[a], &AtomicBool::new(true)), None);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(folders(&[b], &go), None);
    }
}
