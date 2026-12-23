//! `skill`: the agent skill in the working tree of the repository. It needs no issues branch and commits nothing.
// WHY: this is a driver; it reads and writes files.
#![allow(clippy::disallowed_methods)]

use super::{Args, Output};
use issueway_core::skill::{self, AGENTS, Agent, FOLDERS, Folder, State};
use std::fmt::Write as _;
use std::path::Path;

/// The skill of this version of the tool.
const SKILL: &str = include_str!("../../../../skills/issueway/SKILL.md");
const VERSION: &str = env!("CARGO_PKG_VERSION");
const USAGE: &str =
    "usage: issueway skill install|uninstall [--agent a,b] [--force], or: issueway skill list";

/// The state of the skill in `folder`; none when it is not there.
fn read(root: &Path, folder: Folder) -> Result<Option<State>, String> {
    match std::fs::read(root.join(folder.file())) {
        Ok(bytes) => Ok(Some(skill::state(
            &String::from_utf8_lossy(&bytes),
            SKILL,
            VERSION,
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", folder.file())),
    }
}

fn named(text: &str) -> Result<Vec<Agent>, String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|name| {
            Agent::parse(name).ok_or_else(|| {
                let known: Vec<&str> = AGENTS.iter().map(|a| a.name()).collect();
                format!("agent `{name}` is not one of {}", known.join(", "))
            })
        })
        .collect()
}

fn install(root: &Path, agents: Option<Vec<Agent>>, force: bool) -> Result<String, String> {
    let agents = agents.unwrap_or_else(|| {
        AGENTS
            .iter()
            .copied()
            .filter(|a| a.signs().iter().any(|sign| root.join(sign).is_dir()))
            .collect()
    });
    if agents.is_empty() {
        return Err("no agent found in this repository; name one: --agent claude,codex".to_owned());
    }
    let mut found = Vec::new();
    for folder in skill::folders(&agents) {
        let state = read(root, folder)?;
        let kept = match state {
            Some(State::Edited) => Some("was changed"),
            Some(State::Newer) => Some("is from a newer issueway"),
            _ => None,
        };
        if let Some(why) = kept
            && !force
        {
            return Err(format!("{} {why}; to replace it: --force", folder.file()));
        }
        found.push((folder, state));
    }
    let mut said = String::new();
    for (folder, state) in found {
        let done = match state {
            Some(State::Current) => "current",
            Some(_) => "updated",
            None => "installed",
        };
        if state != Some(State::Current) {
            let path = root.join(folder.file());
            path.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, skill::stamp(SKILL, VERSION)))
                .map_err(|e| format!("cannot write {}: {e}", folder.file()))?;
        }
        let _ = writeln!(said, "{done} {}", folder.file());
    }
    Ok(said)
}

fn uninstall(root: &Path, agents: Option<Vec<Agent>>, force: bool) -> Result<String, String> {
    let folders = agents.map_or_else(|| FOLDERS.to_vec(), |a| skill::folders(&a));
    let mut found = Vec::new();
    for folder in folders {
        match read(root, folder)? {
            Some(State::Edited) if !force => {
                return Err(format!(
                    "{} was changed; to remove it: --force",
                    folder.file()
                ));
            }
            Some(_) => found.push(folder),
            None => {}
        }
    }
    let mut said = String::new();
    for folder in found {
        let path = root.join(folder.file());
        std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", folder.file()))?;
        // The skill's own folder goes when nothing else is in it.
        if let Some(own) = path.parent() {
            let _ = std::fs::remove_dir(own);
        }
        let _ = writeln!(said, "removed {}", folder.file());
    }
    if said.is_empty() {
        "the skill is not installed\n".clone_into(&mut said);
    }
    Ok(said)
}

fn list(root: &Path) -> Result<String, String> {
    let mut said = String::new();
    for folder in FOLDERS {
        let state = match read(root, *folder)? {
            None => "not installed",
            Some(State::Current) => "current",
            Some(State::Outdated) => "outdated",
            Some(State::Newer) => "newer",
            Some(State::Edited) => "changed",
        };
        let readers: Vec<&str> = AGENTS
            .iter()
            .filter(|a| a.reads(*folder))
            .map(|a| a.name())
            .collect();
        let _ = writeln!(said, "{}  {state}  ({})", folder.file(), readers.join(", "));
    }
    Ok(said)
}

pub(crate) fn run(root: &Path, mut args: Args) -> Result<Output, String> {
    let agents = args.option("--agent")?.map(|a| named(&a)).transpose()?;
    let force = args.flag("--force");
    if !args.projects.is_empty() || args.all_projects {
        return Err(USAGE.to_owned());
    }
    match args.one(USAGE)? {
        "install" => install(root, agents, force),
        "uninstall" => uninstall(root, agents, force),
        "list" if agents.is_none() && !force => list(root),
        _ => Err(USAGE.to_owned()),
    }
    .map(Output::from)
}
