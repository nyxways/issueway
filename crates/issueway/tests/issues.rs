//! The life of issues in one repository.
// WHY: the test writes files.
#![allow(clippy::disallowed_methods)]

mod support;

use support::*;

#[test]
fn the_first_issue_makes_the_branch_and_each_change_is_a_commit() -> Result<(), String> {
    let dir = repo("branch")?;
    assert!(ok(&dir, "check")?.contains("no issues branch"));
    assert_eq!(new(&dir, "A bug")?, "REPO-1");
    assert_eq!(new(&dir, "Another thing")?, "REPO-2");
    ok(&dir, "move 1 done")?;
    ok(&dir, "set 2 --priority 1 --title Renamed")?;
    let log = git(&dir, &["log", "--format=%s", "issues"])?;
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "issues: REPO-2 changed",
            "issues: REPO-1 is done",
            "issues: REPO-2 new, Another thing",
            "issues: REPO-1 new, A bug",
        ]
    );
    let tree = files(&dir)?;
    assert!(
        tree.contains("REPO/done/0001-a-bug.md") && tree.contains("REPO/open/0002-renamed.md"),
        "{tree}"
    );
    assert!(!tree.contains("another-thing"), "{tree}");
    // WHY: nothing is checked out or staged: the issues are only on the branch.
    assert_eq!(git(&dir, &["status", "--short"])?, "");
    assert!(ok(&dir, "list")?.starts_with("REPO-2 "));
    assert!(ok(&dir, "list --status done")?.starts_with("REPO-1 "));
    let body = git(&dir, &["log", "-1", "--format=%B", "issues"])?;
    assert!(
        body.contains("Code-Branch: master\nCode-Rev: none")
            && body.ends_with(concat!("\nIssueway-Version: ", env!("CARGO_PKG_VERSION"))),
        "{body}"
    );
    assert!(
        ok(&dir, "log 1")?
            .lines()
            .all(|l| l.ends_with("[master@none]"))
    );
    Ok(())
}

#[test]
fn a_title_of_any_language_is_kept_and_found() -> Result<(), String> {
    let dir = repo("language")?;
    let title = "Caf\u{e9} \u{65e5}\u{672c}";
    new(&dir, title)?;
    let said = run(
        &dir,
        &[
            "new",
            "--priority",
            "1",
            "--kind",
            "docs",
            "--area",
            "x",
            "--why",
            "Because of the Needle",
            "Plain",
        ],
    )?;
    assert!(said.ok, "{}", said.err);
    let tree = git(
        &dir,
        &[
            "-c",
            "core.quotepath=false",
            "ls-tree",
            "-r",
            "--name-only",
            "issues",
        ],
    )?;
    assert!(
        tree.contains("0001-caf\u{e9}-\u{65e5}\u{672c}.md"),
        "{tree}"
    );
    assert!(ok(&dir, "check")?.contains("no problems"));
    assert!(ok(&dir, "search CAF\u{c9}")?.starts_with("REPO-1 "));
    assert!(ok(&dir, "search needle")?.starts_with("REPO-2 "));
    assert_eq!(ok(&dir, "search haystack")?, "");
    Ok(())
}

#[test]
fn json_output_holds_the_fields() -> Result<(), String> {
    let dir = repo("json")?;
    new(&dir, "--tags a,b The base")?;
    new(&dir, "--waits-on 1 The top")?;
    let list = ok(&dir, "list --json")?;
    assert!(
        list.starts_with("[{\"name\":\"REPO-1\",\"project\":\"REPO\",\"number\":1,")
            && list.contains("\"tags\":[\"a\",\"b\"]")
            && list.contains("\"waits_on\":[\"REPO-1\"]")
            && list.ends_with("}]\n"),
        "{list}"
    );
    assert!(ok(&dir, "ready --json")?.contains("\"unblocks\":1"));
    assert!(ok(&dir, "show 1 --json")?.contains("\"body\":\"## Why\\n"));
    assert!(ok(&dir, "search base --json")?.contains("\"REPO-1\""));
    assert_eq!(
        ok(&dir, "projects --json")?,
        "[{\"prefix\":\"REPO\",\"path\":\".\",\"open\":1}]\n"
    );
    Ok(())
}

