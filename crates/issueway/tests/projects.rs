//! Projects, their prefixes and numbers, the choice of a project, and moves between projects.
// WHY: the test writes files.
#![allow(clippy::disallowed_methods)]

mod support;

use std::path::PathBuf;
use support::*;

const CONFIG: &str = "format = 1
[projects]
discover = [\"games/*/*\", \"modules/*\"]
[projects.\"gameway\"]
prefix = \"GW\"
[priorities]
1 = \"now\"
2 = \"next\"
";

/// A repository with the projects `gameway` (GW), `games/dev/toast`, `games/dev/pebble-knights` and `modules/ui`.
fn monorepo(name: &str) -> Result<PathBuf, String> {
    let dir = repo(name)?;
    for path in [
        "gameway",
        "games/dev/toast/src",
        "games/dev/pebble-knights",
        "modules/ui",
    ] {
        folder(&dir, path)?;
    }
    assert_eq!(ok(&dir, "init")?, "made the issues branch\n");
    edit_branch(&dir, "issues.toml", CONFIG)?;
    Ok(dir)
}

#[test]
fn init_makes_the_branch_once_with_the_format() -> Result<(), String> {
    let dir = repo("init")?;
    ok(&dir, "init")?;
    assert_eq!(files(&dir)?, "issues.toml");
    assert!(show_branch(&dir, "issues.toml")?.contains("\nformat = 1\n"));
    assert!(refused(&dir, "init")?.contains("already"));
    assert_eq!(git(&dir, &["status", "--short"])?, "");
    Ok(())
}

#[test]
fn numbers_are_per_project_and_the_first_issue_records_the_prefix() -> Result<(), String> {
    let dir = monorepo("numbers")?;
    let toast = folder(&dir, "games/dev/toast/src")?;
    let pebble = folder(&dir, "games/dev/pebble-knights")?;
    assert_eq!(new(&dir, "At the root")?, "REPO-1");
    assert_eq!(new(&toast, "In a folder of toast")?, "TOAST-1");
    assert_eq!(new(&toast, "Again")?, "TOAST-2");
    assert_eq!(new(&pebble, "Knight")?, "PEBBLE-KNIGHTS-1");
    assert_eq!(new(&dir, "-p gameway Engine")?, "GW-1");
    assert_eq!(new(&dir, "-p ui Button")?, "UI-1");
    let config = show_branch(&dir, "issues.toml")?;
    for wanted in [
        "default_prefix = \"REPO\"",
        "[projects.\"games/dev/toast\"]\nprefix = \"TOAST\"",
        "[projects.\"modules/ui\"]\nprefix = \"UI\"",
        "[priorities]",
    ] {
        assert!(config.contains(wanted), "{wanted} in {config}");
    }
    let tree = files(&dir)?;
    assert!(
        tree.contains("TOAST/open/0001-in-a-folder-of-toast.md"),
        "{tree}"
    );
    assert!(tree.contains("REPO/open/0001-at-the-root.md"), "{tree}");
    assert!(ok(&dir, "check")?.contains("6 files, no problems"));
    Ok(())
}

#[test]
fn the_folder_chooses_the_project_and_flags_choose_others() -> Result<(), String> {
    let dir = monorepo("choice")?;
    let toast = folder(&dir, "games/dev/toast/src")?;
    let other = folder(&dir, "docs")?;
    new(&dir, "Root one")?;
    new(&toast, "Toast one")?;
    new(&dir, "-p GW Engine one")?;
    new(&dir, "-p modules/ui Ui one")?;
    let names = |dir: &std::path::Path, line: &str| -> Result<Vec<String>, String> {
        Ok(ok(dir, line)?
            .lines()
            .filter_map(|l| l.split_whitespace().next())
            .map(str::to_owned)
            .collect())
    };
    let all = ["GW-1", "REPO-1", "TOAST-1", "UI-1"];
    assert_eq!(names(&toast, "list")?, ["TOAST-1"]);
    assert_eq!(names(&toast, "ready")?, ["TOAST-1"]);
    assert_eq!(names(&dir, "list")?, all);
    assert_eq!(names(&other, "list")?, all);
    assert_eq!(names(&toast, "list -a")?, all);
    assert_eq!(names(&toast, "list -p gw,UI")?, ["GW-1", "UI-1"]);
    assert_eq!(
        names(&dir, "list -p gameway -p modules/*")?,
        ["GW-1", "UI-1"]
    );
    assert_eq!(names(&dir, "list -p games/dev/*")?, ["TOAST-1"]);
    assert!(refused(&dir, "list -p nothing")?.contains("no project matches"));
    assert!(ok(&toast, "stat")?.starts_with("1 issues:"));
    assert!(ok(&dir, "stat")?.contains("priorities: 1 now, 2 next"));
    assert!(ok(&dir, "help")?.contains("priorities: 1 now"));
    // a bare number is in the project of the folder
    assert!(ok(&toast, "show 1")?.starts_with("TOAST-1 [open]"));
    assert!(ok(&dir, "show 1")?.starts_with("REPO-1 [open]"));
    assert!(ok(&toast, "show #GW-1")?.starts_with("GW-1 [open]"));
    assert!(ok(&dir, "show 1 -p ui")?.starts_with("UI-1 [open]"));
    // links cross projects
    new(&toast, "--waits-on 1,#GW-1 --parent REPO-1 Waits")?;
    let shown = ok(&dir, "show TOAST-2")?;
    assert!(
        shown.contains("waits-on: #TOAST-1, #GW-1") && shown.contains("parent: #REPO-1"),
        "{shown}"
    );
    assert!(ok(&dir, "blocks GW-1")?.starts_with("TOAST-2 "));
    assert!(
        ok(&dir, "projects")?
            .lines()
            .any(|l| l.starts_with("GW ") && l.contains("gameway") && l.ends_with("1 open"))
    );
    Ok(())
}

#[test]
fn two_projects_with_one_prefix_are_refused_with_the_line_to_add() -> Result<(), String> {
    let dir = monorepo("clash")?;
    folder(&dir, "modules/toast")?;
    let said = refused(
        &dir,
        "new -p games/dev/toast --priority 1 --kind bug --area x T",
    )?;
    assert!(
        said.contains("add to issues.toml")
            && said.contains("[projects.\"games/dev/toast\"]\nprefix = \"TOAST2\""),
        "{said}"
    );
    assert!(refused(&dir, "check")?.contains("two projects have the prefix TOAST"));
    edit_branch(
        &dir,
        "issues.toml",
        &format!("{CONFIG}[projects.\"modules/toast\"]\nprefix = \"JAM\"\n"),
    )?;
    assert_eq!(new(&dir, "-p games/dev/toast Fine now")?, "TOAST-1");
    assert_eq!(new(&dir, "-p modules/toast Jam")?, "JAM-1");
    Ok(())
}

#[test]
fn a_moved_issue_keeps_its_old_name_and_the_number_is_never_used_again() -> Result<(), String> {
    let dir = monorepo("moves")?;
    let toast = folder(&dir, "games/dev/toast")?;
    assert_eq!(new(&dir, "Moves around")?, "REPO-1");
    new(&dir, "--waits-on REPO-1 Waits for it")?;
    assert_eq!(ok(&dir, "move REPO-1 -p toast")?, "REPO-1 -> TOAST-1\n");
    let tree = files(&dir)?;
    assert!(
        tree.contains("TOAST/open/0001-moves-around.md") && !tree.contains("REPO/open/0001"),
        "{tree}"
    );
    let shown = ok(&dir, "show REPO-1")?;
    assert!(
        shown.starts_with("TOAST-1 [open]") && shown.contains("aliases: #REPO-1"),
        "{shown}"
    );
    assert!(ok(&dir, "deps REPO-2")?.contains("\n  TOAST-1 open"));
    assert_eq!(ok(&dir, "log TOAST-1")?.lines().count(), 2);
    assert!(ok(&dir, "check")?.contains("no problems"));
    assert_eq!(new(&dir, "Not number one")?, "REPO-3");
    assert_eq!(ok(&dir, "move TOAST-1 -p REPO")?, "TOAST-1 -> REPO-4\n");
    for old in ["REPO-1", "TOAST-1", "REPO-4"] {
        assert!(
            ok(&dir, &format!("show {old}"))?.starts_with("REPO-4 "),
            "{old}"
        );
    }
    assert_eq!(new(&toast, "Toast again")?, "TOAST-2");
    assert!(refused(&dir, "move REPO-4 -p REPO")?.contains("already in"));
    Ok(())
}

#[test]
fn a_todo_in_the_code_names_an_open_issue_of_any_project() -> Result<(), String> {
    let dir = monorepo("todos")?;
    let toast = folder(&dir, "games/dev/toast")?;
    new(&dir, "Root")?;
    new(&toast, "Toast")?;
    // WHY: the marker is built so that a scan of this repository does not find this test.
    let t = ["TO", "DO"].concat();
    let write = |path: &std::path::Path, text: String| {
        std::fs::write(path, text).map_err(|e| e.to_string())
    };
    write(
        &dir.join("a.rs"),
        format!("// {t}(#REPO-1) {t}(#TOAST-1)\n"),
    )?;
    write(&toast.join("b.py"), format!("# {t}(#1)\n"))?;
    assert!(ok(&dir, "check")?.contains("no problems"));
    write(&toast.join("b.py"), format!("\n# {t}(#7) {t}(#GW-3)\n"))?;
    let said = refused(&dir, "check")?;
    assert!(
        said.contains("games/dev/toast/b.py:2: TODO names #TOAST-7") && said.contains("#GW-3"),
        "{said}"
    );
    write(&toast.join("b.py"), String::new())?;
    ok(&dir, "move TOAST-1 done")?;
    assert!(refused(&dir, "check")?.contains("a.rs:1: TODO names #TOAST-1, which is done"));
    Ok(())
}

#[test]
fn an_unknown_key_in_the_settings_is_an_error() -> Result<(), String> {
    let dir = monorepo("keys")?;
    edit_branch(&dir, "issues.toml", "format = 1\ncolour = 2\n")?;
    assert!(refused(&dir, "list")?.contains("unknown key colour"));
    Ok(())
}
