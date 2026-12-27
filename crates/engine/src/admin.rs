//! The part that needs an administrator is done by a small program of its own,
//! `ocd-admin.exe`. The window starts it when there is something for it to do, Windows
//! asks the user once, and it ends together with the work.
//!
//! Both talk through a pipe with a name that nobody can guess. The helper believes
//! nothing it is told: it touches only what is for all users, looks at every item
//! again, and applies the same rules as the core.
use crate::backup::{self, Brought, Wish};
use crate::details::{self, Switch};
use crate::run::{Started, start_as_admin};
use remove::{Home, Options, Problem, Scope};
use rules::Item;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use win::{Folders, Known, Pc};
use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION};
use windows_sys::Win32::System::Pipes::*;

pub const HELPER: &str = "ocd-admin.exe";
/// Reading everything that is known about one app takes less than this.
const LONGEST: u64 = 64 << 20;
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    /// `is_followed` says that the leftovers of another app come next.
    Remove { number: u64, known: Box<Known>, wanted: Vec<Item>, is_installed: bool, is_followed: bool },
    Undo { number: u64 },
    Forget { numbers: Vec<u64> },
    Switch { switch: Switch, on: bool },
    /// The part of an app in a backup that is for all users.
    Bring { number: u64, file: PathBuf, wish: Wish },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    /// So many items are dealt with. The window answers whether to go on.
    Step(usize),
    Removed { is_any: bool, gone: Vec<Item>, stayed: Vec<(Item, Problem)> },
    Undone(Result<Vec<(Item, Problem)>, Problem>),
    Forgotten(Vec<u64>),
    Switched(Option<Problem>),
    /// The error is a sentence.
    Brought(Result<Brought, String>),
}

/// One side of the pipe.
struct Line {
    read: BufReader<File>,
    write: File,
}

impl Line {
    fn new(file: File) -> io::Result<Line> {
        Ok(Line { read: BufReader::new(file.try_clone()?), write: file })
    }

    fn send<T: Serialize>(&mut self, what: &T) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(what)?;
        bytes.push(b'\n');
        self.write.write_all(&bytes)
    }

    fn receive<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let mut bytes = Vec::new();
        self.read.by_ref().take(LONGEST).read_until(b'\n', &mut bytes)?;
        if bytes.last() != Some(&b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}

/// The helper as the window sees it.
#[derive(Default)]
pub struct Admin {
    line: Option<Line>,
    helper: Option<Started>,
    /// The user said no. They are not asked again on their own.
    is_refused: bool,
}

fn helper_file() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|p| p.with_file_name(HELPER)).filter(|p| p.is_file())
}

/// A name that no other program can know.
fn secret() -> io::Result<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut raw = [0u8; 16];
    // SAFETY: the length matches the buffer.
    let code = unsafe { BCryptGenRandom(std::ptr::null_mut(), raw.as_mut_ptr(), raw.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if code != 0 { Err(io::Error::other("no random numbers")) } else { Ok(raw.iter().map(|b| format!("{b:02x}")).collect()) }
}

/// Makes the window's end. Only this first one exists, and only on this PC. Without
/// further words Windows lets in the user, administrators and itself, and others
/// may only read, which fails because the helper needs both.
fn make_pipe(name: &str) -> io::Result<File> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends with zero. The handle belongs to the file from here on.
    unsafe {
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let pipe = CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, mode, 1, 1 << 16, 1 << 16, 0, std::ptr::null());
        if pipe == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(File::from_raw_handle(pipe)) }
    }
}

