//! What the issues say about each other: filters, the order of work, and what is wrong.

use crate::github::is_github;
use crate::id::{Id, same_prefix};
use crate::issue::{Issue, Kind, Status};

/// Writes every link to an old name (`parent`, `waits-on`) as the name the issue has now.
pub fn resolve_aliases(issues: &mut [Issue]) {
    let renamed: Vec<(Id, Id)> = issues
        .iter()
        .flat_map(|i| i.aliases.iter().map(|a| (a.clone(), i.id.clone())))
        .collect();
    let now = |id: &mut Id| {
        if let Some((_, new)) = renamed.iter().find(|(old, _)| old.same(id)) {
            *id = new.clone();
        }
    };
    for issue in issues {
        if let Some(parent) = &mut issue.parent {
            now(parent);
        }
        issue.waits_on.iter_mut().for_each(now);
    }
}

/// The number the next issue of the project `prefix` takes, given every name in use, old names included.
#[must_use]
pub fn next_number<'a>(prefix: &str, names: impl IntoIterator<Item = &'a Id>) -> u32 {
    names
        .into_iter()
        .filter(|n| same_prefix(&n.prefix, prefix))
        .map(|n| n.number)
        .max()
        .map_or(1, |n| n + 1)
}

/// What the filters of `list` keep: an unset one keeps everything.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// The prefixes of the projects.
    pub projects: Option<Vec<String>>,
    pub status: Option<Status>,
    pub priority: Option<u8>,
    pub area: Option<String>,
    pub kind: Option<Kind>,
    /// The sub-issues of this one, at any depth.
    pub under: Option<Id>,
    /// Issues that have all of these tags.
    pub tags: Vec<String>,
}

impl Filter {
    #[must_use]
    pub fn in_projects(&self, issue: &Issue) -> bool {
        self.projects
            .as_ref()
            .is_none_or(|p| p.iter().any(|p| same_prefix(p, &issue.id.prefix)))
    }
}

/// The issues the filter keeps, by priority and then name.
#[must_use]
pub fn select<'a>(issues: &'a [Issue], filter: &Filter) -> Vec<&'a Issue> {
    let mut found: Vec<&Issue> = issues
        .iter()
        .filter(|i| filter.in_projects(i))
        .filter(|i| filter.status.is_none_or(|s| i.status == s))
        .filter(|i| filter.priority.is_none_or(|p| i.priority == p))
        .filter(|i| filter.area.as_ref().is_none_or(|a| i.area == *a))
        .filter(|i| filter.kind.is_none_or(|k| i.kind == k))
        .filter(|i| {
            filter
                .under
                .as_ref()
                .is_none_or(|n| is_under(issues, &i.id, n))
        })
        .filter(|i| filter.tags.iter().all(|t| i.tags.contains(t)))
        .collect();
    found.sort_by_key(|i| (i.priority, &i.id));
    found
}

fn find<'a>(issues: &'a [Issue], id: &Id) -> Option<&'a Issue> {
    issues.iter().find(|i| i.id.same(id))
}

/// Whether `id` is below `ancestor`: its parent, the parent's parent, and so on.
#[must_use]
pub fn is_under(issues: &[Issue], id: &Id, ancestor: &Id) -> bool {
    let mut at = id.clone();
    for _ in 0..=issues.len() {
        let Some(parent) = find(issues, &at).and_then(|i| i.parent.clone()) else {
            return false;
        };
        if parent.same(ancestor) {
            return true;
        }
        at = parent;
    }
    false
}

/// The issues that have `id` as their parent.
#[must_use]
pub fn children<'a>(issues: &'a [Issue], id: &Id) -> Vec<&'a Issue> {
    let mut found: Vec<&Issue> = issues
        .iter()
        .filter(|i| i.parent.as_ref().is_some_and(|p| p.same(id)))
        .collect();
    found.sort_by_key(|i| (i.priority, &i.id));
    found
}

/// How many of the issues below `id` (at any depth) are closed, and how many there are.
#[must_use]
pub fn progress(issues: &[Issue], id: &Id) -> (usize, usize) {
    let below: Vec<&Issue> = issues
        .iter()
        .filter(|i| is_under(issues, &i.id, id))
        .collect();
    let closed = below.iter().filter(|i| i.status.closed()).count();
    (closed, below.len())
}

/// The issues that must be done before `id`: what it waits on, what those wait on, and so on, nearest first.
#[must_use]
pub fn prerequisites<'a>(issues: &'a [Issue], id: &Id) -> Vec<&'a Issue> {
    let mut found: Vec<&Issue> = Vec::new();
    let mut frontier = vec![id.clone()];
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for n in frontier {
            let Some(issue) = find(issues, &n) else {
                continue;
            };
            for wanted in &issue.waits_on {
                if wanted.same(id) || found.iter().any(|f| f.id.same(wanted)) {
                    continue;
                }
                if let Some(prerequisite) = find(issues, wanted) {
                    found.push(prerequisite);
                    next.push(wanted.clone());
                }
            }
        }
        frontier = next;
    }
    found
}

