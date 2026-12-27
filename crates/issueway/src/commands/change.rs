//! The commands that change issues. A command that takes a number (`new`, a move to another project) exchanges the branch with `origin` first and says the name only
//! when it is pushed, so that two clones do not give one number twice.
// WHY: this is a driver; it reads files, runs an editor and waits.
#![allow(clippy::disallowed_methods)]

use super::branch::{Branch, Ctx, transact};
use super::{Args, Output, github as gh};
use crate::remote::{self, Fetched, Pushed};
use crate::store::{BRANCH, Change};
use crate::sync;
use issueway_core::report::SUBJECT;
use issueway_core::{Id, Issue, Kind, Status, github, is_tag, next_number, slugify};
use std::collections::HashSet;
use std::path::Path;

type Plan<T> = (Vec<Change>, String, T);

/// Makes the change that `plan` gives, which takes a number, and publishes it when there is an `origin` that has the issues.
fn numbered(
    ctx: &Ctx,
    plan: impl Fn(&Branch) -> Result<Plan<Id>, String>,
) -> Result<(Id, Vec<String>, bool), String> {
    if !remote::enabled(ctx.store) {
        return Ok((transact(ctx, &plan)?, Vec::new(), false));
    }
    let _lock = remote::lock(ctx.store)?;
    let mut mine: Option<Id> = None;
    let mut notes = Vec::new();
    let unpublished =
        |id: &Id, why: &str| format!("issueway: {id} is not published ({why}); run: issueway sync");
    let mut why = String::new();
    for attempt in 0..40_u64 {
        let fetched = remote::fetch(ctx.store);
        if let Fetched::Got = fetched {
            let report = sync::reconcile(ctx.store)?;
            notes.extend(report.lines(mine.as_ref()));
            mine = mine.map(|id| report.now(&id));
        }
        let id = match &mine {
            Some(id) => id.clone(),
            None => transact(ctx, &plan)?,
        };
        mine = Some(id.clone());
        match fetched {
            Fetched::Failed(said) => {
                notes.push(unpublished(&id, &said));
                return Ok((id, notes, false));
            }
            // WHY: the person publishes the issues the first time; the line that says how is given once.
            Fetched::Missing => return Ok((id, notes, true)),
            Fetched::Got => {}
        }
        match remote::push(ctx.store) {
            Pushed::Done => return Ok((id, notes, false)),
            Pushed::Raced(said) => why = said,
            Pushed::Failed(said) => {
                notes.push(unpublished(&id, &said));
                return Ok((id, notes, false));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(
            attempt * 10 + u64::from(std::process::id() % 50),
        ));
    }
    let id = mine.ok_or("no issue was made")?;
    notes.push(unpublished(&id, &why));
    Ok((id, notes, false))
}

pub(crate) fn one_line(what: &str, text: &str) -> Result<String, String> {
    if text.contains(['\n', '\r']) {
        Err(format!("{what} is one line"))
    } else {
        Ok(text.trim().to_owned())
    }
}

fn tag_list(text: &str) -> Result<Vec<String>, String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|t| {
            if is_tag(t) {
                Ok(t.to_owned())
            } else {
                Err(format!("tag `{t}` is not lower case words joined by -"))
            }
        })
        .collect()
}

fn ref_list(text: &str) -> Result<Vec<String>, String> {
    Ok(one_line("--refs", text)?
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect())
}

fn priority_of(text: &str) -> Result<u8, String> {
    text.parse()
        .ok()
        .filter(|p| (1..=4).contains(p))
        .ok_or_else(|| "--priority is 1, 2, 3 or 4".to_owned())
}

fn kind_of(text: &str) -> Result<Kind, String> {
    Kind::parse(text).ok_or_else(|| format!("kind `{text}` is not known"))
}