#[test]
fn a_tracking_issue_cannot_close_before_its_sub_issues() -> Result<(), String> {
    let dir = repo("tracking")?;
    ok(&dir, "new --priority 2 --kind tracking --area x Goal")?;
    new(&dir, "--parent 1 Piece")?;
    new(&dir, "--parent 2 Part")?;
    assert!(ok(&dir, "tree")?.starts_with("REPO-1 open p2 tracking Goal [0/2]\n  REPO-2 "));
    assert!(ok(&dir, "show 1")?.contains("Sub-issues (0/2 closed)"));
    assert!(ok(&dir, "list --under 2")?.starts_with("REPO-3 "));
    assert!(refused(&dir, "move 1 done")?.contains("below it are not"));
    ok(&dir, "move 2 done")?;
    ok(&dir, "move 3 dropped")?;
    ok(&dir, "move 1 done")?;
    assert!(refused(&dir, "set 1 --parent 3")?.contains("cannot be its parent"));
    assert!(refused(&dir, "set 2 --parent 9")?.contains("there is no issue"));
    Ok(())
}

#[test]
fn what_waits_and_what_makes_the_most_possible() -> Result<(), String> {
    let dir = repo("impact")?;
    new(&dir, "Base")?;
    new(&dir, "--waits-on 1 Middle")?;
    new(&dir, "--waits-on 2 Top")?;
    assert!(ok(&dir, "list --status waiting")?.contains("(waits on REPO-1)"));
    assert!(ok(&dir, "top")?.starts_with("REPO-1 "));
    assert!(ok(&dir, "top --limit 1")?.ends_with("(1 more not shown: --offset 1, or --all)\n"));
    assert!(ok(&dir, "ready")?.contains("unblocks 2"));
    assert!(ok(&dir, "deps 3")?.contains("\n    REPO-1 open"));
    assert_eq!(ok(&dir, "blocks 1")?.lines().count(), 2);
    ok(&dir, "move 1 done")?;
    assert!(refused(&dir, "check")?.contains("move it to open"));
    ok(&dir, "move 2 open")?;
    assert!(ok(&dir, "check")?.contains("no problems"));
    assert!(refused(&dir, "list --limit 0")?.contains("above 0"));
    assert!(refused(&dir, "list --colour")?.contains("not an argument"));
    Ok(())
}

#[test]
fn tags_are_given_found_by_and_listed() -> Result<(), String> {
    let dir = repo("tags")?;
    new(&dir, "--tags m4,spec One")?;
    new(&dir, "--tags m4 Two")?;
    assert!(
        refused(
            &dir,
            "new --priority 1 --kind bug --area x --tags Bad Three"
        )?
        .contains("tag")
    );
    assert_eq!(ok(&dir, "list --tag m4")?.lines().count(), 2);
    assert_eq!(ok(&dir, "list --tag m4 --tag spec")?.lines().count(), 1);
    assert_eq!(ok(&dir, "tags")?, "2    m4\n1    spec\n");
    Ok(())
}

#[test]
fn export_and_import_carry_the_issues() -> Result<(), String> {
    let dir = repo("export")?;
    new(&dir, "Carried")?;
    ok(&dir, "move 1 dropped")?;
    let out = dir.join("out");
    let at = out.display().to_string();
    assert!(run(&dir, &["export", &at])?.out.starts_with("2 files"));
    let other = repo("import")?;
    assert_eq!(run(&other, &["import", &at])?.out, "1 issues imported\n");
    assert!(ok(&other, "list --status dropped")?.starts_with("REPO-1 "));
    assert_eq!(run(&other, &["import", &at])?.out, "0 issues imported\n");
    ok(&other, "set 1 --priority 4")?;
    assert!(
        run(&other, &["import", &at])?
            .err
            .contains("already an issue")
    );
    Ok(())
}

#[test]
fn changes_at_the_same_time_in_one_clone_are_all_kept() -> Result<(), String> {
    let dir = repo("same-clone")?;
    new(&dir, "First")?;
    let workers: Vec<_> = (0..5)
        .map(|n| {
            let dir = dir.clone();
            std::thread::spawn(move || new(&dir, &format!("Racer {n}")))
        })
        .collect();
    let mut names = Vec::new();
    for worker in workers {
        names.push(worker.join().map_err(|_| "a thread stopped".to_owned())??);
    }
    names.sort();
    assert_eq!(names, ["REPO-2", "REPO-3", "REPO-4", "REPO-5", "REPO-6"]);
    assert!(ok(&dir, "check")?.contains("6 files, no problems"));
    Ok(())
}

