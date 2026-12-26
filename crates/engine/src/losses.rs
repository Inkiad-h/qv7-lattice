//! What one would lose without the apps that come with Windows. Only facts, and
//! only for apps that nothing else in Windows needs.

const KNOWN: &[(&str, &str)] = &[
    ("Clipchamp.Clipchamp", "A video editor. Videos you saved stay."),
    ("Microsoft.BingNews", "News and weather, also as widgets."),
    ("Microsoft.BingSearch", "Web results from Bing in Windows' search."),
    ("Microsoft.BingWeather", "The weather, also as a widget."),
    ("Microsoft.Copilot", "Microsoft's assistant."),
    ("Microsoft.GamingApp", "Games from Game Pass need it."),
    ("Microsoft.GetHelp", "Help from Microsoft. Some fixes in Windows Settings open it."),
    ("Microsoft.Getstarted", "Tips for Windows."),
    ("Microsoft.Microsoft3DViewer", "Shows 3D models."),
    ("Microsoft.MicrosoftEdge.Stable", "Microsoft's browser. Links need another browser then."),
    ("Microsoft.MicrosoftOfficeHub", "The start page of Microsoft 365. Word and the others stay."),
    ("Microsoft.MicrosoftSolitaireCollection", "Card games. Your scores stay if you signed in."),
    ("Microsoft.MicrosoftStickyNotes", "Notes that are saved only on this PC would go too."),
    ("Microsoft.MixedReality.Portal", "For mixed reality headsets."),
    ("Microsoft.MSPaint", "Paint 3D. The normal Paint stays."),
    ("Microsoft.Office.OneNote", "Notes. What is in the cloud stays there."),
    ("Microsoft.OutlookForWindows", "Mail and calendar. Your mail stays with your provider."),
    ("Microsoft.Paint", "Simple drawing. Pictures you saved stay."),
    ("Microsoft.People", "Your contacts in one place."),
    ("Microsoft.PowerAutomateDesktop", "Does repeated steps for you. Flows are kept in your account."),
    ("Microsoft.ScreenSketch", "The key for screenshots needs it."),
    ("Microsoft.SkypeApp", "Skype no longer works since 2025."),
    ("Microsoft.Todos", "Tasks and lists. They are kept in your account."),
    ("Microsoft.Wallet", "Not used any more."),
    ("Microsoft.Whiteboard", "A board for drawing together."),
    ("Microsoft.Windows.DevHome", "A start page for developers. Microsoft has ended it."),
    ("Microsoft.Windows.Photos", "Opens your photos now. You need another app for that."),
    ("Microsoft.WindowsAlarms", "Alarms, timers and focus sessions."),
    ("Microsoft.WindowsCalculator", "The calculator. The key for it on some keyboards needs it."),
    ("Microsoft.WindowsCamera", "Takes photos with the PC's camera."),
    ("microsoft.windowscommunicationsapps", "Mail and Calendar. Microsoft has replaced it with Outlook."),
    ("Microsoft.WindowsFeedbackHub", "Sends feedback to Microsoft."),
    ("Microsoft.WindowsMaps", "Maps. Microsoft has ended it."),
    ("Microsoft.WindowsNotepad", "Opens text files now. You need another app for that."),
    ("Microsoft.WindowsSoundRecorder", "Records sound. Recordings you saved stay."),
    ("Microsoft.WindowsTerminal", "Command windows. The old one stays."),
    ("Microsoft.Xbox.TCUI", "Friends and invitations in some games."),
    ("Microsoft.XboxApp", "The old Xbox app."),
    ("Microsoft.XboxGameOverlay", "Recording and performance while you play."),
    ("Microsoft.XboxGamingOverlay", "Recording and performance while you play."),
    ("Microsoft.XboxIdentityProvider", "Signing in to Xbox. Some games need it."),
    ("Microsoft.XboxSpeechToTextOverlay", "Turns speech into text in some games."),
    ("Microsoft.YourPhone", "Your phone's messages and photos on this PC."),
    ("Microsoft.ZuneMusic", "Opens your music now. You need another app for that."),
    ("Microsoft.ZuneVideo", "Opens your videos now. You need another app for that."),
    ("MicrosoftCorporationII.MicrosoftFamily", "Microsoft's settings for families."),
    ("MicrosoftCorporationII.QuickAssist", "Lets somebody you trust help on this PC."),
    ("MicrosoftWindows.Client.WebExperience", "Widgets."),
    ("MSTeams", "Calls and meetings. Everything is kept in your account."),
    ("MicrosoftTeams", "Calls and meetings. Everything is kept in your account."),
];

/// The sentence for this preinstalled app.
pub fn of(family: &str, maker: &str) -> String {
    let name = family.split('_').next().unwrap_or(family);
    if let Some((_, loss)) = KNOWN.iter().find(|(known, _)| name.eq_ignore_ascii_case(known)) {
        return (*loss).into();
    }
    if maker.to_lowercase().starts_with("microsoft") { "It came with Windows.".into() } else { "Added by the maker of the PC. Nothing in Windows needs it.".into() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sentences() {
        assert_eq!(super::of("MSTeams_8wekyb3d8bbwe", "Microsoft"), "Calls and meetings. Everything is kept in your account.");
        assert!(super::of("Acme.Tool_x", "Acme").starts_with("Added by the maker"));
        assert!(super::KNOWN.iter().all(|(_, text)| text.ends_with('.')));
    }
}
