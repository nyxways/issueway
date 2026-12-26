//! `start`: an issue that is being worked on says so, with its branch and who works on it.

mod support;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use support::*;

/// A repository with one commit and three issues.
fn repository(name: &str) -> Result<PathBuf, String> {
    let dir = repo(name)?;
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "start"])?;
    for title in ["One", "Two", "Three"] {
        new(&dir, title)?;
    }
    Ok(dir)
}

fn worktree(dir: &Path, name: &str, branch: &str) -> Result<PathBuf, String> {
    let path = dir.join(name);
    git(dir, &["worktree", "add", "-q", name, "-b", branch])?;
    Ok(path)
}

#[test]
fn start_records_the_branch_and_the_owner_and_no_path() -> Result<(), String> {
    let dir = repository("start-here")?;
    let wt = worktree(&dir, "wt", "feat/x")?;
    assert_eq!(ok(&wt, "start 1")?, "REPO-1 -> working on feat/x (test)\n");
    let show = ok(&dir, "show 1")?;
    assert!(
        show.starts_with("REPO-1 [working]\n")
            && show.contains("\nbranch: feat/x\n")
            && show.contains("\nowner: test\n")
            && !show.contains("wt"),
        "{show}"
    );
    git(&dir, &["config", "issueway.user", "Sam Roe"])?;
    ok(&dir, "start 2 --worktree wt")?;
    assert!(ok(&dir, "list")?.contains("Two  (on feat/x, Sam Roe)"));
    assert!(ok(&dir, "check")?.contains("no problems"));
    Ok(())
}

#[test]
fn start_works_on_the_default_branch_and_tells_sessions_apart() -> Result<(), String> {
    let dir = repository("start-default")?;
    assert_eq!(ok(&dir, "start 1")?, "REPO-1 -> working on master (test)\n");
    let other = [("ISSUEWAY_USER", OsStr::new("session-2"))];
    let said = run_env(&dir, &["start", "1"], &other)?;
    assert!(!said.ok && said.err.contains("--take"), "{}", said.err);
    let said = run_env(&dir, &["start", "1", "--take"], &other)?;
    assert_eq!(said.out, "REPO-1 -> working on master (session-2)\n");
    assert!(refused(&dir, "start 2 --branch issues")?.contains("not a branch to work"));
    Ok(())
}

#[test]
fn start_with_a_branch_per_issue_refuses_the_default_branch() -> Result<(), String> {
    let dir = repository("start-refused")?;
    git(&dir, &["config", "issueway.branchPerIssue", "true"])?;
    let said = refused(&dir, "start 1")?;
    assert!(
        said.contains("`master`") && said.contains("git worktree add"),
        "{said}"
    );
    assert!(refused(&dir, "start 1 --branch nope")?.contains("git branch nope"));
    assert!(refused(&dir, "start 1 --branch issues")?.contains("not a branch to work"));
    assert!(refused(&dir, "start 1 --worktree elsewhere")?.contains("git worktree add"));
    assert!(refused(&dir, "move 1 working")?.contains("issueway start 1"));
    Ok(())
}

#[test]
fn a_working_issue_is_taken_only_with_take_and_a_move_ends_the_work() -> Result<(), String> {
    let dir = repository("start-take")?;
    let a = worktree(&dir, "a", "a")?;
    let b = worktree(&dir, "b", "b")?;
    ok(&a, "start 1")?;
    assert!(ok(&a, "start 1")?.contains("already being worked on"));
    assert!(refused(&b, "start 1")?.contains("--take"));
    assert_eq!(ok(&b, "start 1 --take")?, "REPO-1 -> working on b (test)\n");
    ok(&b, "move 1 done")?;
    let done = ok(&dir, "show 1")?;
    assert!(
        done.contains("branch: b\n") && done.contains("owner: test\n"),
        "{done}"
    );
    assert!(refused(&b, "start 1")?.contains("open it again"));
    ok(&a, "start 2")?;
    ok(&a, "move 2 open")?;
    assert!(!ok(&dir, "show 2")?.contains("branch:"));
    // a waiting issue that was started goes back to waiting while what it waits on is not done
    ok(&dir, "move 3 waiting --waits-on 2")?;
    ok(&a, "start 3")?;
    assert_eq!(ok(&a, "move 3 open")?, "REPO-3 -> waiting\n");
    Ok(())
}

#[test]
fn check_names_a_branch_that_is_gone_where_the_issue_was_started() -> Result<(), String> {
    let dir = repository("start-gone")?;
    git(&dir, &["branch", "x"])?;
    ok(&dir, "start 1 --branch x")?;
    git(&dir, &["branch", "-D", "x"])?;
    assert!(refused(&dir, "check")?.contains("`x` is gone"));
    let clone = dir.with_file_name("clone");
    git(&dir, &["clone", "-q", ".", &clone.display().to_string()])?;
    let said = ok(&clone, "check")?;
    assert!(
        said.contains("note: ") && said.contains("no problems"),
        "{said}"
    );
    Ok(())
}