/// Waits until this very program is at the other end.
fn wait_for(pipe: &File, helper: &Started) -> io::Result<()> {
    let start = Instant::now();
    let handle = pipe.as_raw_handle();
    loop {
        // SAFETY: the handle is open. No second argument means that nothing is awaited.
        let is_there = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED };
        let mut id = 0;
        // SAFETY: as above.
        if is_there && unsafe { GetNamedPipeClientProcessId(handle, &mut id) } != 0 {
            if id != helper.id() {
                return Err(io::Error::other("somebody else came"));
            }
            let mode = PIPE_READMODE_BYTE | PIPE_WAIT;
            // SAFETY: as above. From now on, reading waits for something to read.
            let is_set = unsafe { SetNamedPipeHandleState(handle, &mode, std::ptr::null(), std::ptr::null()) } != 0;
            return if is_set { Ok(()) } else { Err(io::Error::last_os_error()) };
        }
        if helper.ended().is_some() || start.elapsed() > PATIENCE {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Admin {
    /// The user wants to be asked once more.
    pub fn ask_again(&mut self) {
        self.is_refused = false;
    }

    /// The user has given permission already.
    pub fn is_open(&self) -> bool {
        self.line.is_some()
    }

    fn connect(&mut self) -> Result<&mut Line, Problem> {
        if self.is_refused {
            return Err(Problem::NeedsAdmin);
        }
        if self.line.is_none() {
            let helper = helper_file().ok_or(Problem::NeedsAdmin)?;
            let name = format!(r"\\.\pipe\{}-{}", catcher::NAME, secret()?);
            let pipe = make_pipe(&name)?;
            let started = match start_as_admin(&helper, &name) {
                Ok(started) => started.ok_or(Problem::NeedsAdmin)?,
                Err(problem) => {
                    self.is_refused = problem == Problem::NeedsAdmin;
                    return Err(problem);
                }
            };
            wait_for(&pipe, &started)?;
            (self.line, self.helper) = (Some(Line::new(pipe)?), Some(started));
        }
        self.line.as_mut().ok_or(Problem::NeedsAdmin)
    }

    /// Asks for one thing. `go_on` hears about every step.
    pub fn ask(&mut self, request: &Request, go_on: &mut dyn FnMut(usize) -> bool) -> Result<Reply, Problem> {
        let line = self.connect()?;
        let mut talk = || -> io::Result<Reply> {
            line.send(request)?;
            loop {
                match line.receive()? {
                    Reply::Step(n) => line.send(&go_on(n))?,
                    reply => return Ok(reply),
                }
            }
        };
        talk().map_err(|_| {
            // It is gone or talks nonsense. The next try starts a new one.
            (self.line, self.helper) = (None, None);
            Problem::NeedsAdmin
        })
    }
}

/// From here on, Windows lets this program not follow links between folders that
/// normal programs made. Older versions of Windows cannot do this, so it is only a
/// second wall behind our own checks. Programs that we start would get it as well,
/// and the helper starts none.
fn refuse_planted_links() -> bool {
    use windows_sys::Win32::System::Threading::{ProcessRedirectionTrustPolicy, SetProcessMitigationPolicy};
    let enforce = 1u32;
    // SAFETY: the policy is one number of this size.
    unsafe { SetProcessMitigationPolicy(ProcessRedirectionTrustPolicy, (&raw const enforce).cast(), size_of::<u32>()) != 0 }
}

/// The helper's whole life: answers until the window hangs up.
pub fn serve(name: &str) -> io::Result<()> {
    // Another kind of file could make us wait forever, or lead elsewhere.
    if !name.starts_with(&format!(r"\\.\pipe\{}-", catcher::NAME)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let is_admin = remove::use_admin_rights();
    if is_admin {
        refuse_planted_links();
    }
    // Whoever is at the other end may see who we are, but may not act as us.
    let file = File::options().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(name)?;
    let mut line = Line::new(file)?;
    let folders = Folders::find();
    let Some(home) = Home::usual(&folders, catcher::NAME) else { return Err(io::ErrorKind::NotFound.into()) };
    let mut look = Look::default();
    while let Ok(request) = line.receive::<Request>() {
        let reply = if is_admin { answer(request, &mut look, &home, &folders, &mut line) } else { refuse(request) };
        line.send(&reply)?;
    }
    Ok(())
}

fn refuse(request: Request) -> Reply {
    match request {
        Request::Remove { wanted, .. } => Reply::Removed { is_any: false, gone: vec![], stayed: wanted.into_iter().map(|i| (i, Problem::NeedsAdmin)).collect() },
        Request::Undo { .. } => Reply::Undone(Err(Problem::NeedsAdmin)),
        Request::Forget { .. } => Reply::Forgotten(vec![]),
        Request::Switch { .. } => Reply::Switched(Some(Problem::NeedsAdmin)),
        Request::Bring { .. } => Reply::Brought(Err(Problem::NeedsAdmin.sentence())),
    }
}

/// This PC, as it was when somebody looked.
pub(crate) struct Seen {
    pub(crate) pc: Pc,
    at: Instant,
    /// How long that took.
    took: Duration,
    /// The app is still there, but was left out.
    is_pretended: bool,
}

/// Keeps what was seen between several apps whose leftovers go one after the other,
/// so that the PC is not read anew for each of them.
#[derive(Default)]
pub(crate) struct Look(Option<Seen>);

/// Nothing older than this decides what may go.
const FRESH: Duration = Duration::from_secs(20);

impl Seen {
    /// On a slow PC a look is old when it has just ended, so there it counts longer.
    fn is_fresh(&self) -> bool {
        self.at.elapsed() < FRESH.max(self.took * 5)
    }
}

impl Look {
    /// `is_installed` means that the app could not be uninstalled. Then the PC is given
    /// as if it were gone.
    pub(crate) fn take(&mut self, known: &Known, is_installed: bool) -> Seen {
        let kept = self.0.take().filter(|s| s.is_fresh() && s.is_pretended == is_installed && !s.pc.is_installed(&known.installed.app.id));
        kept.unwrap_or_else(|| {
            let (at, pc) = (Instant::now(), Pc::read());
            Seen { at, took: at.elapsed(), pc: if is_installed { pc.without(&known.installed.app.id) } else { pc }, is_pretended: is_installed }
        })
    }

    /// Whoever has just looked, with this app as if it were gone, need not do it twice.
    pub(crate) fn begin(&mut self, at: Instant, pc: Pc) {
        self.0 = Some(Seen { at, took: at.elapsed(), pc, is_pretended: true });
    }

    /// Only for another app that comes right after this one.
    pub(crate) fn keep(&mut self, seen: Seen, is_followed: bool) {
        self.0 = Some(seen).filter(|s| is_followed && !s.is_pretended);
    }
}

const ALL_USERS: &[Scope] = &[Scope::Machine];

fn answer(request: Request, look: &mut Look, home: &Home, folders: &Folders, line: &mut Line) -> Reply {
    match request {
        Request::Remove { number, known, wanted, is_installed, is_followed } => {
            let (wanted, others): (Vec<Item>, Vec<Item>) = wanted.into_iter().partition(|i| home.scope_of(i, folders) == Scope::Machine);
            let options = Options { id: Some(number), ..Default::default() };
            let mut go_on = |n| line.send(&Reply::Step(n)).and_then(|()| line.receive()).unwrap_or(false);
            let seen = look.take(&known, is_installed);
            let out = remove::remove_step_by_step(home, &seen.pc, &known, &wanted, options, &mut go_on);
            look.keep(seen, is_followed);
            let refused = others.into_iter().map(|i| (i, Problem::NotAgreed));
            Reply::Removed { is_any: out.id.is_some(), gone: out.gone, stayed: out.stayed.into_iter().chain(refused).collect() }
        }
        Request::Undo { number } => Reply::Undone(remove::undo_in(home, folders, number, ALL_USERS)),
        Request::Forget { numbers } => {
            let is_gone = |n: &u64| matches!(remove::forget_in(home, folders, *n, ALL_USERS), Ok(()) | Err(Problem::Gone));
            Reply::Forgotten(numbers.into_iter().filter(is_gone).collect())
        }
        Request::Switch { switch, on } if switch.needs_admin() => Reply::Switched(details::switch(&switch, on).err()),
        Request::Switch { .. } => Reply::Switched(Some(Problem::NotAgreed)),
        Request::Bring { number, file, wish } => {
            let (mut done, mut told) = (0, Instant::now());
            let mut go_on = |n: u64| {
                done += n;
                // Asking for every small file would take longer than writing it.
                if told.elapsed() < Duration::from_millis(100) {
                    return true;
                }
                told = Instant::now();
                line.send(&Reply::Step(done as usize)).and_then(|()| line.receive()).unwrap_or(false)
            };
            let all = backup::All::new(home, folders, Scope::Machine);
            Reply::Brought(backup::bring(&file, &all, &wish, number, &mut go_on))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_understand_each_other() {
        let name = format!(r"\\.\pipe\{}-test-{}", catcher::NAME, secret().unwrap());
        let pipe = make_pipe(&name).unwrap();
        assert!(make_pipe(&name).is_err(), "nobody else may have a pipe with this name");
        let other = std::thread::spawn({
            let name = name.clone();
            move || {
                let mut line = Line::new(File::options().read(true).write(true).open(name).unwrap()).unwrap();
                let Request::Forget { numbers } = line.receive().unwrap() else { panic!("something else arrived") };
                line.send(&Reply::Step(1)).unwrap();
                assert!(!line.receive::<bool>().unwrap());
                line.send(&Reply::Forgotten(numbers)).unwrap();
            }
        });
        // The one who comes is this very process.
        let me = crate::run::Started::this();
        wait_for(&pipe, &me).unwrap();
        let mut admin = Admin { line: Some(Line::new(pipe).unwrap()), helper: None, is_refused: false };
        let mut steps = vec![];
        let reply = admin.ask(&Request::Forget { numbers: vec![7, 8] }, &mut |n| {
            steps.push(n);
            false
        });
        assert!(matches!(reply, Ok(Reply::Forgotten(n)) if n == [7, 8]) && steps == [1]);
        other.join().unwrap();
        // The other end is gone, and there is no helper beside a test.
        assert_eq!(admin.ask(&Request::Undo { number: 1 }, &mut |_| true).err(), Some(Problem::NeedsAdmin));
        assert!(serve(r"C:\Windows\win.ini").is_err());
    }
}
