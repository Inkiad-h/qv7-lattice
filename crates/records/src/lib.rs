//! Reads what installers and apps say about their own files.
//!
//! Every file here is untrusted: it may be damaged, or written to trick us.
//! The readers have size limits, never run anything, and give up with `None`
//! instead of guessing. What they return is only a statement. The `rules`
//! crate decides what it is worth.
#![forbid(unsafe_code)]

mod bytes;
pub mod inno;
pub mod nsis;
pub mod shortcut;
pub mod stated;

/// Feeds damaged files to every reader. Nothing may crash, hang or use endless memory.
#[cfg(test)]
mod damaged {
    use super::*;
    use std::io::Cursor;

    /// A small, repeatable source of random numbers.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % below as u64) as usize
        }
    }

    fn damage(good: &[u8], dice: &mut Dice) -> Vec<u8> {
        let mut bad = good.to_vec();
        for _ in 0..1 + dice.roll(8) {
            let at = dice.roll(bad.len());
            bad[at] = [0, 1, 0x7F, 0x80, 0xFF, dice.roll(256) as u8][dice.roll(6)];
        }
        if dice.roll(3) == 0 {
            bad.truncate(dice.roll(bad.len()));
        }
        bad
    }

    fn try_all(file: &[u8]) {
        inno::read(file);
        nsis::read(file);
        shortcut::target(file);
        stated::from_asar(Cursor::new(file), "package.json");
        stated::electron(file);
        stated::code_editor(file);
        stated::unity(&String::from_utf8_lossy(file));
    }

    #[test]
    fn never_crashes() {
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        let mut samples = nsis::tests::samples();
        samples.extend([inno::tests::sample(), stated::tests::asar(), shortcut::tests::sample(true)]);
        for sample in &samples {
            for _ in 0..400 {
                try_all(&damage(sample, &mut dice));
            }
        }
    }
}
