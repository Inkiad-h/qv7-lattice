//! `ocd-nasty <prepare|install|run|uninstall> <app>`. Copies of this program are
//! also the made-up apps themselves.
use nasty::{APPS, Places, find, is_throw_away_machine};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // What a service, a task or a startup entry starts. It does nothing.
    if args.first() == Some(&"stay") {
        std::thread::sleep(std::time::Duration::from_secs(30 * 60));
        return ExitCode::SUCCESS;
    }
    if !is_throw_away_machine() {
        eprintln!("These programs leave junk everywhere, on purpose. They only run on GitHub's own machines.");
        return ExitCode::from(2);
    }
    let [step, name] = args.as_slice() else {
        eprintln!("ocd-nasty <prepare|install|run|uninstall> <{}>", APPS.iter().map(|a| a.name).collect::<Vec<_>>().join("|"));
        return ExitCode::FAILURE;
    };
    let Some(app) = find(name) else { return ExitCode::FAILURE };
    let places = Places::find();
    match *step {
        "prepare" => (app.prepare)(&places),
        "install" => (app.install)(&places),
        "uninstall" => (app.uninstall)(&places),
        "run" => {
            (app.run)(&places);
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        _ => return ExitCode::FAILURE,
    }
    ExitCode::SUCCESS
}
