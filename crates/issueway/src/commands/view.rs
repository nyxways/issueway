//! The commands that show the issues.

use super::branch::{Branch, Ctx};
use super::{Args, Output, USAGE};
use issueway_core::config::Project;
use issueway_core::report::{self, Page};
use issueway_core::{Filter, Issue, Kind, Status, json};
use std::fmt::Write as _;

const PAGE: usize = 40;

fn lines(problems: &[String]) -> String {
    problems.iter().fold(String::new(), |mut out, p| {
        let _ = writeln!(out, "{p}");
        out
    })
}

/// The `--json` output of issues; paging does not go with it.
fn json_issues(issues: &[&Issue]) -> Output {
    let all: Vec<String> = issues.iter().map(|i| json::issue(i, &[])).collect();
    Output::from(format!("{}\n", json::array(&all)))
}

/// The page, when the output is not `--json`.
fn page_or_json(args: &mut Args, default: usize) -> Result<(bool, Page), String> {
    let json = args.flag("--json");
    if json
        && args
            .rest()
            .iter()
            .any(|a| ["--limit", "--offset"].contains(&a.as_str()))
    {
        return Err("--json prints everything; leave --limit and --offset out".to_owned());
    }
    Ok((json, args.page(default)?))
}

fn priorities(branch: &Branch) -> String {
    if branch.config.priorities.is_empty() {
        return String::new();
    }
    let said: Vec<String> = branch
        .config
        .priorities
        .iter()
        .map(|(n, meaning)| format!("{n} {meaning}"))
        .collect();
    format!("priorities: {}\n", said.join(", "))
}

pub(crate) fn help(ctx: &Ctx) -> Output {
    let meanings = Branch::load(ctx)
        .map(|b| priorities(&b))
        .unwrap_or_default();
    Output::from(format!("{USAGE}\n{meanings}"))
}

fn filter(branch: &Branch, args: &mut Args) -> Result<Filter, String> {
    let status = args
        .option("--status")?
        .map(|s| Status::from_folder(&s).ok_or_else(|| format!("status `{s}` is not known")))
        .transpose()?;
    let priority = args
        .option("--priority")?
        .map(|p| {
            p.parse::<u8>()
                .ok()
                .filter(|p| (1..=4).contains(p))
                .ok_or_else(|| "--priority is 1, 2, 3 or 4".to_owned())
        })
        .transpose()?;
    let kind = args
        .option("--kind")?
        .map(|k| Kind::parse(&k).ok_or_else(|| format!("kind `{k}` is not known")))
        .transpose()?;
    let mut tags = Vec::new();
    while let Some(tag) = args.option("--tag")? {
        tags.push(tag);
    }
    let under = args
        .option("--under")?
        .map(|n| branch.find(&n, &args.projects))
        .transpose()?;
    Ok(Filter {
        projects: branch.scope(args)?,
        tags,
        status,
        priority,
        area: args.option("--area")?,
        kind,
        under,
    })
}

pub(crate) fn list(ctx: &Ctx, mut args: Args, as_tree: bool) -> Result<Output, String> {
    let branch = Branch::load(ctx)?;
    let as_tree = args.flag("--tree") || as_tree;
    let filter = filter(&branch, &mut args)?;
    let (as_json, page) = page_or_json(&mut args, PAGE)?;
    args.nothing_else()?;
    let issues = branch.resolved();
    let mut shown = issueway_core::select(&issues, &filter);
    if filter.status.is_none() {
        shown.retain(|i| !i.status.closed());
    }
    if as_json {
        return Ok(json_issues(&shown));
    }
    let text = if as_tree {
        report::tree(&issues, &shown)
    } else {
        report::table(&shown)
    };
    Ok(Output::from(format!(
        "{}{}",
        lines(&branch.problems),
        report::paged(&text, page)
    )))
}

pub(crate) fn search(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let branch = Branch::load(ctx)?;
    let (as_json, page) = page_or_json(&mut args, PAGE)?;
    let wanted = args.rest().join(" ").to_lowercase();
    if wanted.is_empty() {
        return Err("usage: search <text>".to_owned());
    }
    let mut issues = branch.all_full()?;
    issueway_core::resolve_aliases(&mut issues);
    let filter = Filter {
        projects: branch.scope(&args)?,
        ..Filter::default()
    };
    let mut shown = issueway_core::select(&issues, &filter);
    shown.retain(|i| {
        i.title.to_lowercase().contains(&wanted) || i.body.to_lowercase().contains(&wanted)
    });
    if as_json {
        return Ok(json_issues(&shown));
    }
    Ok(Output::from(report::paged(&report::table(&shown), page)))
}

fn folder(project: &Project) -> &str {
    if project.path.is_empty() {
        "."
    } else {
        &project.path
    }
}

pub(crate) fn projects(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let as_json = args.flag("--json");
    args.nothing_else()?;
    let branch = Branch::load(ctx)?;
    let open = |p: &Project| {
        branch
            .issues
            .iter()
            .filter(|i| i.status == Status::Open && i.id.prefix.eq_ignore_ascii_case(&p.prefix))
            .count()
    };
    let text = if as_json {
        let all: Vec<String> = branch
            .projects
            .iter()
            .map(|p| {
                json::object(&[
                    ("prefix", json::string(&p.prefix)),
                    ("path", json::string(folder(p))),
                    ("open", open(p).to_string()),
                ])
            })
            .collect();
        format!("{}\n", json::array(&all))
    } else {
        branch.projects.iter().fold(String::new(), |mut out, p| {
            let _ = writeln!(out, "{:<16} {:<32} {} open", p.prefix, folder(p), open(p));
            out
        })
    };
    Ok(Output::from(text))
}

