//! The commands that move the whole branch: `init`, `sync`, `export` and `import`.
// WHY: this is a driver; it reads and writes files.
#![allow(clippy::disallowed_methods)]

use super::branch::{Ctx, transact};
use super::{Args, Output};
use crate::remote::{self, Fetched, Pushed};
use crate::store::{Change, REF, TRACKING};
use crate::sync::{self, Report};
use issueway_core::config;
use issueway_core::format::{self, Access};
use issueway_core::merge::Files;
use issueway_core::report::SUBJECT;
use issueway_core::split_path;
use std::path::{Path, PathBuf};

pub(crate) fn init(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    args.nothing_else()?;
    let store = ctx.store;
    if store.head().is_some() {
        return Err("there is already an issues branch".to_owned());
    }
    let mut notes = Vec::new();
    if remote::has_origin(store) {
        let _lock = remote::lock(store)?;
        match remote::fetch(store) {
            Fetched::Got | Fetched::Missing => {}
            Fetched::Failed(why) => notes.push(format!("issueway: origin was not asked ({why})")),
        }
    }
    if store.revision(TRACKING).is_some() {
        store.require_format(TRACKING, Access::Read)?;
        store.adopt()?;
        return Ok(Output {
            text: "took the issues branch of origin\n".to_owned(),
            notes,
            push: false,
        });
    }
    let change = Change::Write {
        path: config::FILE.to_owned(),
        text: config::INITIAL.to_owned(),
    };
    store.commit_from(None, &[change], &format!("{SUBJECT}init"))?;
    Ok(Output {
        text: "made the issues branch\n".to_owned(),
        notes,
        push: remote::enabled(store),
    })
}

pub(crate) fn sync(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    args.nothing_else()?;
    let store = ctx.store;
    if !remote::has_origin(store) {
        return Err("there is no remote origin".to_owned());
    }
    let _lock = remote::lock(store)?;
    let mut told: Vec<String> = Vec::new();
    let mut last = String::new();
    for _ in 0..20 {
        let report = match remote::fetch(store) {
            Fetched::Got => sync::reconcile(store)?,
            Fetched::Missing => Report::default(),
            Fetched::Failed(why) => return Err(format!("origin could not be reached: {why}")),
        };
        told.extend(report.lines(None));
        if store.head().is_none() {
            return Ok(Output::from("there are no issues to sync\n".to_owned()));
        }
        store.require_format(REF, Access::Write)?;
        match remote::push(store) {
            Pushed::Done => {
                told.push("synced".to_owned());
                return Ok(Output::from(format!("{}\n", told.join("\n"))));
            }
            Pushed::Raced(why) => last = why,
            Pushed::Failed(why) => return Err(format!("not pushed: {why}")),
        }
    }
    Err(format!("not pushed: {last}"))
}

pub(crate) fn export(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    let dir = PathBuf::from(args.one("export <dir>")?);
    ctx.store.require_format(REF, Access::Read)?;
    let files = ctx.store.files_at(REF)?;
    for (path, text) in &files {
        let target = dir.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        std::fs::write(&target, text)
            .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    }
    Ok(Output::from(format!(
        "{} files in {}\n",
        files.len(),
        dir.display()
    )))
}

/// The files of an exported folder, by the path they have on the branch.
fn exported(dir: &Path, at: &str, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let folder = dir.join(at);
    let entries =
        std::fs::read_dir(&folder).map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if at.is_empty() {
            name
        } else {
            format!("{at}/{name}")
        };
        if entry.path().is_dir() {
            if path.split('/').count() < 3 {
                exported(dir, &path, out)?;
            }
        } else if path == config::FILE || split_path(&path).is_some() {
            let text = std::fs::read_to_string(entry.path())
                .map_err(|e| format!("cannot read {path}: {e}"))?;
            out.push((path, text));
        }
    }
    Ok(())
}

pub(crate) fn import(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    let dir = PathBuf::from(args.one("import <dir>")?);
    let mut files = Vec::new();
    exported(&dir, "", &mut files)?;
    files.sort();
    for (path, text) in &files {
        if path == config::FILE {
            format::gate(format::of(text)?, format::FORMAT, Access::Write)
                .map_err(|e| format!("{path} of the folder: {e}"))?;
            config::Config::parse(text)?;
        } else {
            issueway_core::parse(path, text)?;
        }
    }
    let count = transact(ctx, |branch| {
        let mut changes = Vec::new();
        let mut count = 0;
        for (path, text) in &files {
            if path == config::FILE {
                // WHY: the settings of a branch that has issues are its own.
                if branch.names().is_empty() {
                    changes.push(Change::Write {
                        path: path.clone(),
                        text: text.clone(),
                    });
                }
                continue;
            }
            let issue = issueway_core::parse(path, text)?;
            if let Some(there) = branch.issues.iter().find(|i| i.is_named(&issue.id)) {
                let same = there.path() == *path && branch.full(&there.id)? == issue;
                if same {
                    continue;
                }
                return Err(format!("{path}: there is already an issue {}", issue.id));
            }
            count += 1;
            changes.push(Change::Write {
                path: path.clone(),
                text: text.clone(),
            });
        }
        Ok((changes, format!("{SUBJECT}import"), count))
    })?;
    Ok(Output {
        text: format!("{count} issues imported\n"),
        notes: Vec::new(),
        push: true,
    })
}

/// Converts a branch of an older format into the current one, in one commit.
pub(crate) fn migrate(ctx: &Ctx, args: &Args) -> Result<Output, String> {
    args.nothing_else()?;
    let store = ctx.store;
    if remote::enabled(store) {
        let _lock = remote::lock(store)?;
        if let Fetched::Got = remote::fetch(store) {
            sync::reconcile(store)?;
        }
    }
    let head = store.head().ok_or("there is no issues branch")?;
    let found = format::of(&store.config_at(&head)?)?;
    format::gate(found, format::FORMAT, Access::Read)?;
    if found == format::FORMAT {
        return Ok(Output::from(format!(
            "the issues branch already has format {found}\n"
        )));
    }
    let before: Files = store.files_at(&head)?.into_iter().collect();
    let after = format::migrate(before.clone(), found, format::FORMAT, format::STEPS)?;
    let mut changes: Vec<Change> = before
        .keys()
        .filter(|path| !after.contains_key(*path))
        .map(|path| Change::Remove { path: path.clone() })
        .collect();
    changes.extend(
        after
            .iter()
            .filter(|(path, text)| before.get(*path) != Some(*text))
            .map(|(path, text)| Change::Write {
                path: path.clone(),
                text: text.clone(),
            }),
    );
    let to = format::FORMAT;
    store.commit_from(
        Some(&head),
        &changes,
        &format!("{SUBJECT}migrate to format {to}"),
    )?;
    Ok(Output {
        text: format!("migrated from format {found} to {to}\n"),
        notes: Vec::new(),
        push: true,
    })
}
