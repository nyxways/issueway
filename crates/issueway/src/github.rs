//! GitHub issues, through the installed `gh`, which has its own login.
// WHY: this is a driver; it runs git and gh.
#![allow(clippy::disallowed_methods)]

use issueway_core::github::{self, fields};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How many issues a list or a search reads at most.
pub const LIMIT: usize = 500;

/// An issue (or pull request) as GitHub has it.
#[derive(Debug)]
pub struct Item {
    pub number: u32,
    /// `open`, `closed` or `merged`.
    pub state: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug)]
pub struct Comment {
    pub author: String,
    pub created: String,
    pub body: String,
}

/// An issue with its text.
#[derive(Debug)]
pub struct Full {
    pub item: Item,
    pub author: String,
    pub body: String,
    pub comments: Vec<Comment>,
}

/// Why the state of an issue is not known.
#[derive(Debug)]
pub enum Miss {
    /// GitHub has no issue of that number.
    Missing,
    /// GitHub was not read.
    Failed(String),
}

/// The repository of `origin` on GitHub.
#[derive(Debug)]
pub struct GitHub {
    root: PathBuf,
    /// `host/owner/name`.
    pub repository: String,
}

const ITEM: &str = "[.number, .state, .title, .url]";

fn item(line: &str) -> Result<Item, String> {
    let mut f = fields(line).into_iter();
    let (Some(number), Some(state), Some(title), Some(url)) =
        (f.next(), f.next(), f.next(), f.next())
    else {
        return Err("gh gave an answer that is not understood".to_owned());
    };
    Ok(Item {
        number: number
            .parse()
            .map_err(|_| "gh gave an answer that is not understood".to_owned())?,
        state: state.to_lowercase(),
        title,
        url,
    })
}

impl GitHub {
    /// # Errors
    /// There is no `origin`, or it is not a repository of a host.
    pub fn of(root: &Path) -> Result<Self, String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["remote", "get-url", "origin"])
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        let repository = out
            .status
            .success()
            .then(|| github::repository(&String::from_utf8_lossy(&out.stdout)))
            .flatten()
            .ok_or("origin is not a GitHub repository")?;
        Ok(Self {
            root: root.to_owned(),
            repository,
        })
    }

    /// Runs `gh issue` on the repository; `input` is what `--body-file -` reads.
    fn gh(&self, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let mut child = Command::new("gh")
            .arg("issue")
            .args(args)
            .args(["-R", &self.repository])
            .current_dir(&self.root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run gh: {e}"))?;
        // WHY: a gh that ends without reading says why on stderr, which is what is told.
        if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
            let _ = pipe.write_all(text.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| format!("gh: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let said = String::from_utf8_lossy(&out.stderr);
        let line = said.lines().map(str::trim).find(|l| !l.is_empty());
        Err(format!("gh: {}", line.unwrap_or("failed")))
    }

    fn items(&self, args: &[&str]) -> Result<Vec<Item>, String> {
        let limit = LIMIT.to_string();
        let jq = format!(".[] | {ITEM} | @tsv");
        let mut all = vec!["list"];
        all.extend_from_slice(args);
        all.extend([
            "--limit",
            &limit,
            "--json",
            "number,state,title,url",
            "--jq",
            &jq,
        ]);
        self.gh(&all, None)?.lines().map(item).collect()
    }

    /// The open issues.
    ///
    /// # Errors
    /// GitHub was not read.
    pub fn open(&self) -> Result<Vec<Item>, String> {
        self.items(&["--state", "open"])
    }

    /// The issues, open or closed, that GitHub finds for `text`.
    ///
    /// # Errors
    /// GitHub was not read.
    pub fn search(&self, text: &str) -> Result<Vec<Item>, String> {
        self.items(&["--state", "all", "--search", text])
    }

    /// # Errors
    /// GitHub has no such issue or was not read.
    pub fn state(&self, number: u32) -> Result<Item, Miss> {
        let jq = format!("{ITEM} | @tsv");
        let n = number.to_string();
        let args = ["view", &n, "--json", "number,state,title,url", "--jq", &jq];
        match self.gh(&args, None) {
            Ok(out) => item(out.lines().next().unwrap_or("")).map_err(Miss::Failed),
            Err(said) if said.contains("Could not resolve to") => Err(Miss::Missing),
            Err(said) => Err(Miss::Failed(said)),
        }
    }

    /// # Errors
    /// GitHub has no such issue or was not read.
    pub fn view(&self, number: u32) -> Result<Full, String> {
        let jq = "([.number, .state, .title, .url, (.author.login // \"ghost\"), .body] | @tsv), (.comments[] | [(.author.login // \"ghost\"), .createdAt, .body] | @tsv)";
        let n = number.to_string();
        let out = self.gh(
            &[
                "view",
                &n,
                "--json",
                "number,state,title,url,author,body,comments",
                "--jq",
                jq,
            ],
            None,
        )?;
        let mut lines = out.lines();
        let first = lines.next().unwrap_or("");
        let mut rest = fields(first).into_iter().skip(4);
        let comments = lines
            .map(|line| {
                let mut f = fields(line).into_iter();
                let mut next = || f.next().unwrap_or_default();
                Comment {
                    author: next(),
                    created: next(),
                    body: next(),
                }
            })
            .collect();
        Ok(Full {
            item: item(first)?,
            author: rest.next().unwrap_or_default(),
            body: rest.next().unwrap_or_default(),
            comments,
        })
    }

    /// Gives the number and the address of the new issue.
    ///
    /// # Errors
    /// It was not made.
    pub fn create(&self, title: &str, body: &str) -> Result<(u32, String), String> {
        let out = self.gh(
            &["create", "--title", title, "--body-file", "-"],
            Some(body),
        )?;
        let url = out.lines().last().unwrap_or("").trim().to_owned();
        let number =
            github::number_of_url(&url).ok_or("gh made the issue but did not give its address")?;
        Ok((number, url))
    }

    /// Gives the address of the issue.
    ///
    /// # Errors
    /// It was not changed.
    pub fn edit(
        &self,
        number: u32,
        title: Option<&str>,
        body: Option<&str>,
    ) -> Result<String, String> {
        let n = number.to_string();
        let mut args = vec!["edit", n.as_str()];
        if let Some(title) = title {
            args.extend(["--title", title]);
        }
        if body.is_some() {
            args.extend(["--body-file", "-"]);
        }
        Ok(self.gh(&args, body)?.trim().to_owned())
    }

    /// # Errors
    /// The comment was not added.
    pub fn comment(&self, number: u32, body: &str) -> Result<String, String> {
        let n = number.to_string();
        let out = self.gh(&["comment", &n, "--body-file", "-"], Some(body))?;
        Ok(out.trim().to_owned())
    }

    /// Closes as `reason` (`completed` or `not planned`), or with none reopens.
    ///
    /// # Errors
    /// It was not changed.
    pub fn set_closed(&self, number: u32, reason: Option<&str>) -> Result<(), String> {
        let n = number.to_string();
        match reason {
            Some(reason) => self.gh(&["close", &n, "--reason", reason], None)?,
            None => self.gh(&["reopen", &n], None)?,
        };
        Ok(())
    }
}
