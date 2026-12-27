//! The issues branch of the repository, read and written with git plumbing and no working copy: a commit is made from a temporary index, and the branch moves
//! only if nobody else moved it first (`update-ref` with the old value), so two processes cannot lose each other's change.
// WHY: this is a driver; it runs `git` and reads files.
#![allow(clippy::disallowed_methods)]

use issueway_core::cache::{self, Listing, Summary};
use issueway_core::format::{self, Access};
pub use issueway_core::merge::Change;
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

/// The branch that holds the issues and nothing else: it has no history in common with the code.
pub const BRANCH: &str = "issues";
pub const REF: &str = "refs/heads/issues";
/// The branch as it was last seen on `origin`.
pub const TRACKING: &str = "refs/remotes/origin/issues";
/// The number of the next temporary file of this process: two commits at once in one process (threads) must not share one.
static NEXT: AtomicU64 = AtomicU64::new(0);
const NO_COMMIT: &str = "0000000000000000000000000000000000000000";

/// Where in the code a change to an issue was made. It goes in the commit that makes the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provenance {
    pub branch: String,
    pub rev: String,
    /// The working tree had changes to files of the code that were not committed.
    pub dirty: bool,
}

impl Provenance {
    /// The lines that go at the end of the message of the commit that makes the change.
    #[must_use]
    pub fn trailers(&self) -> String {
        let mut out = format!("Code-Branch: {}\nCode-Rev: {}", self.branch, self.rev);
        if self.dirty {
            out.push_str("\nCode-Dirty: yes");
        }
        out
    }
}

/// A file of the branch: its path and the blob it holds, which names its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub oid: String,
}

/// Who wrote a commit and when, kept when the commit is replayed.
#[derive(Clone, Debug, Default)]
pub struct Author {
    pub name: String,
    pub email: String,
    pub date: String,
}

/// The two files a read of blobs goes through, removed when it ends.
struct Scratch {
    request: PathBuf,
    answer: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let name = format!(
            "issueway-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir();
        Self {
            request: dir.join(format!("{name}.request")),
            answer: dir.join(format!("{name}.answer")),
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.request);
        let _ = std::fs::remove_file(&self.answer);
    }
}

/// The trailer that records which version of the tool made a commit.
const VERSION_TRAILER: &str = "Issueway-Version:";

/// The message with the version of this tool as its last trailer, in place of one it had.
fn with_version(message: &str) -> String {
    let kept: Vec<&str> = message
        .lines()
        .filter(|l| !l.starts_with(VERSION_TRAILER))
        .collect();
    let kept = kept.join("\n");
    let kept = kept.trim_end();
    let in_trailers = kept
        .rsplit_once("\n\n")
        .is_some_and(|(_, last)| last.starts_with("Code-"));
    let gap = if in_trailers { "\n" } else { "\n\n" };
    format!("{kept}{gap}{VERSION_TRAILER} {}", env!("CARGO_PKG_VERSION"))
}

pub struct Store {
    /// Any working tree of the repository.
    repo: PathBuf,
    /// The blobs read so far (a test counts what a command reads).
    blobs: AtomicUsize,
    /// The folder of the repository that its worktrees share, when it is known.
    common_dir: OnceLock<Option<PathBuf>>,
    /// The commit the branch was at when the tool started, until it is used or the branch is moved.
    seen: Mutex<Option<String>>,
}

/// Where the tool is run.
pub struct Place {
    pub store: Store,
    /// The top of the working tree.
    pub root: PathBuf,
    /// Where in it the command is run.
    pub folder: String,
}

