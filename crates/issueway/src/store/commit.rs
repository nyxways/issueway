//! Commits on the branch, made by one `git fast-import`, and the move of the branch to them.
// WHY: this is a driver; it runs `git` and reads files.
#![allow(clippy::disallowed_methods)]

use super::{Author, BRANCH, CommitRuns, NEXT, REF, Store, held};
use crate::git::Started;
use issueway_core::cache::{self, Listing};
use issueway_core::config;
use issueway_core::merge::Change;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// The trailer that records which version of the tool made a commit.
pub(super) const VERSION_TRAILER: &str = "Issueway-Version:";

/// The message with the version of this tool as its last trailer, in place of one it had.
fn with_version(message: &str) -> String {
    let kept: Vec<&str> = message
        .lines()
        .filter(|l| !l.starts_with(VERSION_TRAILER))
        .collect();
    let kept = kept.join("\n");
    let kept = kept.trim_end();
    let in_trailers = kept
        .rsplit_once("\n\n")
        .is_some_and(|(_, last)| last.starts_with("Code-"));
    let gap = if in_trailers { "\n" } else { "\n\n" };
    format!("{kept}{gap}{VERSION_TRAILER} {}", env!("CARGO_PKG_VERSION"))
}

/// A path as `git fast-import` reads it.
fn quoted(path: &str) -> String {
    let path = path
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!("\"{path}\"")
}

/// Whether a working tree may have the branch checked out, from the files that say it.
///
/// WHY: `git worktree list` looks at every worktree in full, which takes a second where there are a thousand.
fn may_be_checked_out(common: &Path) -> bool {
    let has_it = |head: PathBuf| {
        std::fs::read_to_string(head).is_ok_and(|text| {
            // With reftable the file holds only this name, and git has to say.
            text.trim() == format!("ref: {REF}") || text.contains("refs/heads/.invalid")
        })
    };
    let linked = std::fs::read_dir(common.join("worktrees"));
    has_it(common.join("HEAD"))
        || linked.is_ok_and(|all| {
            all.filter_map(Result::ok)
                .any(|one| has_it(one.path().join("HEAD")))
        })
}

/// The texts of the files that the changes write.
fn writes(changes: &[Change]) -> impl Iterator<Item = &str> {
    changes.iter().filter_map(|change| match change {
        Change::Write { text, .. } => Some(text.as_str()),
        Change::Remove { .. } => None,
    })
}

/// What `git fast-import` reads to make the commit on the ref `name`, say its id and then those of the written files, and remove the ref (`none` is the id of nothing).
fn stream(
    name: &str,
    parent: Option<&str>,
    none: &str,
    changes: &[Change],
    message: &str,
    [author, committer]: [&str; 2],
) -> String {
    let data = |text: &str| format!("data {}\n{text}\n", text.len());
    let mut parts = vec!["feature done\n".to_owned()];
    let mut marks = vec![1];
    for text in writes(changes) {
        let mark = marks.len() + 1;
        parts.push(format!("blob\nmark :{mark}\n{}", data(text)));
        marks.push(mark);
    }
    parts.push(format!(
        "commit {name}\nmark :1\nauthor {author}\ncommitter {committer}\n{}",
        data(&format!("{message}\n"))
    ));
    parts.extend(parent.map(|parent| format!("from {parent}\n")));
    let mut blobs = marks.iter().skip(1);
    for change in changes {
        let path = match change {
            Change::Write { path, .. } | Change::Remove { path } => quoted(path),
        };
        parts.push(match change {
            Change::Write { .. } => {
                format!("M 100644 :{} {path}\n", blobs.next().unwrap_or(&0))
            }
            Change::Remove { .. } => format!("D {path}\n"),
        });
    }
    parts.push("\n".to_owned());
    parts.extend(marks.iter().map(|mark| format!("get-mark :{mark}\n")));
    parts.push(format!("reset {name}\nfrom {none}\n\ndone\n"));
    parts.concat()
}

