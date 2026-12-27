//! Days and times, and how we write them.
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME, LOCALE_SSHORTDATE};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// A day on this PC's calendar, counted from 1 January 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Day(pub i32);

/// What the clock says, or what pictures of the window pretend it says.
static PRETENDED: OnceLock<u64> = OnceLock::new();

/// For pictures that must look the same on every day and every PC.
pub fn pretend(now: u64) {
    _ = PRETENDED.set(now);
}

/// Seconds since 1970.
pub fn now() -> u64 {
    PRETENDED.get().copied().unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
}

/// The date and time of this PC's zone at that moment.
fn local(seconds: u64) -> SYSTEMTIME {
    let ticks = (seconds + 11_644_473_600) * 10_000_000;
    let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all of these are plain numbers that live long enough.
    unsafe {
        FileTimeToSystemTime(&time, &mut utc);
        if PRETENDED.get().is_some() || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return utc;
        }
    }
    local
}

fn setting(kind: u32) -> String {
    let mut text = [0u16; 80];
    // SAFETY: the length matches the buffer. No name means the user's own settings.
    let len = unsafe { GetLocaleInfoEx(std::ptr::null(), kind, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..(len.max(1) - 1) as usize])
}

fn month_first() -> bool {
    static FIRST: OnceLock<bool> = OnceLock::new();
    PRETENDED.get().is_none() && *FIRST.get_or_init(|| setting(LOCALE_SSHORTDATE).starts_with('M'))
}

fn has_24_hours() -> bool {
    static LONG: OnceLock<bool> = OnceLock::new();
    PRETENDED.get().is_some() || *LONG.get_or_init(|| setting(LOCALE_ITIME) != "0")
}

/// Such as "09:12".
pub fn clock(seconds: u64) -> String {
    let time = local(seconds);
    let (hour, minute) = (time.wHour, time.wMinute);
    if has_24_hours() {
        return format!("{hour:02}:{minute:02}");
    }
    format!("{}:{minute:02} {}", if hour % 12 == 0 { 12 } else { hour % 12 }, if hour < 12 { "AM" } else { "PM" })
}

impl Day {
    /// Counts the days from 1970 in the calendar we all use.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Day> {
        if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        // Years start in March here, so that the odd day comes last.
        let (y, m) = if month > 2 { (year, month as i32 - 3) } else { (year - 1, month as i32 + 9) };
        let day = Day(y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day as i32 - 1 - 719_468);
        (day.parts().0 == year && day.parts().1 == month).then_some(day)
    }

    /// Year, month and day.
    pub fn parts(self) -> (i32, u32, u32) {
        let days = self.0 + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let m = (5 * of_year + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 };
        (year + era * 400 + i32::from(month <= 2), month as u32, (of_year - (153 * m + 2) / 5 + 1) as u32)
    }

    pub fn of(seconds: u64) -> Day {
        let t = local(seconds);
        Day::new(i32::from(t.wYear), t.wMonth.into(), t.wDay.into()).unwrap_or(Day((seconds / 86_400) as i32))
    }

    pub fn today() -> Day {
        Day::of(now())
    }

    /// How installers write it: `20261112`.
    pub fn from_installer(text: &str) -> Option<Day> {
        let text = text.trim();
        if text.len() != 8 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Day::new(text[..4].parse().ok()?, text[4..6].parse().ok()?, text[6..].parse().ok()?).filter(|d| *d <= Day::today())
    }

    fn write(self, month: &str, has_year: bool) -> String {
        let (year, _, day) = self.parts();
        match (month_first(), has_year) {
            (true, true) => format!("{month} {day}, {year}"),
            (true, false) => format!("{month} {day}"),
            (false, true) => format!("{day} {month} {year}"),
            (false, false) => format!("{day} {month}"),
        }
    }

    fn month(self) -> &'static str {
        MONTHS[self.parts().1 as usize - 1]
    }

    /// For lists: `12 Nov 2026`.
    pub fn short(self) -> String {
        self.write(&self.month()[..3], true)
    }

    /// `12 November 2026`.
    pub fn long(self) -> String {
        self.write(self.month(), true)
    }

    /// `12 November`.
    pub fn in_year(self) -> String {
        self.write(self.month(), false)
    }

    /// `today`, `yesterday`, `on 22 December`, `on 22 December 2025`.
    pub fn near(self) -> String {
        let today = Day::today();
        match today.0 - self.0 {
            0 => "today".into(),
            1 => "yesterday".into(),
            _ => format!("on {}", self.write(self.month(), self.parts().0 != today.parts().0)),
        }
    }

    /// `May`, or `May 2024` when that was another year.
    pub fn in_month(self) -> String {
        let year = self.parts().0;
        if year == Day::today().parts().0 { self.month().into() } else { format!("{} {year}", self.month()) }
    }

    /// Whole months since then.
    pub fn months_ago(self) -> i32 {
        let ((y, m, d), (year, month, day)) = (self.parts(), Day::today().parts());
        (year - y) * 12 + month as i32 - m as i32 - i32::from(day < d)
    }

    /// `Today`, `Yesterday`, `5 days ago`, `3 months ago`, `2 years ago`.
    pub fn ago(self) -> String {
        let (days, months) = (Day::today().0 - self.0, self.months_ago());
        let many = |n: i32, one: &str| if n == 1 { format!("1 {one} ago") } else { format!("{n} {one}s ago") };
        match (days, months) {
            (..=0, _) => "Today".into(),
            (1, _) => "Yesterday".into(),
            (_, ..=0) => many(days, "day"),
            (_, 1..=11) => many(months, "month"),
            _ => many(months / 12, "year"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_right() {
        assert_eq!(Day::new(1970, 1, 1), Some(Day(0)));
        assert_eq!(Day::new(2000, 3, 1), Some(Day(11_017)));
        assert_eq!(Day::new(2026, 2, 29), None);
        for number in 0..60_000 {
            let (y, m, d) = Day(number).parts();
            assert_eq!(Day::new(y, m, d), Some(Day(number)));
        }
    }

    #[test]
    fn how_days_are_written() {
        // 27 December 2026, 09:30.
        pretend(1_798_363_800);
        let day = |y, m, d| Day::new(y, m, d).unwrap();
        assert_eq!(Day::today(), day(2026, 12, 27));
        assert_eq!(clock(now()), "09:30");
        assert_eq!(day(2026, 11, 12).short(), "12 Nov 2026");
        assert_eq!(day(2026, 11, 12).long(), "12 November 2026");
        assert_eq!([day(2026, 12, 27).near(), day(2026, 12, 26).near()], ["today", "yesterday"]);
        assert_eq!([day(2026, 12, 22).near(), day(2025, 12, 22).near()], ["on 22 December", "on 22 December 2025"]);
        assert_eq!([day(2026, 12, 20).ago(), day(2026, 9, 20).ago(), day(2024, 11, 1).ago()], ["7 days ago", "3 months ago", "2 years ago"]);
        assert_eq!([day(2026, 11, 28).ago(), day(2026, 11, 27).ago()], ["29 days ago", "1 month ago"]);
        assert_eq!(Day::from_installer("20261112"), Some(day(2026, 11, 12)));
        for odd in ["", "2026111", "12/11/2026", "20270101", "20261340"] {
            assert_eq!(Day::from_installer(odd), None, "{odd}");
        }
    }
}
