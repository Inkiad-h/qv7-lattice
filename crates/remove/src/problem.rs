use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::*;

/// Why something stayed, or could not be brought back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Problem {
    Gone,
    InUse,
    NotAllowed,
    /// The way to it goes through a link, so it is not where it seems to be.
    LeadsElsewhere,
    /// Since the user agreed, something has changed that speaks against it.
    NotAgreed,
    /// Something newer is in its place.
    Taken,
    /// It is everybody's, and this program does not run as administrator.
    NeedsAdmin,
    /// Windows lets it go, or takes it back, only after a restart.
    NeedsRestart,
    /// It would need a password that only its owner knows.
    NeedsPassword,
    /// Only installing its app again brings it back.
    GoneForGood,
    /// The journal could not be written, so nothing was touched.
    NoJournal,
    /// Any other answer of Windows, by its number.
    Windows(u32),
}

impl Problem {
    pub fn from_code(code: u32) -> Problem {
        match code {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_SERVICE_DOES_NOT_EXIST => Problem::Gone,
            ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_USER_MAPPED_FILE => Problem::InUse,
            ERROR_ACCESS_DENIED => Problem::NotAllowed,
            ERROR_SERVICE_MARKED_FOR_DELETE => Problem::NeedsRestart,
            ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS | ERROR_SERVICE_EXISTS => Problem::Taken,
            other => Problem::Windows(other),
        }
    }

    pub fn last() -> Problem {
        // SAFETY: reads a number that belongs to this thread.
        Problem::from_code(unsafe { GetLastError() })
    }

    pub fn sentence(&self) -> String {
        match self {
            Problem::Gone => "It is not there any more.".into(),
            Problem::InUse => "A running program uses it.".into(),
            Problem::NotAllowed => "Windows does not allow it.".into(),
            Problem::LeadsElsewhere => "It is behind a link to another place.".into(),
            Problem::NotAgreed => "Something has changed since you agreed, so it stayed.".into(),
            Problem::Taken => "Something newer is in its place.".into(),
            Problem::NeedsAdmin => "Only an administrator may change it.".into(),
            Problem::NeedsRestart => "Windows must restart first.".into(),
            Problem::NeedsPassword => "It needs a password that we do not have.".into(),
            Problem::GoneForGood => "Only installing its app again brings it back.".into(),
            Problem::NoJournal => "It could not be written down first, so it stayed.".into(),
            Problem::Windows(code) => format!("Windows says no, with number {code}."),
        }
    }
}

impl From<std::io::Error> for Problem {
    fn from(e: std::io::Error) -> Problem {
        e.raw_os_error().map_or(Problem::NoJournal, |code| Problem::from_code(code as u32))
    }
}

/// 0 means that it worked.
pub fn check(code: u32) -> Result<(), Problem> {
    if code == 0 { Ok(()) } else { Err(Problem::from_code(code)) }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Raw data as text, so that a journal stays readable.
pub mod hex {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(data: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&data.iter().map(|b| format!("{b:02x}")).collect::<String>())
    }

    pub fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(from)?;
        let pair = |at: usize| text.get(at..at + 2).and_then(|t| u8::from_str_radix(t, 16).ok());
        (0..text.len()).step_by(2).map(pair).collect::<Option<_>>().ok_or_else(|| D::Error::custom("damaged data"))
    }
}
