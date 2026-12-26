//! The 32-bit view of the registry holds links to the usual keys. Our list of them
//! must fit the PC, or one key would have two names. Only reads.
use rules::{Hive, RegPath};
use win::Key;
use windows_sys::Wdk::System::Registry::{KeyNameInformation, NtQueryKey};

/// The name Windows itself uses for an open key.
fn real_name(key: &Key) -> String {
    let (mut raw, mut size) = (vec![0u32; 1024], 0);
    // SAFETY: the length is the buffer's, and it starts at a whole number.
    let result = unsafe { NtQueryKey(key.handle(), KeyNameInformation, raw.as_mut_ptr().cast(), 4096, &mut size) };
    assert_eq!(result, 0);
    let bytes: Vec<u8> = raw.iter().flat_map(|n| n.to_le_bytes()).collect();
    let units: Vec<u16> = bytes[4..4 + raw[0] as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16(&units).unwrap()
}

/// `path` is the plain text, because `RegPath` would already say the real name.
fn compare(key: &Key, path: &str, depth: usize, wrong: &mut Vec<String>) {
    for name in key.names() {
        let (path, Ok(sub)) = (format!(r"{path}\{name}"), key.sub(&name)) else { continue };
        let (Some(ours), real) = (RegPath::new(Hive::Machine, &path), real_name(&sub)) else { continue };
        let ours = format!(r"\REGISTRY\MACHINE\{}", ours.as_str());
        if !ours.eq_ignore_ascii_case(&real) {
            wrong.push(format!("{path} is really {real}, not {ours}"));
        } else if depth > 0 && real.len() == path.len() + r"\REGISTRY\MACHINE\".len() {
            compare(&sub, &path, depth - 1, wrong);
        }
    }
}

#[test]
fn our_list_of_links_fits_this_pc() {
    let mut wrong = Vec::new();
    for (path, depth) in [(r"SOFTWARE\WOW6432Node", 4), (r"SOFTWARE\Classes\WOW6432Node", 0)] {
        let key = Key::open_at(Hive::Machine, path).unwrap_or_else(|p| panic!("{path}: {p:?}"));
        compare(&key, path, depth, &mut wrong);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
