//! Made-up apps, and every page as it was drawn. Only for pictures, so that they
//! can be compared with the drawings. The numbers are those of the drawings.
use crate::from_list::Plan;
use crate::look::Logo;
use crate::shell::Shell;
use crate::small::{Page, Small};
use crate::state::*;
use engine::details::{Start, Switch};
use engine::carry::{self, Carried, Planned};
use engine::review::Sign;
use engine::updates::{Step, Update, Updates};
use engine::{Again, App, Choice, Day, Group, Line, Origin, Section, Sort};
use gpui::Context;
use gpui_winui::icons::{Glyph, glyphs};
use rules::{Hive, Item, RegPath, WinPath};
use std::rc::Rc;

/// 27 December 2026, 09:30.
pub const NOW: u64 = 1_798_363_800;
const MB: u64 = 1 << 20;

fn mb(size: f64) -> u64 {
    (size * MB as f64) as u64
}

fn day(y: i32, m: u32, d: u32) -> Day {
    Day::new(y, m, d).expect("a real day")
}

type Made = (&'static str, &'static str, Origin, (i32, u32, u32), f64, (i32, u32, u32), (u32, u32, Glyph));

const APPS: [Made; 12] = [
    ("Cobalt Sync", "Cobalt Cloud", Origin::Store, (2026, 10, 3), 183.5, (2026, 12, 26), (0x2AA5C8, 0x0E6F96, glyphs::CLOUD)),
    ("Drift Racer", "Apex Games", Origin::Steam, (2025, 12, 21), 19046.4, (2026, 1, 14), (0xFF6B57, 0xC9261B, glyphs::GAME)),
    ("Ember Chat", "Ember Inc.", Origin::Website, (2026, 12, 14), 402.1, (2026, 12, 27), (0xF2559D, 0xB31E6B, glyphs::MESSAGE)),
    ("Forge Code", "Forge Tools", Origin::Winget, (2026, 12, 2), 612.3, (2026, 12, 25), (0x3C4A63, 0x1B2436, glyphs::CODE)),
    ("Harbor Mail", "Harbor Software", Origin::Preinstalled, (2026, 3, 30), 214.8, (2026, 12, 20), (0x2F9BFF, 0x0B57C9, glyphs::MAIL)),
    ("Kestrel VPN", "Kestrel Networks", Origin::Website, (2026, 8, 8), 88.7, (2026, 12, 22), (0x2FBF7A, 0x0C7A4A, glyphs::SHIELD)),
    ("Lumen Player", "Lumen Project", Origin::Store, (2026, 6, 17), 148.0, (2026, 12, 19), (0xFF8A3D, 0xD94F0E, glyphs::PLAY)),
    ("Nimbus Recorder", "Nimbus Labs", Origin::Winget, (2026, 11, 12), 371.4, (2026, 12, 26), (0x7A5CFF, 0x4A2BD0, glyphs::VIDEO)),
    ("Orbit 3D", "Orbit Foundation", Origin::Epic, (2026, 5, 5), 1126.4, (2026, 6, 11), (0x7C879B, 0x4B5568, glyphs::GLOBE)),
    ("Palette Studio", "Palette Arts", Origin::Website, (2026, 9, 19), 2355.2, (2026, 9, 21), (0xB45CF0, 0x7A2BB8, glyphs::COLOR)),
    ("Pixel Viewer", "Pixel Viewer Team", Origin::Preinstalled, (2026, 2, 26), 42.6, (2026, 12, 23), (0x3FA84A, 0x1C7030, glyphs::PICTURE)),
    ("Quill Notes", "Quill Works", Origin::Preinstalled, (2026, 9, 28), 96.2, (2026, 12, 24), (0xFFB938, 0xE08A00, glyphs::EDIT)),
];