pub(crate) fn tags(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    args.nothing_else()?;
    let branch = Branch::load(ctx)?;
    let filter = Filter {
        projects: branch.scope(args)?,
        ..Filter::default()
    };
    let shown = issueway_core::select(&branch.issues, &filter);
    let mut out = String::new();
    for (tag, count) in report::tag_counts(&shown) {
        let _ = writeln!(out, "{count:<4} {tag}");
    }
    Ok(Output::from(out))
}

pub(crate) fn stat(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let days = match args.option("--days")? {
        Some(n) => n
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or("--days is a number above 0")?,
        None => 7,
    };
    args.nothing_else()?;
    let branch = Branch::load(ctx)?;
    let scope = branch.scope(&args)?;
    let issues = branch.resolved();
    let shown = issueway_core::select(
        &issues,
        &Filter {
            projects: scope.clone(),
            ..Filter::default()
        },
    );
    let recent = report::recent(&ctx.store.subjects_since(days)?, scope.as_deref());
    let problems = branch.problems.len() + issueway_core::check(&issues).len();
    let mut out = report::stat(&issues, &shown, recent, days, problems);
    out.push_str(&priorities(&branch));
    Ok(Output::from(out))
}

pub(crate) fn show(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let as_json = args.flag("--json");
    let target = args.one("show <N> [--json]")?;
    let branch = Branch::load(ctx)?;
    let id = branch.find(target, &args.projects)?;
    let issue = branch.full(&id)?;
    if as_json {
        let body = [("body", json::string(&issue.body))];
        return Ok(Output::from(format!("{}\n", json::issue(&issue, &body))));
    }
    let issues = branch.resolved();
    let mut out = format!(
        "{id} [{}]\n{}",
        issue.status.folder(),
        issueway_core::render(&issue)
    );
    let below = issueway_core::children(&issues, &id);
    if !below.is_empty() {
        let (closed, total) = issueway_core::progress(&issues, &id);
        let _ = writeln!(out, "\nSub-issues ({closed}/{total} closed):");
        out.push_str(&report::table(&below));
    }
    Ok(Output::from(out))
}

pub(crate) fn log(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    let target = args.one("log <N>")?;
    let branch = Branch::load(ctx)?;
    let id = branch.find(target, &args.projects)?;
    let issue = branch.full(&id)?;
    let specs: Vec<String> = std::iter::once(&issue.id)
        .chain(&issue.aliases)
        .map(|i| format!(":(glob){}/*/{:04}-*.md", i.prefix, i.number))
        .collect();
    let mut out = String::new();
    for line in ctx.store.history(&specs)? {
        let _ = writeln!(out, "{line}");
    }
    Ok(Output::from(out))
}

pub(crate) fn ready(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let (as_json, page) = page_or_json(&mut args, PAGE)?;
    args.nothing_else()?;
    let branch = Branch::load(ctx)?;
    let filter = Filter {
        projects: branch.scope(&args)?,
        ..Filter::default()
    };
    let issues = branch.resolved();
    let impact = issueway_core::impact(&issues);
    let rows: Vec<(&Issue, usize)> = issueway_core::ready(&issues)
        .into_iter()
        .filter(|i| filter.in_projects(i))
        .map(|i| {
            let count = impact
                .iter()
                .find(|(o, _)| o.id == i.id)
                .map_or(0, |(_, c)| *c);
            (i, count)
        })
        .collect();
    if as_json {
        let all: Vec<String> = rows
            .iter()
            .map(|(i, count)| json::issue(i, &[("unblocks", count.to_string())]))
            .collect();
        return Ok(Output::from(format!("{}\n", json::array(&all))));
    }
    Ok(Output::from(report::paged(
        &report::impact_table(&rows),
        page,
    )))
}

pub(crate) fn top(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let page = args.page(10)?;
    args.nothing_else()?;
    let branch = Branch::load(ctx)?;
    let filter = Filter {
        projects: branch.scope(&args)?,
        ..Filter::default()
    };
    let issues = branch.resolved();
    let mut rows = issueway_core::impact(&issues);
    rows.retain(|(i, _)| filter.in_projects(i));
    Ok(Output::from(report::paged(
        &report::impact_table(&rows),
        page,
    )))
}

pub(crate) fn deps(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let page = args.page(PAGE)?;
    let target = args.one("deps <N> [--limit N] [--offset N] [--all]")?;
    let branch = Branch::load(ctx)?;
    let id = branch.find(target, &args.projects)?;
    let text = report::prerequisite_tree(&branch.resolved(), &id);
    Ok(Output::from(report::paged(&text, page)))
}

pub(crate) fn blocks(ctx: &Ctx, mut args: Args) -> Result<Output, String> {
    let page = args.page(PAGE)?;
    let target = args.one("blocks <N> [--limit N] [--offset N] [--all]")?;
    let branch = Branch::load(ctx)?;
    let id = branch.find(target, &args.projects)?;
    let issues = branch.resolved();
    let text = report::table(&issueway_core::dependents(&issues, &id));
    Ok(Output::from(report::paged(&text, page)))
}