impl Place {
    /// The repository the current folder is in.
    ///
    /// # Errors
    /// It is in none, or `git` could not be run.
    pub fn here() -> Result<Self, String> {
        let ask = |branch: &[&str]| {
            Command::new("git")
                .args(["rev-parse", "--show-toplevel", "--show-prefix"])
                .args(["--path-format=absolute", "--git-common-dir"])
                .args(branch)
                .output()
                .map_err(|e| format!("cannot run git: {e}"))
        };
        // WHY: starting git takes most of the time of a command, so one run says all of it. It fails where there is no branch yet.
        let mut out = ask(&[REF])?;
        if !out.status.success() {
            out = ask(&[])?;
        }
        if !out.status.success() {
            return Err("this is not a git repository".to_owned());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        let root = PathBuf::from(lines.next().ok_or("git rev-parse said nothing")?);
        let folder = lines.next().unwrap_or("").to_owned();
        let mut store = Store::new(&root);
        if let Some(dir) = lines.next() {
            store.common_dir = OnceLock::from(Some(PathBuf::from(dir)));
        }
        store.seen = Mutex::new(lines.next().map(str::to_owned));
        Ok(Self {
            store,
            root,
            folder,
        })
    }
}

impl Store {
    #[must_use]
    pub fn new(repo: &Path) -> Self {
        Self {
            repo: repo.to_path_buf(),
            blobs: AtomicUsize::new(0),
            common_dir: OnceLock::new(),
            seen: Mutex::new(None),
        }
    }

    /// The value of a git setting, when it is set.
    #[must_use]
    pub fn config(&self, key: &str) -> Option<String> {
        self.text(&["config", "--get", key], None, None)
            .ok()
            .filter(|v| !v.is_empty())
    }

    /// The folder of the repository that its worktrees share.
    pub fn common_dir(&self) -> Option<PathBuf> {
        self.common_dir
            .get_or_init(|| {
                self.text(
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                    None,
                    None,
                )
                .ok()
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from)
            })
            .clone()
    }

