//! GitHub issues through a stand-in for `gh`: no test reaches the network.
// WHY: the test writes files and builds the stand-in.
#![allow(clippy::disallowed_methods)]

mod support;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use support::*;

/// The folder of the built stand-in for `gh`.
fn fake() -> Result<PathBuf, String> {
    static BUILT: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let dir = scratch("fake-gh")?;
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fake_gh.rs");
            let status = Command::new("rustc")
                .args(["--edition", "2024", "-o"])
                .arg(dir.join(format!("gh{}", std::env::consts::EXE_SUFFIX)))
                .arg(source)
                .status()
                .map_err(|e| format!("rustc: {e}"))?;
            if status.success() {
                Ok(dir)
            } else {
                Err("the stand-in for gh does not build".to_owned())
            }
        })
        .clone()
}

/// A repository whose `origin` is on GitHub and a folder of what `gh` answers.
struct World {
    dir: PathBuf,
    answers: PathBuf,
    path: OsString,
}

impl World {
    fn new(name: &str) -> Result<Self, String> {
        let dir = repo(name)?;
        git(
            &dir,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/widgets.git",
            ],
        )?;
        // WHY: the issues are not to be exchanged with that address.
        git(&dir, &["config", "issueway.push", "false"])?;
        let answers = dir.with_file_name("gh");
        std::fs::create_dir_all(&answers).map_err(|e| e.to_string())?;
        let old = std::env::var_os("PATH").unwrap_or_default();
        let path =
            std::env::join_paths(std::iter::once(fake()?).chain(std::env::split_paths(&old)))
                .map_err(|e| e.to_string())?;
        Ok(Self { dir, answers, path })
    }

    fn answer(&self, file: &str, text: &str) -> Result<(), String> {
        std::fs::write(self.answers.join(file), text).map_err(|e| e.to_string())
    }

    fn offline(&self, offline: bool) -> Result<(), String> {
        if offline {
            self.answer(
                "fail",
                "error connecting to api.github.com\ncheck your connection\n",
            )
        } else {
            std::fs::remove_file(self.answers.join("fail")).map_err(|e| e.to_string())
        }
    }

    /// What `gh` was given since the last call.
    fn given(&self) -> String {
        let log = self.answers.join("log");
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(log);
        text
    }

    fn run(&self, args: &[&str]) -> Result<Said, String> {
        run_env(
            &self.dir,
            args,
            &[("PATH", &self.path), ("FAKE_GH", self.answers.as_os_str())],
        )
    }

    fn ok(&self, line: &str) -> Result<String, String> {
        let said = self.run(&line.split_whitespace().collect::<Vec<_>>())?;
        if said.ok {
            Ok(said.out)
        } else {
            Err(format!("`{line}` failed: {}", said.err))
        }
    }

    fn refused(&self, line: &str) -> Result<String, String> {
        let said = self.run(&line.split_whitespace().collect::<Vec<_>>())?;
        if said.ok {
            Err(format!("`{line}` was accepted: {}", said.out))
        } else {
            Ok(said.err)
        }
    }

    fn new_issue(&self, rest: &str) -> Result<String, String> {
        self.ok(&format!("new --priority 2 --kind bug --area x {rest}"))
    }
}

const ROW: &str = "12\tOPEN\tCrash of the parser\thttps://github.com/acme/widgets/issues/12\n";

