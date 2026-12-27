//! Shortcuts. A copied one would lead to where the app was on the old PC, so they are
//! written down, and made anew.
use super::spots::{Place, Spots};
use rules::WinPath;
use serde::{Deserialize, Serialize};
use std::path::Path;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{GUID, HSTRING, Interface};

/// Under this, Windows files what belongs to the app, such as its notifications.
const APP_ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcut {
    /// Where it is, and what it starts.
    pub at: Option<(Place, String)>,
    pub target: Option<(Place, String)>,
    pub words: String,
    pub folder: Option<(Place, String)>,
    pub icon: Option<(Place, String)>,
    pub icon_number: i32,
    pub about: String,
    pub app_id: String,
}

/// Every thread that asks for shortcuts signs in first.
struct Entered(bool);

impl Entered {
    fn new() -> Entered {
        // SAFETY: what succeeds here is undone when this is dropped.
        Entered(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Entered {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: goes with the call above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn text(buffer: &[u16]) -> String {
    String::from_utf16_lossy(buffer.split(|u| *u == 0).next().unwrap_or_default())
}

/// Nothing when it leads to something that is in no known place.
pub fn read(file: &WinPath, spots: &Spots) -> Option<Shortcut> {
    let _entered = Entered::new();
    let split = |path: String| WinPath::parse(&path).and_then(|p| spots.split(&p));
    // SAFETY: each buffer says how long it is, and Windows' own text is freed.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(file.as_str()), STGM_READ).ok()?;
        let mut buffer = [0u16; 2048];
        link.GetPath(&mut buffer, std::ptr::null_mut(), 0).ok()?;
        let mut out = Shortcut { at: Some(spots.split(file)?), target: Some(split(text(&buffer))?), ..Default::default() };
        let mut take = |ask: &dyn Fn(&mut [u16]) -> windows::core::Result<()>| {
            buffer.fill(0);
            ask(&mut buffer).map(|()| text(&buffer)).unwrap_or_default()
        };
        out.words = take(&|b| link.GetArguments(b));
        out.folder = split(take(&|b| link.GetWorkingDirectory(b)));
        out.about = take(&|b| link.GetDescription(b));
        let number = std::cell::Cell::new(0);
        out.icon = split(take(&|b| {
            let mut at = 0;
            let result = link.GetIconLocation(b, &mut at);
            number.set(at);
            result
        }));
        out.icon_number = number.get();
        let id = link.cast::<IPropertyStore>().and_then(|store| store.GetValue(&APP_ID)).and_then(|value| PropVariantToStringAlloc(&value));
        if let Ok(id) = id {
            out.app_id = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
        }
        Some(out)
    }
}

impl Shortcut {
    /// Makes it here. One that is there already stays.
    pub fn make(&self, spots: &Spots) -> Option<WinPath> {
        let find = |at: &Option<(Place, String)>| at.as_ref().and_then(|(place, more)| spots.join(*place, more));
        let (file, target) = (find(&self.at)?, find(&self.target)?);
        let is_link = file.key().ends_with(".LNK") && self.at.as_ref().is_some_and(|(place, _)| place.is_for_links());
        if !is_link || Path::new(file.as_str()).exists() {
            return None;
        }
        std::fs::create_dir_all(file.parent()?.as_str()).ok()?;
        let _entered = Entered::new();
        let wide = |text: &str| HSTRING::from(text);
        // SAFETY: all texts end with zero and outlive their calls.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            link.SetPath(&wide(target.as_str())).ok()?;
            link.SetArguments(&wide(&self.words)).ok()?;
            link.SetDescription(&wide(&self.about)).ok()?;
            if let Some(folder) = find(&self.folder).or_else(|| target.parent()) {
                link.SetWorkingDirectory(&wide(folder.as_str())).ok()?;
            }
            if let Some(icon) = find(&self.icon) {
                link.SetIconLocation(&wide(icon.as_str()), self.icon_number).ok()?;
            }
            if !self.app_id.is_empty() {
                let store: IPropertyStore = link.cast().ok()?;
                store.SetValue(&APP_ID, &PROPVARIANT::from(self.app_id.as_str())).ok()?;
                store.Commit().ok()?;
            }
            link.cast::<IPersistFile>().ok()?.Save(&wide(file.as_str()), true).ok()?;
        }
        Some(file)
    }
}