/// In MB, what they keep outside of their own folder.
fn data(name: &str) -> f64 {
    match name {
        "Cobalt Sync" => 64.2,
        "Drift Racer" => 512.6,
        "Ember Chat" => 1331.2,
        "Forge Code" => 846.9,
        "Harbor Mail" => 238.1,
        "Lumen Player" => 3.4,
        "Nimbus Recorder" => 128.4,
        "Orbit 3D" => 22.7,
        "Palette Studio" => 694.3,
        "Quill Notes" => 11.8,
        _ => 0.,
    }
}

fn drawn((from, to, glyph): (u32, u32, Glyph)) -> Logo {
    Logo::Drawn { from, to, glyph }
}

fn fill(shell: &mut Shell) {
    let app = |(name, maker, origin, installed, size, used, _): &Made| App {
        id: (*name).into(),
        name: (*name).into(),
        maker: (*maker).into(),
        version: "6.2.1".into(),
        origin: *origin,
        installed: Some(day(installed.0, installed.1, installed.2)),
        used: Some(day(used.0, used.1, used.2)),
        size: Some(mb(*size)),
        data: Some(mb(data(name))),
        loss: match *name {
            "Harbor Mail" => Some("Added by the maker of the PC. Nothing in Windows needs it.".into()),
            "Quill Notes" => Some("Notes that are saved only on this PC would go too.".into()),
            "Pixel Viewer" => Some("Opens your photos now. You need another app for that.".into()),
            _ => None,
        },
    };
    shell.apps = Apps { all: Rc::new(APPS.iter().map(app).collect()), is_read: true, ..Default::default() };
    shell.apps.logos = APPS.iter().map(|a| (a.0.to_string(), drawn(a.6))).collect();
    shell.settings.looks_for_updates = true;
    let update = |id: &str, from: &str, to: &str| Update { app_id: id.into(), package: "Made.Up".into(), from: from.into(), to: to.into(), listed: "6.2.1".into() };
    let found = vec![update("Forge Code", "3.4.0", "3.5.1"), update("Nimbus Recorder", "6.2.1", "6.3.0"), update("Palette Studio", "12.1", "12.2")];
    // On the day of the drawings, at 09:12.
    shell.news = News { known: Updates::of(NOW - 18 * 60, found), ..Default::default() };
    let gone: [(&str, (u32, u32, Glyph)); 6] = [
        ("Tandem Radio", (0x19B39A, 0x0B7C6C, glyphs::RADIO_BULLET)),
        ("Vault Keys", (0x5B6B86, 0x36435B, glyphs::LOCK)),
        ("Day Planner", (0xFF5A7A, 0xD1264F, glyphs::CALENDAR)),
        ("Reef Maps", (0x35B36B, 0x127A3F, glyphs::MAP_PIN)),
        ("Frame Shop", (0xE667C0, 0x8E3CE0, glyphs::PICTURE)),
        ("Abacus", (0x5A8BFF, 0x2F4FD6, glyphs::CALCULATOR)),
    ];
    shell.apps.logos.extend(gone.map(|(app, picture)| (app.to_string(), drawn(picture))));
    let wait = |app: &'static str, items, size, since| Waiting { id: app.into(), app: app.into(), items, bytes: mb(size), since, left: None };
    shell.waiting = vec![wait("Tandem Radio", 14, 48.2, NOW - 18 * 60), wait("Vault Keys", 6, 3.1, NOW - 86_400), wait("Day Planner", 9, 112.6, NOW - 5 * 86_400)];
    let past = |days: u64, app: &str, items, size, stayed, fate, has_source: bool| Past {
        number: NOW - days * 86_400,
        app: app.into(),
        app_id: app.into(),
        items,
        bytes: mb(size),
        stayed,
        fate,
        again: has_source.then(|| engine::Again::Winget("Made.Up".into())),
        needs_admin: false,
        is_reset: false,
    };
    shell.history = vec![
        past(0, "Nimbus Recorder", 31, 226.8, 0, Fate::Kept, true),
        past(9, "Reef Maps", 12, 64.0, 0, Fate::Kept, true),
        past(18, "Frame Shop", 58, 931.5, 2, Fate::Kept, false),
        past(24, "Quill Notes", 8, 5.2, 0, Fate::BroughtBack(day(2026, 12, 4)), false),
        Past { is_reset: true, ..past(26, "Kestrel VPN", 9, 12.4, 0, Fate::Kept, true) },
        past(37, "Abacus", 15, 38.1, 0, Fate::Deleted(day(2026, 12, 21)), false),
    ];
}