pub(crate) fn new(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let priority = priority_of(&args.option("--priority")?.ok_or("--priority is needed")?)?;
    let kind = kind_of(&args.option("--kind")?.ok_or("--kind is needed")?)?;
    let area = one_line("--area", &args.option("--area")?.ok_or("--area is needed")?)?;
    let parent = args.option("--parent")?;
    let waits_on = args.option("--waits-on")?.unwrap_or_default();
    let refs = ref_list(&args.option("--refs")?.unwrap_or_default())?;
    let tags = tag_list(&args.option("--tags")?.unwrap_or_default())?;
    let why = args.option("--why")?.unwrap_or_default();
    let done = args.option("--done")?.unwrap_or_default();
    if args.all_projects {
        return Err("a new issue is in one project; name it with -p".to_owned());
    }
    let title = one_line("the title", &args.rest().join(" "))?;
    if title.is_empty() {
        return Err("a title is needed".to_owned());
    }
    let blank = |t: &str| {
        if t.is_empty() {
            "(to write)".to_owned()
        } else {
            t.to_owned()
        }
    };
    let patterns = args.projects.clone();
    let (id, notes, push) = numbered(ctx, |branch| {
        let project = branch.target(&patterns)?;
        let id = Id::new(
            &project.prefix,
            next_number(&project.prefix, branch.names()),
        );
        // WHY: a bare number in a link is in the project of the new issue.
        let own = std::slice::from_ref(&project.prefix);
        let link_patterns = if patterns.is_empty() { &[][..] } else { own };
        let waits_on = branch.find_all(&waits_on, link_patterns)?;
        let issue = Issue {
            slug: slugify(&title),
            status: if waits_on.is_empty() {
                Status::Open
            } else {
                Status::Waiting
            },
            title: title.clone(),
            priority,
            kind,
            area: area.clone(),
            parent: parent
                .as_deref()
                .map(|p| branch.find(p, link_patterns))
                .transpose()?,
            tags: tags.clone(),
            waits_on,
            refs: refs.clone(),
            aliases: Vec::new(),
            owner: None,
            branch: None,
            body: format!(
                "## Why\n\n{}\n\n## Done when\n\n{}\n",
                blank(&why),
                blank(&done)
            ),
            id: id.clone(),
        };
        let mut changes = branch.replace(None, &issue)?;
        changes.extend(branch.record(&project)?);
        Ok((changes, format!("{SUBJECT}{id} new, {title}"), id))
    })?;
    Ok(Output {
        text: format!("{id}\n"),
        notes,
        push,
    })
}

/// The branch the work is on: what the flags say, and for the rest what the tool is run in.
fn work_branch(
    ctx: &Ctx,
    branch: Option<String>,
    worktree: Option<&str>,
) -> Result<String, String> {
    let store = ctx.store;
    std::thread::scope(|scope| {
        let branches = scope.spawn(|| store.branches());
        let name = named_branch(ctx, branch, worktree)?;
        let branches = branches
            .join()
            .map_err(|_| "the read of the branches stopped".to_owned())??;
        usable_branch(ctx, name, &branches)
    })
}

/// The branch the flags or the place name.
fn named_branch(
    ctx: &Ctx,
    branch: Option<String>,
    worktree: Option<&str>,
) -> Result<String, String> {
    let store = ctx.store;
    let name = match (branch, worktree) {
        (Some(name), _) => Some(name),
        (None, Some(path)) => {
            let full = std::path::absolute(path).map_err(|e| format!("{path}: {e}"))?;
            let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
            let top = store.top_level(&full).ok();
            let worktrees = store.worktrees()?;
            let found = top.and_then(|top| worktrees.into_iter().find(|(p, _)| same(p, &top)));
            let (_, name) = found.ok_or_else(|| {
                format!("there is no worktree of this repository at {path}; make one: git worktree add {path} -b <branch>")
            })?;
            name
        }
        (None, None) => store.current_branch(),
    };
    name.ok_or_else(|| {
        "there is no branch here (the checkout is detached); give --branch <name>".to_owned()
    })
}

/// The branch, if work on an issue may be on it.
fn usable_branch(ctx: &Ctx, name: String, branches: &HashSet<String>) -> Result<String, String> {
    let store = ctx.store;
    // WHY: many repositories work straight on the default branch; a branch for each issue is a rule a clone asks for.
    let is_default = || match store.remote_default() {
        Some(default) => name == default,
        None => name == "main" || name == "master",
    };
    let own_branch = store
        .config("issueway.branchPerIssue")
        .is_some_and(|v| ["true", "yes", "on", "1"].contains(&v.to_ascii_lowercase().as_str()));
    if name == BRANCH || (own_branch && is_default()) {
        return Err(format!(
            "`{name}` is not a branch to work on an issue in; make one first: git worktree add ../work -b <branch>, and run start there"
        ));
    }
    if !branches.contains(&name) {
        return Err(format!(
            "there is no branch `{name}`; make it first (git branch {name}), or give --branch a branch that exists"
        ));
    }
    Ok(name)
}

fn done(text: String) -> Output {
    Output {
        text,
        notes: Vec::new(),
        push: true,
    }
}

