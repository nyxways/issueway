//! The commands on GitHub issues (`GH-N`), and where the commands on the issues of the repository show or check them.
// WHY: this is a driver; it reads the files it is given.
#![allow(clippy::disallowed_methods)]

use super::branch::{Branch, Ctx, transact};
use super::change::one_line;
use super::{Args, Output};
use crate::github::{GitHub, Item, LIMIT, Miss};
use crate::remote::{self, Fetched};
use crate::sync;
use issueway_core::github::{self, PUBLISHED};
use issueway_core::report::SUBJECT;
use issueway_core::{Issue, Status, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;

fn name(number: u32) -> String {
    format!("GH-{number}")
}

fn read(file: &str) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))
}

fn row(item: &Item) -> String {
    format!(
        "{:<8} {:<8} {}\n",
        name(item.number),
        item.state,
        item.title
    )
}

fn object(item: &Item, extra: &[(&str, String)]) -> String {
    let mut fields = vec![
        ("name", json::string(&name(item.number))),
        ("status", json::string(&item.state)),
        ("title", json::string(&item.title)),
        ("url", json::string(&item.url)),
    ];
    fields.extend(extra.iter().cloned());
    json::object(&fields)
}

/// What `--github` adds to a list: rows of text, `--json` objects and what is to be told.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub rows: String,
    pub objects: Vec<String>,
    pub notes: Vec<String>,
}

/// The open issues, or those GitHub finds for `text`. A GitHub that cannot be read is one line to tell.
pub(crate) fn found(ctx: &Ctx, text: Option<&str>) -> Found {
    let items = GitHub::of(ctx.root).and_then(|gh| match text {
        Some(text) => gh.search(text),
        None => gh.open(),
    });
    match items {
        Ok(items) => Found {
            rows: items.iter().map(row).collect(),
            objects: items.iter().map(|i| object(i, &[])).collect(),
            notes: (items.len() >= LIMIT)
                .then(|| format!("issueway: only the first {LIMIT} GitHub issues were read"))
                .into_iter()
                .collect(),
        },
        Err(why) => Found {
            notes: vec![format!("issueway: GitHub was not read ({why})")],
            ..Found::default()
        },
    }
}

pub(crate) fn show(ctx: &Ctx, number: u32, as_json: bool) -> Result<Output, String> {
    let full = GitHub::of(ctx.root)?.view(number)?;
    if as_json {
        let comments: Vec<String> = full
            .comments
            .iter()
            .map(|c| {
                json::object(&[
                    ("author", json::string(&c.author)),
                    ("created", json::string(&c.created)),
                    ("body", json::string(&c.body)),
                ])
            })
            .collect();
        let extra = [
            ("author", json::string(&full.author)),
            ("body", json::string(&full.body)),
            ("comments", json::array(&comments)),
        ];
        return Ok(Output::from(format!("{}\n", object(&full.item, &extra))));
    }
    let item = &full.item;
    let mut out = format!(
        "{} [{}]\ntitle: {}\nauthor: {}\nurl: {}\n\n{}\n",
        name(item.number),
        item.state,
        item.title,
        full.author,
        item.url,
        full.body.trim_end()
    );
    for c in &full.comments {
        let _ = writeln!(
            out,
            "\n--- comment by {}, {}\n{}",
            c.author,
            c.created,
            c.body.trim_end()
        );
    }
    Ok(Output::from(out))
}

/// The GitHub issues `issue` names, as text to put after it and as the value of its `--json` key; none when it names none.
pub(crate) fn linked(ctx: &Ctx, issue: &Issue) -> Option<(String, String)> {
    // WHY: most issues name none, and to ask for the address of origin takes time.
    if github::linked(issue, None).is_empty()
        && !issue.refs.iter().any(|r| r.starts_with(PUBLISHED))
    {
        return None;
    }
    let gh = GitHub::of(ctx.root).ok();
    let numbers = github::linked(issue, gh.as_ref().map(|g| g.repository.as_str()));
    if numbers.is_empty() {
        return None;
    }
    let mut text = "\nGitHub:\n".to_owned();
    let mut objects = Vec::new();
    // WHY: after one failure to read, the others are not waited for.
    let mut unreadable = false;
    for number in numbers {
        let item = match gh.as_ref().filter(|_| !unreadable).map(|g| g.state(number)) {
            Some(Ok(item)) => Some(item),
            Some(Err(Miss::Failed(_))) => {
                unreadable = true;
                None
            }
            Some(Err(Miss::Missing)) | None => None,
        };
        let null = || "null".to_owned();
        if let Some(item) = item {
            text.push_str(&row(&item));
            objects.push(object(&item, &[]));
        } else {
            let _ = writeln!(text, "{}", name(number));
            objects.push(json::object(&[
                ("name", json::string(&name(number))),
                ("status", null()),
                ("title", null()),
                ("url", null()),
            ]));
        }
    }
    Some((text, json::array(&objects)))
}

