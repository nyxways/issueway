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
    std::fs::create_dir_all(dir.join(folder)).map_err(|e| e.to_string())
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
    assert!(refused(&dir, "skill install --user")?.contains("usage"));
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