#[test]
fn a_checkout_of_the_branch_follows_it_and_is_not_written_over() -> Result<(), String> {
    let dir = repo("checkout")?;
    new(&dir, "First")?;
    let view = dir.with_file_name("view");
    git(
        &dir,
        &[
            "worktree",
            "add",
            "-q",
            &view.display().to_string(),
            "issues",
        ],
    )?;
    new(&dir, "Second")?;
    assert!(view.join("REPO/open/0002-second.md").exists());
    std::fs::write(view.join("REPO/open/0001-first.md"), "changed by hand")
        .map_err(|e| e.to_string())?;
    assert!(refused(&dir, "move 2 done")?.contains("not committed"));
    Ok(())
}

#[test]
fn a_newer_format_is_refused_by_every_command() -> Result<(), String> {
    let dir = repo("newer")?;
    new(&dir, "One")?;
    edit_branch(&dir, "issues.toml", "format = 3\nfrom_the_future = true\n")?;
    let head = git(&dir, &["rev-parse", "issues"])?;
    for line in [
        "list",
        "show 1",
        "check",
        "search x",
        "projects",
        "stat",
        "log 1",
        "export out",
        "new --priority 1 --kind bug --area x Two",
        "move 1 done",
        "set 1 --priority 1",
        "migrate",
    ] {
        let said = refused(&dir, line)?;
        assert!(
            said.contains("format 3") && said.contains("update issueway"),
            "{line}: {said}"
        );
    }
    assert_eq!(git(&dir, &["rev-parse", "issues"])?, head);
    Ok(())
}

#[test]
fn a_format_that_is_missing_or_invalid_is_an_error() -> Result<(), String> {
    let dir = repo("no-format")?;
    new(&dir, "One")?;
    for (text, wanted) in [
        ("default_prefix = \"REPO\"\n", "format is missing"),
        ("format = 0\n", "whole number"),
        ("format = \"one\"\n", "whole number"),
    ] {
        edit_branch(&dir, "issues.toml", text)?;
        for line in ["list", "move 1 done", "migrate"] {
            let said = refused(&dir, line)?;
            assert!(said.contains(wanted), "{line} {text}: {said}");
        }
    }
    Ok(())
}

#[test]
fn the_version_names_the_format_and_migrate_has_nothing_to_do_on_a_new_branch() -> Result<(), String>
{
    let dir = repo("version")?;
    assert_eq!(
        ok(&dir, "--version")?,
        concat!(
            "issueway ",
            env!("CARGO_PKG_VERSION"),
            " (writes format 2)\n"
        )
    );
    new(&dir, "One")?;
    assert_eq!(
        ok(&dir, "migrate")?,
        "the issues branch already has format 2\n"
    );
    Ok(())
}

#[test]
fn log_names_the_commits_of_an_issue_and_those_made_without_the_tool() -> Result<(), String> {
    let dir = repo("log")?;
    new(&dir, "First")?;
    new(&dir, "Second")?;
    ok(&dir, "move 1 done")?;
    let view = dir.with_file_name("view");
    let at = view.display().to_string();
    git(&dir, &["worktree", "add", "-q", &at, "issues"])?;
    for (file, subject) in [
        ("REPO/done/0001-first.md", "by hand"),
        // The subject is as the tool writes it, and the commit is not of the tool.
        ("REPO/open/0002-second.md", "issues: REPO-1 changed"),
    ] {
        let path = view.join(file);
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        std::fs::write(&path, format!("{text}\nMore.\n")).map_err(|e| e.to_string())?;
        git(&view, &["commit", "-qam", subject])?;
    }
    let subjects = |line: &str| -> Result<Vec<String>, String> {
        Ok(ok(&dir, line)?
            .lines()
            .filter_map(|l| Some(l.splitn(3, ' ').nth(2)?.split("  [").next()?.to_owned()))
            .collect())
    };
    let first = [
        "by hand",
        "issues: REPO-1 is done",
        "issues: REPO-1 new, First",
    ];
    let second = ["issues: REPO-1 changed", "issues: REPO-2 new, Second"];
    assert_eq!(subjects("log 1")?, first);
    assert_eq!(subjects("log 2")?, second);
    let kept = dir.join(".git").join("issueway-history");
    std::fs::write(&kept, "damaged").map_err(|e| e.to_string())?;
    assert_eq!(subjects("log 1")?, first);
    Ok(())
}
