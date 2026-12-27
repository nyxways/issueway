//! The text the commands print.

use crate::graph::{Links, impact, ready};
use crate::id::{Id, same_prefix};
use crate::issue::{Issue, Kind, Status};
use std::fmt::Write as _;

/// The end of the line of a working issue: the branch and who works on it.
fn on_branch(issue: &Issue) -> String {
    match &issue.branch {
        Some(branch) if issue.status == Status::Working => match &issue.owner {
            Some(owner) => format!("  (on {branch}, {owner})"),
            None => format!("  (on {branch})"),
        },
        _ => String::new(),
    }
}

/// One line for each issue: name, status, priority, kind, area, title, and what it waits on.
#[must_use]
pub fn table(issues: &[&Issue]) -> String {
    let mut out = String::new();
    for i in issues {
        let waits = if i.waits_on.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = i.waits_on.iter().map(ToString::to_string).collect();
            format!("  (waits on {})", ids.join(", "))
        };
        let _ = writeln!(
            out,
            "{:<8} {:<8} p{} {:<8} {:<10} {}{waits}{}",
            i.id,
            i.status.folder(),
            i.priority,
            i.kind.name(),
            i.area,
            i.title,
            on_branch(i)
        );
    }
    out
}

/// One line for each issue with the number of issues it makes possible.
#[must_use]
pub fn impact_table(rows: &[(&Issue, usize)]) -> String {
    let mut out = String::new();
    for (i, count) in rows {
        let _ = writeln!(
            out,
            "{:<8} {:<8} p{} {:<8} {:<10} unblocks {:<3} {}",
            i.id,
            i.status.folder(),
            i.priority,
            i.kind.name(),
            i.area,
            count,
            i.title
        );
    }
    out
}

/// The prerequisites of `id` as a tree; an issue met again is marked.
#[must_use]
pub fn prerequisite_tree(issues: &[Issue], id: &Id) -> String {
    let mut out = String::new();
    prerequisite_line(issues, id, 0, &mut Vec::new(), &mut out);
    out
}

fn prerequisite_line(
    issues: &[Issue],
    id: &Id,
    depth: usize,
    seen: &mut Vec<Id>,
    out: &mut String,
) {
    let Some(issue) = issues.iter().find(|i| i.id.same(id)) else {
        if depth > 0 && crate::github::is_github(id) {
            let _ = writeln!(out, "{}{id}", "  ".repeat(depth));
        }
        return;
    };
    let again = seen.contains(&issue.id);
    seen.push(issue.id.clone());
    let _ = writeln!(
        out,
        "{}{} {} p{} {}{}",
        "  ".repeat(depth),
        issue.id,
        issue.status.folder(),
        issue.priority,
        issue.title,
        if again { "  (above)" } else { "" }
    );
    if !again && depth < 32 {
        for wanted in &issue.waits_on {
            prerequisite_line(issues, wanted, depth + 1, seen, out);
        }
    }
}

/// The selected issues as a tree: an issue whose parent is not selected is a root; a tracking issue shows how many issues below it are closed.
#[must_use]
pub fn tree(all: &[Issue], selected: &[&Issue]) -> String {
    let links = Links::of(all);
    let mut is_selected = vec![false; all.len()];
    for at in selected.iter().filter_map(|i| links.at(&i.id)) {
        is_selected.get_mut(at).into_iter().for_each(|s| *s = true);
    }
    let shown = |id: &Id| links.at(id).and_then(|at| is_selected.get(at)) == Some(&true);
    let mut out = String::new();
    for root in selected
        .iter()
        .filter(|i| i.parent.as_ref().is_none_or(|p| !shown(p)))
    {
        tree_line(&links, &shown, root, 0, &mut out);
    }
    out
}

fn tree_line(
    links: &Links,
    shown: &impl Fn(&Id) -> bool,
    issue: &Issue,
    depth: usize,
    out: &mut String,
) {
    let progress = if issue.kind == Kind::Tracking {
        let (closed, total) = links.progress(&issue.id);
        format!(" [{closed}/{total}]")
    } else {
        String::new()
    };
    let _ = writeln!(
        out,
        "{}{} {} p{} {} {}{progress}{}",
        "  ".repeat(depth),
        issue.id,
        issue.status.folder(),
        issue.priority,
        issue.kind.name(),
        issue.title,
        on_branch(issue)
    );
    for child in links.children(&issue.id) {
        if depth < 32 && shown(&child.id) {
            tree_line(links, shown, child, depth + 1, out);
        }
    }
}