/// A commit that is made and that the branch is not at yet.
struct Made {
    commit: String,
    /// What it has.
    listing: Listing,
    /// The ids of the files it writes, with their texts.
    written: Vec<(String, String)>,
}

impl Store {
    /// Makes one commit on the branch with the changes (the branch is made, from nothing, by the first). Returns false when the files are already what the changes say.
    ///
    /// # Errors
    /// `git` failed, or the branch was moved by someone else in the meantime (`conflict`): read again and retry.
    pub fn commit(&self, changes: &[Change], message: &str) -> Result<bool, String> {
        self.commit_from(self.head().as_deref(), changes, message)
    }

    /// Commits `changes` on `old` (none: there is no branch yet) if the branch is still there.
    ///
    /// # Errors
    /// `git` failed, or the branch is not at `old` (`conflict`).
    pub fn commit_from(
        &self,
        old: Option<&str>,
        changes: &[Change],
        message: &str,
    ) -> Result<bool, String> {
        let started = held(&self.early).as_mut().and_then(|e| e.commit.take());
        let runs = started.map_or_else(|| CommitRuns::new(&self.repo), Ok)?;
        let (made, checkout) = std::thread::scope(|scope| {
            let checkout = scope.spawn(|| self.checkout());
            let made = self.make(runs.import, old, changes, message, None);
            (made, checkout.join())
        });
        let Some(made) = made? else {
            return Ok(false);
        };
        let checkout = checkout.map_err(|_| "the look for a checkout stopped".to_owned())??;
        self.move_to(&made.commit, old, checkout.as_deref(), runs.update)?;
        self.keep_listing(&made.commit, &made.listing);
        self.learn(&made);
        Ok(true)
    }

    /// Makes a commit object after `parent` and leaves the branch where it is; none when the changes change nothing.
    ///
    /// # Errors
    /// `git` failed.
    pub fn commit_on(
        &self,
        parent: Option<&str>,
        changes: &[Change],
        message: &str,
        author: Option<&Author>,
    ) -> Result<Option<String>, String> {
        let import = Started::new(&self.repo, super::IMPORT)?;
        let made = self.make(import, parent, changes, message, author)?;
        Ok(made.map(|made| made.commit))
    }

    /// Moves the branch from `old` (none: it does not exist) to `new`, and a checkout of it with it.
    ///
    /// # Errors
    /// `git` failed, the checkout has changes of its own, or the branch is not at `old` (`conflict`).
    pub fn move_ref(&self, new: &str, old: Option<&str>) -> Result<(), String> {
        let update = Started::new(&self.repo, super::UPDATE)?;
        self.move_to(new, old, self.checkout()?.as_deref(), update)
    }

    fn move_to(
        &self,
        new: &str,
        old: Option<&str>,
        checkout: Option<&Path>,
        update: Started,
    ) -> Result<(), String> {
        held(&self.seen).take();
        if let Some(dir) = checkout {
            let dirty = self.text(
                &["-C", &dir.display().to_string(), "status", "--porcelain"],
                None,
            )?;
            if !dirty.is_empty() {
                return Err(format!(
                    "the checkout of {BRANCH} at {} has changes that are not committed; commit them (git -C {0} commit -a) or discard them first",
                    dir.display()
                ));
            }
        }
        let order = match old {
            Some(old) => format!("update {REF} {new} {old}\n"),
            None => format!("create {REF} {new}\n"),
        };
        update.finish(order.as_bytes()).map_err(|e| {
            format!("conflict: the {BRANCH} branch was moved by someone else ({e})")
        })?;
        if let Some(dir) = checkout {
            let dir = dir.display().to_string();
            self.git(&["-C", &dir, "reset", "--hard", "--quiet", new], None)?;
        }
        Ok(())
    }

