//! What is read of the branch: a file is read once, a changed file again and no other, a cache that is damaged is made again.
// WHY: the test runs the commands in the process to count what they read, and writes files.
#![allow(clippy::disallowed_methods)]

mod support;

use issueway::commands;
use issueway::store::{Change, Store};
use std::path::Path;
use support::*;

/// How many blobs the command read.
fn reads(store: &Store, dir: &Path, line: &str) -> Result<usize, String> {
    let before = store.blobs_read();
    commands::run(
        store,
        dir,
        "",
        line.split_whitespace().map(str::to_owned).collect(),
    )?;
    Ok(store.blobs_read() - before)
}

#[test]
fn a_file_is_read_once_and_a_damaged_cache_is_made_again() -> Result<(), String> {
    let dir = repo("cache")?;
    for n in 0..5 {
        new(&dir, &format!("Issue {n}"))?;
    }
    let store = Store::new(&dir);
    reads(&store, &dir, "list")?;
    assert_eq!(reads(&store, &dir, "list")?, 0);
    ok(&dir, "set 3 --priority 1")?;
    // The command that changed it has put it in the cache.
    assert_eq!(reads(&store, &dir, "list")?, 0);
    let old = git(&dir, &["rev-parse", "issues~1"])?;
    git(&dir, &["update-ref", "refs/heads/issues", &old])?;
    // issues.toml, which is read for another commit, and the file as it was
    assert_eq!(reads(&Store::new(&dir), &dir, "list")?, 2);
    let cache = dir.join(".git").join("issueway-cache");
    for damaged in ["", "not a cache\n", "issueway-cache 1\nend 0\n"] {
        std::fs::write(&cache, damaged).map_err(|e| e.to_string())?;
        assert_eq!(reads(&store, &dir, "list")?, 5, "{damaged:?}");
        assert_eq!(reads(&store, &dir, "list")?, 0);
    }
    let listing = dir.join(".git").join("issueway-listing");
    let good = std::fs::read_to_string(&listing).map_err(|e| e.to_string())?;
    for damaged in [String::new(), good.replace("open", "done")] {
        std::fs::write(&listing, damaged).map_err(|e| e.to_string())?;
        assert_eq!(reads(&store, &dir, "list")?, 1);
        let now = std::fs::read_to_string(&listing).map_err(|e| e.to_string())?;
        assert_eq!(now, good);
    }
    Ok(())
}

#[test]
fn a_search_reads_a_text_once() -> Result<(), String> {
    let dir = repo("texts")?;
    for n in 0..5 {
        new(&dir, &format!("Issue {n}"))?;
    }
    let store = Store::new(&dir);
    reads(&store, &dir, "list")?;
    assert_eq!(reads(&store, &dir, "search needle")?, 5);
    assert_eq!(reads(&store, &dir, "search needle")?, 0);
    let body = dir.join("body.md");
    std::fs::write(&body, "a needle\r\nend 0\n").map_err(|e| e.to_string())?;
    ok(&dir, "set 3 --body-file body.md")?;
    reads(&store, &dir, "list")?;
    // The changed file and no other.
    assert_eq!(reads(&store, &dir, "search needle")?, 1);
    assert!(ok(&dir, "search needle")?.starts_with("REPO-3 "));
    let texts = dir.join(".git").join("issueway-texts");
    let good = std::fs::read_to_string(&texts).map_err(|e| e.to_string())?;
    std::fs::write(&texts, good.replace("needle", "noodle")).map_err(|e| e.to_string())?;
    assert!(ok(&dir, "search needle")?.starts_with("REPO-3 "));
    Ok(())
}

#[test]
fn every_file_of_a_branch_larger_than_a_pipe_is_read() -> Result<(), String> {
    let dir = repo("large")?;
    let store = Store::new(&dir);
    let changes: Vec<Change> = (0..100)
        .map(|n| Change::Write {
            path: format!("REPO/open/{n:04}-{}{n}.md", "a-long-title-".repeat(12)),
            text: format!("issue {n}\n{}\n", "text of the body ".repeat(120)),
        })
        .collect();
    store.commit(&changes, "many files")?;
    assert_eq!(store.entries()?.len(), 100);
    assert_eq!(store.blobs_read(), 0);
    let files = store.files_at("issues")?;
    assert_eq!(files.len(), 100);
    assert_eq!(store.blobs_read(), 100);
    Ok(())
}
