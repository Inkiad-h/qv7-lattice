//! Asks with a Windows notification, for those who prefer that to a small window.
use crate::details::write;
use catcher::NAME;
use rules::{Hive, RegPath};
use std::sync::mpsc::channel;
use std::time::Duration;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, IInspectable, Interface};
use windows_sys::Win32::System::Registry::REG_SZ;

/// An answer after this long does not reach us any more. The leftovers are still on
/// their page.
const LONGEST: Duration = Duration::from_secs(15 * 60);

fn safe(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Shows it and waits. True when the user wants to see the leftovers.
pub fn ask(title: &str, text: &str) -> windows::core::Result<bool> {
    // Windows shows this name above the notification.
    if let Some(key) = RegPath::new(Hive::User, &format!(r"Software\Classes\AppUserModelId\{NAME}")) {
        let name: Vec<u8> = NAME.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        _ = write(&key, "DisplayName", REG_SZ, &name);
    }
    let page = XmlDocument::new()?;
    page.LoadXml(&HSTRING::from(format!(
        r#"<toast launch="review"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions><action content="Review" arguments="review"/><action content="Not now" arguments="later"/></actions></toast>"#,
        safe(title),
        safe(text)
    )))?;
    let toast = ToastNotification::CreateToastNotification(&page)?;
    let (say, answer) = channel::<bool>();
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, event| {
        let words = event.as_ref().and_then(|e| e.cast::<ToastActivatedEventArgs>().ok()).and_then(|e| e.Arguments().ok());
        _ = say.send(words.is_none_or(|w| w != "later"));
        Ok(())
    }))?;
    let shower = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(NAME))?;
    shower.Show(&toast)?;
    let is_wanted = answer.recv_timeout(LONGEST).unwrap_or(false);
    _ = shower.Hide(&toast);
    Ok(is_wanted)
}
