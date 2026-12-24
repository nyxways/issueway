//! The commands of `issueway`: each reads the issues from the branch, and the ones that change something make commits on it.

mod branch;
mod change;
mod check;
mod github;
mod skill;
mod transfer;
mod update;
mod view;

use crate::store::Store;
use branch::Ctx;
use issueway_core::report::Page;
use std::path::Path;

pub const USAGE: &str = "usage: issueway <command>
  init                     (makes the issues branch with an issues.toml)
  new <title> --priority 1|2|3|4 --kind bug|design|feature|perf|research|debt|docs|tracking --area <area>
      [-p <project>] [--parent N] [--waits-on N,M] [--tags a,b] [--refs a,b] [--why <text>] [--done <text>]
  new <title> --github [--body-file F]   (a GitHub issue of origin)
  list [--status S] [--priority N] [--area A] [--kind K] [--tag T]... [--under N] [--tree] [--json]   (no --status: not closed)
  list --github [--json]   (also the open GitHub issues; no filters)
  tree [the same filters]
  search <text> [--github] [--json]   (titles and bodies)
  show <N> [--json]
  ready [--json]           (open issues that can be worked on now, with what each makes possible)
  top                      (the issues that make the most others possible)
  deps <N>                 (what must be done before N, as a tree)
  blocks <N>               (what waits on N, directly or through others)
  log <N>                  (when, and on which branch and revision of the code, each change was made)
  start <N> [--branch B] [--worktree PATH] [--take]   (says you work on N)
  move <N> open|waiting|done|dropped [--waits-on N,M]
  move <N> -p <project>    (to another project; the old name keeps working)
  set <N> [--body-file F] [--title T] [--priority P] [--kind K] [--area A] [--parent N|none] [--tags a,b] [--refs a,b] [--waits-on N,M]
  edit <N>                 (in $VISUAL or $EDITOR)
  set GH-N [--title T] [--body-file F]
  comment GH-N <text> | --body-file F
  move GH-N open|done|dropped   (reopens or closes on GitHub)
  publish <N>              (makes or updates the GitHub issue of N)
  projects [--json]        (each project with its folder and open issues)
  tags                     (the tags in use)
  stat [--days 7]          (counts by state, priority and kind, and what happened lately)
  check                    (what is wrong in the issues and in the TODO(#PREFIX-N) comments of the code)
  sync                     (exchanges changes with origin)
  migrate                  (converts a branch of an older format)
  export <dir>             (writes the files of the branch)
  import <dir>             (adds the files of an export)
  skill install|uninstall [--user] [--agent claude,codex,gemini,cursor,copilot,opencode,pi,omp] [--force]
  skill list [--user]      (the agent skill in this repository, or with --user in your home folder)
  update [--check]         (replaces the program with the newest release)

An issue is PREFIX-N; a bare N is in the project of the current folder. GH-N is a GitHub issue, read and written with gh.
Projects: -p <prefix or folder, a, b or games/*> or -a for all. Without them, a project folder means that project, the root means all.
Long lists show 40 lines (top: 10): --limit N, --offset N, --all.";

/// What a command has to say.
#[derive(Debug, Default)]
pub struct Output {
    pub text: String,
    /// Lines for the standard error.
    pub notes: Vec<String>,
    /// A change was made that is not on `origin` yet and may be pushed now.
    pub push: bool,
}

impl From<String> for Output {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

/// The arguments of a command, taken one by one.
pub(crate) struct Args {
    words: Vec<String>,
    /// The projects named by `-p`.
    pub projects: Vec<String>,
    /// `-a`.
    pub all_projects: bool,
}

impl Args {
    fn new(args: Vec<String>) -> Result<Self, String> {
        let mut found = Self {
            words: args,
            projects: Vec::new(),
            all_projects: false,
        };
        for name in ["-p", "--project"] {
            while let Some(value) = found.option(name)? {
                found.projects.extend(
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                );
            }
        }
        found.all_projects = found.flag("-a");
        Ok(found)
    }

    /// The value of `--name`, taken out.
    pub(crate) fn option(&mut self, name: &str) -> Result<Option<String>, String> {
        let Some(at) = self.words.iter().position(|a| a == name) else {
            return Ok(None);
        };
        let value = self
            .words
            .get(at + 1)
            .cloned()
            .ok_or_else(|| format!("{name} needs a value"))?;
        self.words.drain(at..=at + 1);
        Ok(Some(value))
    }

    pub(crate) fn flag(&mut self, name: &str) -> bool {
        let found = self.words.iter().position(|a| a == name);
        if let Some(at) = found {
            self.words.remove(at);
        }
        found.is_some()
    }

    /// The page of the output that is asked for: `--limit N` lines (`default` when it is not given), from `--offset N`, or `--all` of them.
    pub(crate) fn page(&mut self, default: usize) -> Result<Page, String> {
        let all = self.flag("--all");
        let limit = self
            .option("--limit")?
            .map(|n| {
                n.parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("--limit is a number above 0")
            })
            .transpose()?;
        let offset = match self.option("--offset")? {
            Some(n) => n.parse::<usize>().map_err(|_| "--offset is a number")?,
            None => 0,
        };
        if all && limit.is_some() {
            return Err("--all and --limit do not go together".to_owned());
        }
        Ok(Page {
            limit: (!all).then(|| limit.unwrap_or(default)),
            offset,
        })
    }

    /// The words that are left.
    pub(crate) fn rest(&self) -> &[String] {
        &self.words
    }

    /// The one word that is left.
    pub(crate) fn one(&self, usage: &str) -> Result<&str, String> {
        match self.words.as_slice() {
            [word] => Ok(word),
            _ => Err(format!("usage: {usage}")),
        }
    }

    /// An argument left when the command has taken what it knows is a mistake, and is named.
    pub(crate) fn nothing_else(&self) -> Result<(), String> {
        match self.words.first() {
            Some(extra) => Err(format!("`{extra}` is not an argument of this command")),
            None => Ok(()),
        }
    }
}

/// Runs `skill`, which also works outside a repository (`root` is none there).
///
/// # Errors
/// What is wrong with the arguments or the files, as one message.
pub fn skill(root: Option<&Path>, args: Vec<String>) -> Result<Output, String> {
    skill::run(root, Args::new(args)?)
}

/// Runs `update`, which needs no repository.
///
/// # Errors
/// What is wrong with the arguments, the answer of the release or the installer, as one message.
pub fn update(args: &[String]) -> Result<Output, String> {
    update::run(args)
}

/// Runs one command; `root` is the top of the working tree and `folder` where in it the command is run.
///
/// # Errors
/// What is wrong with the command, the files or git, as one message.
pub fn run(
    store: &Store,
    root: &Path,
    folder: &str,
    mut args: Vec<String>,
) -> Result<Output, String> {
    if args.is_empty() {
        return Err(USAGE.to_owned());
    }
    let command = args.remove(0);
    let args = Args::new(args)?;
    let ctx = Ctx {
        store,
        root,
        folder,
    };
    if command == "init" {
        return transfer::init(&ctx, &args);
    }
    store.adopt()?;
    match command.as_str() {
        "help" | "--help" | "-h" => Ok(view::help(&ctx)),
        "new" => {
            let mut args = args;
            if args.flag("--github") {
                github::new(&ctx, args)
            } else {
                change::new(&ctx, args)
            }
        }
        "comment" => github::comment(&ctx, args),
        "publish" => github::publish(&ctx, &args),
        "list" => view::list(&ctx, args, false),
        "tree" => view::list(&ctx, args, true),
        "search" => view::search(&ctx, args),
        "projects" => view::projects(&ctx, args),
        "tags" => view::tags(&ctx, &args),
        "stat" => view::stat(&ctx, args),
        "show" => view::show(&ctx, args),
        "log" => view::log(&ctx, &args),
        "ready" => view::ready(&ctx, args),
        "top" => view::top(&ctx, args),
        "deps" => view::deps(&ctx, args),
        "blocks" => view::blocks(&ctx, args),
        "start" => change::start(&ctx, args),
        "move" => change::move_issue(&ctx, args),
        "set" => change::set(&ctx, args),
        "edit" => change::edit(&ctx, &args),
        "check" => check::check(&ctx, &args),
        "sync" => transfer::sync(&ctx, &args),
        "migrate" => transfer::migrate(&ctx, &args),
        "export" => transfer::export(&ctx, &args),
        "import" => transfer::import(&ctx, &args),
        _ => Err(USAGE.to_owned()),
    }
}
