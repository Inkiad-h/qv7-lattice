//! The test lab. For one app: list the machine, install the app, use it,
//! uninstall it, let the catcher notice, and compare.
//!
//! It installs and removes software, so it refuses to run on anything but a
//! throw-away machine from GitHub.
mod score;
mod snapshot;
mod trial;

use catcher::{Remains, Store};
use score::{Judged, Score};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use trial::Trial;
use win::{Folders, Found, Installed, Key, Pc, Source, installed};

#[derive(Default, Serialize, Deserialize)]
struct Report {
    package: String,
    /// Empty when everything went as planned.
    problem: String,
    apps: Vec<String>,
    installer: String,
    /// The catcher noticed it by itself, after this many seconds.
    noticed_after: Option<f64>,
    score: Score,
    /// Only for our own made-up apps.
    #[serde(default)]
    facts: Vec<Judged>,
    found: Vec<Found>,
    /// What is in the registry entries that were missed or not ticked.
    #[serde(default)]
    contents: Vec<String>,
    #[serde(default)]
    trial: Option<Trial>,
    log: String,
    /// What was there before the app and is gone now, whoever removed it.
    #[serde(default)]
    vanished: Vec<String>,
}

/// What a registry entry holds, to understand why it was missed.
fn content(item: &rules::Item) -> Option<String> {
    use rules::Item;
    let short = |data: &win::Data| format!("{data:?}").chars().take(120).collect::<String>();
    let text = match item {
        Item::Key(path) => {
            let values = |key: &Key| key.values().iter().take(12).map(|(name, data)| format!("\"{name}\" = {}", short(data))).collect::<Vec<_>>().join(", ");
            let key = Key::open(path).ok()?;
            let below = |name: &String| format!("{name} [{}]", key.sub(name).map(|k| format!("{} below: {}", values(&k), k.names().join(", "))).unwrap_or_default());
            format!("{} below: {}", values(&key), key.names().iter().take(8).map(below).collect::<Vec<_>>().join(", "))
        }
        Item::Value(path, name) => Key::open(path).ok()?.get("", name).map(|data| short(&data))?,
        Item::Service(name) => {
            let key = Key::open(&rules::RegPath::new(rules::Hive::Machine, &format!(r"SYSTEM\CurrentControlSet\Services\{name}"))?).ok()?;
            key.values().iter().map(|(name, data)| format!("\"{name}\" = {}", short(data))).collect::<Vec<_>>().join(", ")
        }
        _ => return None,
    };
    Some(format!("{item}: {}", text.chars().take(500).collect::<String>()))
}

fn is_throw_away_machine() -> bool {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
    is("GITHUB_ACTIONS", "true") && is("RUNNER_ENVIRONMENT", "github-hosted") && is("OCD_LAB", "yes")
}

