//! Replays a change that another clone has not seen onto the branch as that clone left it: an issue whose number was taken gets the next one, with the links to it,
//! and two changes of one issue are merged field by field.

use crate::config;
use crate::graph::next_number;
use crate::id::Id;
use crate::issue::{Issue, parse, render, split_path};
use std::collections::{BTreeMap, BTreeSet};

/// Files of the branch, path to text.
pub type Files = BTreeMap<String, String>;

/// One change to a file of the branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Write { path: String, text: String },
    Remove { path: String },
}

/// What a replay of several commits keeps from one to the next.
#[derive(Debug, Default)]
pub struct State {
    /// The new name of each issue that got one, old name to new.
    pub renamed: BTreeMap<Id, Id>,
    /// Prefixes that the other side names otherwise, ours to theirs.
    prefixes: Vec<(String, String)>,
    /// What was changed on both sides, one line each; ours was kept.
    pub conflicts: Vec<String>,
    /// Names the commits that are replayed use, which a new number must not take.
    pub reserved: BTreeSet<Id>,
}

/// The names an issue file holds: its own and its old ones.
#[must_use]
pub fn names_in(path: &str, text: &str) -> Vec<Id> {
    let Some((id, _, _)) = split_path(path) else {
        return Vec::new();
    };
    let mut names = vec![id];
    if let Ok(issue) = parse(path, text) {
        names.extend(issue.aliases);
    }
    names
}

impl State {
    /// The name the issue `id` of the replayed commits has now.
    #[must_use]
    pub fn now(&self, id: &Id) -> Id {
        self.renamed.get(id).cloned().unwrap_or_else(|| id.clone())
    }

    /// `text` with `#OLD` written as `#NEW` for every new name.
    #[must_use]
    pub fn rewrite(&self, text: &str) -> String {
        if self.renamed.is_empty() {
            return text.to_owned();
        }
        let mut out = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('#') {
            out.push_str(before);
            out.push('#');
            let name: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            match Id::parse(&name, None).and_then(|id| self.renamed.get(&id)) {
                Some(new) => {
                    out.push_str(&new.to_string());
                    rest = after.get(name.len()..).unwrap_or("");
                }
                None => rest = after,
            }
        }
        out.push_str(rest);
        out
    }

    /// The issue with every name in it written as it is now.
    fn renamed_issue(&self, mut issue: Issue) -> Issue {
        issue.id = self.now(&issue.id);
        issue.parent = issue.parent.map(|p| self.now(&p));
        issue.waits_on = issue.waits_on.iter().map(|n| self.now(n)).collect();
        issue.aliases = issue.aliases.iter().map(|n| self.now(n)).collect();
        issue.title = self.rewrite(&issue.title);
        issue.body = self.rewrite(&issue.body);
        issue
    }
}

/// The path and issue in `files` that has the name `id`, or had it.
fn find(files: &Files, id: &Id) -> Option<(String, Issue)> {
    let mut old = None;
    for (path, text) in files {
        let Ok(issue) = parse(path, text) else {
            continue;
        };
        if issue.id.same(id) {
            return Some((path.clone(), issue));
        }
        if issue.is_named(id) {
            old = Some((path.clone(), issue));
        }
    }
    old
}

/// The issues of the files of one side of a commit, by the name they have there.
fn issues(files: &Files) -> BTreeMap<Id, Issue> {
    files
        .iter()
        .filter_map(|(path, text)| parse(path, text).ok())
        .map(|i| (i.id.clone(), i))
        .collect()
}

fn pick<T: PartialEq + Clone>(
    base: &T,
    ours: &T,
    theirs: &T,
    field: &str,
    lost: &mut Vec<String>,
) -> T {
    if ours == base {
        theirs.clone()
    } else {
        if theirs != base && theirs != ours {
            lost.push(field.to_owned());
        }
        ours.clone()
    }
}

/// The issue with what each side changed since `base`; where both changed a field, ours is kept and the field is named.
#[must_use]
pub fn merge_issue(base: &Issue, ours: &Issue, theirs: &Issue) -> (Issue, Vec<String>) {
    let mut lost = Vec::new();
    macro_rules! merged {
        ($field:ident) => {
            pick(
                &base.$field,
                &ours.$field,
                &theirs.$field,
                stringify!($field),
                &mut lost,
            )
        };
    }
    let mut aliases = theirs.aliases.clone();
    for alias in &ours.aliases {
        if !aliases.contains(alias) {
            aliases.push(alias.clone());
        }
    }
    let issue = Issue {
        id: merged!(id),
        slug: merged!(slug),
        status: merged!(status),
        title: merged!(title),
        priority: merged!(priority),
        kind: merged!(kind),
        area: merged!(area),
        parent: merged!(parent),
        tags: merged!(tags),
        waits_on: merged!(waits_on),
        refs: merged!(refs),
        owner: merged!(owner),
        branch: merged!(branch),
        body: merged!(body),
        aliases,
    };
    (issue, lost)
}

