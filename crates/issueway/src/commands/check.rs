//! `check`: what is wrong in the files of the branch, in `issues.toml`, and in the `TODO(#PREFIX-N)` comments of the code.
// WHY: this is a driver; it reads the files of the code.
#![allow(clippy::disallowed_methods)]

use super::branch::{Branch, Ctx};
use super::{Args, Output, github as gh};
use crate::store::BRANCH;
use issueway_core::{Issue, Status};
use issueway_core::{config, github};
use std::fmt::Write as _;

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
    issues: &[Issue],
    problems: &mut Vec<String>,
) -> Result<String, String> {
    let branches = ctx.store.branches()?;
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
    Ok(notes)
}

fn todos(
    ctx: &Ctx,
    branch: &Branch,
    issues: &[Issue],
    problems: &mut Vec<String>,
    named: &mut Vec<(String, u32)>,
) -> Result<(), String> {
    for name in ctx.store.code_files()? {
        let path = ctx.root.join(&name);
        if std::fs::metadata(&path).map_or(true, |m| !m.is_file() || m.len() > LARGEST) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
        let bare = config::project_at(&branch.projects, folder)
            .map_or(config::ROOT_PREFIX, |p| p.prefix.as_str());
        for (line, id) in issueway_core::todos(&text, bare) {
            if github::is_github(&id) {
                named.push((format!("{name}:{line}: TODO names"), id.number));
                continue;
            }
            let found = issues
                .iter()
                .find(|i| i.id.same(&id))
                .or_else(|| issues.iter().find(|i| i.is_named(&id)));
            match found {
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
    Ok(())
}

pub(crate) fn check(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    args.nothing_else()?;
    let branch = Branch::load(ctx)?;
    if branch.fresh {
        return Ok(Output::from(format!(
            "issues: there is no {BRANCH} branch here (issueway init, or git fetch origin); not checked\n"
        )));
    }
    let issues = branch.resolved();
    let mut problems = branch.problems.clone();
    project_problems(&branch, &mut problems);
    problems.extend(issueway_core::check(&issues).into_iter().map(|(_, p)| p));
    let notes = gone_branches(ctx, &issues, &mut problems)?;
    let mut named: Vec<(String, u32)> = issues
        .iter()
        .flat_map(|i| {
            i.waits_on
                .iter()
                .filter(|id| github::is_github(id))
                .map(|id| (format!("{}: it waits on", i.path()), id.number))
        })
        .collect();
    todos(ctx, &branch, &issues, &mut problems, &mut named)?;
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