/// Waits until `ready` gives something, or gives up.
fn wait_for<T>(longest: u64, mut ready: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    loop {
        if let Some(value) = ready() {
            return Some(value);
        }
        if start.elapsed() > Duration::from_secs(longest) {
            return None;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// True when it ended in time, whatever its result.
fn finish(mut child: Child, longest: u64) -> bool {
    let ended = wait_for(longest, || child.try_wait().ok().flatten()).is_some();
    if !ended {
        let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &child.id().to_string()]).status();
    }
    ended
}

/// The silent form of the command that Windows Settings would start.
fn quiet_uninstall(app: &Installed, folders: &Folders) -> Option<(String, String)> {
    let Source::Desktop { key, uninstall, msi_product } = &app.source else { return None };
    if let Some(code) = msi_product {
        return Some(("MSI".into(), format!("msiexec.exe /x {code} /qn /norestart")));
    }
    let quiet = Key::open(key).ok()?.text("", "QuietUninstallString");
    let name = app.uninstaller(folders)?.name().to_lowercase();
    if name.starts_with("unins0") {
        return Some(("Inno Setup".into(), format!("{uninstall} /VERYSILENT /SUPPRESSMSGBOXES /NORESTART")));
    }
    // IrfanView has a word of its own.
    let word = match name.as_str() {
        "iv_uninstall.exe" => "/silent",
        // Browsers built on Chrome ask a question without this.
        "setup.exe" if uninstall.contains("--uninstall") => "--force-uninstall",
        "anydesk.exe" => "--silent --remove",
        _ => "/S",
    };
    if name == "anydesk.exe" {
        return Some(("own words".into(), format!("{} {word}", uninstall.split(" --").next().unwrap_or(uninstall))));
    }
    Some(match quiet {
        Some(command) => ("own quiet command".into(), command),
        // Whatever follows `_?=` is a folder, so it must stay at the end.
        None => ("NSIS or other".into(), match uninstall.split_once("_?=") {
            Some((start, folder)) => format!("{start}{word} _?={folder}"),
            None => format!("{uninstall} {word}"),
        }),
    })
}

/// What OCD knows about the things it did not show.
fn why_missed(remains: &[Remains], missed: &[rules::Item]) -> Vec<String> {
    let pc = Pc::read();
    let mut out = Vec::new();
    for app in remains {
        let all = pc.check(&app.known, &|| false);
        for item in missed.iter().take(60) {
            let signs: Vec<_> = app.known.claims.iter().filter(|c| c.item.covers(item) || item.covers(&c.item)).map(|c| (c.item.to_string(), c.evidence, c.shared)).take(6).collect();
            let rated: Vec<_> = all.iter().filter(|f| f.item.covers(item) || item.covers(&f.item)).map(|f| (f.item.to_string(), f.verdict.rating, f.verdict.reasons.join(" "))).take(4).collect();
            out.push(format!("WHY {item}: saved signs {signs:?}, rated {rated:?}"));
        }
    }
    out
}

fn open(link: &Path) {
    let _ = Command::new("cmd").raw_arg(format!("/C start \"\" \"{}\"", link.display())).status();
}

/// Starts the app from its new shortcuts, as a person would, then closes it.
fn use_app(folders: &Folders, old: &BTreeSet<PathBuf>, apps: &[Installed]) {
    let words = ["uninstall", "help", "faq", "manual", "readme", "documentation", "safe mode", "remove", "repair"];
    let own: Vec<_> = apps.iter().flat_map(|a| &a.app.folders).collect();
    // Only its own programs. Opening a text or a web page would leave traces of others.
    let is_program = |link: &Path| {
        let target = std::fs::read(link).ok().and_then(|raw| records::shortcut::target(&raw));
        let file = target.and_then(|t| win::full_path(&folders.expand(&t, false)?));
        file.is_some_and(|f| f.name().to_lowercase().ends_with(".exe") && own.iter().any(|o| f.is_inside(o)))
    };
    let new = shortcuts(folders).into_iter().filter(|p| !old.contains(p));
    let new = new.filter(|p| !words.iter().any(|w| p.to_string_lossy().to_lowercase().contains(w)));
    for link in new.filter(|p| is_program(p)).take(2) {
        println!("starting {}", link.display());
        open(&link);
        std::thread::sleep(Duration::from_secs(25));
    }
    for force in [false, true] {
        for p in win::processes::list() {
            let Some(file) = win::processes::file_of(p.id) else { continue };
            if apps.iter().flat_map(|a| &a.app.folders).any(|f| file.is_inside(f)) {
                let mut kill = Command::new("taskkill");
                kill.args(["/PID", &p.id.to_string()]).args(force.then_some("/F"));
                let _ = kill.output();
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

fn shortcuts(folders: &Folders) -> BTreeSet<PathBuf> {
    fn walk(folder: &Path, out: &mut BTreeSet<PathBuf>) {
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                out.insert(e.path());
            }
        }
    }
    let mut out = BTreeSet::new();
    folders.places.shortcuts.iter().for_each(|f| walk(Path::new(f.as_str()), &mut out));
    out
}

/// Another uninstaller does the uninstalling and the cleaning. What it said is returned.
fn ask_rival(package: &str, apps: &[Installed], work: &Path) -> String {
    // Without this, it would list the package manager's copy as a second app.
    for entry in std::fs::read_dir(r"C:\ProgramData\chocolatey\lib").into_iter().flatten().flatten() {
        let (name, package) = (entry.file_name().to_string_lossy().to_lowercase(), package.to_lowercase());
        if name.starts_with(package.split('.').next().unwrap_or(&package)) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let names: Vec<&str> = apps.iter().map(|a| a.app.name.as_str()).collect();
    let mut run = Command::new("powershell");
    run.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", r"crates\lab\rival\run.ps1", "-Names", &names.join("|"), "-Work"]).arg(work);
    let said = run.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    println!("{said}");
    said
}

fn test(package: &str, tools: &Path, work: &Path, rival: bool) -> Report {
    let mut report = Report { package: package.into(), ..Default::default() };
    let folders = Folders::find();
    let catcher = tools.join("ocd-catcher.exe");
    let data = work.join("catcher");
    let store = Store::at(data.clone());

    // Our own apps first set up what must survive them.
    let nasty = package.strip_prefix("nasty-").and_then(nasty::find);
    let step = |step: &str| Command::new(tools.join("ocd-nasty.exe")).args([step, nasty.map_or("", |n| n.name)]).status().is_ok_and(|s| s.success());
    if package.starts_with("nasty-") && !step("prepare") {
        report.problem = "the made-up app could not be prepared".into();
        return report;
    }
    let old_apps: BTreeSet<String> = installed(&folders).into_iter().map(|i| i.app.id).collect();
    let old_links = shortcuts(&folders);
    let watching = if rival { None } else { Command::new(&catcher).arg("--in").arg(&data).spawn().ok() };
    if watching.is_none() && !rival {
        report.problem = "the catcher did not start".into();
        return report;
    }
    // The first program started from the desktop makes Windows set up its own
    // Store apps. Let that happen before we look.
    if let Some(link) = old_links.iter().find(|l| l.to_string_lossy().contains("Character Map")).or(old_links.first()) {
        open(link);
    }
    std::thread::sleep(Duration::from_secs(75));
    if !rival && wait_for(60, || (!store.index().is_empty()).then_some(())).is_none() {
        report.problem = "the catcher saved nothing".into();
    }
    let time = Instant::now();
    let before = snapshot::take(&folders);
    println!("{} things before, listed in {:.0} s", before.len(), time.elapsed().as_secs_f64());

    if !rival {
        let _ = Command::new(tools.join("ocd.exe")).arg("time").status();
    }

    let mut apps: Vec<Installed> = Vec::new();
    // "nothing" shows what changes on the machine without any app.
    if package == "nothing" {
        std::thread::sleep(Duration::from_secs(60));
    } else {
        let ended = if nasty.is_some() {
            step("install")
        } else {
            let choco = Command::new("choco").args(["install", package, "-y", "--no-progress"]).spawn();
            choco.is_ok_and(|c| finish(c, 600))
        };
        apps = installed(&folders).into_iter().filter(|i| !i.hidden && matches!(i.source, Source::Desktop { .. }) && !old_apps.contains(&i.app.id)).collect();
        report.apps = apps.iter().map(|i| format!("{} {}", i.app.name, i.app.version)).collect();
        if apps.is_empty() {
            report.problem = if ended { "not installed" } else { "the installation did not end" }.into();
        }
    }
    let ids: Vec<String> = apps.iter().map(|i| i.app.id.clone()).collect();
    if !apps.is_empty() {
        use_app(&folders, &old_links, &apps);
        let is_saved = || ids.iter().all(|id| store.known(id).is_some()).then_some(());
        if !rival && wait_for(180, is_saved).is_none() {
            report.problem = "the catcher did not save the new app in time".into();
        }
        let mut last = Instant::now();
        if rival {
            report.log = ask_rival(package, &apps, work);
        }
        for app in apps.iter().filter(|_| !rival) {
            let Some((kind, command)) = quiet_uninstall(app, &folders) else { continue };
            println!("uninstalling {}: {command}", app.app.name);
            report.installer = kind;
            let child = Command::new("cmd").raw_arg(format!("/S /C \"{command}\"")).spawn();
            if !child.is_ok_and(|c| finish(c, 300)) {
                report.problem = "the uninstaller did not end".into();
            }
        }
        let is_gone = || installed(&folders).iter().all(|i| !ids.contains(&i.app.id)).then_some(());
        if !rival && wait_for(30, is_gone).is_none() {
            // Every uninstaller has its own word for "silent". The package knows it.
            println!("still there, asking the package manager");
            report.installer += ", by package";
            let _ = Command::new("choco").args(["uninstall", package, "-y", "--no-progress"]).spawn().is_ok_and(|c| finish(c, 300));
        }
        if wait_for(90, is_gone).is_some() {
            last = Instant::now();
        } else {
            report.problem = "still installed after its uninstaller ran".into();
        }
        // It forgets an app when it has been checked.
        let is_checked = || store.index().iter().all(|i| !ids.contains(&i.app.id)).then_some(());
        if rival {
            // Nobody else looks for leftovers.
        } else if report.problem.is_empty() && wait_for(660, is_checked).is_some() {
            // An uninstall taken for an update is also forgotten, but never checked.
            let took = last.elapsed().as_secs_f64();
            // It writes its diary right after forgetting the app.
            let in_diary = || {
                let log = std::fs::read_to_string(data.join("catcher.log")).unwrap_or_default();
                ids.iter().any(|id| log.lines().any(|l| l.contains(" checked ") && l.contains(id.as_str()))).then_some(())
            };
            if wait_for(10, in_diary).is_some() {
                report.noticed_after = Some(took);
            } else {
                report.problem = "the catcher took the uninstall for an update".into();
            }
        } else {
            let at_work: Vec<String> = win::processes::list().into_iter().map(|p| p.name).collect();
            println!("not noticed. Running: {}", at_work.join(", "));
            let _ = Command::new(&catcher).arg("--in").arg(&data).arg("--check").args(&ids).status();
        }
    }
    let after = snapshot::take(&folders);
    let remains: Vec<Remains> = store.reviews().into_iter().flat_map(|(_, r)| r.apps).collect();
    report.found = remains.iter().flat_map(|a| a.found.clone()).collect();
    let helpers = installed(&folders).into_iter().filter(|i| i.helper && !old_apps.contains(&i.app.id));
    let packages: Vec<(String, String)> = helpers.filter_map(|i| match i.source {
        Source::Store { family } => family.rsplit_once('_').map(|(name, hash)| (name.into(), hash.into())),
        _ => None,
    }).collect();
    report.vanished = before.iter().filter(|i| after.binary_search(i).is_err() && !snapshot::is_known_noise(i)).map(ToString::to_string).collect();
    report.score = score::score(&before, &after, &report.found, &packages);
    if let Some(app) = nasty {
        report.facts = score::check_facts((app.facts)(&nasty::Places::find()), &after, &report.found);
        if !rival && report.problem.is_empty() && report.facts.iter().any(|f| !f.exists) {
            report.problem = "the made-up app did not leave all it should".into();
        }
    }
    let unticked = report.found.iter().filter(|f| !f.verdict.ticked).map(|f| &f.item);
    report.contents = report.score.missed_items.iter().chain(unticked).filter_map(content).collect();
    let Some(watching) = watching else { return report };
    report.contents.extend(why_missed(&remains, &report.score.missed_items));
    let _ = Command::new(&catcher).arg("--stop").status();
    finish(watching, 15);
    if report.problem.is_empty() && !remains.is_empty() {
        report.trial = Some(trial::run(&folders, &remains, &report.facts, &after));
    }
    report.log = std::fs::read_to_string(data.join("catcher.log")).unwrap_or_default();
    report.log += &std::fs::read_to_string(data.join("links.json")).unwrap_or_default();
    report
}

fn list(out: &mut String, title: &str, lines: &[String]) {
    if !lines.is_empty() {
        let _ = writeln!(out, "\n**{title}** ({})\n", lines.len());
        lines.iter().take(60).for_each(|l| _ = writeln!(out, "- `{l}`"));
        if lines.len() > 60 {
            let _ = writeln!(out, "- and {} more", lines.len() - 60);
        }
    }
}

/// Our own apps, fact by fact.
fn fact_table(out: &mut String, facts: &[Judged]) {
    use nasty::Fate;
    let (left, keep): (Vec<&Judged>, Vec<&Judged>) = facts.iter().partition(|f| f.fact.fate == Fate::Left);
    let sum = |f: fn(&Judged) -> f64| left.iter().map(|j| f(j)).sum::<f64>();
    let _ = writeln!(
        out, "\nOf {} things it left, {:.1} were shown and {:.1} ticked. Of {} things that must stay, {} were ticked.\n\n| | Shown | Ticked | Clue | What | Where |\n|---|---|---|---|---|---|",
        left.len(), sum(|j| j.shown), sum(|j| j.ticked), keep.len(), keep.iter().filter(|j| j.is_wrong()).count()
    );
    for j in left.iter().chain(&keep) {
        let state = match (j.exists, j.fact.fate) {
            (false, _) => "NOT THERE",
            (_, Fate::Keep) if j.is_wrong() => "WRONG",
            (_, Fate::Keep) if j.shown > 0.0 => "offered",
            (_, Fate::Keep) => "stays",
            _ if j.shown == 0.0 => "missed",
            _ => "",
        };
        let _ = writeln!(out, "| {state} | {:.0}% | {:.0}% | {:?} | {} | `{}` |", j.shown * 100.0, j.ticked * 100.0, j.fact.clue, j.fact.why, j.fact.item);
    }
}

fn summary(reports: &[Report]) -> String {
    let mut out = String::from("# Test lab\n\n| Package | Installer | Left | Shown | Ticked | Wrong ticks | Noticed after | Removed | Undone | Problem |\n|---|---|---|---|---|---|---|---|---|---|\n");
    let share = |part: f64, whole: usize| if whole == 0 { "-".into() } else { format!("{:.0}%", part * 100.0 / whole as f64) };
    for r in reports {
        let noticed = r.noticed_after.map_or("no".into(), |s| format!("{s:.0} s"));
        let s = &r.score;
        let removed = r.trial.as_ref().map_or("-".into(), |t| format!("{} of {} in {:.1} s{}", t.gone, t.chosen, t.seconds, if t.lost.is_empty() { "" } else { ", TOO MUCH" }));
        let undone = r.trial.as_ref().map_or("-".into(), |t| if t.not_restored.is_empty() { format!("all, in {:.1} s", t.undo_seconds) } else { format!("{} PROBLEMS", t.not_restored.len()) });
        let _ = writeln!(
            out, "| {} | {} | {} | {} | {} | {} | {noticed} | {removed} | {undone} | {} |",
            r.package, r.installer, s.left, share(s.shown, s.left), share(s.ticked, s.left), s.wrong.len(), r.problem
        );
    }
    // An app that could not be tested says nothing about OCD.
    let valid: Vec<&Report> = reports.iter().filter(|r| r.problem.is_empty() && r.package != "nothing" && r.facts.is_empty()).collect();
    let sum = |f: fn(&Score) -> f64| valid.iter().map(|r| f(&r.score)).sum::<f64>();
    let left = sum(|s| s.left as f64) as usize;
    let wrong: usize = reports.iter().map(|r| r.score.wrong.len()).sum();
    let _ = writeln!(
        out, "\n**{} apps tested. Of {left} things left, {} were shown and {} ticked. Wrong ticks: {wrong}.**",
        valid.len(), share(sum(|s| s.shown), left), share(sum(|s| s.ticked), left)
    );
    let places = sum(|s| s.places as f64) as usize;
    let _ = writeln!(
        out, "\nCounting everything in one folder or key as one: of {places} places, {} were shown and {} ticked.",
        share(sum(|s| s.places_shown), places), share(sum(|s| s.places_ticked), places)
    );
    for r in reports {
        let _ = writeln!(out, "\n## {}\n\n{}", r.package, r.apps.join(", "));
        if !r.facts.is_empty() {
            fact_table(&mut out, &r.facts);
        }
        list(&mut out, "WRONG TICKS", &r.score.wrong);
        if let Some(trial) = &r.trial {
            list(&mut out, "GONE ALTHOUGH NOBODY CHOSE IT", &trial.lost);
            list(&mut out, "SAID TO BE GONE, BUT THERE", &trial.still_there);
            list(&mut out, "DID NOT COME BACK AS IT WAS", &trial.not_restored);
            list(&mut out, "Could not be removed", &trial.stayed);
        }
        list(&mut out, "Doubtful, shown without a tick but there before", &r.score.doubtful);
        list(&mut out, "Missed", &r.score.missed);
        list(&mut out, "Shown, not ticked", &r.score.unticked);
        list(&mut out, "Shown only because it appeared during the installation or removal", &r.score.only_arrived);
        list(&mut out, "What is in the registry entries that were missed or not ticked", &r.contents);
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [mode @ ("test" | "rival"), package, tools, work] => {
            if !is_throw_away_machine() {
                eprintln!("The lab installs and removes apps. It only runs on GitHub's own machines.");
                std::process::exit(2);
            }
            let report = test(package, Path::new(tools), Path::new(work), *mode == "rival");
            print!("{}", summary(std::slice::from_ref(&report)));
            println!("{}", report.log);
            let text = serde_json::to_vec(&report).expect("a report can always be written");
            std::fs::write(Path::new(work).join(format!("{}-{package}.json", if *mode == "rival" { "rival" } else { "report" })), text).expect("the report could not be saved");
        }
        ["summary", folder] => {
            let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path())
                // The other uninstaller's results are compared, not added.
                .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rival-")));
            let mut reports: Vec<Report> = files.filter_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok()).collect();
            reports.sort_by(|a, b| a.package.cmp(&b.package));
            print!("{}", summary(&reports));
            if reports.iter().any(|r| !r.score.wrong.is_empty() || r.facts.iter().any(Judged::is_wrong) || r.trial.as_ref().is_some_and(Trial::went_wrong) || r.problem.starts_with("the catcher")) {
                std::process::exit(1);
            }
        }
        _ => eprintln!("ocd-lab test <package> <folder with the programs> <work folder>\nocd-lab summary <folder with reports>"),
    }
}
