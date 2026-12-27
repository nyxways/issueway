//! The commits that changed an issue.
// WHY: this is a driver; it runs `git` and reads files.
#![allow(clippy::disallowed_methods)]

use super::commit::VERSION_TRAILER;
use super::{REF, Store};
use issueway_core::report::SUBJECT;
use issueway_core::{Id, cache};
use std::collections::BTreeMap;

/// The issue a file of the branch is of.
fn issue_of(path: &str) -> Option<Id> {
    let mut parts = path.trim().trim_matches('"').split('/');
    let (prefix, _, file) = (parts.next()?, parts.next()?, parts.next()?);
    let (number, _) = file.split_once('-')?;
    Id::parse(&format!("{prefix}-{number}"), None)
}

struct Commit<'a> {
    hash: &'a str,
    short: &'a str,
    date: &'a str,
    subject: &'a str,
    body: &'a str,
}

impl<'a> Commit<'a> {
    fn of(record: &'a str) -> Self {
        let mut parts = record.splitn(5, '\u{1f}');
        let mut next = || parts.next().unwrap_or("");
        Self {
            hash: next().trim(),
            short: next().trim(),
            date: next().trim(),
            subject: next().trim(),
            body: next(),
        }
    }

    fn field(&self, name: &str) -> Option<&str> {
        self.body
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .map(str::trim)
    }

    /// The one issue it changed, when this tool made it for one issue and says so.
    fn issue(&self) -> Option<Id> {
        self.field(VERSION_TRAILER)?;
        let (name, _) = self.subject.strip_prefix(SUBJECT)?.split_once(' ')?;
        Id::parse(name, None)
    }

    fn line(&self) -> String {
        let at = match (self.field("Code-Branch:"), self.field("Code-Rev:")) {
            (Some(b), Some(r)) => {
                let dirty = self.field("Code-Dirty:").map_or("", |_| "+dirty");
                format!("{b}@{r}{dirty}")
            }
            _ => "no record".to_owned(),
        };
        format!("{} {} {}  [{at}]", self.short, self.date, self.subject)
    }
}

impl Store {
    /// The commits of the branch that touched a file of an issue with one of the names, newest first, each as one line: the short hash, the date, the subject, and
    /// where in the code it was made.
    ///
    /// # Errors
    /// `git` failed.
    pub fn history(&self, names: &[&Id]) -> Result<Vec<String>, String> {
        let format = "--format=%x1e%H%x1f%h%x1f%aI%x1f%s%x1f%b";
        let out = match self.text(&["log", REF, format], None) {
            Err(_) if self.head().is_none() => return Ok(Vec::new()),
            out => out?,
        };
        let commits: Vec<Commit> = out
            .split('\u{1e}')
            .filter(|r| !r.trim().is_empty())
            .map(Commit::of)
            .collect();
        let others: Vec<&str> = commits
            .iter()
            .filter(|c| c.issue().is_none())
            .map(|c| c.hash)
            .collect();
        let touched = self.touched(&others)?;
        let is_named = |id: &Id| names.iter().any(|n| n.same(id));
        Ok(commits
            .iter()
            .filter(|c| match c.issue() {
                Some(id) => is_named(&id),
                None => touched
                    .get(c.hash)
                    .is_some_and(|ids| ids.iter().any(is_named)),
            })
            .map(Commit::line)
            .collect())
    }

    /// The issues that each of the commits changed: from the file `issueway-history` of the git folder, as a commit never changes, and from git for the others.
    ///
    /// WHY: git compares the folders of the branch for every commit, which takes seconds for some thousands.
    fn touched(&self, commits: &[&str]) -> Result<BTreeMap<String, Vec<Id>>, String> {
        let file = self.common_dir().map(|dir| dir.join("issueway-history"));
        let mut known = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| cache::decode_touched(&text))
            .unwrap_or_default();
        let missing: Vec<&str> = commits
            .iter()
            .copied()
            .filter(|c| !known.contains_key(*c))
            .collect();
        if missing.is_empty() {
            return Ok(known);
        }
        let args = [
            "-c",
            "core.quotePath=false",
            "-c",
            "log.showRoot=true",
            "log",
            "--no-walk=unsorted",
            "--stdin",
            "--format=%x1e%H",
            "--name-only",
            "--no-renames",
        ];
        let out = self.text(&args, Some(format!("{}\n", missing.join("\n")).as_bytes()))?;
        for record in out.split('\u{1e}') {
            let mut lines = record.lines();
            if let Some(commit) = lines.next().filter(|c| !c.is_empty()) {
                let mut ids: Vec<Id> = lines.filter_map(issue_of).collect();
                ids.sort();
                ids.dedup();
                known.insert(commit.to_owned(), ids);
            }
        }
        if let Some(file) = &file {
            Self::save_cache(file, &cache::encode_touched(&known));
        }
        Ok(known)
    }
}