#[test]
fn lists_and_searches_add_what_github_has_or_say_that_it_was_not_read() -> Result<(), String> {
    let world = World::new("gh-read")?;
    world.new_issue("Parser loses a line")?;
    world.answer("list", ROW)?;

    let listed = world.ok("list --github")?;
    assert!(listed.contains("REPO-1") && listed.contains("GH-12    open     Crash of the parser"));
    assert!(world.given().contains("issue list --state open"));
    let found = world.ok("search parser --github --json")?;
    assert!(found.contains("\"name\":\"REPO-1\"") && found.contains("\"name\":\"GH-12\""));
    let given = world.given();
    assert!(given.contains("--state all --search parser"), "{given}");
    assert!(given.contains("-R github.com/acme/widgets"), "{given}");

    assert!(!world.ok("list")?.contains("GH-12"));
    assert_eq!(world.given(), "");
    assert!(
        world
            .refused("list --github --priority 1")?
            .contains("filters")
    );

    world.offline(true)?;
    let said = world.run(&["search", "parser", "--github"])?;
    assert!(said.ok && said.out.contains("REPO-1"), "{}", said.out);
    assert_eq!(
        said.err,
        "issueway: GitHub was not read (gh: error connecting to api.github.com)\n"
    );

    git(
        &world.dir,
        &["remote", "set-url", "origin", "../elsewhere.git"],
    )?;
    let said = world.run(&["list", "--github"])?;
    assert!(said.ok && said.out.contains("REPO-1"), "{}", said.out);
    assert!(said.err.contains("not a GitHub repository"), "{}", said.err);
    Ok(())
}

#[test]
fn a_github_issue_is_shown_with_its_comments() -> Result<(), String> {
    let world = World::new("gh-show")?;
    world.ok("init")?;
    world.answer(
        "full-12",
        "12\tCLOSED\tCrash\thttps://github.com/acme/widgets/issues/12\tsam\tline one\\r\\nline \u{1b}[31mtwo\nkim\t2026-01-02T03:04:05Z\tSame here\n",
    )?;
    let shown = world.ok("show GH-12")?;
    for wanted in [
        "GH-12 [closed]",
        "title: Crash",
        "author: sam",
        "line one\nline [31mtwo",
        "--- comment by kim, 2026-01-02T03:04:05Z\nSame here",
    ] {
        assert!(shown.contains(wanted), "{wanted}: {shown}");
    }
    let json = world.ok("show #gh-12 --json")?;
    assert!(json.contains("\"comments\":[{\"author\":\"kim\""), "{json}");
    assert!(world.refused("show GH-13")?.contains("Could not resolve"));
    Ok(())
}

#[test]
fn github_issues_are_made_changed_commented_closed_and_reopened() -> Result<(), String> {
    let world = World::new("gh-write")?;
    world.ok("init")?;
    std::fs::write(world.dir.join("body.md"), "The body").map_err(|e| e.to_string())?;
    world.answer("create", "https://github.com/acme/widgets/issues/7\n")?;
    assert_eq!(
        world.ok("new Crash --github --body-file body.md")?,
        "GH-7 https://github.com/acme/widgets/issues/7\n"
    );
    assert!(
        world
            .given()
            .contains("create --title Crash --body-file - -R github.com/acme/widgets <The body>")
    );

    world.ok("set GH-7 --title Worse")?;
    assert!(world.given().contains("edit 7 --title Worse -R"));
    world.ok("comment GH-7 still there")?;
    assert!(
        world
            .given()
            .contains("comment 7 --body-file - -R github.com/acme/widgets <still there>")
    );
    assert_eq!(world.ok("move GH-7 done")?, "GH-7 -> done\n");
    assert!(world.given().contains("close 7 --reason completed"));
    world.ok("move GH-7 dropped")?;
    assert!(world.given().contains("close 7 --reason not planned"));
    world.ok("move GH-7 open")?;
    assert!(world.given().contains("reopen 7"));

    for line in [
        "new --github --priority 1 Crash",
        "set GH-7 --priority 1",
        "set GH-7",
        "move GH-7 waiting",
        "comment REPO-1 text",
        "comment GH-7",
    ] {
        world.refused(line)?;
    }
    assert_eq!(world.given(), "");
    world.offline(true)?;
    assert!(
        world
            .refused("move GH-7 done")?
            .contains("error connecting")
    );
    Ok(())
}

