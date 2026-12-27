//! The issues branch of the repository, read and written with git plumbing and no working copy: a commit is made from a temporary index, and the branch moves
//! only if nobody else moved it first (`update-ref` with the old value), so two processes cannot lose each other's change.
// WHY: this is a driver; it runs `git` and reads files.
#![allow(clippy::disallowed_methods)]

mod commit;
mod history;

use crate::git::{Object, Reader, Started};
use issueway_core::cache::{self, Listing, Summary};
use issueway_core::format::{self, Access};
pub use issueway_core::merge::Change;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// The branch that holds the issues and nothing else: it has no history in common with the code.
pub const BRANCH: &str = "issues";
pub const REF: &str = "refs/heads/issues";
/// The branch as it was last seen on `origin`.
pub const TRACKING: &str = "refs/remotes/origin/issues";
/// The number of the next temporary file of this process: two commits at once in one process (threads) must not share one.
static NEXT: AtomicU64 = AtomicU64::new(0);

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
    /// As git writes it in a commit: the seconds and the time zone.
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

/// So many blobs are asked for one by one; more are read through files.
const FEW: usize = 32;
const IMPORT: &[&str] = &["fast-import", "--quiet"];
const UPDATE: &[&str] = &["update-ref", "--stdin"];
/// The file of the summaries.
const SUMMARIES: &str = "issueway-cache";
const SETTINGS: &[&str] = &["config", "--list", "-z"];

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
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
    reader: Mutex<Option<Reader>>,
    settings: OnceLock<HashMap<String, String>>,
    early: Mutex<Option<Early>>,
    makers: Mutex<Option<Makers>>,
}

/// What a command that changes an issue asks of git before it knows the issue.
#[derive(Default)]
struct Early {
    settings: Option<Started>,
    place: Option<PlaceRuns>,
    commit: Option<CommitRuns>,
}

/// The runs that say where in the code a change is made, and by whom.
struct PlaceRuns {
    status: Started,
    rev: Started,
    author: Started,
    committer: Started,
}

impl PlaceRuns {
    fn new(repo: &Path) -> Result<Self, String> {
        let status = [
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=no",
        ];
        Ok(Self {
            status: Started::new(repo, &status)?,
            rev: Started::new(repo, &["rev-parse", "--short", "--verify", "-q", "HEAD"])?,
            author: Started::new(repo, &["var", "GIT_AUTHOR_IDENT"])?,
            committer: Started::new(repo, &["var", "GIT_COMMITTER_IDENT"])?,
        })
    }
}

/// The runs that make a commit and move the branch to it.
struct CommitRuns {
    import: Started,
    update: Started,
}

impl CommitRuns {
    fn new(repo: &Path) -> Result<Self, String> {
        Ok(Self {
            import: Started::new(repo, IMPORT)?,
            update: Started::new(repo, UPDATE)?,
        })
    }
}

/// Who makes a commit, as git writes it in one.
#[derive(Clone)]
struct Makers {
    author: String,
    committer: String,
}

