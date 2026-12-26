//! Command line for the core. It asks before it removes anything, and whatever
//! it removed can come back.
use remove::{Home, Options, Problem};
use rules::{Item, Kind, Rating};
use std::io::Write;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use win::{Folders, Found, Known, Pc, Source};

const HELP: &str = "Finds what uninstalled apps left, and removes it after asking.

  ocd list              all installed apps
  ocd scan <name>       everything that belongs to an app, with reasons
  ocd scan <name> all   also what must stay, and what only has a similar name
  ocd reviews           what uninstalled apps left, found by the catcher

  ocd remove            removes what is ticked there, after asking
  ocd remove keep       the same, but settings and sign-ins stay
  ocd removed           what was removed and can come back
  ocd undo <number>     brings it back
  ocd forget <number>   deletes it for good

  ocd time              how long reading this PC takes
";

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        1_000_000..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

fn title(rating: Rating) -> &'static str {
    match rating {
        Rating::Safe => "Safe to remove",
        Rating::CheckFirst => "Check first",
        Rating::YourFiles => "Your files",
        Rating::Unknown => "Only a similar name",
        Rating::Keep => "Must stay",
    }
}

fn print_found(found: &[Found], all: bool) {
    let mut last = None;
    for f in found.iter().filter(|f| all || f.verdict.rating < Rating::Unknown) {
        if last != Some(f.verdict.rating) {
            println!("\n{}", title(f.verdict.rating));
            last = Some(f.verdict.rating);
        }
        let amount = if f.size.files > 0 { format!(", {}{}", if f.size.partial { "at least " } else { "" }, size(f.size.bytes)) } else { String::new() };
        println!("  [{}] {}  ({}{amount})", if f.verdict.ticked { "x" } else { " " }, f.item, f.what);
        println!("      {}", f.verdict.reasons.join(" "));
        f.except.iter().for_each(|e| println!("      stays: {e}"));
    }
}

/// A warning that other apps may need what is found.
fn print_related(related: &[win::Related]) {
    if !related.is_empty() {
        println!("\nThese apps belong together with it and are still here:");
        related.iter().for_each(|r| println!("  {}. {}", r.app, r.why));
    }
}

fn find<'a>(pc: &'a Pc, name: &str) -> Vec<&'a Known> {
    let name = name.to_lowercase();
    let mut fits: Vec<&Known> = pc.apps.iter().filter(|k| !k.installed.hidden && k.installed.app.name.to_lowercase().contains(&name)).collect();
    if let Some(exact) = fits.iter().position(|k| k.installed.app.name.to_lowercase() == name) {
        fits = vec![fits[exact]];
    }
    fits
}

fn ago(seconds: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    match now.saturating_sub(seconds) {
        0..120 => "just now".into(),
        past @ 120..7_200 => format!("{} minutes ago", past / 60),
        past @ 7_200..172_800 => format!("{} hours ago", past / 3_600),
        past => format!("{} days ago", past / 86_400),
    }
}

fn agrees(question: &str) -> bool {
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).is_ok() && ["y", "yes"].contains(&answer.trim().to_lowercase().as_str())
}

fn print_problems(title: &str, problems: &[(Item, Problem)]) {
    if !problems.is_empty() {
        println!("{title}");
        problems.iter().for_each(|(item, problem)| println!("  {item}\n      {}", problem.sentence()));
    }
}

