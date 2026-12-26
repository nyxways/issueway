//! Real git repositories for the tests, and the tool run in them.
// WHY: test support runs git and the tool and writes files; each test file uses a part of it.
#![allow(clippy::disallowed_methods, dead_code)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const TOOL: &str = env!("CARGO_BIN_EXE_issueway");

/// An empty folder of its own for the test.
pub fn scratch(name: &str) -> Result<PathBuf, String> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// A command that does not see the settings of the machine it runs on.
fn isolated(program: &str, dir: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(dir)
        .env(
            "GIT_CONFIG_GLOBAL",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-git-config"),
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("ISSUEWAY_USER")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE");
    command
}

pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = isolated("git", dir)
        .args(args)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(format!(
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

pub fn identify(dir: &Path, name: &str) -> Result<(), String> {
    git(dir, &["config", "user.name", name])?;
    git(dir, &["config", "user.email", "test@example.com"])?;
    Ok(())
}

/// A repository on `master`.
pub fn repo(name: &str) -> Result<PathBuf, String> {
    let dir = scratch(name)?.join("repo");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    git(&dir, &["init", "-q", "-b", "master"])?;
    identify(&dir, "test")?;
    Ok(dir)
}

/// What a run of the tool said.
pub struct Said {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

pub fn run(dir: &Path, args: &[&str]) -> Result<Said, String> {
    run_env(dir, args, &[])
}

pub fn run_env(dir: &Path, args: &[&str], envs: &[(&str, &OsStr)]) -> Result<Said, String> {
    let out = isolated(TOOL, dir)
        .args(args)
        .envs(envs.iter().copied())
        .output()
        .map_err(|e| format!("issueway: {e}"))?;
    Ok(Said {
        ok: out.status.success(),
        out: String::from_utf8_lossy(&out.stdout).into_owned(),
        err: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// The output of a command that must succeed; the arguments are the words of `line`.
pub fn ok(dir: &Path, line: &str) -> Result<String, String> {
    let said = run(dir, &words(line))?;
    if said.ok {
        Ok(said.out)
    } else {
        Err(format!("`{line}` failed: {}", said.err))
    }
}

/// The message of a command that must fail.
pub fn refused(dir: &Path, line: &str) -> Result<String, String> {
    let said = run(dir, &words(line))?;
    if said.ok {
        Err(format!("`{line}` was accepted: {}", said.out))
    } else {
        Ok(said.err)
    }
}

/// `new` with what it needs filled in; `rest` is more options and the title. Gives the name.
pub fn new(dir: &Path, rest: &str) -> Result<String, String> {
    Ok(
        ok(dir, &format!("new --priority 2 --kind bug --area x {rest}"))?
            .trim()
            .to_owned(),
    )
}

/// Writes `text` as a file of the issues branch, by hand, through a checkout of it.
pub fn edit_branch(dir: &Path, file: &str, text: &str) -> Result<(), String> {
    let view = dir.with_file_name(format!(
        "view-{}",
        dir.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    ));
    let at = view.display().to_string();
    git(dir, &["worktree", "add", "-q", &at, "issues"])?;
    std::fs::write(view.join(file), text).map_err(|e| e.to_string())?;
    git(&view, &["add", "-A"])?;
    git(&view, &["commit", "-qm", "by hand"])?;
    git(dir, &["worktree", "remove", "--force", &at])?;
    Ok(())
}

pub fn show_branch(dir: &Path, file: &str) -> Result<String, String> {
    git(dir, &["show", &format!("issues:{file}")])
}

pub fn files(dir: &Path) -> Result<String, String> {
    git(dir, &["ls-tree", "-r", "--name-only", "issues"])
}

pub fn folder(dir: &Path, path: &str) -> Result<PathBuf, String> {
    let at = dir.join(path);
    std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
    Ok(at)
}
