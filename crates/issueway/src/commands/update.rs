//! `update`: a copy that the install script put there is replaced by running the install script of the newest release; any other copy is left as it is, and the way
//! to update it is said.
// WHY: this is a driver; it reads and renames files, reads the environment and runs git and the shell.
#![allow(clippy::disallowed_methods)]

use super::Output;
use issueway_core::update::{self, Receipt, Version};
use std::path::{Path, PathBuf};
use std::process::Command;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const USAGE: &str = "usage: issueway update [--check]";
const PROGRAM: &str = if cfg!(windows) {
    "issueway.exe"
} else {
    "issueway"
};

fn current() -> Result<Version, String> {
    Version::parse(env!("CARGO_PKG_VERSION"))
        .ok_or_else(|| "this build is not a release".to_owned())
}

fn newest() -> Result<Version, String> {
    let asked = |why: &str| format!("the newest release could not be asked for: {why}");
    let out = Command::new("git")
        // a server that stops answering ends the call
        .args([
            "-c",
            "http.lowSpeedLimit=1000",
            "-c",
            "http.lowSpeedTime=20",
        ])
        .args(["ls-remote", "--tags", REPOSITORY])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| asked(&e.to_string()))?;
    if !out.status.success() {
        return Err(asked(String::from_utf8_lossy(&out.stderr).trim()));
    }
    update::newest(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| asked("there is none"))
}

/// The receipt, from where the install script writes it.
fn receipt() -> Option<Receipt> {
    let set = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let usual = if cfg!(windows) {
        set("LOCALAPPDATA")
    } else {
        std::env::home_dir().map(|h| h.join(".config"))
    };
    let file = [set("XDG_CONFIG_HOME"), usual]
        .into_iter()
        .flatten()
        .map(|folder| folder.join("issueway").join("issueway-receipt.json"))
        .find(|file| file.is_file())?;
    update::receipt(&std::fs::read_to_string(file).ok()?)
}

/// The receipt, if it is of the copy at `exe`.
fn receipt_of(exe: &Path) -> Option<Receipt> {
    let receipt = receipt()?;
    let installed = Path::new(&receipt.prefix).join("bin").canonicalize().ok()?;
    (exe.file_name()? == PROGRAM && exe.parent()? == installed).then_some(receipt)
}

/// Whether `exe` is where `cargo install` puts programs.
fn in_cargo_bin(exe: &Path) -> bool {
    let cargo = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".cargo")));
    let bin = cargo.and_then(|c| c.join("bin").canonicalize().ok());
    bin.is_some() && exe.parent() == bin.as_deref()
}

fn by_hand(exe: &Path) -> String {
    let how = if in_cargo_bin(exe) {
        format!("update it with: cargo install --git {REPOSITORY} --locked")
    } else {
        format!("get the newest version from {REPOSITORY}/releases")
    };
    format!("this copy was not installed by the install script, so it is left as it is\n{how}\n")
}

/// The install script of the release `version`, run as the README says to run it.
fn installer(version: Version) -> Command {
    // The same setting makes the script fetch its files from there.
    let server = std::env::var("ISSUEWAY_INSTALLER_GITHUB_BASE_URL")
        .unwrap_or_else(|_| "https://github.com".to_owned());
    let path = REPOSITORY.trim_start_matches("https://github.com");
    let script = if cfg!(windows) { "ps1" } else { "sh" };
    let url = format!("{server}{path}/releases/download/v{version}/issueway-installer.{script}");
    let mut command;
    if cfg!(windows) {
        command = Command::new("powershell");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-c"])
            .arg("irm $env:ISSUEWAY_UPDATE_URL | iex")
            // WHY: the modules of a newer PowerShell that started this break the older one.
            .env_remove("PSModulePath");
    } else {
        let strict = if url.starts_with("https://") {
            "--proto =https --tlsv1.2 "
        } else {
            ""
        };
        command = Command::new("sh");
        // WHY: a pipe from curl would end well when curl fails.
        command.arg("-c").arg(format!(
            "script=$(curl {strict}-LsSf \"$ISSUEWAY_UPDATE_URL\") || exit; printf '%s\\n' \"$script\" | sh"
        ));
    }
    command.env("ISSUEWAY_UPDATE_URL", url);
    command
}

/// Runs the script into the folder of the receipt; what it said when it did not end well.
fn install(version: Version, receipt: &Receipt) -> Result<(), String> {
    let mut command = installer(version);
    command
        .env("ISSUEWAY_INSTALL_DIR", &receipt.prefix)
        // either would leave no receipt behind
        .env_remove("ISSUEWAY_DISABLE_UPDATE")
        .env_remove("ISSUEWAY_UNMANAGED_INSTALL");
    if !receipt.modify_path {
        command.env("ISSUEWAY_NO_MODIFY_PATH", "1");
    }
    let out = command
        .output()
        .map_err(|e| format!("cannot run the install script: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let said = [out.stdout, out.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    let lines: Vec<&str> = said.trim().lines().collect();
    Err(lines
        .get(lines.len().saturating_sub(8)..)
        .unwrap_or_default()
        .join("\n"))
}

/// Puts the new program where `exe` is. A running program cannot be written over on Windows but can be renamed, so it is moved aside first and put back when no
/// new one took its place.
fn replace(exe: &Path, version: Version, receipt: &Receipt) -> Result<(), String> {
    let aside = exe.with_added_extension("old");
    // of the update before: it could not be removed while it ran
    let _ = std::fs::remove_file(&aside);
    std::fs::rename(exe, &aside)
        .map_err(|e| format!("not updated: cannot rename {}: {e}", exe.display()))?;
    let done = install(version, receipt).and_then(|()| {
        if exe.is_file() {
            Ok(())
        } else {
            Err("the install script left no program".to_owned())
        }
    });
    match done {
        Ok(()) => {
            // fails on Windows, where this program is that file
            let _ = std::fs::remove_file(&aside);
            Ok(())
        }
        Err(why) => {
            let _ = std::fs::remove_file(exe);
            std::fs::rename(&aside, exe).map_err(|e| {
                format!(
                    "not updated: {why}\nthe program is left at {}: {e}",
                    aside.display()
                )
            })?;
            Err(format!("not updated: {why}"))
        }
    }
}

fn check() -> Result<String, String> {
    let (newest, current) = (newest()?, current()?);
    Ok(if newest > current {
        format!("issueway {newest} is available (this is {current}); see: issueway update\n")
    } else {
        format!("issueway {current} is the newest version\n")
    })
}

fn run_update() -> Result<String, String> {
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .map_err(|e| format!("cannot find this program: {e}"))?;
    let Some(receipt) = receipt_of(&exe) else {
        return Ok(by_hand(&exe));
    };
    let (newest, current) = (newest()?, current()?);
    if newest <= current {
        let _ = std::fs::remove_file(exe.with_added_extension("old"));
        return Ok(format!("issueway {current} is the newest version\n"));
    }
    replace(&exe, newest, &receipt)?;
    Ok(format!("updated issueway {current} to {newest}\n"))
}

pub(crate) fn run(args: &[String]) -> Result<Output, String> {
    match args {
        [] => run_update(),
        [flag] if flag == "--check" => check(),
        _ => Err(USAGE.to_owned()),
    }
    .map(Output::from)
}