    /// The working tree that has the branch checked out, if there is one.
    ///
    /// # Errors
    /// `git` failed.
    pub fn checkout(&self) -> Result<Option<PathBuf>, String> {
        if self
            .common_dir()
            .is_some_and(|dir| !may_be_checked_out(&dir))
        {
            return Ok(None);
        }
        Ok(self
            .worktrees()?
            .into_iter()
            .find(|(_, branch)| branch.as_deref() == Some(BRANCH))
            .map(|(path, _)| path))
    }

    /// The files of `commit`, and its config, which is not kept as the listing of the branch.
    fn listing_of(&self, commit: &str) -> Result<Listing, String> {
        if let Some(kept) = self.kept_listing(commit) {
            return Ok(kept);
        }
        let files = self.tree_of(commit)?;
        Ok(Listing {
            config: self.config_at(commit)?,
            files: files.into_iter().map(|e| (e.oid, e.path)).collect(),
        })
    }

    fn make(
        &self,
        import: Started,
        parent: Option<&str>,
        changes: &[Change],
        message: &str,
        author: Option<&Author>,
    ) -> Result<Option<Made>, String> {
        let before = parent.map_or_else(|| Ok(Listing::default()), |at| self.listing_of(at))?;
        let makers = self.makers()?;
        let author = author.map_or(makers.author, |a| {
            format!("{} <{}> {}", a.name, a.email, a.date)
        });
        let length = match parent {
            Some(parent) => parent.len(),
            None if self.text(&["rev-parse", "--show-object-format"], None)? == "sha256" => 64,
            None => 40,
        };
        // WHY: the commit is made on a name of its own, which is gone when the run ends, so that the branch moves only by the update that knows where it was.
        let name = format!(
            "refs/issueway/{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let message = with_version(message);
        let people = [author.as_str(), makers.committer.as_str()];
        let order = stream(
            &name,
            parent,
            &"0".repeat(length),
            changes,
            &message,
            people,
        );
        let said = String::from_utf8_lossy(&import.finish(order.as_bytes())?).into_owned();
        let mut oids = said.lines().map(str::to_owned);
        let commit = oids.next().ok_or("git fast-import: it named no commit")?;
        let written: Vec<(String, String)> = oids.zip(writes(changes).map(str::to_owned)).collect();
        let mut files: BTreeMap<&str, &str> = before
            .files
            .iter()
            .map(|(oid, path)| (path.as_str(), oid.as_str()))
            .collect();
        let mut config = before.config.clone();
        let mut oids = written.iter();
        for change in changes {
            match change {
                Change::Write { path, text } => {
                    let (oid, _) = oids.next().ok_or("git fast-import: it named no blob")?;
                    files.insert(path, oid);
                    if path == config::FILE {
                        config.clone_from(text);
                    }
                }
                Change::Remove { path } => {
                    files.remove(path.as_str());
                }
            }
        }
        let after = Listing {
            config,
            files: files
                .into_iter()
                .map(|(path, oid)| (oid.to_owned(), path.to_owned()))
                .collect(),
        };
        Ok((after != before).then_some(Made {
            commit,
            listing: after,
            written,
        }))
    }

    /// Puts what is known of the written files in the cache, so that the next command does not read them.
    fn learn(&self, made: &Made) {
        let Some(file) = self.common_dir().map(|dir| dir.join(super::SUMMARIES)) else {
            return;
        };
        let kept = std::fs::read(&file).ok();
        let Some(mut known) =
            kept.and_then(|bytes| cache::decode(&String::from_utf8_lossy(&bytes)))
        else {
            return;
        };
        let keep: HashSet<&str> = made
            .listing
            .files
            .iter()
            .map(|(oid, _)| oid.as_str())
            .collect();
        known.retain(|oid, _| keep.contains(oid.as_str()));
        for (oid, text) in &made.written {
            known.insert(oid.clone(), cache::summarize(text));
        }
        let all: Vec<_> = known.iter().map(|(oid, one)| (oid.as_str(), one)).collect();
        Self::save_cache(&file, &cache::encode(&all));
    }
}