impl Makers {
    fn of(author: Started, committer: Started) -> Result<Self, String> {
        Ok(Self {
            author: author.text()?,
            committer: committer.text()?,
        })
    }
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
    /// The repository the current folder is in, for the command of this name.
    ///
    /// # Errors
    /// It is in none, or `git` could not be run.
    pub fn here(command: Option<&str>) -> Result<Self, String> {
        let here = Path::new(".");
        let changes = matches!(command, Some("set" | "move" | "start"));
        // WHY: these start beside the first question, as the command needs them whatever its answer is. One that cannot start is started again where it is used.
        let reader = (changes || matches!(command, Some("show" | "log")))
            .then(|| Reader::new(here).ok())
            .flatten();
        let early = changes.then(|| Early {
            settings: Started::new(here, SETTINGS).ok(),
            place: PlaceRuns::new(here).ok(),
            commit: CommitRuns::new(here).ok(),
        });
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
        store.reader = Mutex::new(reader);
        store.early = Mutex::new(early);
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
            reader: Mutex::new(None),
            settings: OnceLock::new(),
            early: Mutex::new(None),
            makers: Mutex::new(None),
        }
    }

    /// The object that `name` is now, or none.
    fn object(&self, name: &str) -> Result<Option<Object>, String> {
        let mut reader = held(&self.reader);
        let mut running = match reader.take() {
            Some(running) => running,
            None => Reader::new(&self.repo)?,
        };
        // WHY: one that failed is not asked again.
        let found = running.ask(name)?;
        *reader = Some(running);
        Ok(found)
    }

    /// Ends the runs of git that wait, so that none has a file of the repository open while another one may remove it.
    pub fn rest(&self) {
        held(&self.reader).take();
        held(&self.early).take();
    }

    /// The value of a git setting that has no part with capitals of its own (a branch or a remote), when it is set.
    #[must_use]
    pub fn config(&self, key: &str) -> Option<String> {
        let settings = self.settings.get_or_init(|| {
            let started = held(&self.early).as_mut().and_then(|e| e.settings.take());
            let said = started
                .map_or_else(|| Started::new(&self.repo, SETTINGS), Ok)
                .and_then(|run| run.finish(&[]))
                .unwrap_or_default();
            // The last value of a name is the one that counts, as in git.
            said.split(|b| *b == 0)
                .filter_map(|one| {
                    let one = String::from_utf8_lossy(one);
                    let (name, value) = one.split_once('\n')?;
                    Some((name.to_owned(), value.trim().to_owned()))
                })
                .collect()
        });
        settings
            .get(&key.to_lowercase())
            .filter(|v| !v.is_empty())
            .cloned()
    }

    /// The folder of the repository that its worktrees share.
    pub fn common_dir(&self) -> Option<PathBuf> {
        self.common_dir
            .get_or_init(|| {
                self.text(
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"],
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
        let list = self.text(&["worktree", "list", "--porcelain"], None)?;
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
        )
        .ok()
        .and_then(|r| r.strip_prefix("origin/").map(str::to_owned))
    }

    /// The branch checked out in the worktree the tool is run in.
    #[must_use]
    pub fn current_branch(&self) -> Option<String> {
        self.text(&["symbolic-ref", "--short", "-q", "HEAD"], None)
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

    fn git(&self, args: &[&str], stdin: Option<&[u8]>) -> Result<Vec<u8>, String> {
        Started::new(&self.repo, args)?.finish(stdin.unwrap_or_default())
    }

    fn text(&self, args: &[&str], stdin: Option<&[u8]>) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.git(args, stdin)?)
            .trim()
            .to_owned())
    }

    /// The branch and revision of the working tree the tool is run in; `(detached)` and `none` where there is neither (a checkout of a revision, a repository with no commit).
    ///
    /// # Errors
    /// `git` could not be run.
    pub fn provenance(&self) -> Result<Provenance, String> {
        let started = held(&self.early).as_mut().and_then(|e| e.place.take());
        let runs = started.map_or_else(|| PlaceRuns::new(&self.repo), Ok)?;
        let status = runs.status.text()?;
        let (about, changed): (Vec<&str>, Vec<&str>) =
            status.lines().partition(|line| line.starts_with('#'));
        let at = Provenance {
            branch: about
                .iter()
                .find_map(|line| line.strip_prefix("# branch.head "))
                .unwrap_or("(detached)")
                .to_owned(),
            rev: runs
                .rev
                .text()
                .ok()
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| "none".to_owned()),
            dirty: !changed.is_empty(),
        };
        let makers = Makers::of(runs.author, runs.committer);
        *held(&self.makers) = makers.ok();
        Ok(at)
    }

    /// Who git says makes the commits of this command.
    fn makers(&self) -> Result<Makers, String> {
        if let Some(makers) = held(&self.makers).clone() {
            return Ok(makers);
        }
        Makers::of(
            Started::new(&self.repo, &["var", "GIT_AUTHOR_IDENT"])?,
            Started::new(&self.repo, &["var", "GIT_COMMITTER_IDENT"])?,
        )
    }

    /// Starts what a change asks of git, as far as it does not wait yet: `git` starts while the issues are read.
    pub fn prepare(&self) {
        let mut early = held(&self.early);
        let early = early.get_or_insert_with(Early::default);
        if early.place.is_none() && held(&self.makers).is_none() {
            early.place = PlaceRuns::new(&self.repo).ok();
        }
        if early.commit.is_none() {
            early.commit = CommitRuns::new(&self.repo).ok();
        }
    }

    /// The subjects of the commits of the branch made in the last `days` days, newest first.
    ///
    /// # Errors
    /// `git` failed.
    pub fn subjects_since(&self, days: u32) -> Result<Vec<String>, String> {
        let since = format!("--since={days}.days.ago");
        let out = match self.text(&["log", REF, "--format=%s", &since], None) {
            Err(_) if self.head().is_none() => return Ok(Vec::new()),
            out => out?,
        };
        Ok(out.lines().map(str::to_owned).collect())
    }

    /// The commit a ref is at, when there is such a ref.
    #[must_use]
    pub fn revision(&self, name: &str) -> Option<String> {
        self.object(name).ok().flatten().map(|found| found.oid)
    }

    /// The commit the branch is at, or `None` before there is one.
    #[must_use]
    pub fn head(&self) -> Option<String> {
        self.revision(REF)
    }

    /// The commit the branch is at, for the first read of a command: what the start of the tool saw. A change that is made on it is refused if the branch moved since.
    pub fn first_head(&self) -> Option<String> {
        let seen = held(&self.seen).take();
        seen.or_else(|| self.head())
    }

    /// Makes the branch from what `origin` had, in a clone that has no branch of its own yet.
    ///
    /// # Errors
    /// `git` failed.
    pub fn adopt(&self) -> Result<(), String> {
        let seen = held(&self.seen).is_some();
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
        self.git(&["merge-base", "--is-ancestor", ancestor, commit], None)
            .is_ok()
    }

    /// The commits that `to` has and `from` has not, oldest first.
    ///
    /// # Errors
    /// `git` failed.
    pub fn commits_between(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let range = format!("{from}..{to}");
        let out = self.text(&["rev-list", "--reverse", "--first-parent", &range], None)?;
        Ok(out.lines().map(str::to_owned).collect())
    }

    /// The author and the message of a commit.
    ///
    /// # Errors
    /// `git` failed.
    pub fn author_and_message(&self, commit: &str) -> Result<(Author, String), String> {
        let out = self.text(
            &[
                "log",
                "-1",
                "--date=raw",
                "--format=%an%x1f%ae%x1f%ad%x1f%B",
                commit,
            ],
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
        let listing = self.git(&["ls-tree", "-r", "-z", commit], None)?;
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
        if let Some(kept) = self.kept_listing(head) {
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
        self.keep_listing(head, &listing);
        Ok(listing)
    }

    fn listing_file(&self) -> Option<PathBuf> {
        self.common_dir().map(|dir| dir.join("issueway-listing"))
    }

    fn kept_listing(&self, commit: &str) -> Option<Listing> {
        let bytes = std::fs::read(self.listing_file()?).ok()?;
        cache::decode_listing(&String::from_utf8_lossy(&bytes), commit)
    }

    fn keep_listing(&self, commit: &str, listing: &Listing) {
        if let Some(file) = self.listing_file()
            && let Some(text) = cache::encode_listing(commit, listing)
        {
            Self::save_cache(&file, &text);
        }
    }

    /// The text of `issues.toml` of a commit or ref, empty when it has none.
    ///
    /// # Errors
    /// `git` failed.
    pub fn config_at(&self, commit: &str) -> Result<String, String> {
        let found = self.object(&format!("{commit}:{}", issueway_core::config::FILE))?;
        Ok(found.map_or_else(String::new, |f| {
            String::from_utf8_lossy(&f.content).into_owned()
        }))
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
        if oids.len() <= FEW {
            return oids
                .iter()
                .map(|oid| {
                    let found = self
                        .object(oid)?
                        .ok_or_else(|| format!("git cat-file: {oid} is missing"))?;
                    Ok(String::from_utf8_lossy(&found.content).into_owned())
                })
                .collect();
        }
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
        self.kept(SUMMARIES, oids, tree, cache::summarize)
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
}