/// The list from another PC.
fn plan() -> Plan {
    let app = |name: &str, website: Option<&str>, again: Option<Again>| {
        let made = APPS.iter().find(|a| a.0 == name).expect("a made-up app");
        Planned { name: name.into(), maker: made.1.into(), origin: made.2, again, website: website.map(Into::into) }
    };
    let winget = |name, package: &str| app(name, None, Some(Again::Winget(package.into())));
    let store = |name, family: &str| app(name, None, Some(Again::Store(family.into())));
    let list = Carried {
        name: "My apps, 27 December".into(),
        all: 9,
        here: 3,
        easy: vec![winget("Forge Code", "ForgeTools.ForgeCode"), winget("Nimbus Recorder", "NimbusLabs.Nimbus"), store("Cobalt Sync", "x_y"), store("Lumen Player", "x_z")],
        yourself: vec![app("Palette Studio", Some("https://palette.example"), None), app("Drift Racer", None, Some(Again::Steam(1)))],
    };
    Plan::new(Ok(list), 0)
}

fn details(id: &str) -> Details {
    Details {
        id: id.into(),
        data: Some(mb(226.8)),
        starts: vec![Start {
            name: "Nimbus Recorder".into(),
            is_on: true,
            switch: Switch::Store { key: RegPath::new(Hive::User, "Made up").expect("a key") },
        }],
        services: vec![("Nimbus Update Service".into(), true)],
        came_along: vec![("Nimbus Updater".into(), mb(14.2))],
        is_well_known: true,
        can_change: true,
        can_install_again: true,
        can_reset: true,
    }
}

fn folder(path: &str) -> Item {
    Item::Folder(WinPath::parse(path).expect("a full path"))
}

fn value(key: &str, name: &str) -> Item {
    Item::Value(RegPath::new(Hive::User, key).expect("a key"), name.into())
}

fn line(item: Item, sort: Sort, name: &str, why: &str, size: f64, ticked: bool) -> Line {
    let signs = vec![Sign { is_for: ticked, text: why.into() }];
    Line { item, sort, name: name.into(), why: why.into(), signs, bytes: mb(size), ticked, may_go: true, can_come_back: true }
}

fn many(sort: Sort, count: usize, size: f64, place: &str) -> Vec<Line> {
    (0..count).map(|i| {
        let item = if sort == Sort::Entries { value(&format!(r"Software\Nimbus Labs\{i}"), "x") } else { folder(&format!(r"C:\{place}\{i}")) };
        line(item, sort, &format!(r"{place}\{i}"), "It has exactly the app's name.", if i == 0 { size } else { 0. }, true)
    }).collect()
}

