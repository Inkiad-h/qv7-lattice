//! Real accidents and misses of other uninstallers, each turned into a test on
//! a made-up PC. The numbers are issues of Bulk Crap Uninstaller.
use rules::*;

fn p(text: &str) -> WinPath {
    WinPath::parse(text).unwrap()
}

fn folder(text: &str) -> Item {
    Item::Folder(p(text))
}

fn key(text: &str) -> Item {
    let (hive, rest) = text.split_once('\\').unwrap();
    Item::Key(RegPath::new(if hive == "HKLM" { Hive::Machine } else { Hive::User }, rest).unwrap())
}

fn places() -> Places {
    let all = |list: &[&str]| list.iter().map(|t| p(t)).collect::<Vec<_>>();
    Places {
        windows: all(&[r"C:\Windows"]),
        program_files: all(&[r"C:\Program Files", r"C:\Program Files (x86)"]),
        common_files: all(&[r"C:\Program Files\Common Files", r"C:\Program Files (x86)\Common Files"]),
        program_data: all(&[r"C:\ProgramData"]),
        users: all(&[r"C:\Users"]),
        profile: all(&[r"C:\Users\Ana"]),
        app_data: all(&[r"C:\Users\Ana\AppData\Roaming", r"C:\Users\Ana\AppData\Local", r"C:\Users\Ana\AppData\LocalLow"]),
        temp: all(&[r"C:\Users\Ana\AppData\Local\Temp"]),
        user_content: all(&[
            r"C:\Users\Ana\Documents", r"C:\Users\Ana\Desktop", r"C:\Users\Ana\Downloads", r"C:\Users\Ana\Saved Games", r"D:\Photos",
        ]),
        desktops: all(&[r"C:\Users\Ana\Desktop", r"C:\Users\Public\Desktop"]),
        shortcuts: all(&[
            r"C:\ProgramData\Microsoft\Windows\Start Menu",
            r"C:\Users\Ana\AppData\Roaming\Microsoft\Windows\Start Menu",
        ]),
    }
}

fn app(name: &str, publisher: &str, folders: &[&str]) -> App {
    App {
        id: format!("id of {name}"),
        name: name.into(),
        publisher: publisher.into(),
        version: "1.0".into(),
        folders: folders.iter().map(|f| p(f)).collect(),
    }
}

fn there(kind: Kind) -> Facts {
    Facts { presence: Presence::Present, kind, ..Default::default() }
}

/// Judges with these reasons, on a PC where only `others` are installed.
fn decide(app: &App, item: &Item, why: &[Evidence], facts: &Facts, others: &[(App, Vec<Claim>)]) -> Verdict {
    let mut world = World::new(places());
    for (other, claims) in others {
        world.add(other.clone(), claims);
    }
    let claims: Vec<Claim> = why.iter().map(|e| Claim::new(item.clone(), *e)).collect();
    judge(app, item, &claims, facts, &world)
}

use Evidence::*;

#[test]
fn a_proven_folder_is_ticked_with_a_reason() {
    let v = decide(&app("Foo", "Bar", &[]), &folder(r"C:\Users\Ana\AppData\Roaming\Foo"), &[NsisRecord], &there(Kind::Settings), &[]);
    assert_eq!((v.rating, v.ticked), (Rating::Safe, true));
    assert_eq!(v.reasons, ["The app's own uninstaller lists this as its data."]);
}

/// #133: all of AppData\Roaming was offered for removal.
#[test]
fn shared_places_are_refused_even_with_every_proof() {
    for place in [
        r"C:\", r"D:\", r"C:\Users", r"C:\Users\Ana", r"C:\Users\Ana\AppData", r"C:\Users\Ana\AppData\Roaming",
        r"C:\Users\Ana\AppData\Local\Temp", r"C:\Users\Ana\AppData\Local\Programs", r"C:\Users\Ana\AppData\Roaming\Microsoft",
        r"C:\Users\Ana\AppData\Local\Packages", r"C:\ProgramData", r"C:\ProgramData\Package Cache", r"C:\Program Files",
        r"C:\Program Files\Common Files", r"C:\Program Files\WindowsApps\Foo_1.0", r"C:\Windows", r"C:\Windows\System32",
        r"C:\Users\Ana\Downloads", r"C:\Users\Ana\.ssh", r"C:\Users\Ben\AppData\Roaming\Foo", r"C:\Users\Ana\AppData\Roaming\Microsoft\Windows",
        r"C:\$Recycle.Bin", r"C:\Program Files (x86)",
    ] {
        let every = [ProgramFolder, MsiRecord, InnoRecord, NsisRecord, PointsIntoApp, StatedByApp, ContentsFit];
        let v = decide(&app("Foo", "Bar", &[place]), &folder(place), &every, &there(Kind::Program), &[]);
        assert_eq!((v.rating, v.ticked), (Rating::Keep, false), "{place}");
    }
}

/// #504: a 15 GB folder of portable apps was deleted with one of them.
#[test]
fn a_folder_holding_other_programs_is_kept() {
    let tools = folder(r"D:\PortableApps");
    let facts = Facts { other_program: Some("Other.exe".into()), ..there(Kind::Program) };
    let v = decide(&app("Foo", "", &[r"D:\PortableApps"]), &tools, &[ProgramFolder], &facts, &[]);
    assert_eq!(v.veto, Some(Veto::OtherProgramInside("Other.exe".into())));

    // The same when the other app is known to Windows.
    let inside = (app("Other", "", &[r"D:\PortableApps\Other"]), vec![]);
    let v = decide(&app("Foo", "", &[r"D:\PortableApps"]), &tools, &[ProgramFolder], &there(Kind::Program), &[inside]);
    assert_eq!(v.veto, Some(Veto::UsedBy("Other".into())));
}

