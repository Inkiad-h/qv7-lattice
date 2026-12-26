//! Windows' own list of what the Start menu can start. A shortcut that names no
//! identity gets a number in it, and Windows keeps its history under that number.
//! Nothing else says which program such a number stands for.
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx};
use windows::Win32::UI::Shell::{BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHGetKnownFolderItem};
use windows::core::{GUID, Interface, Result};

/// System.AppUserModel.ID
const ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
/// System.Link.TargetParsingPath
const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
const MOST: usize = 5000;

fn text(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: the text is copied before its memory is given back.
    unsafe {
        let raw = item.GetString(key).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as _));
        text.filter(|t| !t.is_empty())
    }
}

fn list() -> Result<Vec<(String, Option<String>)>> {
    let mut out = Vec::new();
    // SAFETY: plain COM calls on objects we own. All of them only read.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let entries: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        for _ in 0..MOST {
            let mut next = [None];
            entries.Next(&mut next, None)?;
            let [Some(item)] = next else { break };
            let Ok(item) = item.cast::<IShellItem2>() else { continue };
            // Apps from the Store lead to no program.
            out.extend(text(&item, &ID).map(|id| (id, text(&item, &TARGET))));
        }
    }
    Ok(out)
}

/// Every entry's identity and the program it starts. Nothing if Windows gives no list.
pub fn read() -> Vec<(String, Option<String>)> {
    // SAFETY: COM is started and stopped on this same thread, and every object
    // is gone before it stops.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return vec![];
        }
        let out = list().unwrap_or_default();
        CoUninitialize();
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_lists_programs() {
        let all = super::read();
        println!("{} entries", all.len());
        assert!(all.iter().filter_map(|(_, target)| target.as_ref()).any(|target| target.to_lowercase().ends_with(".exe")), "{all:?}");
    }
}