struct Step<'a> {
    state: &'a mut State,
    tip: &'a mut Files,
    changes: Vec<Change>,
}

impl Step<'_> {
    fn write(&mut self, path: String, text: String) {
        self.tip.insert(path.clone(), text.clone());
        self.changes.push(Change::Write { path, text });
    }

    fn remove(&mut self, path: &str) {
        if self.tip.remove(path).is_some() {
            self.changes.push(Change::Remove {
                path: path.to_owned(),
            });
        }
    }

    /// Gives a new number to each issue the commit makes whose name the other side has taken.
    fn rename(&mut self, before: &BTreeMap<Id, Issue>, after: &BTreeMap<Id, Issue>) {
        for (id, issue) in after {
            if before.contains_key(id) {
                continue;
            }
            let mut wanted = self.state.now(id);
            if let Some((_, theirs)) = self
                .state
                .prefixes
                .iter()
                .find(|(ours, _)| *ours == wanted.prefix)
            {
                wanted.prefix.clone_from(theirs);
            }
            let taken = find(self.tip, &wanted);
            let same = taken.as_ref().is_some_and(|(_, other)| {
                let mut mine = issue.clone();
                mine.id = wanted.clone();
                *other == mine
            });
            if taken.is_some() && !same {
                let used: Vec<Id> = self
                    .tip
                    .iter()
                    .flat_map(|(path, text)| names_in(path, text))
                    .chain(self.state.reserved.iter().cloned())
                    .collect();
                wanted.number = next_number(&wanted.prefix, &used);
                self.state.reserved.insert(wanted.clone());
            }
            if wanted != *id {
                self.state.renamed.insert(id.clone(), wanted);
            }
        }
    }

    /// The change of one issue, from `base` (none when the commit makes it) to `ours`.
    fn issue(&mut self, base: Option<&Issue>, ours: &Issue) {
        let ours = self.state.renamed_issue(ours.clone());
        let Some(base) = base else {
            self.write(ours.path(), render(&ours));
            return;
        };
        let renamed = self.state.renamed_issue(base.clone());
        let Some((path, theirs)) = find(self.tip, &renamed.id) else {
            self.write(ours.path(), render(&ours));
            return;
        };
        let (merged, lost) = if theirs == *base || theirs == renamed {
            (ours, Vec::new())
        } else {
            merge_issue(&renamed, &ours, &theirs)
        };
        if !lost.is_empty() {
            self.state.conflicts.push(format!(
                "{}: {} changed on both sides; kept yours",
                merged.id,
                lost.join(", ")
            ));
        }
        if path != merged.path() {
            self.remove(&path);
        }
        self.write(merged.path(), render(&merged));
    }
}