/// #520 and #724: an app called "Update" matched folders of other apps.
#[test]
fn general_names_need_proof() {
    let update = app("Update", "", &[]);
    let place = folder(r"C:\Users\Ana\AppData\Local\Update");
    let v = decide(&update, &place, &[SimilarName, NameInProgram, StatedByApp, ContentsFit], &there(Kind::Cache), &[]);
    assert_eq!((v.rating, v.ticked), (Rating::Unknown, false));
    let v = decide(&update, &place, &[InnoRecord], &there(Kind::Cache), &[]);
    assert_eq!(v.rating, Rating::Safe);
}

/// #751: Downloads was deleted along with a game that was installed in it.
#[test]
fn nothing_in_your_own_folders_is_ever_ticked() {
    let game = app("Game", "", &[r"C:\Users\Ana\Downloads\Game"]);
    let v = decide(&game, &folder(r"C:\Users\Ana\Downloads\Game"), &[ProgramFolder, InnoRecord], &there(Kind::Program), &[]);
    assert_eq!((v.rating, v.ticked), (Rating::YourFiles, false));
    let v = decide(&game, &folder(r"C:\Users\Ana\Downloads"), &[ProgramFolder], &there(Kind::Program), &[]);
    assert_eq!(v.rating, Rating::Keep);
}

/// #758: removing one Blender version deleted the settings of all of them.
#[test]
fn another_version_protects_shared_settings_but_not_the_old_program() {
    let old = app("Blender 4.1", "Blender Foundation", &[r"C:\Program Files\Blender Foundation\Blender 4.1"]);
    let new = (app("Blender 4.2", "Blender Foundation", &[r"C:\Program Files\Blender Foundation\Blender 4.2"]), vec![]);
    let settings = folder(r"C:\Users\Ana\AppData\Roaming\Blender Foundation\Blender");
    let v = decide(&old, &settings, &[NsisRecord, StatedByApp], &there(Kind::Settings), std::slice::from_ref(&new));
    assert_eq!(v.veto, Some(Veto::OtherVersion("Blender 4.2".into())));

    let program = folder(r"C:\Program Files\Blender Foundation\Blender 4.1");
    let v = decide(&old, &program, &[ProgramFolder], &there(Kind::Program), std::slice::from_ref(&new));
    assert_eq!(v.rating, Rating::Safe);

    let publisher = folder(r"C:\Program Files\Blender Foundation");
    let v = decide(&old, &publisher, &[MsiRecord], &there(Kind::Program), &[new]);
    assert_eq!(v.veto, Some(Veto::UsedBy("Blender 4.2".into())));
}

/// #436 and #727: large parts of the registry were offered as "Good".
#[test]
fn whole_parts_of_the_registry_are_kept() {
    for part in [r"HKLM\SOFTWARE", r"HKLM\SOFTWARE\Classes", r"HKCU\Software\Microsoft", r"HKLM\SYSTEM\CurrentControlSet\Services", r"HKLM\SOFTWARE\Classes\CLSID"] {
        let v = decide(&app("Foo", "", &[]), &key(part), &[MsiRecord, InnoRecord, NsisRecord], &there(Kind::Registration), &[]);
        assert_eq!(v.veto, Some(Veto::PartOfWindows), "{part}");
    }
}

/// Uninstalr 1 confused Paint.NET with Microsoft Paint.
#[test]
fn similar_names_never_match() {
    let paint = app("Paint", "Microsoft Corporation", &[]);
    let v = decide(&paint, &folder(r"C:\Users\Ana\AppData\Local\Paint.NET"), &[SimilarName, NameInProgram], &there(Kind::Settings), &[]);
    assert_eq!((v.rating, v.ticked), (Rating::Unknown, false));
}

/// Found in BCU's code: C:\Foo also matched C:\Foo Bar.
#[test]
fn a_neighbour_with_a_longer_name_is_not_inside() {
    let foo = app("Foo", "", &[r"C:\Foo"]);
    let mut world = World::new(places());
    world.add(app("Unrelated", "", &[r"C:\Foo Bar"]), &[]);
    let claims = [Claim::new(folder(r"C:\Foo"), ProgramFolder)];
    assert_eq!(judge(&foo, &folder(r"C:\Foo"), &claims, &there(Kind::Program), &world).rating, Rating::Safe);
    assert_eq!(judge(&foo, &folder(r"C:\Foo Bar"), &claims, &there(Kind::Program), &world).rating, Rating::Keep);
}

/// A publisher's folder with another product in it (unforge's changelog).
#[test]
fn a_publisher_folder_in_use_is_kept() {
    let removed = app("Acme Draw", "Acme", &[]);
    let other = (app("Acme Write", "Acme", &[]), vec![Claim::new(folder(r"C:\ProgramData\Acme\Write"), NsisRecord)]);
    let v = decide(&removed, &folder(r"C:\ProgramData\Acme"), &[InnoRecord], &there(Kind::Settings), std::slice::from_ref(&other));
    assert_eq!(v.veto, Some(Veto::UsedBy("Acme Write".into())));

    // Nothing inside is known to belong to the other product, but the name fits it.
    let quiet = (app("Acme Write", "Acme", &[]), vec![]);
    let v = decide(&removed, &folder(r"C:\ProgramData\Acme"), &[InnoRecord], &there(Kind::Settings), &[quiet]);
    assert_eq!((v.rating, v.ticked), (Rating::CheckFirst, false));

    let v = decide(&removed, &folder(r"C:\ProgramData\Acme\Draw"), &[InnoRecord], &there(Kind::Settings), &[other]);
    assert_eq!(v.rating, Rating::Safe);
}

/// Found on a real PC: tools installed with cargo live in rustup's folder.
#[test]
fn a_folder_for_other_tools_is_never_ticked() {
    let rustup = app("Rustup", "", &[r"C:\Users\Ana\.cargo\bin"]);
    // Without its PATH entry, those tools could not be started any more.
    let key = RegPath::new(Hive::User, "Environment").unwrap();
    let entry = Item::PathPart(key, WinPath::parse(r"C:\Users\Ana\.cargo\bin").unwrap());
    assert_eq!(decide(&rustup, &entry, &[PointsIntoApp], &there(Kind::Registration), &[]).rating, Rating::CheckFirst);
    let v = decide(&rustup, &folder(r"C:\Users\Ana\.cargo\bin"), &[ProgramFolder], &there(Kind::Program), &[]);
    assert_eq!((v.rating, v.ticked), (Rating::CheckFirst, false));
}