pub(crate) fn start(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let take = args.flag("--take");
    let branch_flag = args.option("--branch")?;
    let worktree_flag = args.option("--worktree")?;
    let target = args.one("start <N> [--branch B] [--worktree PATH] [--take]")?;
    let name = work_branch(ctx, branch_flag, worktree_flag.as_deref())?;
    // WHY: sessions that share a clone and a branch are told apart only by this name.
    let owner = std::env::var("ISSUEWAY_USER")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .or_else(|| ctx.store.config("issueway.user"))
        .or_else(|| ctx.store.config("user.name"))
        .ok_or("say who you are: git config issueway.user <name>")?;
    let (id, text) = transact(ctx, |branch| {
        let id = branch.find(target, &args.projects)?;
        let old = branch.full(&id)?;
        if old.status.closed() {
            return Err(format!(
                "{id} is {}; open it again first: issueway move {id} open",
                old.status.folder()
            ));
        }
        if old.status == Status::Working {
            let by = format!(
                "{} ({})",
                old.branch.as_deref().unwrap_or("?"),
                old.owner.as_deref().unwrap_or("?")
            );
            if old.branch.as_ref() == Some(&name) && old.owner.as_ref() == Some(&owner) {
                let text = format!("{id} is already being worked on, on {by}\n");
                return Ok((Vec::new(), String::new(), (id, text)));
            }
            if !take {
                return Err(format!(
                    "{id} is already being worked on, on {by}; if that work is yours to take over: issueway start {id} --take"
                ));
            }
        }
        let mut issue = old.clone();
        issue.status = Status::Working;
        issue.branch = Some(name.clone());
        issue.owner = Some(owner.clone());
        let changes = branch.replace(Some(&old), &issue)?;
        let text = format!("{id} -> working on {name} ({owner})\n");
        Ok((changes, format!("{SUBJECT}{id} is working"), (id, text)))
    })?;
    ctx.store.note_started(&id.to_string(), &name);
    Ok(done(text))
}

pub(crate) fn move_issue(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    if !args.projects.is_empty() {
        return move_project(ctx, &args);
    }
    let waits_on = args.option("--waits-on")?.unwrap_or_default();
    let [target, status] = args.rest() else {
        return Err(
            "usage: move <N> open|waiting|done|dropped, or move <N> -p <project>".to_owned(),
        );
    };
    let status =
        Status::from_folder(status).ok_or_else(|| format!("status `{status}` is not known"))?;
    if let Some(number) = github::number(target) {
        if !waits_on.is_empty() {
            return Err("a GitHub issue has no --waits-on".to_owned());
        }
        return gh::close_or_reopen(ctx, number, status);
    }
    if status == Status::Working {
        return Err(format!("say who works on it: issueway start {target}"));
    }
    let text = transact(ctx, |branch| {
        let id = branch.find(target, &[])?;
        let old = branch.full(&id)?;
        let mut issue = old.clone();
        issue.status = status;
        issue.waits_on = if status == Status::Waiting {
            branch.find_all(&waits_on, &[])?
        } else {
            Vec::new()
        };
        if old.status == Status::Working {
            // WHY: a waiting issue that was started goes back to waiting when it is given up, unless all it waits on is done by now.
            if status == Status::Waiting && issue.waits_on.is_empty() {
                issue.waits_on.clone_from(&old.waits_on);
            }
            let resolved = branch.resolved();
            // WHY: whether a GitHub issue is closed is not asked here, so it is taken to be open.
            let unmet = resolved.iter().find(|i| i.id == id).is_some_and(|me| {
                me.waits_on.iter().any(|n| {
                    github::is_github(n)
                        || resolved
                            .iter()
                            .any(|o| o.id.same(n) && o.status != Status::Done)
                })
            });
            if status == Status::Open && unmet {
                issue.status = Status::Waiting;
                issue.waits_on.clone_from(&old.waits_on);
            }
        }
        // WHY: a done issue keeps its branch and owner as a record of where it was built.
        if issue.status != Status::Done {
            issue.branch = None;
            issue.owner = None;
        }
        let changes = branch.replace(Some(&old), &issue)?;
        let now = issue.status.folder();
        Ok((
            changes,
            format!("{SUBJECT}{id} is {now}"),
            format!("{id} -> {now}\n"),
        ))
    })?;
    Ok(done(text))
}