/// Applies the commit that turned `before` into `after` (the files it touched, on each side) to `tip`, and gives what changed in `tip`.
///
/// # Errors
/// `issues.toml` of one of the sides is not valid.
pub fn replay(
    before: &Files,
    after: &Files,
    tip: &mut Files,
    state: &mut State,
) -> Result<Vec<Change>, String> {
    let mut step = Step {
        state,
        tip,
        changes: Vec::new(),
    };
    // WHY: first, so that the issues of this commit take the prefix the other side wrote.
    let file = |files: &Files| files.get(config::FILE).cloned().unwrap_or_default();
    if file(before) != file(after) {
        let theirs = file(step.tip);
        let merged = config::merge(&file(before), &file(after), &theirs)?;
        step.state.prefixes.extend(merged.renamed);
        step.state.conflicts.extend(merged.conflicts);
        if merged.text != theirs {
            step.write(config::FILE.to_owned(), merged.text);
        }
    }
    for (path, text) in after {
        if path != config::FILE && split_path(path).is_none() {
            step.write(path.clone(), text.clone());
        }
    }
    let (old, new) = (issues(before), issues(after));
    step.rename(&old, &new);
    // An issue that is moved to another project is gone under one name and made under another that lists it.
    let moved: BTreeMap<&Id, &Issue> = new
        .iter()
        .filter(|(id, _)| !old.contains_key(*id))
        .filter_map(|(_, issue)| {
            let from = old
                .keys()
                .find(|o| !new.contains_key(*o) && issue.aliases.contains(o))?;
            Some((from, issue))
        })
        .collect();
    for (id, issue) in &new {
        if let Some(base) = old.get(id) {
            if base != issue {
                step.issue(Some(base), issue);
            }
        } else if !moved.values().any(|m| m.id == *id) {
            step.issue(None, issue);
        }
    }
    for (id, base) in &old {
        if new.contains_key(id) {
            continue;
        }
        if let Some(issue) = moved.get(id) {
            step.issue(Some(base), issue);
        } else if let Some((path, _)) = find(step.tip, &step.state.now(id)) {
            step.remove(&path);
        }
    }
    Ok(step.changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> Id {
        Id::parse(name, None).unwrap_or_else(|| Id::new("BAD", 0))
    }

    fn file(name: &str, extra: &str) -> (String, String) {
        let id = id(name);
        (
            format!("{}/open/{:04}-x.md", id.prefix, id.number),
            format!("---\ntitle: {name}\npriority: 2\nkind: bug\narea: a\n{extra}---\n\nbody\n"),
        )
    }

    fn files(all: &[(String, String)]) -> Files {
        all.iter().cloned().collect()
    }

    #[test]
    fn a_number_that_was_taken_is_replaced_with_the_links_to_it() -> Result<(), String> {
        let mut state = State::default();
        state.reserved.extend([id("R-1"), id("R-2")]);
        let mut theirs = file("R-1", "");
        theirs.1 = theirs.1.replace("body", "their body");
        let mut tip = files(&[theirs]);
        // ours made R-1, then R-2 that waits on it
        replay(
            &Files::new(),
            &files(&[file("R-1", "")]),
            &mut tip,
            &mut state,
        )?;
        assert_eq!(state.now(&id("R-1")), id("R-3"));
        let second = file("R-2", "waits-on: #R-1\nparent: #R-1\n");
        replay(&Files::new(), &files(&[second]), &mut tip, &mut state)?;
        let text = tip.get("R/open/0002-x.md").ok_or("R-2 is missing")?;
        assert!(
            text.contains("waits-on: #R-3") && text.contains("parent: #R-3"),
            "{text}"
        );
        assert!(tip.contains_key("R/open/0001-x.md") && tip.contains_key("R/open/0003-x.md"));
        assert_eq!(
            state.rewrite("#R-1 and #R-10 and #"),
            "#R-3 and #R-10 and #"
        );
        assert!(state.conflicts.is_empty());
        Ok(())
    }

    #[test]
    fn changes_of_both_sides_are_kept_and_a_field_both_changed_is_named() -> Result<(), String> {
        let base = file("R-1", "");
        let ours = (
            base.0.clone(),
            base.1
                .replace("priority: 2", "priority: 1")
                .replace("area: a", "area: ours"),
        );
        let theirs = (
            "R/done/0001-x.md".to_owned(),
            base.1.replace("area: a", "area: theirs"),
        );
        let mut tip = files(&[theirs]);
        let mut state = State::default();
        replay(&files(&[base]), &files(&[ours]), &mut tip, &mut state)?;
        let text = tip.get("R/done/0001-x.md").ok_or("moved")?;
        assert!(
            text.contains("priority: 1") && text.contains("area: ours"),
            "{text}"
        );
        assert_eq!(
            state.conflicts,
            ["R-1: area changed on both sides; kept yours"]
        );
        Ok(())
    }

    #[test]
    fn a_move_to_another_project_keeps_what_the_other_side_changed() -> Result<(), String> {
        let base = file("R-1", "");
        let mut moved = file("GW-1", "aliases: #R-1\n");
        moved.1 = moved.1.replace("title: GW-1", "title: R-1");
        let theirs = (base.0.clone(), base.1.replace("priority: 2", "priority: 4"));
        let mut tip = files(&[theirs, file("GW-1", "")]);
        let mut state = State::default();
        replay(&files(&[base]), &files(&[moved]), &mut tip, &mut state)?;
        assert!(!tip.contains_key("R/open/0001-x.md"), "{tip:?}");
        let text = tip.get("GW/open/0002-x.md").ok_or("GW-2 is missing")?;
        assert!(
            text.contains("priority: 4") && text.contains("aliases: #R-1"),
            "{text}"
        );
        Ok(())
    }
}
