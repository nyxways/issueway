//! `check`: what is wrong in the files of the branch, in `issues.toml`, and in the `TODO(#PREFIX-N)` comments of the code.
// WHY: this is a driver; it reads the files of the code.
#![allow(clippy::disallowed_methods)]

use super::branch::{Branch, Ctx};
use super::{Args, Output, github as gh};
use crate::store::BRANCH;
use issueway_core::config::Project;
use issueway_core::{Id, Issue, Status};
use issueway_core::{config, github};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::Read as _;

/// A file of the code that is larger than this is not looked through.
const LARGEST: u64 = 1 << 20;

fn project_problems(branch: &Branch, problems: &mut Vec<String>) {
    let mut said = Vec::new();
    for project in branch
        .projects
        .iter()
        .filter(|p| p.prefix.eq_ignore_ascii_case(github::PREFIX))
    {
        problems.push(format!(
            "{}: GH names GitHub issues; add to it:\n{}",
            config::FILE,
            config::line_to_add(project)
        ));
    }
    for project in &branch.projects {
        let clashes = config::clashes(&branch.projects, project);
        let prefix = project.prefix.to_uppercase();
        if !clashes.is_empty() && !said.contains(&prefix) {
            said.push(prefix);
            problems.push(format!(
                "{}: two projects have the prefix {}; add to it:\n{}",
                config::FILE,
                project.prefix,
                config::line_to_add(project)
            ));
        }
    }
    for prefix in branch.branch_prefixes() {
        if !branch
            .projects
            .iter()
            .any(|p| p.prefix.eq_ignore_ascii_case(prefix))
        {
            problems.push(format!("{prefix}/: no project has this prefix"));
        }
    }
}

/// Branches of working issues that are gone: a problem where this clone started the issue, else a note.
fn gone_branches(
    ctx: &Ctx,
    branches: &HashSet<String>,
    issues: &[Issue],
    problems: &mut Vec<String>,
) -> String {
    let mut notes = String::new();
    for issue in issues.iter().filter(|i| i.status == Status::Working) {
        let Some(name) = issue.branch.as_ref().filter(|b| !branches.contains(*b)) else {
            continue;
        };
        let (file, id) = (issue.path(), &issue.id);
        // WHY: a clone that never had the branch (another machine works on it) must not fail for it; the one that started the issue had it.
        if ctx.store.started_here(&id.to_string(), name) {
            problems.push(format!(
                "{file}: its branch `{name}` is gone; if it is merged: issueway move {id} done, else issueway move {id} open (or issueway start {id} --branch <branch> --take)"
            ));
        } else {
            let _ = writeln!(
                notes,
                "note: {file}: the branch `{name}` is not in this clone (git fetch, or it is only where the work is done)"
            );
        }
    }
    notes
}

/// The issues that the comments of a file of the code name, with the lines; none when it is no text or is too large.
fn named_in(ctx: &Ctx, projects: &[Project], name: &str) -> Vec<(usize, Id)> {
    let mut bytes = Vec::new();
    // WHY: the size is asked of the open file, as to look a path up twice takes twice as long.
    let read = std::fs::File::open(ctx.root.join(name)).and_then(|mut file| {
        let about = file.metadata()?;
        if about.is_file() && about.len() <= LARGEST {
            file.read_to_end(&mut bytes)?;
        }
        Ok(())
    });
    let Some(text) = read.ok().and_then(|()| std::str::from_utf8(&bytes).ok()) else {
        return Vec::new();
    };
    let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
    let bare =
        config::project_at(projects, folder).map_or(config::ROOT_PREFIX, |p| p.prefix.as_str());
    issueway_core::todos(text, bare)
}

/// Reads the files on several threads, as most of the time is the wait for the system; what they name is in the order of the files.
fn all_named(ctx: &Ctx, projects: &[Project], names: &[String]) -> Vec<Vec<(usize, Id)>> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let size = names.len().div_ceil(threads).max(1);
    let read = |part: &[String]| -> Vec<Vec<(usize, Id)>> {
        part.iter().map(|n| named_in(ctx, projects, n)).collect()
    };
    let read = &read;
    std::thread::scope(|scope| {
        let parts: Vec<_> = names
            .chunks(size)
            .map(|part| (part, scope.spawn(move || read(part))))
            .collect();
        parts
            .into_iter()
            .flat_map(|(part, thread)| thread.join().unwrap_or_else(|_| read(part)))
            .collect()
    })
}

fn todos(
    ctx: &Ctx,
    files: &[String],
    branch: &Branch,
    issues: &[Issue],
    problems: &mut Vec<String>,
    named: &mut Vec<(String, u32)>,
) {
    let found = all_named(ctx, &branch.projects, files);
    let found = files
        .iter()
        .zip(found)
        .flat_map(|(name, ids)| ids.into_iter().map(move |(line, id)| (name, line, id)));
    for (name, line, id) in found {
        if github::is_github(&id) {
            named.push((format!("{name}:{line}: TODO names"), id.number));
            continue;
        }
        let issue = issues
            .iter()
            .find(|i| i.id.same(&id))
            .or_else(|| issues.iter().find(|i| i.is_named(&id)));
        match issue {
            None => problems.push(format!(
                "{name}:{line}: TODO names #{id}, which does not exist"
            )),
            Some(i) if i.status.closed() => problems.push(format!(
                "{name}:{line}: TODO names #{id}, which is {}",
                i.status.folder()
            )),
            Some(_) => {}
        }
    }
}

pub(crate) fn check(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    args.nothing_else()?;
    // WHY: most of the time git takes is its start, so both start beside the read of the issues.
    let (branch, branches, files) = std::thread::scope(|scope| {
        let branches = scope.spawn(|| ctx.store.branches());
        let files = scope.spawn(|| ctx.store.code_files());
        (Branch::load(ctx), branches.join(), files.join())
    });
    let branch = branch?;
    if branch.fresh {
        return Ok(Output::from(format!(
            "issues: there is no {BRANCH} branch here (issueway init, or git fetch origin); not checked\n"
        )));
    }
    let stopped = |_| "a read of git stopped".to_owned();
    let (branches, files) = (branches.map_err(stopped)??, files.map_err(stopped)??);
    let issues = branch.resolved();
    let mut problems = branch.problems.clone();
    project_problems(&branch, &mut problems);
    problems.extend(issueway_core::check(&issues).into_iter().map(|(_, p)| p));
    let notes = gone_branches(ctx, &branches, &issues, &mut problems);
    let mut named: Vec<(String, u32)> = issues
        .iter()
        .flat_map(|i| {
            i.waits_on
                .iter()
                .filter(|id| github::is_github(id))
                .map(|id| (format!("{}: it waits on", i.path()), id.number))
        })
        .collect();
    todos(ctx, &files, &branch, &issues, &mut problems, &mut named);
    let notes = notes + &gh::closed(ctx, &named, &mut problems);
    if problems.is_empty() {
        Ok(Output::from(format!(
            "{notes}issues: {} files, no problems\n",
            issues.len()
        )))
    } else {
        problems.extend(notes.lines().map(str::to_owned));
        Err(problems.join("\n"))
    }
}