    /// Every worktree of the repository, the main one first, with the branch it has checked out, if it has one.
    ///
    /// # Errors
    /// `git` failed.
    pub fn worktrees(&self) -> Result<Vec<(PathBuf, Option<String>)>, String> {
        let list = self.text(&["worktree", "list", "--porcelain"], None, None)?;
        let mut found: Vec<(PathBuf, Option<String>)> = Vec::new();
        for line in list.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                found.push((PathBuf::from(path), None));
            } else if let Some(name) = line.strip_prefix("branch refs/heads/")
                && let Some(last) = found.last_mut()
            {
                last.1 = Some(name.to_owned());
            }
        }
        Ok(found)
    }

    /// The top folder of the worktree that `path` is in.
    ///
    /// # Errors
    /// `path` is in no worktree.
    pub fn top_level(&self, path: &Path) -> Result<PathBuf, String> {
        self.text(
            &[
                "-C",
                &path.display().to_string(),
                "rev-parse",
                "--show-toplevel",
            ],
            None,
            None,
        )
        .map(PathBuf::from)
    }

    /// The branch names of the repository, local and of every remote.
    ///
    /// # Errors
    /// `git` failed.
    pub fn branches(&self) -> Result<HashSet<String>, String> {
        let refs = self.text(
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/heads",
                "refs/remotes",
            ],
            None,
            None,
        )?;
        Ok(refs
            .lines()
            .filter_map(|r| {
                r.strip_prefix("refs/heads/").or_else(|| {
                    r.strip_prefix("refs/remotes/")
                        .and_then(|r| r.split_once('/'))
                        .map(|(_, name)| name)
                })
            })
            .map(str::to_owned)
            .collect())
    }

    /// The default branch of the remote `origin`, when the clone knows it.
    #[must_use]
    pub fn remote_default(&self) -> Option<String> {
        self.text(
            &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"],
            None,
            None,
        )
        .ok()
        .and_then(|r| r.strip_prefix("origin/").map(str::to_owned))
    }

    /// The branch checked out in the worktree the tool is run in.
    #[must_use]
    pub fn current_branch(&self) -> Option<String> {
        self.text(&["symbolic-ref", "--short", "-q", "HEAD"], None, None)
            .ok()
            .filter(|b| !b.is_empty())
    }

    /// The files of the working tree that git does not ignore, relative to its top.
    ///
    /// # Errors
    /// `git` failed.
    pub fn code_files(&self) -> Result<Vec<String>, String> {
        let out = self.git(
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
            None,
            None,
        )?;
        Ok(out
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect())
    }

    /// Records that this clone started the issue `name` on `branch`: a branch that is gone later is gone, and not only missing from this clone.
    pub fn note_started(&self, name: &str, branch: &str) {
        if let Some(dir) = self.common_dir().map(|d| d.join("issueway-started")) {
            let _ =
                std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(name), branch));
        }
    }

    /// Whether this clone started the issue `name` on `branch`.
    #[must_use]
    pub fn started_here(&self, name: &str, branch: &str) -> bool {
        self.common_dir()
            .and_then(|d| std::fs::read_to_string(d.join("issueway-started").join(name)).ok())
            .is_some_and(|b| b == branch)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.repo).args(args);
        command
    }

    fn finish(mut command: Command, name: &str, stdin: Option<&[u8]>) -> Result<Vec<u8>, String> {
        command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot run git: {e}"))?;
        // WHY: git can answer while it reads, so writing all of the input before reading any output can stop both sides.
        let writer = match (stdin, child.stdin.take()) {
            (Some(bytes), Some(mut pipe)) => {
                let bytes = bytes.to_vec();
                Some(std::thread::spawn(move || pipe.write_all(&bytes)))
            }
            _ => None,
        };
        let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
        let written = match writer {
            Some(thread) => thread
                .join()
                .map_err(|_| "git: the thread that writes its input stopped".to_owned())?,
            None => Ok(()),
        };
        if out.status.success() {
            written.map_err(|e| format!("git: {e}"))?;
            Ok(out.stdout)
        } else {
            Err(format!(
                "git {name}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    fn git(
        &self,
        args: &[&str],
        stdin: Option<&[u8]>,
        index: Option<&Path>,
    ) -> Result<Vec<u8>, String> {
        let mut command = self.command(args);
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        Self::finish(command, args.first().copied().unwrap_or(""), stdin)
    }

    fn text(
        &self,
        args: &[&str],
        stdin: Option<&[u8]>,
        index: Option<&Path>,
    ) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.git(args, stdin, index)?)
            .trim()
            .to_owned())
    }

    /// The branch and revision of the working tree the tool is run in; `(detached)` and `none` where there is neither (a checkout of a revision, a repository with no commit).
    ///
    /// # Errors
    /// `git` could not be run.
    pub fn provenance(&self) -> Result<Provenance, String> {
        let branch = self
            .git(&["symbolic-ref", "--short", "-q", "HEAD"], None, None)
            .ok()
            .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "(detached)".to_owned());
        let rev = self
            .git(
                &["rev-parse", "--short", "--verify", "-q", "HEAD"],
                None,
                None,
            )
            .ok()
            .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| "none".to_owned());
        let dirty = !self
            .text(
                &["status", "--porcelain", "--untracked-files=no"],
                None,
                None,
            )?
            .is_empty();
        Ok(Provenance { branch, rev, dirty })
    }

    /// The subjects of the commits of the branch made in the last `days` days, newest first.
    ///
    /// # Errors
    /// `git` failed.
    pub fn subjects_since(&self, days: u32) -> Result<Vec<String>, String> {
        if self.head().is_none() {
            return Ok(Vec::new());
        }
        let since = format!("--since={days}.days.ago");
        let out = self.text(&["log", REF, "--format=%s", &since], None, None)?;
        Ok(out.lines().map(str::to_owned).collect())
    }

    /// The commits of the branch that touched a file of one of the pathspecs, newest first, each as one line: the short hash, the date, the subject, and where in
    /// the code it was made.
    ///
    /// # Errors
    /// `git` failed.
    pub fn history(&self, specs: &[String]) -> Result<Vec<String>, String> {
        if self.head().is_none() {
            return Ok(Vec::new());
        }
        let mut args = vec!["log", REF, "--format=%x1e%h%x1f%aI%x1f%s%x1f%b", "--"];
        args.extend(specs.iter().map(String::as_str));
        let out = self.text(&args, None, None)?;
        let mut lines = Vec::new();
        for record in out.split('\u{1e}').filter(|r| !r.trim().is_empty()) {
            let mut parts = record.splitn(4, '\u{1f}');
            let (hash, date, subject, body) = (
                parts.next().unwrap_or("").trim(),
                parts.next().unwrap_or("").trim(),
                parts.next().unwrap_or("").trim(),
                parts.next().unwrap_or(""),
            );
            let field = |name: &str| {
                body.lines()
                    .find_map(|l| l.strip_prefix(name))
                    .map(|v| v.trim().to_owned())
            };
            let at = match (field("Code-Branch:"), field("Code-Rev:")) {
                (Some(b), Some(r)) => format!(
                    "{b}@{r}{}",
                    if field("Code-Dirty:").is_some() {
                        "+dirty"
                    } else {
                        ""
                    }
                ),
                _ => "no record".to_owned(),
            };
            lines.push(format!("{hash} {date} {subject}  [{at}]"));
        }
        Ok(lines)
    }

    /// The commit a ref is at, when there is such a ref.
    #[must_use]
    pub fn revision(&self, name: &str) -> Option<String> {
        self.text(&["rev-parse", "--verify", "--quiet", name], None, None)
            .ok()
            .filter(|s| !s.is_empty())
    }

    /// The commit the branch is at, or `None` before there is one.
    #[must_use]
    pub fn head(&self) -> Option<String> {
        self.revision(REF)
    }

    /// The commit the branch is at, for the first read of a command: what the start of the tool saw. A change that is made on it is refused if the branch moved since.
    pub fn first_head(&self) -> Option<String> {
        let seen = self
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        seen.or_else(|| self.head())
    }

    /// Makes the branch from what `origin` had, in a clone that has no branch of its own yet.
    ///
    /// # Errors
    /// `git` failed.
    pub fn adopt(&self) -> Result<(), String> {
        let seen = self
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        if !seen
            && self.head().is_none()
            && let Some(remote) = self.revision(TRACKING)
        {
            self.move_ref(&remote, None)?;
        }
        Ok(())
    }

    /// Whether `ancestor` is `commit` or comes before it.
    #[must_use]
    pub fn is_ancestor(&self, ancestor: &str, commit: &str) -> bool {
        self.git(
            &["merge-base", "--is-ancestor", ancestor, commit],
            None,
            None,
        )
        .is_ok()
    }

    /// The commits that `to` has and `from` has not, oldest first.
    ///
    /// # Errors
    /// `git` failed.
    pub fn commits_between(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let range = format!("{from}..{to}");
        let out = self.text(
            &["rev-list", "--reverse", "--first-parent", &range],
            None,
            None,
        )?;
        Ok(out.lines().map(str::to_owned).collect())
    }

    /// The author and the message of a commit.
    ///
    /// # Errors
    /// `git` failed.
    pub fn author_and_message(&self, commit: &str) -> Result<(Author, String), String> {
        let out = self.text(
            &["log", "-1", "--format=%an%x1f%ae%x1f%aI%x1f%B", commit],
            None,
            None,
        )?;
        let mut parts = out.splitn(4, '\u{1f}');
        let mut next = || parts.next().unwrap_or("").to_owned();
        let author = Author {
            name: next(),
            email: next(),
            date: next(),
        };
        Ok((author, next()))
    }

    /// Every file of a commit or ref with the blob it holds, without reading any blob; none when there is no such commit.
    ///
    /// # Errors
    /// `git` failed.
    pub fn entries_at(&self, commit: &str) -> Result<Vec<Entry>, String> {
        if self.revision(commit).is_none() {
            return Ok(Vec::new());
        }
        self.tree_of(commit)
    }

    /// The same for a commit that is there.
    fn tree_of(&self, commit: &str) -> Result<Vec<Entry>, String> {
        let listing = self.git(&["ls-tree", "-r", "-z", commit], None, None)?;
        let mut entries = Vec::new();
        for record in listing.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let record = String::from_utf8_lossy(record);
            let (info, path) = record
                .split_once('\t')
                .ok_or_else(|| format!("git ls-tree: \"{record}\""))?;
            let oid = info
                .rsplit(' ')
                .next()
                .ok_or_else(|| format!("git ls-tree: \"{record}\""))?;
            entries.push(Entry {
                path: path.to_owned(),
                oid: oid.to_owned(),
            });
        }
        Ok(entries)
    }

    /// What the commit `head` of the branch has: from the file `issueway-listing` of the git folder when that is of this commit, as a commit never changes.
    ///
    /// # Errors
    /// `git` failed.
    pub fn listing(&self, head: &str) -> Result<Listing, String> {
        let file = self.common_dir().map(|dir| dir.join("issueway-listing"));
        let kept = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|bytes| cache::decode_listing(&String::from_utf8_lossy(&bytes), head));
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let entries = self.tree_of(head)?;
        let config = entries
            .iter()
            .find(|e| e.path == issueway_core::config::FILE);
        let config = match config {
            Some(entry) => self.read(&[entry.oid.as_str()])?.join(""),
            None => String::new(),
        };
        let files = entries.into_iter().map(|e| (e.oid, e.path)).collect();
        let listing = Listing { config, files };
        if let Some(file) = &file
            && let Some(text) = cache::encode_listing(head, &listing)
        {
            Self::save_cache(file, &text);
        }
        Ok(listing)
    }

    /// The text of `issues.toml` of a commit or ref, empty when it has none.
    ///
    /// # Errors
    /// `git` failed.
    pub fn config_at(&self, commit: &str) -> Result<String, String> {
        match self
            .entries_at(commit)?
            .iter()
            .find(|e| e.path == issueway_core::config::FILE)
        {
            Some(entry) => Ok(self.read(&[entry.oid.as_str()])?.join("")),
            None => Ok(String::new()),
        }
    }

    /// Refuses `access` on a commit or ref whose format this tool may not do it on.
    ///
    /// # Errors
    /// The format is missing, invalid, newer, or older and `access` writes.
    pub fn require_format(&self, commit: &str, access: Access) -> Result<(), String> {
        format::gate(
            format::of(&self.config_at(commit)?)?,
            format::FORMAT,
            access,
        )
    }

    /// Every file of the branch.
    ///
    /// # Errors
    /// `git` failed.
    pub fn entries(&self) -> Result<Vec<Entry>, String> {
        self.entries_at(REF)
    }

    /// The text of the blobs `oids`, in the same order.
    ///
    /// # Errors
    /// `git` failed, or a blob is not there.
    pub fn read(&self, oids: &[&str]) -> Result<Vec<String>, String> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        self.blobs.fetch_add(oids.len(), Ordering::Relaxed);
        let mut request = String::new();
        for oid in oids {
            request.push_str(oid);
            request.push('\n');
        }
        // WHY: git answers while it reads, so a request and an answer larger than a pipe stop both sides when each is a pipe (the answer of 800 issues did). Files cannot stop, and git writes a file much faster than a pipe on Windows (9.5 MB: 140 ms, against 2300 ms).
        let scratch = Scratch::new();
        std::fs::write(&scratch.request, request)
            .map_err(|e| format!("cannot write {}: {e}", scratch.request.display()))?;
        let input = std::fs::File::open(&scratch.request)
            .map_err(|e| format!("cannot read {}: {e}", scratch.request.display()))?;
        let output = std::fs::File::create(&scratch.answer)
            .map_err(|e| format!("cannot write {}: {e}", scratch.answer.display()))?;
        let done = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["cat-file", "--batch"])
            .stdin(input)
            .stdout(output)
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !done.status.success() {
            return Err(format!(
                "git cat-file: {}",
                String::from_utf8_lossy(&done.stderr).trim()
            ));
        }
        let answer = std::fs::read(&scratch.answer)
            .map_err(|e| format!("cannot read {}: {e}", scratch.answer.display()))?;
        let mut rest: &[u8] = &answer;
        let mut texts = Vec::new();
        for _ in oids {
            let end = rest
                .iter()
                .position(|b| *b == b'\n')
                .ok_or("git cat-file: the answer is cut")?;
            let (header, after) = rest.split_at(end);
            let header = String::from_utf8_lossy(header).into_owned();
            let size: usize = header
                .rsplit(' ')
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("git cat-file: \"{header}\""))?;
            let body = after
                .get(1..1 + size)
                .ok_or("git cat-file: the answer is cut")?;
            texts.push(String::from_utf8_lossy(body).into_owned());
            rest = after.get(2 + size..).unwrap_or(&[]);
        }
        Ok(texts)
    }

    /// How many blobs this store has been asked to read.
    #[must_use]
    pub fn blobs_read(&self) -> usize {
        self.blobs.load(Ordering::Relaxed)
    }

    /// What each of the blobs `oids` says of itself, in the same order: from the cache where it is, and by reading the blob where it is not. `tree` is every blob of the branch now; the
    /// cache keeps those and nothing else, so it does not grow with every version of every file.
    ///
    /// The cache is the file `issueway-cache` of the git folder, written whole to a file of its own and put in its place at once. A file that is damaged, of another version or taken from
    /// under us by another process is as good as none: it is made again, and an error of writing it is not an error of the command, which has what it asked for.
    ///
    /// # Errors
    /// `git` failed.
    pub fn summaries(&self, oids: &[&str], tree: &[&str]) -> Result<Vec<Summary>, String> {
        self.kept("issueway-cache", oids, tree, cache::summarize)
    }

    /// The whole text of each of the blobs `oids`, which are every issue of the branch, kept like the summaries but in the file `issueway-texts`: only a search needs it.
    ///
    /// # Errors
    /// `git` failed.
    pub fn texts(&self, oids: &[&str]) -> Result<Vec<String>, String> {
        let texts = self.kept("issueway-texts", oids, oids, |text| Some(text.to_owned()))?;
        Ok(texts.into_iter().map(Option::unwrap_or_default).collect())
    }

    /// What `make` gives for each of the blobs, from the file `name` in the folder that the worktrees of the repository share, so that all of them have it.
    fn kept(
        &self,
        name: &str,
        oids: &[&str],
        tree: &[&str],
        make: impl Fn(&str) -> Summary,
    ) -> Result<Vec<Summary>, String> {
        let file = self.common_dir().map(|dir| dir.join(name));
        let mut known: HashMap<String, Summary> = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|bytes| cache::decode(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let missing: Vec<&str> = oids
            .iter()
            .copied()
            .filter(|oid| !known.contains_key(*oid) && seen.insert(*oid))
            .collect();
        if !missing.is_empty() {
            for (oid, text) in missing.iter().zip(self.read(&missing)?) {
                known.insert((*oid).to_owned(), make(&text));
            }
            if let Some(file) = &file {
                let keep: HashSet<&str> =
                    tree.iter().copied().chain(oids.iter().copied()).collect();
                let kept: Vec<(&str, &Summary)> = known
                    .iter()
                    .filter(|(oid, _)| keep.contains(oid.as_str()))
                    .map(|(oid, summary)| (oid.as_str(), summary))
                    .collect();
                Self::save_cache(file, &cache::encode(&kept));
            }
        }
        oids.iter()
            .map(|oid| {
                known
                    .get(*oid)
                    .cloned()
                    .ok_or_else(|| format!("no summary of {oid}"))
            })
            .collect()
    }

    /// Puts `text` in the place of the cache. Two processes that do it at once each write a file of their own and the later one stays, which loses what the other had learned and nothing more.
    fn save_cache(file: &Path, text: &str) {
        let temp = file.with_extension(format!(
            "{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if std::fs::write(&temp, text).is_err() || std::fs::rename(&temp, file).is_err() {
            let _ = std::fs::remove_file(&temp);
        }
    }

    /// Every file of a commit or ref, by path and text.
    ///
    /// # Errors
    /// `git` failed.
    pub fn files_at(&self, commit: &str) -> Result<Vec<(String, String)>, String> {
        let entries = self.entries_at(commit)?;
        let oids: Vec<&str> = entries.iter().map(|e| e.oid.as_str()).collect();
        let texts = self.read(&oids)?;
        Ok(entries.into_iter().map(|e| e.path).zip(texts).collect())
    }

    /// Makes one commit on the branch with the changes (the branch is made, from nothing, by the first). Returns false when the files are already what the changes say.
    ///
    /// # Errors
    /// `git` failed, or the branch was moved by someone else in the meantime (`conflict`): read again and retry.
    pub fn commit(&self, changes: &[Change], message: &str) -> Result<bool, String> {
        self.commit_from(self.head().as_deref(), changes, message)
    }

    /// Commits `changes` on `old` (none: there is no branch yet) if the branch is still there.
    ///
    /// # Errors
    /// `git` failed, or the branch is not at `old` (`conflict`).
    pub fn commit_from(
        &self,
        old: Option<&str>,
        changes: &[Change],
        message: &str,
    ) -> Result<bool, String> {
        match self.commit_on(old, changes, message, None)? {
            Some(new) => {
                self.move_ref(&new, old)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Makes a commit object after `parent` and leaves the branch where it is; none when the changes change nothing.
    ///
    /// # Errors
    /// `git` failed.
    pub fn commit_on(
        &self,
        parent: Option<&str>,
        changes: &[Change],
        message: &str,
        author: Option<&Author>,
    ) -> Result<Option<String>, String> {
        let git_dir = PathBuf::from(self.text(&["rev-parse", "--absolute-git-dir"], None, None)?);
        let index = git_dir.join(format!(
            "issueway-{}-{}.index",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let result = self.commit_with(&index, parent, changes, message, author);
        let _ = std::fs::remove_file(&index);
        result
    }

    /// Moves the branch from `old` (none: it does not exist) to `new`, and a checkout of it with it.
    ///
    /// # Errors
    /// `git` failed, the checkout has changes of its own, or the branch is not at `old` (`conflict`).
    pub fn move_ref(&self, new: &str, old: Option<&str>) -> Result<(), String> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let checkout = self.checkout()?;
        if let Some(dir) = &checkout {
            let dirty = self.text(
                &["-C", &dir.display().to_string(), "status", "--porcelain"],
                None,
                None,
            )?;
            if !dirty.is_empty() {
                return Err(format!(
                    "the checkout of {BRANCH} at {} has changes that are not committed; commit them (git -C {0} commit -a) or discard them first",
                    dir.display()
                ));
            }
        }
        self.git(
            &["update-ref", REF, new, old.unwrap_or(NO_COMMIT)],
            None,
            None,
        )
        .map_err(|e| format!("conflict: the {BRANCH} branch was moved by someone else ({e})"))?;
        if let Some(dir) = &checkout {
            self.git(
                &[
                    "-C",
                    &dir.display().to_string(),
                    "reset",
                    "--hard",
                    "--quiet",
                    new,
                ],
                None,
                None,
            )?;
        }
        Ok(())
    }

    /// The working tree that has the branch checked out, if there is one.
    ///
    /// # Errors
    /// `git` failed.
    pub fn checkout(&self) -> Result<Option<PathBuf>, String> {
        Ok(self
            .worktrees()?
            .into_iter()
            .find(|(_, branch)| branch.as_deref() == Some(BRANCH))
            .map(|(path, _)| path))
    }

    fn commit_with(
        &self,
        index: &Path,
        old: Option<&str>,
        changes: &[Change],
        message: &str,
        author: Option<&Author>,
    ) -> Result<Option<String>, String> {
        let old_tree = match old {
            Some(commit) => {
                self.git(&["read-tree", commit], None, Some(index))?;
                Some(self.text(&["rev-parse", &format!("{commit}^{{tree}}")], None, None)?)
            }
            None => None,
        };
        for change in changes {
            match change {
                Change::Write { path, text } => {
                    let oid = self.text(
                        &["hash-object", "-w", "--stdin"],
                        Some(text.as_bytes()),
                        None,
                    )?;
                    let entry = format!("100644,{oid},{path}");
                    self.git(
                        &["update-index", "--add", "--cacheinfo", &entry],
                        None,
                        Some(index),
                    )?;
                }
                Change::Remove { path } => {
                    self.git(
                        &["update-index", "--force-remove", "--", path],
                        None,
                        Some(index),
                    )?;
                }
            }
        }
        let tree = self.text(&["write-tree"], None, Some(index))?;
        if old_tree.as_deref() == Some(tree.as_str()) {
            return Ok(None);
        }
        let message = with_version(message);
        let mut command = self.command(&["commit-tree", &tree, "-F", "-"]);
        if let Some(parent) = old {
            command.args(["-p", parent]);
        }
        if let Some(author) = author {
            command
                .env("GIT_AUTHOR_NAME", &author.name)
                .env("GIT_AUTHOR_EMAIL", &author.email)
                .env("GIT_AUTHOR_DATE", &author.date);
        }
        let out = Self::finish(command, "commit-tree", Some(message.as_bytes()))?;
        Ok(Some(String::from_utf8_lossy(&out).trim().to_owned()))
    }
}
