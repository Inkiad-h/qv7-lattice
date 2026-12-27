//! Small pieces of text that many places need.

/// Such as `371.4 MB`. Windows counts in steps of 1024 too.
pub fn size(bytes: u64) -> String {
    const MB: f64 = 1_048_576.0;
    let b = bytes as f64;
    match bytes {
        0..=1024 => "1 KB".into(),
        ..=99_999 => format!("{} KB", bytes.div_ceil(1024)),
        // From here on it would be written as 1024.0.
        _ if b < 1023.95 * MB => format!("{:.1} MB", (b / MB).max(0.1)),
        _ if b < 1023.95 * 1024.0 * MB => format!("{:.1} GB", b / MB / 1024.0),
        _ => format!("{:.1} TB", b / MB / 1024.0 / 1024.0),
    }
}

/// What an app keeps, which can be nothing at all.
pub fn data(bytes: u64) -> String {
    if bytes == 0 { "None".into() } else { size(bytes) }
}

/// `1 leftover`, `31 leftovers`.
pub fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// The number, and the size when there is one worth telling.
pub fn count_and_size(n: usize, one: &str, bytes: u64) -> String {
    if bytes == 0 { count(n, one) } else { format!("{}, {}", count(n, one), size(bytes)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let shown = [0, 1500, 99_999, 100_000, 12_373_196, 1_073_741_823, 1_181_116_006, 19_971_597_926].map(size);
        assert_eq!(shown, ["1 KB", "2 KB", "98 KB", "0.1 MB", "11.8 MB", "1.0 GB", "1.1 GB", "18.6 GB"]);
        assert_eq!(count_and_size(1, "leftover", 0), "1 leftover");
        assert_eq!(count_and_size(31, "leftover", 237_817_037), "31 leftovers, 226.8 MB");
    }
}
