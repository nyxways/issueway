//! `update`: which copies it replaces and what happens to them, against tags and a release that are on this machine. Every folder it looks in is one of the test.
// WHY: the test serves the release, copies the program and writes the receipt.
#![allow(clippy::disallowed_methods)]

mod support;

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The install script of the release: it writes a program that is the word `new`.
const INSTALLS: &str = if cfg!(windows) {
    "Set-Content -Path (Join-Path $env:ISSUEWAY_INSTALL_DIR 'bin\\issueway.exe') -Value new\n"
} else {
    "echo new > \"$ISSUEWAY_INSTALL_DIR/bin/issueway\"\n"
};
const FAILS: &str = if cfg!(windows) {
    "Write-Output 'no room'; exit 1\n"
} else {
    "echo no room; exit 1\n"
};

/// Serves `script` as the install script of 9.9.9 on this machine and gives the address.
fn serve(script: &'static str) -> Result<String, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let at = format!(
        "http://{}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    let extension = if cfg!(windows) { "ps1" } else { "sh" };
    let wanted =
        format!("/NyxWays/issueway/releases/download/v9.9.9/issueway-installer.{extension}");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut lines = BufReader::new(&stream).lines();
            let request = lines.next().and_then(Result::ok).unwrap_or_default();
            while lines
                .next()
                .and_then(Result::ok)
                .is_some_and(|l| !l.is_empty())
            {}
            let (status, body) = if request.split(' ').nth(1) == Some(wanted.as_str()) {
                ("200 OK", script)
            } else {
                ("404 Not Found", "")
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Ok(at)
}

struct Machine {
    home: PathBuf,
    config: PathBuf,
    server: String,
}

impl Machine {
    /// A machine that sees the releases `tags`, whose install script is `script`.
    fn new(name: &str, tags: &[&str], script: &'static str) -> Result<Self, String> {
        let releases = repo(name)?;
        git(&releases, &["commit", "-q", "--allow-empty", "-m", "a"])?;
        for tag in tags {
            git(&releases, &["tag", tag])?;
        }
        let base = releases.with_file_name("machine");
        let (home, config) = (base.join("home"), base.join("config"));
        for dir in [&home, &config] {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // git reads the tags here and never asks the network
        let settings = format!(
            "[url \"{}\"]\n\tinsteadOf = {REPOSITORY}\n",
            releases.display().to_string().replace('\\', "/")
        );
        std::fs::write(home.join("gitconfig"), settings).map_err(|e| e.to_string())?;
        Ok(Self {
            home,
            config,
            server: serve(script)?,
        })
    }

    /// A copy of the program in `folder` of the home folder.
    fn copy(&self, folder: &str) -> Result<PathBuf, String> {
        let dir = self.home.join(folder);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let program = dir.join(format!("issueway{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(TOOL, &program).map_err(|e| e.to_string())?;
        Ok(program)
    }

    /// The receipt the install script writes when it installs under `prefix`.
    fn receipt(&self, prefix: &Path) -> Result<(), String> {
        let dir = self.config.join("issueway");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let prefix = prefix.display().to_string().replace('\\', "\\\\");
        let receipt = format!(
            r#"{{"install_prefix":"{prefix}","install_layout":"cargo-home","version":"{VERSION}","modify_path":false}}"#
        );
        std::fs::write(dir.join("issueway-receipt.json"), receipt).map_err(|e| e.to_string())
    }

    fn run(&self, program: &Path, args: &[&str]) -> Result<String, String> {
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.home);
        for name in [
            "CARGO_HOME",
            "HTTP_PROXY",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ] {
            command.env_remove(name);
        }
        command
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_CONFIG_HOME", &self.config)
            .env("LOCALAPPDATA", &self.config)
            .env("GIT_CONFIG_GLOBAL", self.home.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("NO_PROXY", "*")
            .env("ISSUEWAY_INSTALLER_GITHUB_BASE_URL", &self.server);
        // WHY: a test that starts a process while this copy of the program is being written keeps it open for a moment, and Linux refuses to run it then
        let mut tries = 0;
        let out = loop {
            match command.output() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 100 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                done => break done.map_err(|e| e.to_string())?,
            }
        };
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    }
}

fn size(file: &Path) -> Result<u64, String> {
    std::fs::metadata(file)
        .map(|m| m.len())
        .map_err(|e| format!("{}: {e}", file.display()))
}

#[test]
fn a_copy_the_install_script_did_not_put_there_is_left_and_said_how_to_update() -> Result<(), String>
{
    let machine = Machine::new("update-by-hand", &["v9.9.9"], INSTALLS)?;
    let cargo = machine.copy(".cargo/bin")?;
    let said = machine.run(&cargo, &["update"])?;
    assert!(
        said.contains("cargo install --git https://github.com/"),
        "{said}"
    );
    let unpacked = machine.copy("tools/bin")?;
    let said = machine.run(&unpacked, &["update"])?;
    assert!(said.contains("/releases"), "{said}");
    // the receipt of another copy
    machine.receipt(&machine.home.join(".cargo"))?;
    let said = machine.run(&unpacked, &["update"])?;
    assert!(said.contains("/releases"), "{said}");
    assert_eq!(size(&unpacked)?, size(Path::new(TOOL))?);
    Ok(())
}

#[test]
fn check_says_whether_there_is_a_newer_release_and_changes_nothing() -> Result<(), String> {
    let machine = Machine::new(
        "update-check",
        &["v0.0.1", "v9.9.9", "v10.0.0-rc.1"],
        INSTALLS,
    )?;
    let program = machine.copy("tools")?;
    let said = machine.run(&program, &["update", "--check"])?;
    assert!(said.contains("9.9.9 is available"), "{said}");
    let same = Machine::new("update-check-same", &[&format!("v{VERSION}")], INSTALLS)?;
    let program = same.copy("tools")?;
    let said = same.run(&program, &["update", "--check"])?;
    assert!(said.contains("is the newest version"), "{said}");
    assert!(
        same.run(&program, &["update", "--yes"])
            .is_err_and(|e| e.contains("usage"))
    );
    Ok(())
}

#[test]
fn a_copy_of_the_install_script_is_replaced_by_the_script_of_the_newest_release()
-> Result<(), String> {
    let machine = Machine::new("update-official", &["v9.9.9"], INSTALLS)?;
    let program = machine.copy("installed/bin")?;
    machine.receipt(&machine.home.join("installed"))?;
    let said = machine.run(&program, &["update"])?;
    assert_eq!(said, format!("updated issueway {VERSION} to 9.9.9\n"));
    let new = std::fs::read_to_string(&program).map_err(|e| e.to_string())?;
    assert_eq!(new.trim(), "new");
    Ok(())
}

#[test]
fn the_program_is_put_back_when_the_install_script_fails_or_leaves_none() -> Result<(), String> {
    for (name, script, why) in [
        ("update-fails", FAILS, "no room"),
        ("update-leaves-none", "\n", "left no program"),
    ] {
        let machine = Machine::new(name, &["v9.9.9"], script)?;
        let program = machine.copy("installed/bin")?;
        machine.receipt(&machine.home.join("installed"))?;
        let said = machine.run(&program, &["update"]).err().unwrap_or_default();
        assert!(said.contains("not updated") && said.contains(why), "{said}");
        assert_eq!(size(&program)?, size(Path::new(TOOL))?);
    }
    Ok(())
}