fn move_project(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    let usage = "move <N> -p <project>";
    let target = args.one(usage)?;
    let patterns = args.projects.clone();
    // WHY: the old name is found before anything else: the number the issue takes may change while it is published.
    let was = Branch::load(ctx)?.find(target, &[])?;
    let (id, notes, push) = numbered(ctx, |branch| {
        let found = branch.find(&was.to_string(), &[])?;
        let old = branch.full(&found)?;
        let project = branch.target(&patterns)?;
        let id = Id::new(
            &project.prefix,
            next_number(&project.prefix, branch.names()),
        );
        if Id::new(&project.prefix, old.id.number).same(&old.id) {
            return Err(format!("{} is already in {}", old.id, project.prefix));
        }
        let mut issue = old.clone();
        issue.id = id.clone();
        issue.aliases.push(old.id.clone());
        let mut changes = branch.replace(Some(&old), &issue)?;
        changes.extend(branch.record(&project)?);
        Ok((changes, format!("{SUBJECT}{id} moved from {}", old.id), id))
    })?;
    Ok(Output {
        text: format!("{was} -> {id}\n"),
        notes,
        push,
    })
}

pub(crate) fn set(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let body_file = args.option("--body-file")?;
    let title = args.option("--title")?;
    let priority = args.option("--priority")?;
    let kind = args.option("--kind")?;
    let area = args.option("--area")?;
    let parent = args.option("--parent")?;
    let refs = args.option("--refs")?;
    let tags = args.option("--tags")?;
    let waits_on = args.option("--waits-on")?;
    let target = args.one("set <N> [--title T] [--priority P] ...")?;
    if let Some(number) = github::number(target) {
        let local = [&priority, &kind, &area, &parent, &refs, &tags, &waits_on];
        if local.iter().any(|v| v.is_some()) {
            return Err("a GitHub issue takes --title and --body-file".to_owned());
        }
        return gh::set(ctx, number, title.as_deref(), body_file.as_deref());
    }
    let text = transact(ctx, |branch| {
        let id = branch.find(target, &args.projects)?;
        let old = branch.full(&id)?;
        let mut issue = old.clone();
        if let Some(f) = &body_file {
            issue.body = std::fs::read_to_string(f).map_err(|e| format!("cannot read {f}: {e}"))?;
        }
        if let Some(t) = &title {
            issue.title = one_line("the title", t)?;
            issue.slug = slugify(t);
        }
        if let Some(p) = &priority {
            issue.priority = priority_of(p)?;
        }
        if let Some(k) = &kind {
            issue.kind = kind_of(k)?;
        }
        if let Some(a) = &area {
            issue.area = one_line("--area", a)?;
        }
        if let Some(p) = &parent {
            issue.parent = if p == "none" {
                None
            } else {
                Some(branch.find(p, &args.projects)?)
            };
        }
        if let Some(r) = &refs {
            issue.refs = ref_list(r)?;
        }
        if let Some(t) = &tags {
            issue.tags = tag_list(t)?;
        }
        if let Some(w) = &waits_on {
            issue.waits_on = branch.find_all(w, &args.projects)?;
        }
        let changes = branch.replace(Some(&old), &issue)?;
        Ok((
            changes,
            format!("{SUBJECT}{id} changed"),
            format!("{id} -> {}\n", issue.status.folder()),
        ))
    })?;
    Ok(done(text))
}

pub(crate) fn edit(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    let target = args.one("edit <N>")?;
    let branch = Branch::load(ctx)?;
    let old = branch.full(&branch.find(target, &args.projects)?)?;
    let file = std::env::temp_dir().join(format!("issue-{}-{}.md", old.id, std::process::id()));
    std::fs::write(&file, issueway_core::render(&old))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| {
            if cfg!(windows) {
                "notepad".to_owned()
            } else {
                "vi".to_owned()
            }
        });
    ctx.store.rest();
    let status = std::process::Command::new(&editor)
        .arg(&file)
        .status()
        .map_err(|e| format!("cannot run {editor}: {e}"))?;
    let text =
        std::fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()));
    let _ = std::fs::remove_file(&file);
    if !status.success() {
        return Err(format!("{editor} did not end well; nothing changed"));
    }
    let mut issue = issueway_core::parse(&old.path(), &text?)?;
    issue.slug = slugify(&issue.title);
    let text = transact(ctx, |branch| {
        let current = branch.full(&old.id)?;
        let changes = branch.replace(Some(&current), &issue)?;
        Ok((
            changes,
            format!("{SUBJECT}{} changed", old.id),
            format!("{} -> {}\n", old.id, issue.status.folder()),
        ))
    })?;
    Ok(done(text))
}
