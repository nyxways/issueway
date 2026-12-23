//! The agent skill: where it is written, what is kept and what is removed.
// WHY: the test edits the installed files.
#![allow(clippy::disallowed_methods)]

mod support;

use std::path::Path;
use support::*;

const CLAUDE: &str = ".claude/skills/issueway/SKILL.md";
const SHARED: &str = ".agents/skills/issueway/SKILL.md";

fn text(dir: &Path, file: &str) -> Result<String, String> {
    std::fs::read_to_string(dir.join(file)).map_err(|e| format!("{file}: {e}"))
}

fn put(dir: &Path, file: &str, text: &str) -> Result<(), String> {
    std::fs::write(dir.join(file), text).map_err(|e| format!("{file}: {e}"))
}

fn make(dir: &Path, folder: &str) -> Result<(), String> {
    // WHY: a trailing `.` cannot be created outside Windows, so it is dropped from the path
    let path: std::path::PathBuf = dir.join(folder).components().collect();
    std::fs::create_dir_all(path).map_err(|e| e.to_string())
}

#[test]
fn agents_are_found_by_their_folders_and_a_shared_folder_is_written_once() -> Result<(), String> {
    let dir = repo("skill-detect")?;
    assert!(refused(&dir, "skill install")?.contains("--agent"));
    for folder in [".gemini", ".cursor", ".opencode"] {
        make(&dir, folder)?;
    }
    assert_eq!(ok(&dir, "skill install")?, format!("installed {SHARED}\n"));
    assert!(!dir.join(CLAUDE).exists());
    let skill = text(&dir, SHARED)?;
    assert!(skill.starts_with("---\nname: issueway\n"), "{skill}");
    assert!(skill.contains("installed by issueway "), "{skill}");
    // nothing is committed or staged
    assert!(git(&dir, &["status", "--porcelain"])?.starts_with("??"));
    make(&dir, ".claude")?;
    assert_eq!(
        ok(&dir, "skill install")?,
        format!("installed {CLAUDE}\ncurrent {SHARED}\n")
    );
    Ok(())
}

#[test]
fn a_named_agent_gets_its_folder_at_the_top_of_the_repository() -> Result<(), String> {
    let dir = repo("skill-named")?;
    make(&dir, "sub/folder")?;
    assert_eq!(
        ok(
            &dir.join("sub/folder"),
            "skill install --agent claude,copilot"
        )?,
        format!("installed {CLAUDE}\n")
    );
    assert!(dir.join(CLAUDE).is_file() && !dir.join(SHARED).exists());
    assert!(refused(&dir, "skill install --agent vim")?.contains("is not one of"));
    let listed = ok(&dir, "skill list")?;
    assert!(listed.contains(&format!("{CLAUDE}  current")), "{listed}");
    assert!(
        listed.contains(&format!("{SHARED}  not installed")),
        "{listed}"
    );
    Ok(())
}

#[test]
fn a_changed_file_stays_and_an_unchanged_older_one_is_updated() -> Result<(), String> {
    let dir = repo("skill-changed")?;
    ok(&dir, "skill install --agent claude,codex")?;
    let written = text(&dir, CLAUDE)?;
    let older = issueway_core::skill::stamp("old\n", "0.0.1");
    put(&dir, SHARED, &older)?;
    assert!(ok(&dir, "skill list")?.contains(&format!("{SHARED}  outdated")));
    put(&dir, CLAUDE, &format!("{written}mine\n"))?;
    // nothing is written when one of the files is kept
    assert!(refused(&dir, "skill install --agent claude,codex")?.contains("--force"));
    assert_eq!(text(&dir, SHARED)?, older);
    assert!(ok(&dir, "skill list")?.contains(&format!("{CLAUDE}  changed")));
    assert!(refused(&dir, "skill uninstall")?.contains("--force"));
    assert!(dir.join(SHARED).exists());
    assert_eq!(
        ok(&dir, "skill install --agent codex")?,
        format!("updated {SHARED}\n")
    );
    assert_eq!(text(&dir, SHARED)?, written);
    assert_eq!(
        ok(&dir, "skill install --agent claude --force")?,
        format!("updated {CLAUDE}\n")
    );
    assert_eq!(text(&dir, CLAUDE)?, written);
    Ok(())
}