/// The issues that wait on `id`, directly or through others, nearest first.
#[must_use]
pub fn dependents<'a>(issues: &'a [Issue], id: &Id) -> Vec<&'a Issue> {
    let mut found: Vec<&Issue> = Vec::new();
    let mut frontier = vec![id.clone()];
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for n in frontier {
            for issue in issues
                .iter()
                .filter(|i| i.waits_on.iter().any(|w| w.same(&n)))
            {
                if !issue.id.same(id) && !found.iter().any(|f| f.id == issue.id) {
                    found.push(issue);
                    next.push(issue.id.clone());
                }
            }
        }
        frontier = next;
    }
    found
}

/// The issues that can be worked on now: open and not a tracking issue, by priority and then name.
#[must_use]
pub fn ready(issues: &[Issue]) -> Vec<&Issue> {
    let mut found: Vec<&Issue> = issues
        .iter()
        .filter(|i| i.status == Status::Open && i.kind != Kind::Tracking)
        .collect();
    found.sort_by_key(|i| (i.priority, &i.id));
    found
}

/// For each issue that is not closed, how many issues that are not closed wait on it; only those that have any, the most first.
#[must_use]
pub fn impact(issues: &[Issue]) -> Vec<(&Issue, usize)> {
    let mut found: Vec<(&Issue, usize)> = issues
        .iter()
        .filter(|i| !i.status.closed())
        .map(|i| {
            let count = dependents(issues, &i.id)
                .into_iter()
                .filter(|d| !d.status.closed())
                .count();
            (i, count)
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    found.sort_by_key(|(i, count)| (std::cmp::Reverse(*count), i.priority, &i.id));
    found
}

/// The problem with the branch and owner fields, which only a working issue has (a done one keeps them).
fn work_fields(issue: &Issue) -> Option<&'static str> {
    match issue.status {
        Status::Working if issue.branch.is_none() => {
            Some("it is working but names no branch; issueway start records it")
        }
        Status::Working | Status::Done => None,
        _ if issue.branch.is_some() || issue.owner.is_some() => {
            Some("it has a branch or an owner but is not working; remove those lines")
        }
        _ => None,
    }
}

/// What is wrong across the issues, each with the name of the issue it is said of. Call [`resolve_aliases`] first.
#[must_use]
pub fn check(issues: &[Issue]) -> Vec<(Id, String)> {
    let mut problems = Vec::new();
    for (at, issue) in issues.iter().enumerate() {
        let mut say = |text: String| {
            problems.push((issue.id.clone(), format!("{}: {text}", issue.path())));
        };
        for (other_at, other) in issues.iter().enumerate().filter(|(o, _)| *o != at) {
            if other_at > at && other.id.same(&issue.id) {
                say(format!("the name {} is used twice", issue.id));
            }
            if let Some(alias) = issue.aliases.iter().find(|a| other.is_named(a)) {
                say(format!("its old name {alias} is also used by {}", other.id));
            }
        }
        if issue.status == Status::Waiting && issue.waits_on.is_empty() {
            say("it is waiting but names no issue it waits on".to_owned());
        }
        if let Some(problem) = work_fields(issue) {
            say(problem.to_owned());
        }
        if !matches!(issue.status, Status::Waiting | Status::Working) && !issue.waits_on.is_empty()
        {
            say("it has waits-on but is not waiting".to_owned());
        }
        for n in &issue.waits_on {
            if n.same(&issue.id) {
                say("it waits on itself".to_owned());
            } else if !is_github(n) && find(issues, n).is_none() {
                say(format!("it waits on #{n}, which does not exist"));
            }
        }
        match &issue.parent {
            Some(p) if p.same(&issue.id) => say("it is its own parent".to_owned()),
            Some(p) if find(issues, p).is_none() => {
                say(format!("its parent #{p} does not exist"));
            }
            Some(p) if is_under(issues, p, &issue.id) => {
                say(format!("#{p} is below it, so it cannot be its parent"));
            }
            _ => {}
        }
        if issue.kind == Kind::Tracking && issue.status.closed() {
            let (closed, total) = progress(issues, &issue.id);
            if closed < total {
                say(format!(
                    "it is closed but {} issues below it are not",
                    total - closed
                ));
            }
        }
        if matches!(issue.status, Status::Waiting | Status::Working)
            && dependents(issues, &issue.id)
                .iter()
                .any(|d| issue.waits_on.iter().any(|w| w.same(&d.id)))
        {
            say("it waits on itself through other issues".to_owned());
        }
        let all_done = !issue.waits_on.is_empty()
            && issue
                .waits_on
                .iter()
                .all(|n| find(issues, n).is_some_and(|o| o.status == Status::Done));
        if issue.status == Status::Waiting && all_done {
            say("everything it waits on is done; move it to open".to_owned());
        }
    }
    problems
}

/// The issues a `TODO(#PREFIX-N)` in a text names, with the line; a bare number is in the project `bare`.
#[must_use]
pub fn todos(text: &str, bare: &str) -> Vec<(usize, Id)> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some((_, after)) = rest.split_once("TODO(#") {
            let name: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if let Some(id) = Id::parse(&name, Some(bare)) {
                found.push((index + 1, id));
            }
            rest = after;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> Id {
        Id::parse(text, Some("R")).unwrap_or_else(|| Id::new("BAD", 0))
    }

    fn issue(name: &str, status: Status, waits_on: &[&str]) -> Issue {
        Issue {
            id: id(name),
            slug: "x".to_owned(),
            status,
            title: "A title".to_owned(),
            priority: 2,
            kind: Kind::Feature,
            area: "a".to_owned(),
            parent: None,
            tags: Vec::new(),
            waits_on: waits_on.iter().map(|w| id(w)).collect(),
            refs: Vec::new(),
            aliases: Vec::new(),
            owner: None,
            branch: None,
            body: String::new(),
        }
    }

    fn names(found: &[&Issue]) -> Vec<String> {
        found.iter().map(|i| i.id.to_string()).collect()
    }

    fn says(issues: &[Issue], wanted: &str) -> bool {
        check(issues).iter().any(|(_, p)| p.contains(wanted))
    }

    #[test]
    fn numbers_are_per_project_and_old_names_are_not_used_again() {
        let used = [id("R-3"), id("GW-9"), id("R-5")];
        assert_eq!(next_number("R", &used), 6);
        assert_eq!(next_number("gw", &used), 10);
        assert_eq!(next_number("NEW", &used), 1);
    }

    #[test]
    fn links_cross_projects_and_follow_old_names() {
        let mut moved = issue("GW-1", Status::Open, &[]);
        moved.aliases = vec![id("R-1")];
        let mut all = [moved, issue("R-2", Status::Waiting, &["R-1"])];
        resolve_aliases(&mut all);
        assert_eq!(names(&prerequisites(&all, &id("R-2"))), ["GW-1"]);
        assert_eq!(names(&dependents(&all, &id("GW-1"))), ["R-2"]);
        assert!(check(&all).is_empty(), "{:?}", check(&all));
        let clash = [
            all.first()
                .cloned()
                .unwrap_or_else(|| issue("R-9", Status::Open, &[])),
            issue("R-1", Status::Open, &[]),
        ];
        assert!(says(&clash, "old name R-1"));
    }

    #[test]
    fn what_waits_on_what_is_followed_through_the_chain() {
        let all = [
            issue("R-1", Status::Open, &[]),
            issue("R-2", Status::Waiting, &["R-1"]),
            issue("B-3", Status::Waiting, &["R-2"]),
            issue("R-4", Status::Waiting, &["R-1"]),
            issue("R-5", Status::Open, &[]),
        ];
        assert_eq!(names(&dependents(&all, &id("R-1"))), ["R-2", "R-4", "B-3"]);
        assert_eq!(names(&prerequisites(&all, &id("B-3"))), ["R-2", "R-1"]);
        assert_eq!(names(&ready(&all)), ["R-1", "R-5"]);
        let rows: Vec<(String, usize)> = impact(&all)
            .iter()
            .map(|(i, c)| (i.id.to_string(), *c))
            .collect();
        assert_eq!(rows, [("R-1".to_owned(), 3), ("R-2".to_owned(), 1)]);
    }

    #[test]
    fn what_is_wrong_is_said() {
        assert!(says(
            &[
                issue("R-1", Status::Open, &[]),
                issue("R-1", Status::Done, &[])
            ],
            "used twice"
        ));
        assert!(says(
            &[issue("R-1", Status::Waiting, &[])],
            "names no issue"
        ));
        assert!(says(
            &[issue("R-1", Status::Waiting, &["R-9"])],
            "does not exist"
        ));
        assert!(says(&[issue("R-1", Status::Open, &["R-1"])], "not waiting"));
        assert!(says(&[issue("R-1", Status::Working, &[])], "no branch"));
        let circle = [
            issue("R-1", Status::Waiting, &["B-2"]),
            issue("B-2", Status::Waiting, &["R-1"]),
        ];
        assert!(says(&circle, "through other issues"));
        assert!(says(
            &[
                issue("R-1", Status::Done, &[]),
                issue("R-2", Status::Waiting, &["R-1"])
            ],
            "move it to open"
        ));
        let mut parent = issue("R-1", Status::Done, &[]);
        parent.kind = Kind::Tracking;
        let mut child = issue("B-1", Status::Open, &[]);
        child.parent = Some(id("R-1"));
        assert!(says(&[parent.clone(), child.clone()], "below it are not"));
        parent.parent = Some(id("B-1"));
        assert!(says(&[parent, child], "cannot be its parent"));
    }

    #[test]
    fn a_todo_names_its_issue() {
        // WHY: the marker is built so that a scan of this repository does not find this test.
        let t = ["TO", "DO"].concat();
        assert_eq!(
            todos(
                &format!("a\n// {t}(#12): x {t}(#MY-APP-3)\n{t}(x) {t}(#)"),
                "R"
            ),
            [(2, id("R-12")), (2, id("MY-APP-3"))]
        );
    }
}