fn nimbus() -> Section {
    let program = vec![
        line(folder(r"C:\Program Files\Nimbus Recorder"), Sort::Program, r"C:\Program Files\Nimbus Recorder", "This is the folder the app was installed in.", 97.4, true),
        line(folder(r"C:\ProgramData\Nimbus Recorder"), Sort::Program, r"C:\ProgramData\Nimbus Recorder", "The app's installer recorded that it created this.", 20.8, true),
        line(folder(r"C:\Program Files\Common Files\Nimbus\codecs"), Sort::Program, r"Common Files\Nimbus\codecs", "Its files are signed by the app's publisher.", 0.7, true),
        line(Item::File(WinPath::parse(r"C:\ProgramData\Nimbus Recorder.log").expect("a full path")), Sort::Program, "Nimbus Recorder.log", "It has exactly the app's name.", 0.1, true),
    ];
    let mut shortcuts = many(Sort::Shortcuts, 3, 0., "Start menu");
    shortcuts[2].name = "Desktop: Nimbus Recorder".into();
    let mut maker = line(folder(r"C:\Users\Ana\AppData\Roaming\Nimbus Labs"), Sort::Settings, r"AppData\Roaming\Nimbus Labs", "Other apps from the same maker may use it.", 17.9, false);
    maker.signs = vec![
        Sign { is_for: true, text: "It is filed under its maker's name.".into() },
        Sign { is_for: true, text: "The app was using this folder while it ran.".into() },
        Sign { is_for: false, text: "Other apps from the same maker may use it.".into() },
    ];
    let temp = line(folder(r"C:\Users\Ana\AppData\Local\nrec-temp"), Sort::Settings, r"AppData\Local\nrec-temp", "There is only one sign, so please check it.", 0.4, false);
    let mut video = line(folder(r"C:\Users\Ana\Videos\Nimbus Recordings"), Sort::Program, r"Videos\Nimbus Recordings", "It holds files that look like yours, such as Holiday.mp4.", 1433.6, false);
    video.may_go = false;
    let mut unknown = many(Sort::Program, 3, 1.4, "ProgramData");
    unknown.iter_mut().for_each(|l| (l.may_go, l.ticked) = (false, false));
    Section {
        id: "Nimbus Recorder".into(),
        app: "Nimbus Recorder".into(),
        safe: vec![
            Group { sort: Sort::Program, lines: program },
            Group { sort: Sort::Settings, lines: many(Sort::Settings, 6, 62.6, r"AppData\Roaming\Nimbus") },
            Group { sort: Sort::Cache, lines: many(Sort::Cache, 5, 45.2, r"AppData\Local\Nimbus") },
            Group { sort: Sort::Shortcuts, lines: shortcuts },
            Group { sort: Sort::Startup, lines: many(Sort::Startup, 2, 0., "Startup") },
            Group { sort: Sort::Entries, lines: many(Sort::Entries, 11, 0., "Entries") },
        ],
        check: vec![maker, temp],
        yours: vec![video],
        unknown,
        related: vec![],
    }
}

fn small(app: &str, groups: &[(Sort, usize, f64)]) -> Section {
    let safe = groups.iter().map(|(sort, n, size)| Group { sort: *sort, lines: many(*sort, *n, *size, &format!("{app} {}", sort.name())) }).collect();
    Section { id: app.into(), app: app.into(), safe, ..Default::default() }
}

pub fn flow(stage: Stage, sections: Vec<Section>) -> Flow {
    let mut flow = Flow::new(Route::Apps, "Nimbus Recorder".into(), vec!["Nimbus Recorder".into()], stage);
    (flow.choice, flow.sections) = (Choice::suggested(&sections, false), sections);
    flow
}

fn three() -> Vec<Section> {
    vec![
        small("Drift Racer", &[(Sort::Program, 3, 2150.4), (Sort::Entries, 2, 0.)]),
        small("Harbor Mail", &[(Sort::Settings, 4, 36.0), (Sort::Cache, 6, 28.4)]),
        small("Pixel Viewer", &[(Sort::Shortcuts, 1, 0.)]),
    ]
}