/// Adds to `problems` each place that names a GitHub issue that is closed or not there; gives a note when GitHub cannot be asked.
pub(crate) fn closed(ctx: &Ctx, places: &[(String, u32)], problems: &mut Vec<String>) -> String {
    if places.is_empty() {
        return String::new();
    }
    let note = |why: &str| format!("note: GitHub issues are not checked ({why})\n");
    let gh = match GitHub::of(ctx.root) {
        Ok(gh) => gh,
        Err(why) => return note(&why),
    };
    let mut known: BTreeMap<u32, Option<&str>> = BTreeMap::new();
    for (place, number) in places {
        let wrong = if let Some(wrong) = known.get(number) {
            *wrong
        } else {
            let wrong = match gh.state(*number) {
                Ok(item) => (item.state != "open").then_some("closed"),
                Err(Miss::Missing) => Some("not there"),
                Err(Miss::Failed(why)) => return note(&why),
            };
            known.insert(*number, wrong);
            wrong
        };
        if let Some(wrong) = wrong {
            problems.push(format!("{place} #{}, which is {wrong}", name(*number)));
        }
    }
    String::new()
}

pub(crate) fn new(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let usage = "usage: new <title> --github [--body-file F]";
    let body_file = args.option("--body-file")?;
    let words = args.rest();
    if words.iter().any(|w| w.starts_with("--")) || !args.projects.is_empty() || args.all_projects {
        return Err(usage.to_owned());
    }
    let title = one_line("the title", &words.join(" "))?;
    if title.is_empty() {
        return Err("a title is needed".to_owned());
    }
    let body = body_file
        .as_deref()
        .map(read)
        .transpose()?
        .unwrap_or_default();
    let (number, url) = GitHub::of(ctx.root)?.create(&title, &body)?;
    Ok(Output::from(format!("{} {url}\n", name(number))))
}

pub(crate) fn set(
    ctx: &Ctx,
    number: u32,
    title: Option<&str>,
    body_file: Option<&str>,
) -> Result<Output, String> {
    if title.is_none() && body_file.is_none() {
        return Err("usage: set GH-N [--title T] [--body-file F]".to_owned());
    }
    let title = title.map(|t| one_line("the title", t)).transpose()?;
    let body = body_file.map(read).transpose()?;
    let url = GitHub::of(ctx.root)?.edit(number, title.as_deref(), body.as_deref())?;
    Ok(Output::from(format!("{} {url}\n", name(number))))
}

pub(crate) fn comment(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let usage = "usage: comment GH-N <text>, or comment GH-N --body-file F";
    let body_file = args.option("--body-file")?;
    let Some((target, words)) = args.rest().split_first() else {
        return Err(usage.to_owned());
    };
    let number = github::number(target).ok_or(usage)?;
    let body = match (body_file, words.is_empty()) {
        (Some(file), true) => read(&file)?,
        (None, false) => words.join(" "),
        _ => return Err(usage.to_owned()),
    };
    let url = GitHub::of(ctx.root)?.comment(number, &body)?;
    Ok(Output::from(format!("{url}\n")))
}

pub(crate) fn close_or_reopen(ctx: &Ctx, number: u32, status: Status) -> Result<Output, String> {
    let (reason, now) = match status {
        Status::Done => (Some("completed"), "done"),
        Status::Dropped => (Some("not planned"), "dropped"),
        Status::Open => (None, "open"),
        Status::Working | Status::Waiting => {
            return Err("a GitHub issue is open, done or dropped".to_owned());
        }
    };
    GitHub::of(ctx.root)?.set_closed(number, reason)?;
    Ok(Output::from(format!("{} -> {now}\n", name(number))))
}

/// Makes the GitHub issue of an issue, or writes its title and text over the one it has.
pub(crate) fn publish(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    let usage = "publish <N>";
    let target = args.one(usage)?;
    if github::number(target).is_some() {
        return Err(format!("usage: {usage}, with an issue of this repository"));
    }
    let gh = GitHub::of(ctx.root)?;
    // WHY: a link another clone made is taken in first, so that no second GitHub issue is made.
    let mut notes = Vec::new();
    let mut id = Branch::load(ctx)?.find(target, &args.projects)?;
    let _lock = if remote::enabled(ctx.store) {
        let lock = remote::lock(ctx.store)?;
        if let Fetched::Got = remote::fetch(ctx.store) {
            let report = sync::reconcile(ctx.store)?;
            notes.extend(report.lines(None));
            id = report.now(&id);
        }
        Some(lock)
    } else {
        None
    };
    // WHY: a branch that may not be written is found before anything is made on GitHub.
    transact(ctx, |_| Ok((Vec::new(), String::new(), ())))?;
    let issue = Branch::load(ctx)?.full(&id)?;
    let done = |number: u32, url: &str, notes| {
        Ok(Output {
            text: format!("{id} -> {} {url}\n", name(number)),
            notes,
            push: true,
        })
    };
    if let Some(number) = github::published(&issue.refs, &gh.repository) {
        let url = gh.edit(number, Some(&issue.title), Some(&issue.body))?;
        return done(number, &url, notes);
    }
    let (number, url) = gh.create(&issue.title, &issue.body)?;
    let link = format!("{PUBLISHED}{url}");
    transact(ctx, |branch| {
        let old = branch.full(&id)?;
        let mut issue = old.clone();
        issue.refs.push(link.clone());
        let changes = branch.replace(Some(&old), &issue)?;
        let message = format!("{SUBJECT}{id} published as {}", name(number));
        Ok((changes, message, ()))
    })
    .map_err(|e| {
        format!(
            "{} was made ({url}), but {id} does not say so: {e}; add {link} to its refs: issueway set {id} --refs",
            name(number)
        )
    })?;
    done(number, &url, notes)
}