#[test]
fn publishing_again_changes_the_same_github_issue() -> Result<(), String> {
    let world = World::new("gh-publish")?;
    world.new_issue("Crash")?;
    world.answer("create", "https://github.com/acme/widgets/issues/7\n")?;
    assert_eq!(
        world.ok("publish 1")?,
        "REPO-1 -> GH-7 https://github.com/acme/widgets/issues/7\n"
    );
    assert!(world.given().contains("create --title Crash"));
    assert!(
        world
            .ok("show 1")?
            .contains("refs: published:https://github.com/acme/widgets/issues/7")
    );
    world.given();

    world.ok("set 1 --title Crash-again")?;
    world.answer("edit", "https://github.com/acme/widgets/issues/7\n")?;
    assert!(world.ok("publish REPO-1")?.starts_with("REPO-1 -> GH-7 "));
    let given = world.given();
    assert!(
        given.contains("edit 7 --title Crash-again --body-file -"),
        "{given}"
    );
    assert!(!given.contains("create"), "{given}");
    world.refused("publish GH-7")?;
    Ok(())
}

#[test]
fn a_github_issue_that_is_named_is_shown_and_checked() -> Result<(), String> {
    let world = World::new("gh-links")?;
    world.new_issue("--waits-on GH-5 --refs GH-6 Blocked")?;
    world.answer(
        "state-5",
        "5\tOPEN\tUpstream bug\thttps://github.com/acme/widgets/issues/5\n",
    )?;
    world.answer(
        "state-6",
        "6\tMERGED\tThe fix\thttps://github.com/acme/widgets/pull/6\n",
    )?;
    let shown = world.ok("show 1")?;
    assert!(
        shown.contains("REPO-1 [waiting]") && shown.contains("waits-on: #GH-5"),
        "{shown}"
    );
    assert!(shown.contains("GH-5     open     Upstream bug"), "{shown}");
    assert!(shown.contains("GH-6     merged   The fix"), "{shown}");
    assert!(
        world
            .ok("show 1 --json")?
            .contains("\"github\":[{\"name\":\"GH-5\"")
    );
    assert!(world.ok("deps 1")?.contains("  GH-5"));
    assert_eq!(world.ok("check")?, "issues: 1 files, no problems\n");

    // WHY: the marker is built so that a check of this repository does not find this test.
    let marker = ["TO", "DO"].concat();
    std::fs::write(world.dir.join("a.rs"), format!("// {marker}(#GH-6): x\n"))
        .map_err(|e| e.to_string())?;
    git(&world.dir, &["add", "a.rs"])?;
    world.answer(
        "state-5",
        "5\tCLOSED\tUpstream bug\thttps://github.com/acme/widgets/issues/5\n",
    )?;
    let said = world.refused("check")?;
    assert!(said.contains("waits on #GH-5, which is closed"), "{said}");
    assert!(
        said.contains(&format!("a.rs:1: {marker} names #GH-6, which is closed")),
        "{said}"
    );
    std::fs::remove_file(world.answers.join("state-5")).map_err(|e| e.to_string())?;
    assert!(
        world
            .refused("check")?
            .contains("#GH-5, which is not there")
    );

    world.offline(true)?;
    let checked = world.ok("check")?;
    assert!(
        checked.contains("GitHub issues are not checked"),
        "{checked}"
    );
    let shown = world.ok("show 1")?;
    assert!(shown.ends_with("GitHub:\nGH-5\nGH-6\n"), "{shown}");
    Ok(())
}

#[test]
fn an_older_branch_is_migrated_and_no_project_takes_the_prefix_gh() -> Result<(), String> {
    let world = World::new("gh-format")?;
    world.new_issue("One")?;
    edit_branch(&world.dir, "issues.toml", "format = 1\n")?;
    assert!(world.refused("move 1 done")?.contains("issueway migrate"));
    assert_eq!(world.ok("migrate")?, "migrated from format 1 to 2\n");

    edit_branch(
        &world.dir,
        "issues.toml",
        "format = 2\n[projects.\"tools/gh\"]\n",
    )?;
    assert!(
        world
            .refused("new -p tools/gh --priority 1 --kind bug --area x Two")?
            .contains("GH names GitHub issues")
    );
    assert!(world.refused("check")?.contains("GH names GitHub issues"));
    Ok(())
}