/// Goes through what the catcher found, app by app.
fn remove_ticked(home: &Home, keep_settings: bool) {
    let Some(store) = catcher::Store::usual_folder().map(catcher::Store::at) else { return };
    let reviews = store.reviews();
    if reviews.is_empty() {
        println!("Nothing is waiting. Is the catcher running?");
    }
    for (path, review) in reviews {
        let mut stayed: Vec<Item> = Vec::new();
        for app in &review.apps {
            let name = &app.known.installed.app.name;
            let ticked = app.found.iter().filter(|f| f.verdict.ticked && !(keep_settings && f.kind == Kind::Settings));
            let wanted: Vec<Item> = ticked.map(|f| f.item.clone()).collect();
            println!("{name} was uninstalled and left this:");
            print_found(&app.found, true);
            print_related(&app.related);
            if wanted.is_empty() || !agrees(&format!("\nRemove {} things? You can undo it later.", wanted.len())) {
                stayed.extend(app.found.iter().map(|f| f.item.clone()));
                continue;
            }
            let outcome = remove::remove(home, &Pc::read(), &app.known, &wanted, Options::default());
            println!("{} of {} are gone.", outcome.gone.len(), wanted.len());
            print_problems("These stayed:", &outcome.stayed);
            if let Some(id) = outcome.id {
                println!("To bring them back: ocd undo {id}\n");
            }
            stayed.extend(outcome.stayed.into_iter().filter(|(_, problem)| *problem != Problem::Gone).map(|(item, _)| item));
        }
        if let Err(problem) = store.settle(&path, review, &stayed) {
            println!("The list could not be updated: {problem}");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["list"] => {
            let pc = Pc::read();
            let mut apps: Vec<_> = pc.apps.iter().map(|k| &k.installed).filter(|i| !i.hidden).collect();
            apps.sort_by_key(|i| i.app.name.to_lowercase());
            for i in &apps {
                let source = if matches!(i.source, Source::Store { .. }) { "Store" } else { "Desktop" };
                println!("{:8} {}  {}", source, i.app.name, i.app.version);
            }
            println!("\n{} apps", apps.len());
        }
        ["scan", name, rest @ ..] => {
            let pc = Pc::read();
            let fits = find(&pc, name);
            match fits.as_slice() {
                [] => println!("No installed app has \"{name}\" in its name."),
                [known] => {
                    let start = Instant::now();
                    let found = pc.check(known, &|| false);
                    println!("{} {}, {} items checked in {:.0} ms", known.installed.app.name, known.installed.app.version, found.len(), start.elapsed().as_secs_f64() * 1e3);
                    print_found(&found, *rest == ["all"]);
                    print_related(&pc.related(known));
                }
                several => {
                    println!("Several apps fit. Please be more exact:");
                    several.iter().for_each(|k| println!("  {}", k.installed.app.name));
                }
            }
        }
        // The folder is only given in tests.
        ["reviews", rest @ ..] => {
            let folder = rest.first().map(std::path::PathBuf::from).or_else(catcher::Store::usual_folder);
            let reviews = folder.map(|f| catcher::Store::at(f).reviews()).unwrap_or_default();
            for remains in reviews.iter().flat_map(|(_, r)| &r.apps) {
                println!("{} {} was uninstalled and left this:", remains.known.installed.app.name, remains.known.installed.app.version);
                print_found(&remains.found, true);
                print_related(&remains.related);
                println!();
            }
            if reviews.is_empty() {
                println!("Nothing is waiting. Is the catcher running?");
            }
        }
        ["remove" | "removed" | "undo" | "forget", ..] => {
            let folders = Folders::find();
            let Some(home) = Home::usual(&folders, catcher::NAME) else { return println!("Windows does not say where your data folders are.") };
            let is_admin = remove::use_admin_rights();
            let number = args.get(1).and_then(|text| text.parse::<u64>().ok());
            match (args[0], number) {
                ("remove", None) => remove_ticked(&home, args.get(1) == Some(&"keep")),
                ("removed", None) => {
                    let all = remove::removals(&home);
                    all.iter().for_each(|r| println!("{}  {}, {} things, {}", r.id, r.app, r.things, ago(r.id)));
                    if all.is_empty() {
                        println!("Nothing was removed, or all of it is back or deleted for good.");
                    }
                    if !is_admin {
                        println!("What was removed for all users is only shown to an administrator.");
                    }
                }
                ("undo", Some(number)) => match remove::undo(&home, &folders, number) {
                    Ok(problems) if problems.is_empty() => println!("Everything is back."),
                    Ok(problems) => print_problems("These could not come back, and are still kept:", &problems),
                    Err(problem) => println!("{}", problem.sentence()),
                },
                ("forget", Some(number)) => {
                    if agrees("Delete this for good? It cannot come back after this.") {
                        println!("{}", remove::forget(&home, &folders, number).err().map_or("Deleted.".into(), |p| p.sentence()));
                    }
                }
                _ => print!("{HELP}"),
            }
        }
        ["time"] => {
            let pc = Pc::read();
            for (what, time) in &pc.timings {
                println!("{:7.0} ms  {what}", time.as_secs_f64() * 1e3);
            }
            let claims: usize = pc.apps.iter().map(|k| k.claims.len()).sum();
            println!("\n{} apps and parts, {claims} reasons, {} registrations", pc.apps.len(), pc.registrations.len());
        }
        // For development: every app in one go, to review the ratings by hand.
        ["review"] => {
            let pc = Pc::read();
            for known in pc.apps.iter().filter(|k| !k.installed.hidden) {
                let start = Instant::now();
                let found = pc.check(known, &|| false);
                println!("\n=== {} ({:.0} ms)", known.installed.app.name, start.elapsed().as_secs_f64() * 1e3);
                print_found(&found, true);
            }
        }
        _ => print!("{HELP}"),
    }
}