/// The name of each picture, the size of the window, and whether it is dark.
pub const SCREENS: &[(&str, (f32, f32), bool)] = &[
    ("01-apps", (1120., 740.), false),
    ("02-details", (1120., 740.), false),
    ("02-details-dark", (1120., 740.), true),
    ("03-confirm", (1120., 740.), false),
    ("04-counting", (1120., 740.), false),
    ("06-several", (1120., 740.), false),
    ("07-nothing-found", (1120., 740.), false),
    ("08-leftovers", (1120., 740.), false),
    ("09-leftovers-empty", (1120., 740.), false),
    ("10-older-apps", (1120., 740.), false),
    ("11-history", (1120., 740.), false),
    ("12-free-space", (1120., 740.), false),
    ("13-settings", (1120., 1000.), false),
    ("14-welcome", (1120., 740.), false),
    ("15-sources", (1120., 740.), false),
    ("16-unused", (1120., 740.), false),
    ("17-preinstalled", (1120., 740.), false),
    ("18-updates", (1120., 740.), false),
    ("18b-turn-on", (1120., 740.), false),
    ("18c-updating", (1120., 740.), false),
    ("18d-up-to-date", (1120., 740.), false),
    ("19-menu", (1120., 740.), false),
    ("19b-reset", (1120., 740.), false),
    ("20-uninstalling", (1120., 740.), false),
    ("21-review", (1120., 1000.), false),
    ("21-review-dark", (1120., 740.), true),
    ("21b-review-open", (1120., 1000.), false),
    ("23-why", (1120., 1000.), false),
    ("24-removing", (1120., 740.), false),
    ("25-done", (1120., 740.), false),
    ("26-some-stayed", (1120., 740.), false),
    ("27-permission", (1120., 740.), false),
    ("28-nothing-left", (1120., 740.), false),
    ("29-still-installed", (1120., 740.), false),
    ("29b-failed", (1120., 740.), false),
    ("30-no-uninstaller", (1120., 740.), false),
    ("31-restart", (1120., 740.), false),
    ("32-confirm-several", (1120., 740.), false),
    ("33-queue", (1120., 740.), false),
    ("34-review-several", (1120., 740.), false),
    ("34b-one-gone", (1120., 740.), false),
    ("35-from-a-list", (1120., 740.), false),
    ("35b-installing", (1120., 740.), false),
    ("35c-no-list", (1120., 740.), false),
    ("35-narrow-list", (500., 700.), false),
    ("18-narrow-updates", (500., 700.), false),
    ("57-medium", (800., 700.), false),
    ("58-narrow", (500., 700.), false),
    ("59-narrow-details", (500., 700.), false),
    // Text as large as Windows' own setting makes it, in percent.
    ("01-text-150", (1120., 740.), false),
    ("01-text-225", (1120., 740.), false),
    ("02-text-225", (1120., 900.), false),
    ("13-text-225", (1120., 1000.), false),
    ("18-text-225", (1120., 740.), false),
    ("21-text-150", (1120., 1000.), false),
    ("21-text-225", (1120., 1000.), false),
    ("35-text-225", (1120., 900.), false),
];

/// The size of the text in a picture, by the end of its name.
pub fn text_scale(name: &str) -> f32 {
    name.split_once("-text-").and_then(|(_, percent)| percent.parse::<f32>().ok()).map_or(1., |p| p / 100.)
}

