//! Sleeps until Windows reports a change in the list of installed apps, or a sign
//! that an installer has started. While nothing changes, this costs no processor
//! time at all.
use crate::reg::{Key, Problem, wide};
use rules::{Hive, WinPath};
use std::ptr::null;
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;

/// A Windows event, closed when dropped.
pub struct Event(HANDLE);

// SAFETY: an event handle may be used from any thread.
unsafe impl Send for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it only here.
        unsafe { CloseHandle(self.0) };
    }
}

impl Event {
    /// A name lets another program of ours set it.
    pub fn new(name: Option<&str>) -> Option<Event> {
        let name = name.map(wide);
        // SAFETY: the name ends with zero and outlives the call.
        let handle = unsafe { CreateEventW(null(), 0, 0, name.as_ref().map_or(null(), |n| n.as_ptr())) };
        (!handle.is_null()).then_some(Event(handle))
    }

    /// Waits until it is set, but not longer than this. That takes it back.
    pub fn wait(&self, longest: Duration) -> bool {
        // SAFETY: the handle is ours and open.
        unsafe { WaitForSingleObject(self.0, longest.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    /// Sets the event with this name. False when nobody is waiting for it.
    pub fn set_named(name: &str) -> bool {
        // SAFETY: the name ends with zero, and the handle is closed again.
        unsafe {
            let handle = OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr());
            !handle.is_null() && SetEvent(handle) != 0 && CloseHandle(handle) != 0
        }
    }
}

/// Held as long as this program runs, so that it runs only once.
pub struct OnlyOne(HANDLE);

impl Drop for OnlyOne {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it only here.
        unsafe { CloseHandle(self.0) };
    }
}

impl OnlyOne {
    /// True while another program of ours holds this name.
    pub fn is_held(name: &str) -> bool {
        // SAFETY: the name ends with zero, and the handle is closed again.
        unsafe {
            let handle = OpenMutexW(SYNCHRONIZE, 0, wide(name).as_ptr());
            !handle.is_null() && CloseHandle(handle) != 0
        }
    }

    pub fn new(name: &str) -> Option<OnlyOne> {
        // SAFETY: the name ends with zero and outlives the call.
        unsafe {
            let handle = CreateMutexW(null(), 0, wide(name).as_ptr());
            let was_there = GetLastError() == ERROR_ALREADY_EXISTS;
            if handle.is_null() {
                return None;
            }
            let one = OnlyOne(handle);
            (!was_there).then_some(one)
        }
    }
}

/// One place in the registry to watch.
#[derive(Clone, Debug)]
pub struct Spot {
    pub hive: Hive,
    pub path: String,
    /// Also report changes below the direct subkeys, and of values.
    pub deep: bool,
}

struct Armed {
    spot: Spot,
    event: Event,
    /// Windows stops reporting when this is closed.
    key: Option<Key>,
}

impl Armed {
    /// Asks Windows to set the event at the next change. A missing key, such as
    /// a new user's list of apps, is awaited at its nearest parent.
    fn arm(&mut self) {
        self.key = None;
        let mut path = self.spot.path.as_str();
        loop {
            match Key::open_to_watch(self.spot.hive, path) {
                Ok(key) => {
                    let deep = self.spot.deep && path == self.spot.path;
                    let what = REG_NOTIFY_CHANGE_NAME | if deep { REG_NOTIFY_CHANGE_LAST_SET } else { 0 };
                    // SAFETY: both handles stay open for as long as Windows may use them.
                    let result = unsafe { RegNotifyChangeKeyValue(key.handle(), deep.into(), what, self.event.0, 1) };
                    if result == 0 {
                        self.key = Some(key);
                        return;
                    }
                    // Deleted between the two calls: look at its parent.
                    if result != ERROR_KEY_DELETED {
                        return;
                    }
                }
                Err(Problem::Refused) => return,
                Err(Problem::Missing) => {}
            }
            match path.rfind('\\') {
                Some(at) => path = &path[..at],
                None => return,
            }
        }
    }
}

/// Waits for new, renamed or deleted folders directly in one folder.
struct Listening(HANDLE);

// SAFETY: the handle may be used from any thread.
unsafe impl Send for Listening {}

impl Drop for Listening {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it only here.
        unsafe { FindCloseChangeNotification(self.0) };
    }
}