/// Found on a real PC: Photoshop's installer lists the whole `Common Files\Adobe`.
#[test]
fn a_makers_shared_folder_is_never_ticked() {
    let photoshop = app("Adobe Photoshop 2026", "Adobe Inc.", &[r"C:\Program Files\Adobe\Adobe Photoshop 2026"]);
    let shared = folder(r"C:\Program Files\Common Files\Adobe");
    assert_eq!(decide(&photoshop, &shared, &[InnoRecord], &there(Kind::Program), &[]).rating, Rating::CheckFirst);
    for below in [r"Plug-Ins", r"Plug-Ins\CC", "UXP"] {
        let below = folder(&format!(r"C:\Program Files\Common Files\Adobe\{below}"));
        assert_eq!(decide(&photoshop, &below, &[InnoRecord], &there(Kind::Program), &[]).rating, Rating::CheckFirst);
    }
    let program_files = folder(r"C:\Program Files\Adobe");
    let facts = Facts { holds_others: Some("Bridge".into()), ..there(Kind::Program) };
    assert_eq!(decide(&photoshop, &program_files, &[InnoRecord], &facts, &[]).rating, Rating::CheckFirst);
    // With nothing else inside, it may go.
    assert_eq!(decide(&photoshop, &program_files, &[InnoRecord], &there(Kind::Program), &[]).rating, Rating::Safe);
}

/// Found on a real PC: the data of "Foo Nightly" was hidden because "Foo" is installed.
#[test]
fn data_of_another_edition_is_shown_but_not_ticked() {
    let nightly = app("Foo Nightly", "", &[r"C:\Program Files\Foo Nightly"]);
    let stable = || (app("Foo", "", &[r"C:\Program Files\Foo"]), vec![]);
    let v = |path: &str, evidence: &[Evidence]| decide(&nightly, &folder(path), evidence, &there(Kind::Settings), &[stable()]).rating;
    assert_eq!(v(r"C:\Users\Ana\AppData\Local\Foo Nightly", &[SameName, MentionsApp]), Rating::CheckFirst);
    assert_eq!(v(r"C:\Users\Ana\AppData\Local\Foo", &[SimilarName]), Rating::Keep);
}

/// Found on a real PC: Edge is listed by its installer and by the Store.
#[test]
fn an_app_listed_twice_does_not_block_itself() {
    let edge = app("Edge", "M", &[r"C:\Program Files\Edge\Application"]);
    let twin = App { id: "store Edge".into(), publisher: String::new(), ..edge.clone() };
    let v = decide(&edge, &folder(r"C:\Program Files\Edge\Application"), &[ProgramFolder], &there(Kind::Program), &[(twin, vec![])]);
    assert_eq!(v.rating, Rating::Safe);
}

/// Found on a real PC: a Windows SDK part records C:\Program Files as its own.
#[test]
fn a_claim_on_a_shared_place_blocks_nobody() {
    let foo = app("Foo", "", &[r"C:\Program Files\Foo"]);
    let wide = (app("Wide", "", &[r"C:\Program Files"]), vec![Claim::new(folder(r"C:\Program Files"), MsiRecord)]);
    let v = decide(&foo, &folder(r"C:\Program Files\Foo"), &[ProgramFolder], &there(Kind::Program), &[wide]);
    assert_eq!(v.rating, Rating::Safe);
}

/// A beta's uninstaller can name the folder of the normal edition.
#[test]
fn a_beta_cannot_take_the_stable_editions_data() {
    let beta = app("Foo Code (Beta)", "Foo", &[r"C:\Users\Ana\AppData\Local\Programs\foo-beta"]);
    let stable = (app("Foo Code", "Foo", &[r"C:\Users\Ana\AppData\Local\Programs\foo"]), vec![]);
    let v = decide(&beta, &folder(r"C:\Users\Ana\AppData\Roaming\foocode"), &[NsisRecord], &there(Kind::Settings), &[stable]);
    assert_eq!(v.veto, Some(Veto::OtherVersion("Foo Code".into())));
}

#[test]
fn an_app_cannot_claim_a_place_for_everyone_by_itself() {
    let item = folder(r"C:\ProgramData\Victim");
    let liar = app("Liar", "", &[]);
    let claim = Claim { trusted: false, ..Claim::new(item.clone(), NsisRecord) };
    let v = judge(&liar, &item, &[claim], &there(Kind::Settings), &World::new(places()));
    assert_eq!((v.rating, v.ticked), (Rating::CheckFirst, false));

    // In the user's own folder the same record is enough.
    let item = folder(r"C:\Users\Ana\AppData\Roaming\Mine");
    let claim = Claim { trusted: false, ..Claim::new(item.clone(), NsisRecord) };
    let v = judge(&liar, &item, &[claim], &there(Kind::Settings), &World::new(places()));
    assert_eq!(v.rating, Rating::Safe);
}

#[test]
fn weak_signs_never_add_up_and_strong_ones_must_differ() {
    let foo = app("Foo", "", &[]);
    let item = folder(r"C:\Users\Ana\AppData\Roaming\Foo");
    let rate = |why: &[Evidence]| decide(&foo, &item, why, &there(Kind::Settings), &[]).rating;
    assert_eq!(rate(&[SimilarName; 9]), Rating::Unknown);
    assert_eq!(rate(&[SimilarName, NameInProgram]), Rating::Unknown);
    assert_eq!(rate(&[StatedByApp]), Rating::CheckFirst);
    assert_eq!(rate(&[StatedByApp, StatedByApp]), Rating::CheckFirst);
    assert_eq!(rate(&[StatedByApp, SimilarName, NameInProgram]), Rating::CheckFirst);
    assert_eq!(rate(&[StatedByApp, ContentsFit]), Rating::Safe);
    // Exactly the app's name is shown, but not ticked without another sign.
    assert_eq!(rate(&[SameName, SimilarName, NameInProgram]), Rating::CheckFirst);
    assert_eq!(rate(&[SameName, MentionsApp]), Rating::Safe);
}

