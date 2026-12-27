//! Fetching and pushing the `issues` branch. Each call to the network has [`LIMIT`] to end; one command at a time does it in a repository, under a lock of the
//! operating system on a file in the git folder that the worktrees share. A push is never forced.
// WHY: this is a driver; it runs git, reads files and the clock.
#![allow(clippy::disallowed_methods)]

use crate::store::{REF, Store, TRACKING};
use std::fs::{File, OpenOptions};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The time one fetch or push has, and the wait for the lock.
const LIMIT: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(50);
const LOCK: &str = "issueway-remote.lock";
/// Made when the line about publishing has been given.
const TOLD: &str = "issueway-publish.told";

/// Whether changes are exchanged with `origin` by themselves: there is one, and `git config issueway.push` is not `false`.
#[must_use]
pub fn enabled(store: &Store) -> bool {
    has_origin(store) && store.config("issueway.push").is_none_or(|v| v != "false")
}

#[must_use]
pub fn has_origin(store: &Store) -> bool {
    store.config("remote.origin.url").is_some()
}

/// Held while a command talks to `origin`; dropped, the next one may.
pub struct Lock(#[allow(dead_code)] File);

/// # Errors
/// Another command holds the lock for longer than [`LIMIT`], or the file cannot be opened.
pub fn lock(store: &Store) -> Result<Lock, String> {
    let common = store.common_dir().ok_or("no git folder")?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(common.join(LOCK))
        .map_err(|e| format!("cannot open {LOCK}: {e}"))?;
    let deadline = Instant::now() + LIMIT;
    while file.try_lock().is_err() {
        if Instant::now() >= deadline {
            return Err("another command is still talking to origin".to_owned());
        }
        std::thread::sleep(PAUSE);
    }
    Ok(Lock(file))
}

fn git(common: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.arg("--git-dir").arg(common).args(args);
    // WHY: nobody is there to answer a question; the answers of git are read, so they are in English.
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C");
    command
}

/// Runs git against the network; what it said when it did not end well.
fn run(store: &Store, args: &[&str]) -> Result<(), String> {
    store.rest();
    let common = store.common_dir().ok_or("no git folder")?;
    // WHY: what git says goes to a file: a helper it leaves behind would hold a pipe open and the read of it would not end.
    let said = common.join(format!(
        "issueway-{}-{:?}.err",
        std::process::id(),
        std::thread::current().id()
    ));
    let result = File::create(&said)
        .map_err(|e| format!("cannot write {}: {e}", said.display()))
        .and_then(|errors| {
            let child = git(&common, args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(errors)
                .spawn()
                .map_err(|e| format!("cannot run git: {e}"))?;
            wait(child, Instant::now() + LIMIT)
        })
        .and_then(|worked| {
            if worked {
                Ok(())
            } else {
                Err(one_line(
                    &std::fs::read_to_string(&said).unwrap_or_default(),
                ))
            }
        });
    let _ = std::fs::remove_file(said);
    result
}

/// What `origin` answered to a fetch.
#[derive(Debug)]
pub enum Fetched {
    /// [`TRACKING`] is what `origin` has.
    Got,
    /// `origin` has no issues yet.
    Missing,
    /// It could not be asked.
    Failed(String),
}

#[must_use]
pub fn fetch(store: &Store) -> Fetched {
    let spec = format!("+{REF}:{TRACKING}");
    match run(store, &["fetch", "--quiet", "--no-tags", "origin", &spec]) {
        Ok(()) => Fetched::Got,
        Err(said) if said.contains("couldn't find remote ref") => Fetched::Missing,
        Err(said) => Fetched::Failed(said),
    }
}

/// How a push ended.
#[derive(Debug)]
pub enum Pushed {
    Done,
    /// Somebody else pushed first.
    Raced(String),
    Failed(String),
}

#[must_use]
pub fn push(store: &Store) -> Pushed {
    let spec = format!("{REF}:{REF}");
    match run(store, &["push", "--quiet", "origin", &spec]) {
        Ok(()) => Pushed::Done,
        Err(said)
            if [
                "non-fast-forward",
                "fetch first",
                "cannot lock ref",
                "failed to update ref",
            ]
            .iter()
            .any(|sign| said.contains(sign)) =>
        {
            Pushed::Raced(said)
        }
        Err(said) => Pushed::Failed(said),
    }
}

/// What follows a command that changed an issue without taking a number: the push, or once the line that says how to publish. Gives the line to print, if there is
/// one; it is never a reason for the command to fail.
#[must_use]
pub fn after_change(store: &Store) -> Option<String> {
    if !enabled(store) {
        return None;
    }
    if store.revision(TRACKING).is_none() {
        let told = store.common_dir()?.join(TOLD);
        return File::create_new(told).is_ok().then(|| {
            "issueway: the issues are not on origin yet, so nothing is pushed; to publish them: issueway sync".to_owned()
        });
    }
    let pushed = lock(store).and_then(|_lock| {
        if store.head() == store.revision(TRACKING) {
            return Ok(());
        }
        match push(store) {
            Pushed::Done => Ok(()),
            Pushed::Raced(why) | Pushed::Failed(why) => Err(why),
        }
    });
    pushed
        .err()
        .map(|why| format!("issueway: not pushed ({why}); run: issueway sync"))
}

/// Whether `child` ended well before `deadline`; it is ended, with what it started, when it has not ended by then.
fn wait(mut child: Child, deadline: Instant) -> Result<bool, String> {
    loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("git: {e}"))? {
            return Ok(status.success());
        }
        if Instant::now() >= deadline {
            stop(&mut child);
            return Err(format!("it did not end within {} s", LIMIT.as_secs()));
        }
        std::thread::sleep(PAUSE);
    }
}

fn stop(child: &mut Child) {
    // WHY: on Windows ending git leaves the programs it started (the transport, and the real git under the one on the path) running.
    if cfg!(windows) {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn one_line(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect()
}