impl Listening {
    fn to(folder: &WinPath) -> Option<Listening> {
        // With its slash, because `C:` alone is another folder.
        let path = wide(&folder.to_string());
        // SAFETY: the path ends with zero and outlives the call.
        let handle = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, FILE_NOTIFY_CHANGE_DIR_NAME) };
        (handle != INVALID_HANDLE_VALUE && !handle.is_null()).then_some(Listening(handle))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woke {
    Change,
    /// Something that installers do first. There may be another reason for it.
    Begin,
    Time,
    Stop,
}

pub struct Changes {
    stop: Event,
    spots: Vec<Armed>,
    /// Where installers show themselves first.
    signs: Vec<Armed>,
    folders: Vec<Listening>,
}

/// Windows waits for at most 64 things at once.
const MOST: usize = 60;

impl Changes {
    pub fn new(stop: Event, spots: Vec<Spot>) -> Option<Changes> {
        let armed = |spot| Event::new(None).map(|event| Armed { spot, event, key: None });
        let mut spots: Vec<Armed> = spots.into_iter().map(armed).collect::<Option<_>>()?;
        spots.iter_mut().for_each(Armed::arm);
        Some(Changes { stop, spots, signs: vec![], folders: vec![] })
    }

    /// Also wakes up when an installer seems to start: when something changes in
    /// one of these keys, or a new folder appears directly in one of these folders.
    pub fn and_begins(mut self, keys: Vec<Spot>, folders: &[WinPath]) -> Changes {
        self.signs = keys.into_iter().filter_map(|spot| Some(Armed { spot, event: Event::new(None)?, key: None })).collect();
        self.signs.iter_mut().for_each(Armed::arm);
        let room = MOST.saturating_sub(self.spots.len() + self.signs.len());
        self.folders = folders.iter().filter_map(Listening::to).take(room).collect();
        self
    }

    /// True when every place with a list of apps is really being watched.
    pub fn is_complete(&self) -> bool {
        self.spots.iter().all(|s| s.key.is_some())
    }

    pub fn wait(&mut self, longest: Duration) -> Woke {
        let events = self.spots.iter().chain(&self.signs).map(|s| s.event.0);
        let handles: Vec<HANDLE> = std::iter::once(self.stop.0).chain(events).chain(self.folders.iter().map(|f| f.0)).collect();
        let longest = longest.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: all handles are open and belong to `self`.
        let result = unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, longest) };
        match result {
            WAIT_OBJECT_0 => Woke::Stop,
            WAIT_TIMEOUT => {
                // Try again where watching was not possible before.
                self.spots.iter_mut().filter(|s| s.key.is_none()).for_each(Armed::arm);
                Woke::Time
            }
            n => {
                // Armed again before anybody reads the list, so nothing is missed in between.
                let at = (n - WAIT_OBJECT_0).wrapping_sub(1) as usize;
                if let Some(spot) = self.spots.get_mut(at) {
                    spot.arm();
                    return Woke::Change;
                }
                let at = at.wrapping_sub(self.spots.len());
                if let Some(sign) = self.signs.get_mut(at) {
                    sign.arm();
                    return Woke::Begin;
                }
                let at = at.wrapping_sub(self.signs.len());
                if at < self.folders.len() {
                    // SAFETY: the handle is open and belongs to `self`.
                    if unsafe { FindNextChangeNotification(self.folders[at].0) } == 0 {
                        // It would report the same change for ever.
                        self.folders.remove(at);
                    }
                    return Woke::Begin;
                }
                // Waiting itself failed. Looking again is always right.
                Woke::Change
            }
        }
    }
}
