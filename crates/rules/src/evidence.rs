use crate::Item;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Strength {
    Weak,
    Strong,
    Proof,
}

/// Why we think an item belongs to an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Evidence {
    /// The app's own program folder, taken from its uninstall entry.
    ProgramFolder,
    /// The app's own entry in the list of installed apps.
    UninstallEntry,
    /// Windows Installer's list of what this product installed.
    MsiRecord,
    /// Inno Setup's log of what was created.
    InnoRecord,
    /// The clean-up steps inside an NSIS uninstaller.
    NsisRecord,
    /// Windows says this data belongs to that Store app.
    StorePackage,
    /// It starts or loads a file from the app's own folder.
    PointsIntoApp,
    /// It only serves something else that is the app's, such as the entry that
    /// lets the app's service run in safe mode.
    GoesWith,
    /// Windows keeps it under the identity that the app's own shortcuts carry.
    AppId,
    /// The app was in it, or its uninstaller removes it when nothing is in it.
    /// Proof once it is empty.
    LeftEmpty,
    /// The app's own settings name this folder.
    StatedByApp,
    /// The running app has this folder in use.
    UsedByRunningApp,
    /// Files in it carry the same publisher's signature.
    SignedByPublisher,
    /// What is inside fits this kind of app.
    ContentsFit,
    /// Its files or values mention the app's own program folder.
    MentionsApp,
    /// It was made after the app was installed.
    CameWithApp,
    /// The catcher was there: it did not exist when the app's installation or removal
    /// began, and it did at the end. Something else may have made it in the meantime.
    SeenArriving,
    /// It has exactly the app's name, or the publisher's and the app's name.
    /// However many names fit, together they are one sign.
    SameName,
    /// It is filed under its maker's name.
    UnderMaker,
    /// A program in it names the app's maker, who has no other app here.
    SameMaker,
    /// It has the maker's name, and no other app of that maker is here.
    MakersName,
    /// Windows named it after one of the app's programs.
    NamedAfterProgram,
    /// Same or similar name.
    SimilarName,
    /// Its name starts with the app's name.
    NameStart,
    /// The name appears as text inside a program file.
    NameInProgram,
}

/// How the reasons for something of an app begin that is gone for a long time.
pub const PROGRAM_GONE: &str = "Its program is gone";
/// Why a link that leads nowhere may go.
pub const LINK_GONE: [&str; 3] = ["It points to a program that is gone.", "The file it starts is gone.", "It belongs to a program that is gone."];

/// The last reason of a folder whose whole content goes.
pub const ALL_INSIDE_GOES: &str = "Everything in it goes too.";

impl Evidence {
    const ALL: [Evidence; 25] = {
        use Evidence::*;
        [
            ProgramFolder, UninstallEntry, MsiRecord, InnoRecord, NsisRecord, StorePackage, PointsIntoApp, GoesWith, AppId, LeftEmpty,
            StatedByApp, UsedByRunningApp, SignedByPublisher, ContentsFit, MentionsApp, CameWithApp, SeenArriving, SameName, UnderMaker,
            SameMaker, MakersName, NamedAfterProgram, SimilarName, NameStart, NameInProgram,
        ]
    };

    /// True when this reason speaks for the item being the app's, false when it
    /// warns of something.
    pub fn is_for(reason: &str) -> bool {
        reason == ALL_INSIDE_GOES || reason.starts_with(PROGRAM_GONE) || LINK_GONE.contains(&reason) || Self::ALL.iter().any(|e| e.sentence() == reason)
    }

    pub fn strength(self) -> Strength {
        use Evidence::*;
        match self {
            ProgramFolder | UninstallEntry | MsiRecord | InnoRecord | NsisRecord | StorePackage | PointsIntoApp | GoesWith | AppId => {
                Strength::Proof
            }
            StatedByApp | UsedByRunningApp | SignedByPublisher | ContentsFit | MentionsApp | CameWithApp | SeenArriving | SameName
            | UnderMaker | SameMaker | MakersName | NamedAfterProgram => Strength::Strong,
            SimilarName | NameStart | NameInProgram | LeftEmpty => Strength::Weak,
        }
    }

    pub fn sentence(self) -> &'static str {
        use Evidence::*;
        match self {
            ProgramFolder => "This is the folder the app was installed in.",
            UninstallEntry => "This is the app's entry in the list of installed apps.",
            MsiRecord => "Windows Installer recorded that this app installed it.",
            InnoRecord => "The app's installer recorded that it created this.",
            NsisRecord => "The app's own uninstaller lists this as its data.",
            StorePackage => "Windows says this belongs to that Store app.",
            PointsIntoApp => "It only starts or loads a file from the app's own folder.",
            GoesWith => "It only serves something else that came with this app.",
            AppId => "Windows keeps it under this app's own identity.",
            LeftEmpty => "This app used it, and now it is empty.",
            StatedByApp => "The app's own settings say it keeps its data here.",
            UsedByRunningApp => "The app was using this folder while it ran.",
            SignedByPublisher => "Its files are signed by the app's publisher.",
            ContentsFit => "Its contents fit this kind of app.",
            MentionsApp => "It mentions the folder this app was installed in.",
            CameWithApp => "It was made after this app was installed.",
            SeenArriving => "It appeared while this app was being installed or removed.",
            SameName => "It has exactly the app's name.",
            UnderMaker => "It is filed under its maker's name.",
            SameMaker => "A program in it is from this app's maker.",
            MakersName => "It has the name of the app's maker, who has no other app here.",
            NamedAfterProgram => "Windows named it after one of the app's programs.",
            SimilarName => "The name is similar.",
            NameStart => "Its name starts with the app's name.",
            NameInProgram => "The name appears inside the app's program files.",
        }
    }
}

/// "This item belongs to this app, because ..."
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Claim {
    pub item: Item,
    pub evidence: Evidence,
    /// False when any normal program could have written the evidence. Such
    /// evidence never proves anything about places shared by all users.
    pub trusted: bool,
    /// The app shares this item, or it was there before the app.
    pub shared: bool,
}

impl Claim {
    pub fn new(item: Item, evidence: Evidence) -> Claim {
        Claim { item, evidence, trusted: true, shared: false }
    }
}
