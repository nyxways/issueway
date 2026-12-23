//! Puts the branch of this clone on top of what `origin` has: its own commits are made again after those of `origin`, and an issue whose number was taken there
//! gets the next one.

use crate::store::{Entry, Store, TRACKING};
use issueway_core::Id;
use issueway_core::format::Access;
use issueway_core::merge::{self, Files, State};
use issueway_core::report::SUBJECT;
use std::collections::{BTreeMap, BTreeSet};

/// What a reconcile changed that the person has to know.
#[derive(Debug, Default)]
pub struct Report {
    /// Issues that have a new number, old name to new.
    pub renamed: BTreeMap<Id, Id>,
    pub conflicts: Vec<String>,
}

impl Report {
    #[must_use]
    pub fn now(&self, id: &Id) -> Id {
        self.renamed.get(id).cloned().unwrap_or_else(|| id.clone())
    }

    /// One line for each thing to tell, `mine` left out: the command says its name itself.
    #[must_use]
    pub fn lines(&self, mine: Option<&Id>) -> Vec<String> {
        self.renamed
            .iter()
            .filter(|(old, _)| Some(*old) != mine)
            .map(|(old, new)| format!("issueway: {old} is now {new}: its number was taken"))
            .chain(self.conflicts.iter().map(|c| format!("issueway: {c}")))
            .collect()
    }
}

/// Call after a fetch.
///
/// # Errors
/// `git` failed, or the checkout of the branch has changes of its own.
pub fn reconcile(store: &Store) -> Result<Report, String> {
    let mut last = String::new();
    for _ in 0..10 {
        match reconcile_once(store) {
            Err(e) if e.starts_with("conflict") => last = e,
            other => return other,
        }
    }
    Err(last)
}

fn reconcile_once(store: &Store) -> Result<Report, String> {
    let mut report = Report::default();
    let Some(remote) = store.revision(TRACKING) else {
        return Ok(report);
    };
    // WHY: nothing of a newer format is taken in or written on.
    store.require_format(TRACKING, Access::Read)?;
    let Some(local) = store.head() else {
        store.move_ref(&remote, None)?;
        return Ok(report);
    };
    if store.is_ancestor(&remote, &local) {
        return Ok(report);
    }
    if store.is_ancestor(&local, &remote) {
        store.move_ref(&remote, Some(&local))?;
        return Ok(report);
    }
    // WHY: commits are made again only between two branches of the format this tool writes.
    store.require_format(&remote, Access::Write)?;
    store.require_format(&local, Access::Write)?;
    let mut state = State::default();
    for (path, text) in store.files_at(&local)? {
        state.reserved.extend(merge::names_in(&path, &text));
    }
    let mut tip_files: Files = store.files_at(&remote)?.into_iter().collect();
    let mut tip = remote.clone();
    for commit in store.commits_between(&remote, &local)? {
        let (before, after) = touched(store, &commit)?;
        let changes = merge::replay(&before, &after, &mut tip_files, &mut state)?;
        if changes.is_empty() {
            continue;
        }
        let (author, message) = store.author_and_message(&commit)?;
        let message = renamed_subject(&message, &state);
        if let Some(new) = store.commit_on(Some(&tip), &changes, &message, Some(&author))? {
            tip = new;
        }
    }
    store.move_ref(&tip, Some(&local))?;
    report.renamed = state.renamed;
    report.conflicts = state.conflicts;
    Ok(report)
}

/// The files the commit changed, as they were before it and as it left them.
fn touched(store: &Store, commit: &str) -> Result<(Files, Files), String> {
    let before = store.entries_at(&format!("{commit}^"))?;
    let after = store.entries_at(commit)?;
    let side = |mine: &[Entry], other: &[Entry]| -> Result<Files, String> {
        let other: BTreeSet<(&str, &str)> = other
            .iter()
            .map(|e| (e.path.as_str(), e.oid.as_str()))
            .collect();
        let changed: Vec<&Entry> = mine
            .iter()
            .filter(|e| !other.contains(&(e.path.as_str(), e.oid.as_str())))
            .collect();
        let oids: Vec<&str> = changed.iter().map(|e| e.oid.as_str()).collect();
        Ok(changed
            .iter()
            .map(|e| e.path.clone())
            .zip(store.read(&oids)?)
            .collect())
    };
    Ok((side(&before, &after)?, side(&after, &before)?))
}

/// The message with the name its subject starts with, and the names written with `#`, as they are now.
fn renamed_subject(message: &str, state: &State) -> String {
    let message = state.rewrite(message);
    let renamed = message.strip_prefix(SUBJECT).and_then(|rest| {
        let (name, after) = rest.split_once(' ')?;
        let id = Id::parse(name, None)?;
        Some(format!("{SUBJECT}{} {after}", state.now(&id)))
    });
    renamed.unwrap_or(message)
}
