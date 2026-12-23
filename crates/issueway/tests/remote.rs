//! Clones of one repository against a bare `origin`: numbers taken at once, offline work and `sync`.
// WHY: the test writes files and reads the clock.
#![allow(clippy::disallowed_methods)]

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use support::*;

struct Net {
    origin: PathBuf,
    one: PathBuf,
    two: PathBuf,
}

fn clone(origin: &Path, into: &Path, name: &str) -> Result<(), String> {
    let root = into.parent().ok_or("no parent")?;
    git(
        root,
        &[
            "clone",
            "-q",
            &origin.display().to_string(),
            &into.display().to_string(),
        ],
    )?;
    identify(into, name)
}

/// A bare `origin` and two clones that have one published issue, REPO-1.
fn net(name: &str) -> Result<Net, String> {
    let root = scratch(name)?;
    let origin = root.join("origin.git");
    std::fs::create_dir_all(&origin).map_err(|e| e.to_string())?;
    git(&origin, &["init", "-q", "--bare", "-b", "master"])?;
    let (one, two) = (root.join("one"), root.join("two"));
    clone(&origin, &one, "one")?;
    new(&one, "First")?;
    ok(&one, "sync")?;
    clone(&origin, &two, "two")?;
    Ok(Net { origin, one, two })
}

fn head(dir: &Path) -> Result<String, String> {
    git(dir, &["rev-parse", "refs/heads/issues"])
}

/// The issues of `origin` as a new clone sees them.
fn fresh(net: &Net, name: &str) -> Result<PathBuf, String> {
    let dir = net.origin.with_file_name(name);
    clone(&net.origin, &dir, name)?;
    Ok(dir)
}

fn unreachable(dir: &Path) -> Result<(), String> {
    git(dir, &["remote", "set-url", "origin", "no-such-folder"])?;
    Ok(())
}

fn reachable(dir: &Path, net: &Net) -> Result<(), String> {
    git(
        dir,
        &[
            "remote",
            "set-url",
            "origin",
            &net.origin.display().to_string(),
        ],
    )?;
    Ok(())
}

#[test]
fn two_clones_that_take_numbers_at_once_never_get_the_same_one() -> Result<(), String> {
    let net = net("race")?;
    let mut names = Vec::new();
    for round in 0..4 {
        let workers: Vec<_> = [&net.one, &net.two]
            .into_iter()
            .enumerate()
            .map(|(clone, dir)| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    run(
                        &dir,
                        &[
                            "new",
                            "--priority",
                            "2",
                            "--kind",
                            "bug",
                            "--area",
                            "x",
                            &format!("Round {round} of clone {clone}"),
                        ],
                    )
                })
            })
            .collect();
        for worker in workers {
            let said = worker.join().map_err(|_| "a thread stopped".to_owned())??;
            assert!(said.ok && said.err.is_empty(), "{}", said.err);
            names.push(said.out.trim().to_owned());
        }
    }
    names.sort();
    let wanted: Vec<String> = (2..=9).map(|n| format!("REPO-{n}")).collect();
    assert_eq!(names, wanted);
    let third = fresh(&net, "third")?;
    assert!(ok(&third, "check")?.contains("9 files, no problems"));
    Ok(())
}

#[test]
fn a_stale_clone_takes_the_next_number_and_prints_it_after_the_push() -> Result<(), String> {
    let net = net("stale")?;
    assert_eq!(new(&net.one, "From one")?, "REPO-2");
    assert_eq!(head(&net.origin)?, head(&net.one)?);
    assert_eq!(new(&net.two, "From two")?, "REPO-3");
    assert_eq!(head(&net.origin)?, head(&net.two)?);
    Ok(())
}

#[test]
fn offline_numbers_are_said_to_be_unpublished_and_sync_renumbers_them_with_their_links()
-> Result<(), String> {
    let net = net("offline")?;
    unreachable(&net.two)?;
    let said = run(
        &net.two,
        &[
            "new",
            "--priority",
            "2",
            "--kind",
            "bug",
            "--area",
            "x",
            "Mine",
        ],
    )?;
    assert_eq!(said.out, "REPO-2\n");
    assert!(said.err.contains("REPO-2 is not published"), "{}", said.err);
    let said = run(
        &net.two,
        &[
            "new",
            "--priority",
            "2",
            "--kind",
            "bug",
            "--area",
            "x",
            "--waits-on",
            "REPO-2",
            "--parent",
            "2",
            "--why",
            "See #REPO-2",
            "Follows",
        ],
    )?;
    assert_eq!(said.out, "REPO-3\n", "{}", said.err);
    assert_eq!(new(&net.one, "Theirs")?, "REPO-2");
    reachable(&net.two, &net)?;
    let synced = ok(&net.two, "sync")?;
    assert!(
        synced.contains("REPO-2 is now REPO-4") && synced.ends_with("synced\n"),
        "{synced}"
    );
    assert_eq!(head(&net.origin)?, head(&net.two)?);
    let third = fresh(&net, "third")?;
    assert!(ok(&third, "show 2")?.contains("title: Theirs"));
    assert!(ok(&third, "show 4")?.contains("title: Mine"));
    let follows = ok(&third, "show 3")?;
    assert!(
        follows.contains("waits-on: #REPO-4")
            && follows.contains("parent: #REPO-4")
            && follows.contains("See #REPO-4"),
        "{follows}"
    );
    assert!(ok(&third, "check")?.contains("4 files, no problems"));
    let log = git(&third, &["log", "--format=%an %s", "origin/issues"])?;
    assert!(log.contains("two issues: REPO-4 new, Mine"), "{log}");
    Ok(())
}