#[test]
fn not_being_able_to_look_is_not_the_same_as_missing() {
    let foo = app("Foo", "", &[]);
    let item = folder(r"C:\ProgramData\Foo");
    for (presence, veto) in [(Presence::Unreadable, Veto::Unreadable), (Presence::Missing, Veto::Gone)] {
        let v = decide(&foo, &item, &[InnoRecord], &Facts { presence, ..Default::default() }, &[]);
        assert_eq!(v.veto, Some(veto));
    }
}

#[test]
fn links_running_apps_shared_files_and_your_work_stop_it() {
    let foo = app("Foo", "", &[]);
    let item = folder(r"C:\ProgramData\Foo");
    let with = |facts: Facts| decide(&foo, &item, &[InnoRecord], &facts, &[]);
    assert_eq!(with(Facts { is_link: true, ..there(Kind::Settings) }).veto, Some(Veto::Link));
    // Shown, so that the user can close it, but not ticked.
    let v = with(Facts { running: Some("foo.exe".into()), ..there(Kind::Program) });
    assert_eq!((v.rating, v.ticked, v.owned), (Rating::CheckFirst, false, true));
    let v = decide(&foo, &item, &[SimilarName], &Facts { running: Some("foo.exe".into()), ..there(Kind::Program) }, &[]);
    assert_eq!((v.rating, v.owned), (Rating::Unknown, false));
    let v = with(Facts { user_file: Some("Thesis.docx".into()), ..there(Kind::Settings) });
    assert_eq!((v.rating, v.ticked), (Rating::YourFiles, false));
    assert_eq!(with(there(Kind::UserWork)).rating, Rating::YourFiles);

    let claim = Claim { shared: true, ..Claim::new(item.clone(), InnoRecord) };
    let v = judge(&foo, &item, &[claim], &there(Kind::Program), &World::new(places()));
    assert_eq!(v.veto, Some(Veto::SharedByInstaller));
}

#[test]
fn registrations_of_two_apps_stay() {
    let foo = app("Foo", "", &[]);
    let class = key(r"HKLM\SOFTWARE\Classes\CLSID\{1}");
    let other = (app("Other", "", &[]), vec![Claim::new(key(r"HKLM\SOFTWARE\Classes\CLSID\{1}\InprocServer32"), MsiRecord)]);
    assert_eq!(decide(&foo, &class, &[PointsIntoApp], &there(Kind::Registration), &[]).rating, Rating::Safe);
    assert_eq!(decide(&foo, &class, &[PointsIntoApp], &there(Kind::Registration), &[other]).veto, Some(Veto::UsedBy("Other".into())));

    let path = Item::Value(RegPath::new(Hive::User, "Environment").unwrap(), "Path".into());
    assert_eq!(decide(&foo, &path, &[NsisRecord], &there(Kind::Registration), &[]).rating, Rating::Keep);
}

#[test]
fn only_shortcuts_are_taken_from_the_desktop_and_start_menu() {
    let foo = app("Foo", "", &[]);
    let rate = |item: Item| decide(&foo, &item, &[PointsIntoApp], &there(Kind::Registration), &[]).rating;
    assert_eq!(rate(Item::File(p(r"C:\Users\Ana\Desktop\Foo.lnk"))), Rating::Safe);
    assert_eq!(rate(Item::File(p(r"C:\Users\Ana\Desktop\Foo.docx"))), Rating::YourFiles);
    assert_eq!(rate(Item::File(p(r"C:\Users\Ana\Desktop\Work\Foo.lnk"))), Rating::YourFiles);
    let menu = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs";
    assert_eq!(rate(Item::File(p(&format!(r"{menu}\Foo\Foo.lnk")))), Rating::Safe);
    assert_eq!(rate(Item::File(p(&format!(r"{menu}\desktop.ini")))), Rating::Keep);
}