#[test]
fn uninstall_removes_the_skill_and_leaves_other_files() -> Result<(), String> {
    let dir = repo("skill-uninstall")?;
    ok(&dir, "skill install --agent claude,codex")?;
    put(&dir, ".agents/skills/issueway/notes.md", "mine\n")?;
    assert_eq!(
        ok(&dir, "skill uninstall --agent claude")?,
        format!("removed {CLAUDE}\n")
    );
    assert!(!dir.join(".claude/skills/issueway").exists() && dir.join(SHARED).exists());
    put(&dir, SHARED, "mine\n")?;
    assert_eq!(
        ok(&dir, "skill uninstall --force")?,
        format!("removed {SHARED}\n")
    );
    assert!(dir.join(".agents/skills/issueway/notes.md").exists());
    assert!(ok(&dir, "skill uninstall")?.contains("not installed"));
    Ok(())
}

/// The tool run in `dir` with `home` as the home folder, so that the real one is never touched.
fn at_home(
    dir: &Path,
    home: &Path,
    claude: Option<&Path>,
    line: &str,
) -> Result<(bool, String), String> {
    let mut command = std::process::Command::new(TOOL);
    command
        .current_dir(dir)
        .args(line.split_whitespace())
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("CLAUDE_CONFIG_DIR")
        // so that `dir` is in no repository, though the folder of the tests may be
        .env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"));
    if let Some(claude) = claude {
        command.env("CLAUDE_CONFIG_DIR", claude);
    }
    let out = command.output().map_err(|e| e.to_string())?;
    let said = if out.status.success() {
        out.stdout
    } else {
        out.stderr
    };
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&said).into_owned(),
    ))
}

#[test]
fn user_level_goes_to_the_home_folder_and_keeps_changed_files() -> Result<(), String> {
    let base = scratch("skill-user")?;
    let (home, out) = (base.join("home"), base.join("outside"));
    make(&home, ".")?;
    make(&out, ".")?;
    let run = |line: &str| at_home(&out, &home, None, line);
    let (ok_, said) = run("skill install --user")?;
    assert!(!ok_ && said.contains("--agent"), "{said}");
    let (ok_, said) = run("skill install")?;
    assert!(!ok_ && said.contains("not a git repository"), "{said}");
    for folder in [".claude", ".codex", ".copilot", ".config/opencode"] {
        make(&home, folder)?;
    }
    assert_eq!(
        run("skill install --user")?,
        (
            true,
            format!("installed ~/{CLAUDE}\ninstalled ~/{SHARED}\n")
        )
    );
    assert!(home.join(CLAUDE).is_file() && home.join(SHARED).is_file());
    assert!(!out.join(".claude").exists() && !out.join(".agents").exists());
    put(&home, CLAUDE, "mine\n")?;
    for line in ["skill install --user", "skill uninstall --user"] {
        let (ok_, said) = run(line)?;
        assert!(!ok_ && said.contains("--force"), "{said}");
    }
    let (_, listed) = run("skill list --user")?;
    assert!(
        listed.contains(&format!("~/{CLAUDE}  changed  (claude, opencode)")),
        "{listed}"
    );
    assert!(listed.contains(&format!("~/{SHARED}  current")), "{listed}");
    assert_eq!(
        run("skill uninstall --user --force")?,
        (true, format!("removed ~/{CLAUDE}\nremoved ~/{SHARED}\n"))
    );
    Ok(())
}

#[test]
fn user_level_follows_the_folder_claude_code_is_set_to() -> Result<(), String> {
    let base = scratch("skill-user-moved")?;
    let (home, moved) = (base.join("home"), base.join("claude-config"));
    make(&home, ".")?;
    make(&moved, ".")?;
    let (ok_, said) = at_home(&base, &home, Some(&moved), "skill install --user")?;
    assert!(ok_, "{said}");
    assert!(moved.join("skills/issueway/SKILL.md").is_file());
    assert!(!home.join(".claude").exists() && !home.join(".agents").exists());
    Ok(())
}