#[test]
fn sync_merges_two_changes_of_one_issue_and_a_move() -> Result<(), String> {
    let net = net("merge")?;
    new(&net.one, "Second")?;
    ok(&net.two, "sync")?;
    unreachable(&net.two)?;
    ok(&net.two, "set 1 --priority 1 --area mine")?;
    let toml = "format = 1\ndefault_prefix = \"REPO\"\n[projects.\"lib\"]\n";
    folder(&net.two, "lib")?;
    edit_branch(&net.two, "issues.toml", toml)?;
    assert_eq!(
        run(&net.two, &["move", "REPO-2", "-p", "lib"])?.out,
        "REPO-2 -> LIB-1\n"
    );
    ok(&net.one, "set 1 --area theirs --tags t")?;
    ok(&net.one, "set 2 --priority 4")?;
    reachable(&net.two, &net)?;
    let synced = ok(&net.two, "sync")?;
    assert!(
        synced.contains("REPO-1: area changed on both sides"),
        "{synced}"
    );
    let one = ok(&net.two, "show 1")?;
    assert!(
        one.contains("priority: 1") && one.contains("area: mine") && one.contains("tags: t"),
        "{one}"
    );
    let moved = ok(&net.two, "show REPO-2")?;
    assert!(
        moved.starts_with("LIB-1 ") && moved.contains("priority: 4"),
        "{moved}"
    );
    assert!(ok(&net.two, "check")?.contains("2 files, no problems"));
    Ok(())
}

#[test]
fn an_origin_without_the_issues_is_told_once_and_sync_publishes() -> Result<(), String> {
    let root = scratch("unpublished")?;
    let origin = root.join("origin.git");
    std::fs::create_dir_all(&origin).map_err(|e| e.to_string())?;
    git(&origin, &["init", "-q", "--bare"])?;
    let one = root.join("one");
    clone(&origin, &one, "one")?;
    let args = [
        "new",
        "--priority",
        "2",
        "--kind",
        "bug",
        "--area",
        "x",
        "T",
    ];
    let said = run(&one, &args)?;
    assert!(said.err.contains("issueway sync"), "{}", said.err);
    assert_eq!(run(&one, &args)?.err, "");
    assert!(git(&origin, &["rev-parse", "-q", "--verify", "issues"]).is_err());
    ok(&one, "sync")?;
    assert_eq!(head(&origin)?, head(&one)?);
    ok(&one, "move 1 done")?;
    assert_eq!(head(&origin)?, head(&one)?);
    Ok(())
}

#[test]
fn the_setting_turns_the_exchange_off() -> Result<(), String> {
    let net = net("off")?;
    let sent = head(&net.origin)?;
    git(&net.one, &["config", "issueway.push", "false"])?;
    assert_eq!(new(&net.one, "Kept here")?, "REPO-2");
    ok(&net.one, "move 2 done")?;
    assert_eq!(head(&net.origin)?, sent);
    Ok(())
}

#[test]
fn a_newer_format_on_origin_is_not_written_over() -> Result<(), String> {
    let net = net("newer-origin")?;
    edit_branch(&net.one, "issues.toml", "format = 2\n")?;
    git(&net.one, &["push", "-q", "origin", "issues"])?;
    let newer = head(&net.origin)?;
    let mine = head(&net.two).or_else(|_| ok(&net.two, "list").and_then(|_| head(&net.two)))?;
    for line in ["new --priority 1 --kind bug --area x No", "sync"] {
        let said = refused(&net.two, line)?;
        assert!(said.contains("update issueway"), "{line}: {said}");
    }
    assert_eq!(head(&net.origin)?, newer);
    assert_eq!(head(&net.two)?, mine);
    // and once it is seen, nothing is written here either
    assert!(refused(&net.two, "move 1 done")?.contains("update issueway"));
    Ok(())
}

#[test]
fn a_push_that_does_not_end_is_left_and_sync_sends_it() -> Result<(), String> {
    let net = net("slow")?;
    let hook = net.origin.join("hooks").join("pre-receive");
    std::fs::write(
        &hook,
        "#!/bin/sh\ni=0\nwhile [ ! -f go ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done\ncat >/dev/null\n",
    )
    .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    let start = Instant::now();
    let said = run(&net.one, &["set", "1", "--priority", "1"])?;
    assert!(
        said.ok && said.err.contains("did not end within 10 s"),
        "{}",
        said.err
    );
    assert!(start.elapsed() < Duration::from_secs(50));
    std::fs::write(net.origin.join("go"), "").map_err(|e| e.to_string())?;
    ok(&net.one, "sync")?;
    assert_eq!(head(&net.origin)?, head(&net.one)?);
    Ok(())
}
