//! `issueway`: runs a command in the repository the current folder is in, and prints what it says.
// WHY: this is the driver; it runs git and prints to the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr, clippy::disallowed_methods)]

use issueway::{commands, remote, store::Store};
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

/// The top folder of the working tree the command is run in, and where in it the command is run.
fn repository() -> Result<(PathBuf, String), String> {
    let out = Command::new("git")
        .args(["rev-parse", "--show-toplevel", "--show-prefix"])
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err("this is not a git repository".to_owned());
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = text.lines();
    let root = lines.next().ok_or("git rev-parse said nothing")?;
    Ok((PathBuf::from(root), lines.next().unwrap_or("").to_owned()))
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(String::as_str);
    if first == Some("--version") {
        println!(
            "issueway {} (writes format {})",
            env!("CARGO_PKG_VERSION"),
            issueway_core::format::FORMAT
        );
        return ExitCode::SUCCESS;
    }
    if first == Some("update") {
        return match commands::update(args.get(1..).unwrap_or_default()) {
            Ok(output) => {
                print!("{}", output.text);
                ExitCode::SUCCESS
            }
            Err(message) => fail(&message),
        };
    }
    if first == Some("skill") {
        let root = repository().ok().map(|(root, _)| root);
        let args = args.into_iter().skip(1).collect();
        return match commands::skill(root.as_deref(), args) {
            Ok(output) => {
                print!("{}", output.text);
                ExitCode::SUCCESS
            }
            Err(message) => fail(&message),
        };
    }
    let help = matches!(first, Some("help" | "--help" | "-h"));
    let (root, folder) = match repository() {
        Ok(found) => found,
        Err(_) if help => {
            println!("{}", commands::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(message) => return fail(&message),
    };
    let store = Store::new(&root);
    match commands::run(&store, &root, &folder, args) {
        Ok(output) => {
            // WHY: what the command has to say is out before the push, so that a caller that stops waiting has it.
            print!("{}", output.text);
            let _ = std::io::stdout().flush();
            for note in &output.notes {
                eprintln!("{note}");
            }
            if output.push
                && let Some(line) = remote::after_change(&store)
            {
                eprintln!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(message) => fail(&message),
    }
}