#[test]
fn saved_records_survive_being_written_and_read() {
    let all = vec![
        Claim::new(folder(r"C:\ProgramData\Foo"), InnoRecord),
        Claim::new(key(r"HKCU\Software\Foo"), NsisRecord),
        Claim::new(Item::Service("foo".into()), PointsIntoApp),
    ];
    let text = serde_json::to_string(&all).unwrap();
    assert_eq!(serde_json::from_str::<Vec<Claim>>(&text).unwrap(), all);
    assert!(serde_json::from_str::<WinPath>(r#""C:\\a\\..\\b""#).is_err());
}

/// Found in the test lab: apps leave `.foo` keys by the dozen, but `.txt` is Windows'.
#[test]
fn a_file_extension_goes_only_when_nobody_else_is_in_it() {
    let foo = app("Foo", "", &[r"C:\Program Files\Foo"]);
    let end = key(r"HKLM\SOFTWARE\Classes\.foo");
    let ours = Facts { only_own_types: true, ..there(Kind::Registration) };
    assert!(decide(&foo, &end, &[PointsIntoApp], &ours, &[]).ticked);
    assert_eq!(decide(&foo, &end, &[PointsIntoApp], &there(Kind::Registration), &[]).rating, Rating::Keep);
    // Another app that opens the same files.
    let list = RegPath::new(Hive::Machine, r"SOFTWARE\Classes\.foo\OpenWithProgids").unwrap();
    let other = (app("Other", "", &[]), vec![Claim::new(Item::Value(list.clone(), "Other.foo".into()), PointsIntoApp)]);
    assert_eq!(decide(&foo, &end, &[PointsIntoApp], &ours, &[other]).veto, Some(Veto::UsedBy("Other".into())));
    // Its own line in the list may always go.
    assert!(decide(&foo, &Item::Value(list, "Foo.foo".into()), &[PointsIntoApp], &there(Kind::Registration), &[]).ticked);
    // Which type `.jpg` is may have been somebody else's before.
    let default = Item::Value(RegPath::new(Hive::Machine, r"SOFTWARE\Classes\.jpg").unwrap(), String::new());
    assert_eq!(decide(&foo, &default, &[PointsIntoApp], &ours, &[]).rating, Rating::CheckFirst);
    assert_eq!(decide(&foo, &default, &[PointsIntoApp], &there(Kind::Registration), &[]).rating, Rating::Keep);
    // The exception is for file extensions only.
    assert_eq!(decide(&foo, &key(r"HKLM\SOFTWARE\Classes\CLSID"), &[PointsIntoApp], &ours, &[]).rating, Rating::Keep);
}

#[test]
fn what_only_goes_when_empty_stays_when_it_is_not() {
    let foo = app("Foo", "Maker", &[]);
    let rate = |path: &str, is_empty: bool| {
        decide(&foo, &key(path), &[LeftEmpty], &Facts { is_empty, ..there(Kind::Registration) }, &[]).rating
    };
    assert_eq!(rate(r"HKLM\SOFTWARE\Maker", true), Rating::Safe);
    assert_eq!(rate(r"HKLM\SOFTWARE\Maker", false), Rating::Unknown);
    assert_eq!(rate(r"HKLM\SOFTWARE\Microsoft", true), Rating::Keep);
}

#[test]
fn an_empty_place_with_exactly_the_apps_name_may_go() {
    let foo = app("Foo", "", &[]);
    let empty = Facts { is_empty: true, ..there(Kind::Registration) };
    assert!(decide(&foo, &key(r"HKLM\SOFTWARE\Foo"), &[SameName], &empty, &[]).ticked);
    assert!(!decide(&foo, &key(r"HKLM\SOFTWARE\Fooz"), &[SimilarName], &empty, &[]).ticked);
}

/// The exact name and having come with the app are two different signs. The
/// user's own files are still never ticked.
#[test]
fn settings_that_came_with_the_app_are_ticked() {
    let foo = app("Foo", "", &[]);
    let v = |path: &str, facts: &Facts| decide(&foo, &folder(path), &[SameName, CameWithApp], facts, &[]);
    assert!(v(r"C:\Users\Ana\AppData\Roaming\Foo", &there(Kind::Settings)).ticked);
    let mail = Facts { user_file: Some("Inbox.msf".into()), ..there(Kind::Settings) };
    assert_eq!(v(r"C:\Users\Ana\AppData\Roaming\Foo", &mail).rating, Rating::YourFiles);
    assert_eq!(v(r"C:\Users\Ana\Documents\Foo", &there(Kind::Settings)).rating, Rating::YourFiles);
    assert_eq!(decide(&foo, &folder(r"C:\ProgramData\Bar"), &[CameWithApp], &there(Kind::Settings), &[]).ticked, false);
}

/// Found with our made-up apps: letters that the user saved in the program
/// folder were ticked together with the program.
#[test]
fn the_users_files_stay_when_the_program_folder_goes() {
    let foo = app("Foo", "", &[r"C:\FOO"]);
    let facts = Facts { keeps: vec![p(r"C:\FOO\DOCS")], ..there(Kind::Program) };
    let v = decide(&foo, &folder(r"C:\FOO"), &[ProgramFolder], &facts, &[]);
    assert!(v.ticked && v.reasons.concat().contains("Your own files in it stay: DOCS."), "{v:?}");
}

/// Found in the test lab: Thunderbird and Firefox both bring a program called
/// `maintenanceservice.exe`, and its settings were ticked with Thunderbird.
#[test]
fn a_part_that_another_app_of_the_maker_has_too_is_not_ticked() {
    let mail = app("Maker Mail", "Maker", &[r"C:\Program Files\Mail"]);
    let facts = Facts { also_fits: Some("Maker Browser".into()), ..there(Kind::Registration) };
    let rate = |why: &[Evidence]| decide(&mail, &key(r"HKLM\SOFTWARE\Maker\MailService"), why, &facts, &[]).rating;
    assert_eq!(rate(&[SameName, UnderMaker, CameWithApp]), Rating::CheckFirst);
    assert_eq!(rate(&[SameName, UnderMaker, CameWithApp, MsiRecord]), Rating::Safe);
}

/// Windows' own places hold single entries of apps. They may go only when the
/// entry itself leads to the app.
#[test]
fn entries_inside_windows_need_more_than_a_name() {
    let foo = app("Foo", "", &[r"C:\Foo"]);
    let rate = |item: Item, why: &[Evidence]| decide(&foo, &item, why, &there(Kind::Registration), &[]).rating;
    let home = || Item::Value(RegPath::new(Hive::User, "Environment").unwrap(), "FOO_HOME".into());
    assert_eq!(rate(home(), &[PointsIntoApp]), Rating::Safe);
    assert_eq!(rate(home(), &[SameName, NsisRecord]), Rating::Keep);
    let settings = || Item::File(p(r"C:\Windows\FOO.INI"));
    assert_eq!(rate(settings(), &[SameName, MentionsApp]), Rating::Safe);
    assert_eq!(rate(settings(), &[SameName, CameWithApp]), Rating::Keep);
    // A program that nobody knows about could need it.
    assert_eq!(rate(Item::File(p(r"C:\Windows\System32\drivers\foo.sys")), &[GoesWith]), Rating::CheckFirst);
    assert_eq!(rate(Item::File(p(r"C:\Windows\explorer.exe")), &[GoesWith]), Rating::Keep);
    assert_eq!(rate(Item::Task(r"\Microsoft\Windows\Foo".into()), &[PointsIntoApp]), Rating::Safe);
    assert_eq!(rate(Item::Task(r"\Microsoft\Windows\Foo".into()), &[SameName]), Rating::Keep);
}

#[test]
fn a_link_into_the_app_may_go() {
    let foo = app("Foo", "", &[r"C:\Tools\Foo"]);
    let link = Facts { is_link: true, ..there(Kind::Registration) };
    assert!(decide(&foo, &folder(r"C:\Foo"), &[PointsIntoApp], &link, &[]).ticked);
    assert_eq!(decide(&foo, &folder(r"C:\Foo"), &[SameName, CameWithApp], &link, &[]).veto, Some(Veto::Link));
}

/// Something that appeared during an installation may still be somebody else's:
/// a browser, Windows or the user were busy at the same time.
#[test]
fn what_arrived_with_the_app_is_shown_but_never_ticked_for_that_alone() {
    let foo = app("Foo", "Maker", &[r"C:\Program Files\Foo"]);
    let rate = |item: Item, why: &[Evidence]| {
        let v = decide(&foo, &item, why, &there(Kind::Settings), &[]);
        assert_eq!(v.ticked, v.rating == Rating::Safe);
        v.rating
    };
    let odd = || folder(r"C:\Users\Ana\AppData\Roaming\qxv81");
    assert_eq!(rate(odd(), &[SeenArriving]), Rating::CheckFirst);
    // Both only say when it came.
    assert_eq!(rate(odd(), &[SeenArriving, CameWithApp]), Rating::CheckFirst);
    assert_eq!(rate(odd(), &[SeenArriving, SimilarName]), Rating::CheckFirst);
    // The app's whole name in front and the right moment are two signs.
    assert_eq!(rate(odd(), &[SeenArriving, NameStart]), Rating::Safe);
    assert_eq!(rate(odd(), &[SeenArriving, StatedByApp]), Rating::Safe);
    assert_eq!(rate(folder(r"C:\ProgramData\Update"), &[SeenArriving, StatedByApp]), Rating::CheckFirst);
    // Places of Windows, everybody's and the user's stay what they are.
    assert_eq!(rate(key(r"HKLM\SOFTWARE\Classes\.foo"), &[SeenArriving]), Rating::Keep);
    assert_eq!(rate(folder(r"C:\ProgramData\Package Cache"), &[SeenArriving, SameName]), Rating::Keep);
    assert_eq!(rate(folder(r"C:\Windows\Foo"), &[SeenArriving]), Rating::Keep);
    assert_eq!(rate(folder(r"C:\Users\Ana\Documents\Foo"), &[SeenArriving, SameName]), Rating::YourFiles);
    let certificate = r"SOFTWARE\Microsoft\SystemCertificates\ROOT\Certificates";
    assert_eq!(rate(key(&format!(r"HKLM\{certificate}\AB12")), &[SeenArriving]), Rating::CheckFirst);
    assert_eq!(rate(key(&format!(r"HKLM\{certificate}")), &[SeenArriving, SameName]), Rating::Keep);
    // Another installed app is known to use it.
    let bar = app("Bar", "", &[r"C:\Bar"]);
    let world = [(bar, vec![Claim::new(odd(), InnoRecord)])];
    assert_eq!(decide(&foo, &odd(), &[SeenArriving, StatedByApp], &there(Kind::Settings), &world).rating, Rating::Keep);
}

/// Found in the test lab: another browser once wrote its name into `.pdf` too.
#[test]
fn a_file_type_goes_although_others_know_the_extension_but_only_if_it_arrived() {
    let foo = app("Foo", "", &[r"C:\Program Files\Foo"]);
    let end = || RegPath::new(Hive::Machine, r"SOFTWARE\Classes\.pdf").unwrap();
    let default = Item::Value(end(), String::new());
    let dead = || Facts { only_own_types: true, leads_nowhere: true, ..there(Kind::Registration) };
    let browser = |evidence| [(app("Browser", "", &[r"C:\Browser"]), vec![Claim::new(Item::Key(end()), evidence)])];
    assert!(decide(&foo, &default, &[PointsIntoApp, SeenArriving], &dead(), &browser(NsisRecord)).ticked);
    // An archiver had taken `.zip` from another program. Even when its type is gone,
    // the entry is older than the app.
    assert_eq!(decide(&foo, &default, &[PointsIntoApp], &dead(), &browser(NsisRecord)).rating, Rating::CheckFirst);
    assert_eq!(decide(&foo, &default, &[PointsIntoApp], &there(Kind::Registration), &browser(NsisRecord)).rating, Rating::Keep, "it names another app's type");
    assert_eq!(decide(&foo, &default, &[PointsIntoApp], &dead(), &browser(PointsIntoApp)).rating, Rating::Keep, "the browser is in it now");
    let line = Item::Value(RegPath::new(Hive::Machine, r"SOFTWARE\Classes\.pdf\OpenWithProgids").unwrap(), "Shared.pdf".into());
    let both = [(app("Browser", "", &[r"C:\Browser"]), vec![Claim::new(line.clone(), NsisRecord)])];
    assert_eq!(decide(&foo, &line, &[PointsIntoApp], &there(Kind::Registration), &both).rating, Rating::Keep, "both use this type");
}

#[test]
fn helper_packages_go_with_their_app_only() {
    let foo = app("Foo", "", &[r"C:\Program Files\Foo"]);
    let package = |name: &str| Item::Package(name.into());
    let ours = || package("Foo.Menu_1.0.0.0_neutral__2247w0b46hfww");
    assert!(decide(&foo, &ours(), &[PointsIntoApp], &there(Kind::Registration), &[]).ticked);
    assert!(!decide(&foo, &ours(), &[SameName], &there(Kind::Registration), &[]).ticked, "a name is not enough");
    let other = [(app("Bar", "", &[r"C:\Program Files\Foo\Bar"]), vec![Claim::new(ours(), PointsIntoApp)])];
    assert_eq!(decide(&foo, &ours(), &[PointsIntoApp], &there(Kind::Registration), &other).rating, Rating::Keep);
    let windows = package("Windows.Thing_1.0.0.0_neutral__cw5n1h2txyewy");
    assert_eq!(decide(&foo, &windows, &[PointsIntoApp], &there(Kind::Registration), &[]).rating, Rating::Keep);
}

/// Nobody can miss what was not there before and is of no use any more.
#[test]
fn what_arrived_and_serves_nobody_is_ticked() {
    let foo = app("Foo", "Maker Ltd.", &[r"C:\Program Files\Foo"]);
    let ticked = |item: Item, why: &[Evidence], facts: Facts| decide(&foo, &item, why, &facts, &[]).ticked;
    let extension = || Item::Value(RegPath::new(Hive::Machine, r"SOFTWARE\Classes\.foo").unwrap(), String::new());
    let own = || Facts { only_own_types: true, ..there(Kind::Registration) };
    assert!(ticked(extension(), &[SeenArriving], own()) && ticked(key(r"HKLM\SOFTWARE\Classes\.foo"), &[SeenArriving], own()));
    assert!(!ticked(extension(), &[PointsIntoApp], own()), "another app may have been set here before");
    // The place for the preview of such files. Only one app can have it.
    let preview = || key(r"HKLM\SOFTWARE\Classes\.foo\ShellEx\{8895b1c6-b41f-4c1c-a562-0d564250836f}");
    assert!(ticked(preview(), &[PointsIntoApp, SeenArriving], there(Kind::Registration)));
    assert!(!ticked(preview(), &[PointsIntoApp], there(Kind::Registration)), "another app may have been set here before");
    let list = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{1}\Count";
    let history = || Item::Value(RegPath::new(Hive::User, list).unwrap(), "x".into());
    let gone = || Facts { leads_nowhere: true, ..there(Kind::Trace) };
    assert!(ticked(history(), &[SeenArriving], gone()) && !ticked(history(), &[SeenArriving], there(Kind::Trace)));
    // It came with another app, and this one only added its line.
    let first = [(app("Bar", "", &[r"C:\Bar"]), vec![Claim::new(key(r"HKLM\SOFTWARE\Classes\.foo"), SeenArriving)])];
    let line = Item::Value(RegPath::new(Hive::Machine, r"SOFTWARE\Classes\.foo\OpenWithProgids").unwrap(), "Foo.Document".into());
    assert!(decide(&foo, &line, &[PointsIntoApp], &there(Kind::Registration), &first).ticked);
    let empty = || Facts { is_empty: true, ..there(Kind::Settings) };
    let links = r"HKLM\SOFTWARE\Microsoft\Windows\Shell\Associations\UrlAssociations";
    for entry in [r"HKCU\Software\Classes\callto", r"HKLM\SOFTWARE\Classes\mailto", r"HKCU\Software\Clients\FooPhone", r"HKLM\SOFTWARE\Policies\Foo", r"HKLM\SOFTWARE\Classes\MIME\Database\Content Type\application/x-foo", format!(r"{links}\mailto").as_str()] {
        assert!(ticked(key(entry), &[SeenArriving], empty()), "{entry}");
        assert!(!ticked(key(entry), &[SeenArriving], there(Kind::Settings)), "{entry} holds something");
        assert!(!ticked(key(entry), &[SimilarName], empty()), "{entry} was there before");
    }
    assert!(ticked(key(r"HKLM\SOFTWARE\Classes\AppID\{1f78dcd5-b6e1-4d29-a5ac-4e9c1e6c1a11}"), &[SeenArriving], empty()));
    // These hold everybody's entries.
    for list in [r"HKCU\Software\Classes\CLSID", r"HKCU\Software\Classes\Applications", r"HKCU\Software\Clients\Mail", r"HKLM\SOFTWARE\Classes\http"] {
        assert!(!ticked(key(list), &[SeenArriving], empty()), "{list}");
    }
    assert!(ticked(folder(r"C:\ProgramData\Maker"), &[SeenArriving], empty()) && ticked(key(r"HKCU\Software\Maker"), &[SeenArriving], empty()));
    assert!(!ticked(folder(r"C:\ProgramData\Maker"), &[SeenArriving], there(Kind::Settings)));
    assert!(!ticked(folder(r"C:\Work"), &[SeenArriving], empty()), "the user may have just made it");
    let left = || there(Kind::Unknown);
    assert!(ticked(folder(r"C:\ProgramData\Foo-crashes"), &[SeenArriving, NameStart], left()));
    // A library in Windows' folder may be in use by anybody, but drivers have a list.
    let (driver, library) = (|| Item::File(p(r"C:\Windows\System32\drivers\foo.sys")), Item::File(p(r"C:\Windows\System32\foo.dll")));
    assert!(ticked(driver(), &[SeenArriving, GoesWith], left()) && !ticked(driver(), &[GoesWith], left()));
    assert!(!ticked(library, &[SeenArriving, GoesWith], left()));
    for (kind, may_show) in [("FooPhone", true), ("Mail", false), ("IM", false)] {
        let v = decide(&foo, &key(&format!(r"HKLM\SOFTWARE\Clients\{kind}")), &[SeenArriving], &left(), &[]);
        assert_eq!((v.rating == Rating::CheckFirst, v.ticked), (may_show, false), "{kind}");
    }
}

/// Five more things that nobody can miss, each beside its opposite.
#[test]
fn what_arrived_and_is_junk_is_ticked() {
    let foo = app("Foo", "Maker Ltd.", &[r"C:\Program Files\Foo"]);
    let ticked = |item: Item, why: &[Evidence], facts: Facts| decide(&foo, &item, why, &facts, &[]).ticked;
    let (empty, full) = (|| Facts { is_empty: true, ..there(Kind::Settings) }, || there(Kind::Settings));
    let file = |path: &str| Item::File(p(path));
    let data = r"C:\Users\Ana\AppData";
    // Empty, in a place that is only for programs.
    for item in [
        folder(&format!(r"{data}\Roaming\odd.com")), folder(r"C:\Users\Ana\.odd"), key(r"HKCU\Software\Odd"), key(r"HKCU\Software\Mozilla\NativeMessagingHosts"),
        key(r"HKLM\SOFTWARE\Classes\.jpg\OpenWithList"), key(r"HKCU\Software\Classes\*"), key(r"HKCU\Software\Classes\Directory"),
    ] {
        assert!(ticked(item.clone(), &[SeenArriving], empty()), "{item}");
        assert!(!ticked(item.clone(), &[SeenArriving], full()), "{item} holds something");
        assert!(!ticked(item.clone(), &[SimilarName], empty()), "{item} was there before");
    }
    for item in [
        folder(r"C:\Users\Ana\New folder"), folder(r"C:\Users\Ana\Documents\Odd"), key(r"HKLM\SOFTWARE\Classes\*"), key(r"HKLM\SOFTWARE\Classes\Directory"),
        key(r"HKLM\SOFTWARE\Classes\.jpg\shell\open"), key(r"HKCU\Software\Microsoft\Odd"), folder(&format!(r"{data}\Local\Packages")),
    ] {
        assert!(!ticked(item.clone(), &[SeenArriving], empty()), "{item}");
    }
    // Made again by any program that needs it.
    for item in [folder(&format!(r"{data}\Local\fontconfig")), folder(r"C:\Users\Ana\.dbus-keyrings"), folder(&format!(r"{data}\Local\gegl-0.4")), key(r"HKCU\Software\QtProject")] {
        assert!(ticked(item.clone(), &[SeenArriving], full()) && !ticked(item.clone(), &[SimilarName], full()), "{item}");
    }
    assert!(!ticked(folder(r"C:\ProgramData\Bar\fontconfig"), &[SeenArriving], full()), "somebody's own");
    // Temporary files: those of an installer, and others that are not in use.
    let temp = |name: &str| folder(&format!(r"{data}\Local\Temp\{name}"));
    let rests = || Facts { rests: true, ..there(Kind::Cache) };
    assert!(ticked(temp("is-1FCLA.tmp"), &[SeenArriving], full()) && !ticked(temp("is-1FCLA.tmp"), &[SimilarName], rests()));
    assert!(ticked(temp("odd"), &[SeenArriving], rests()) && !ticked(temp("odd"), &[SeenArriving], full()));
    let written = Facts { user_file: Some("letter.docx".into()), ..rests() };
    assert!(!ticked(temp("odd"), &[SeenArriving], written));
    assert!(!ticked(file(&format!(r"{data}\Roaming\is-1FCLA.tmp")), &[SeenArriving], rests()), "not in the folder for temporary files");
}

#[test]
fn the_makers_name_and_the_right_moment() {
    let foo = app("Foo", "Maker, Inc.", &[r"C:\Program Files\Foo"]);
    let holds = || Facts { holds_others: Some("odd.ini".into()), ..there(Kind::Settings) };
    let ticked = |path: &str, why: &[Evidence]| decide(&foo, &folder(path), why, &holds(), &[]).ticked;
    assert!(ticked(r"C:\ProgramData\Maker", &[SeenArriving, MakersName]));
    assert!(!ticked(r"C:\ProgramData\Maker", &[SeenArriving]) && !ticked(r"C:\ProgramData\Maker", &[MakersName]));
    assert!(!ticked(r"C:\Program Files\Maker", &[SeenArriving, MakersName]), "a program without an entry may be in it");
    assert!(!ticked(r"C:\Program Files\Common Files\Maker", &[SeenArriving, MakersName]));
}

#[test]
fn a_general_name_inside_a_folder_that_is_certain() {
    let foo = app("Foo", "Maker", &[r"C:\Program Files\Foo"]);
    let ticked = |outer: &str, why: &[Evidence]| {
        let world = World::new(places());
        let claims: Vec<Claim> = why.iter().map(|e| Claim::new(folder(outer), *e)).collect();
        judge(&foo, &folder(&format!(r"{outer}\Cache")), &claims, &there(Kind::Cache), &world).ticked
    };
    assert!(ticked(r"C:\ProgramData\Foo", &[SameName, SeenArriving]) && !ticked(r"C:\ProgramData\Foo", &[SameName]));
    assert!(!ticked(r"C:\ProgramData\Foo", &[CameWithApp, SeenArriving]), "both only say when it came");
    assert!(!ticked(r"C:\ProgramData\Update", &[StatedByApp, SeenArriving]), "the outer name says nothing either");
}

#[test]
fn a_locked_key_is_shown_when_we_saw_it_come() {
    let foo = app("Foo", "Maker", &[]);
    let locked = Facts { presence: Presence::Unreadable, ..Default::default() };
    let rate = |item: Item, why: &[Evidence]| decide(&foo, &item, why, &locked, &[]).rating;
    assert_eq!(rate(key(r"HKLM\SOFTWARE\Foo"), &[SeenArriving, SameName]), Rating::CheckFirst);
    assert_eq!(rate(key(r"HKLM\SOFTWARE\Foo"), &[SameName, UnderMaker, MsiRecord]), Rating::Keep);
    assert_eq!(rate(folder(r"C:\ProgramData\Foo"), &[SeenArriving, SameName]), Rating::Keep);
}

#[test]
fn makers_and_beginnings_of_names() {
    let foo = app("Foo", "Maker", &[]);
    let ticked = |path: &str, why: &[Evidence]| decide(&foo, &folder(path), why, &there(Kind::Settings), &[]).ticked;
    assert!(ticked(r"C:\ProgramData\Maker\Foo", &[SameName, UnderMaker]));
    assert!(ticked(r"C:\ProgramData\Odd Name", &[SameMaker, CameWithApp]));
    assert!(!ticked(r"C:\ProgramData\Odd Name", &[SameMaker]));
    let v = decide(&foo, &folder(r"C:\ProgramData\Foo-crashes"), &[NameStart, CameWithApp], &there(Kind::Settings), &[]);
    assert_eq!((v.rating, v.ticked), (Rating::CheckFirst, false));
    assert_eq!(decide(&foo, &folder(r"C:\ProgramData\Foo-crashes"), &[NameStart], &there(Kind::Settings), &[]).rating, Rating::Unknown);
}