/// The tags in use and how many issues have each, the most used first.
#[must_use]
pub fn tag_counts(issues: &[&Issue]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for tag in issues.iter().flat_map(|i| &i.tags) {
        match counts.iter_mut().find(|(t, _)| t == tag) {
            Some((_, n)) => *n += 1,
            None => counts.push((tag.clone(), 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts
}

/// The start of the subject of every commit the tool makes.
pub const SUBJECT: &str = "issues: ";

/// What happened to the issues lately, counted from the subjects of the commits of the branch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recent {
    pub opened: usize,
    pub done: usize,
    pub dropped: usize,
}

/// Counts the subjects `issues: PREFIX-N new, …`, `… is done` and `… is dropped` of the given projects.
#[must_use]
pub fn recent(subjects: &[String], projects: Option<&[String]>) -> Recent {
    let mut found = Recent::default();
    for subject in subjects {
        let Some((name, what)) = subject
            .strip_prefix(SUBJECT)
            .and_then(|r| r.split_once(' '))
        else {
            continue;
        };
        let Some(id) = Id::parse(name, None) else {
            continue;
        };
        if projects.is_some_and(|p| !p.iter().any(|p| same_prefix(p, &id.prefix))) {
            continue;
        }
        if what.starts_with("new,") {
            found.opened += 1;
        } else if what == "is done" {
            found.done += 1;
        } else if what == "is dropped" {
            found.dropped += 1;
        }
    }
    found
}

/// The summary `stat` prints for `issues`; `all` is every issue, which is what waits are followed through.
#[must_use]
pub fn stat(
    all: &[Issue],
    issues: &[&Issue],
    recent: Recent,
    days: u32,
    problems: usize,
) -> String {
    let count = |status: Status| issues.iter().filter(|i| i.status == status).count();
    let live: Vec<&&Issue> = issues.iter().filter(|i| !i.status.closed()).collect();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} issues: open {}, working {}, waiting {}, done {}, dropped {}",
        issues.len(),
        count(Status::Open),
        count(Status::Working),
        count(Status::Waiting),
        count(Status::Done),
        count(Status::Dropped)
    );
    let by_priority: Vec<String> = (1..=4u8)
        .map(|p| format!("p{p} {}", live.iter().filter(|i| i.priority == p).count()))
        .collect();
    let _ = writeln!(out, "not closed, by priority: {}", by_priority.join(", "));
    let by_kind: Vec<String> = Kind::ALL
        .into_iter()
        .map(|k| (k, live.iter().filter(|i| i.kind == k).count()))
        .filter(|(_, n)| *n > 0)
        .map(|(k, n)| format!("{} {n}", k.name()))
        .collect();
    let _ = writeln!(out, "not closed, by kind: {}", by_kind.join(", "));
    let shown = |i: &Issue| issues.iter().any(|s| s.id == i.id);
    let ready: Vec<&Issue> = ready(all).into_iter().filter(|i| shown(i)).collect();
    let ready_at = |p: u8| ready.iter().filter(|i| i.priority == p).count();
    let _ = writeln!(
        out,
        "ready now: {} (p1 {}, p2 {}, p3 {}, p4 {})",
        ready.len(),
        ready_at(1),
        ready_at(2),
        ready_at(3),
        ready_at(4)
    );
    let most: Vec<(&Issue, usize)> = impact(all)
        .into_iter()
        .filter(|(i, _)| shown(i))
        .take(3)
        .collect();
    if !most.is_empty() {
        let _ = writeln!(out, "makes the most possible:");
        out.push_str(&impact_table(&most));
    }
    let _ = writeln!(
        out,
        "last {days} days: {} opened, {} done, {} dropped",
        recent.opened, recent.done, recent.dropped
    );
    if problems == 0 {
        let _ = writeln!(out, "files: no problems");
    } else {
        let _ = writeln!(
            out,
            "files: {problems} problems (`issueway check` names them)"
        );
    }
    out
}

/// How many lines of a long output are printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    /// None prints to the end.
    pub limit: Option<usize>,
    /// The lines before the page.
    pub offset: usize,
}

/// The page of `text`, and as its last line what is not shown and how to see it.
#[must_use]
pub fn paged(text: &str, page: Page) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    let end = page
        .limit
        .map_or(total, |limit| page.offset.saturating_add(limit).min(total));
    let mut out = String::new();
    for line in lines
        .iter()
        .skip(page.offset)
        .take(end.saturating_sub(page.offset))
    {
        out.push_str(line);
        out.push('\n');
    }
    if page.offset >= total && total > 0 {
        let _ = writeln!(
            out,
            "(there are {total} lines, none at --offset {}: --all shows them)",
            page.offset
        );
    } else if end < total {
        let _ = writeln!(
            out,
            "({} more not shown: --offset {end}, or --all)",
            total - end
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_a_slice_of_the_lines_and_says_what_is_left() {
        let text = (1..=10).fold(String::new(), |mut s, n| {
            let _ = writeln!(s, "line {n}");
            s
        });
        let page = |limit, offset| paged(&text, Page { limit, offset });
        assert_eq!(page(None, 0), text);
        assert_eq!(page(Some(20), 0), text);
        assert_eq!(
            page(Some(3), 3),
            "line 4\nline 5\nline 6\n(4 more not shown: --offset 6, or --all)\n"
        );
        assert_eq!(page(None, 8), "line 9\nline 10\n");
        assert!(page(Some(3), 10).starts_with("(there are 10 lines, none at --offset 10"));
        assert_eq!(
            paged(
                "",
                Page {
                    limit: Some(3),
                    offset: 0
                }
            ),
            ""
        );
    }

    #[test]
    fn the_subjects_of_the_tool_are_counted_and_other_subjects_are_not() {
        let subjects: Vec<String> = [
            "issues: R-5 new, A title",
            "issues: GW-6 new, Another",
            "issues: R-5 is done",
            "issues: R-7 is dropped",
            "issues: R-8 is open",
            "issues: import",
            "fix: something",
        ]
        .map(str::to_owned)
        .into();
        assert_eq!(
            recent(&subjects, None),
            Recent {
                opened: 2,
                done: 1,
                dropped: 1
            }
        );
        assert_eq!(recent(&subjects, Some(&["gw".to_owned()])).opened, 1);
    }
}