/// Puts the window into the state of this drawing.
pub fn show(name: &str, shell: &mut Shell, cx: &mut Context<Shell>) {
    fill(shell);
    (shell.route, shell.over, shell.flow, shell.nav_open) = (Route::Apps, None, None, None);
    shell.back.clear();
    let until = day(2027, 1, 26);
    let set = |shell: &mut Shell, flow: Flow| {
        (shell.route, shell.flow) = (Route::Flow, Some(flow));
        shell.back = vec![Route::Apps];
    };
    let ending = |shell: &mut Shell, stage: Stage| set(shell, flow(stage, vec![]));
    let pick = |shell: &mut Shell| shell.apps.picked = ["Drift Racer", "Harbor Mail", "Pixel Viewer"].map(String::from).into();
    match name.split('-').next().unwrap_or(name) {
        "02" | "59" => shell.apps.open = Some(details("Nimbus Recorder")),
        "03" => (shell.apps.open, shell.over) = (Some(details("Nimbus Recorder")), Some(Over::ConfirmUninstall)),
        "19" => (shell.apps.open, shell.over) = (Some(details("Nimbus Recorder")), Some(Over::AppMenu)),
        "19b" => (shell.apps.open, shell.over) = (Some(details("Nimbus Recorder")), Some(Over::ConfirmReset)),
        "18" => {
            shell.apps.view = View::Updates;
            if name == "18-updates" {
                shell.over = Some(Over::UpdateMenu("Forge Code".into()));
            }
        }
        "18b" => (shell.apps.view, shell.settings.looks_for_updates) = (View::Updates, false),
        "18c" => {
            shell.apps.view = View::Updates;
            shell.news.doing = [
                ("Forge Code".into(), Doing::At(Step::Downloading(0.45))),
                ("Nimbus Recorder".into(), Doing::At(Step::Waiting)),
                ("Palette Studio".into(), Doing::Failed("Its installer ended with the number 5.".into())),
            ]
            .into();
        }
        "18d" => (shell.apps.view, shell.news.known) = (View::Updates, Updates::of(NOW - 18 * 60, vec![])),
        "35" => {
            shell.plan = Some(plan());
            (shell.route, shell.back) = (Route::FromList, vec![Route::Settings]);
        }
        "35b" => {
            let mut plan = plan();
            plan.is_at_work = true;
            plan.doing = vec![Doing::Done { needs_restart: false }, Doing::At(Step::Installing), Doing::Failed("The Store does not have it any more.".into()), Doing::At(Step::Waiting)];
            shell.plan = Some(plan);
            (shell.route, shell.back) = (Route::FromList, vec![Route::Settings]);
        }
        "35c" => {
            shell.plan = Some(Plan::new(Err(carry::NOT_A_LIST.into()), 0));
            (shell.route, shell.back) = (Route::FromList, vec![Route::Settings]);
        }
        "04" => {
            let apps = shell.apps.all.iter().enumerate().map(|(i, a)| App { size: a.size.filter(|_| i < 3), data: None, ..a.clone() });
            shell.apps.all = Rc::new(apps.collect());
        }
        "06" => {
            shell.apps.is_choosing = true;
            pick(shell);
        }
        "07" => shell.apps.needle = "vault".into(),
        "08" => shell.route = Route::Leftovers,
        "09" => {
            shell.route = Route::Leftovers;
            shell.waiting.clear();
        }
        "10" => {
            let link = |item, name: &str, why| line(item, Sort::DeadLinks, name, why, 0., true);
            let links = vec![
                link(folder(r"C:\ProgramData\Start Menu\Paper Lamp"), "Start menu: Paper Lamp", rules::LINK_GONE[0]),
                link(value(r"Software\Run", "Lamp Helper"), "Starts with Windows: Lamp Helper", rules::LINK_GONE[1]),
                link(value(r"Software\Classes", "Old Viewer"), "Open with: Old Viewer", rules::LINK_GONE[2]),
            ];
            let check = vec![
                line(folder(r"C:\Users\Ana\AppData\Local\OldViewer"), Sort::Settings, r"AppData\Local\OldViewer", "Its program is gone, and nothing has changed in it since March.", 112.6, false),
                line(folder(r"C:\ProgramData\Paper Lamp"), Sort::Program, r"C:\ProgramData\Paper Lamp", "Its program is gone, and nothing has changed in it since May.", 48.2, false),
            ];
            let section = Section { id: "older apps".into(), app: "Older apps".into(), safe: vec![Group { sort: Sort::DeadLinks, lines: links }], check, ..Default::default() };
            let mut f = flow(Stage::Review, vec![section]);
            (f.from, f.name, f.is_older) = (Route::Leftovers, "Older apps".into(), true);
            f.open.insert((0, Sort::DeadLinks));
            set(shell, f);
        }
        "11" => shell.route = Route::History,
        "12" => (shell.route, shell.over) = (Route::History, Some(Over::FreeSpace)),
        "13" => shell.route = Route::Settings,
        "14" => shell.route = Route::Welcome,
        "15" => shell.apps.sources = [Origin::Steam, Origin::Epic].into(),
        "16" => shell.apps.view = View::Unused,
        "17" => shell.apps.view = View::Preinstalled,
        "29b" => ending(shell, Stage::Failed("Windows did not let OCD read the whole list of installed apps.".into())),
        "20" => ending(shell, Stage::Uninstalling { files: 412, entries: 96 }),
        "21" => set(shell, flow(Stage::Review, vec![nimbus()])),
        "21b" => {
            let mut f = flow(Stage::Review, vec![nimbus()]);
            f.open.insert((0, Sort::Program));
            set(shell, f);
        }
        "23" => {
            let section = nimbus();
            shell.over = Some(Over::Why(0, section.check[0].item.clone()));
            set(shell, flow(Stage::Review, vec![section]));
        }
        "24" => ending(shell, Stage::Removing { done: 18, of: 31 }),
        "25" => ending(shell, Stage::Done { items: 31, bytes: mb(226.8), until }),
        "26" => {
            let mut f = flow(Stage::SomeStayed { gone: 29, of: 31, until }, vec![]);
            let stayed = |name: &'static str, size| Stayed { name: name.into(), why: "A running program uses it.".into(), bytes: mb(size) };
            f.stayed = vec![stayed(r"C:\Program Files\Nimbus Recorder\shell.dll", 1.2), stayed(r"Common Files\Nimbus\codecs", 0.7)];
            set(shell, f);
        }
        "27" => ending(shell, Stage::NeedsPermission { gone: 23, left: 8 }),
        "28" => ending(shell, Stage::NothingLeft),
        "29" => ending(shell, Stage::StillInstalled),
        "30" => ending(shell, Stage::NoUninstaller),
        "31" => ending(shell, Stage::NeedsRestart),
        "32" => {
            shell.apps.is_choosing = true;
            pick(shell);
            shell.over = Some(Over::ConfirmSeveral);
        }
        "33" => {
            let mut f = flow(Stage::Queue, vec![]);
            f.name = "Uninstall 3 apps".into();
            let one = |id: &'static str, turn| Queued { id: id.into(), name: id.into(), turn };
            f.queue = vec![one("Drift Racer", Turn::Done { found: 5 }), one("Harbor Mail", Turn::AtWork), one("Pixel Viewer", Turn::Next)];
            set(shell, f);
        }
        "34" | "34b" => {
            let mut f = flow(Stage::Review, three());
            f.name = "3 apps".into();
            if name.starts_with("34b") {
                f.gone.insert(0, (5, mb(2150.4)));
            }
            set(shell, f);
        }
        _ => {}
    }
    cx.notify();
}

/// The small windows, and whether they are dark.
pub const SMALL_SCREENS: &[(&str, bool)] =
    &[("40-ask", false), ("40-ask-dark", true), ("41-small-removing", false), ("42-small-done", false), ("43-small-stayed", false), ("44-small-several", false), ("40-text-225", false), ("44-text-225", false)];

pub fn show_small(name: &str, small: &mut Small) {
    let until = day(2027, 1, 26);
    small.sections = vec![nimbus()];
    small.logos = APPS.iter().map(|a| (a.0.to_string(), drawn(a.6))).collect();
    small.page = Some(match &name[..2] {
        "41" => Page::Removing { done: 18, of: 31 },
        "42" => Page::Done { items: 31, bytes: mb(226.8), until },
        "43" => Page::SomeStayed { gone: 29, of: 31, bytes: mb(224.9), why: "A running program uses the other 2.".into() },
        _ => Page::Ask,
    });
    if name.starts_with("44") {
        small.sections = three();
    }
    small.choice = Choice::suggested(&small.sections, false);
}
