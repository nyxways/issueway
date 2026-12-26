# issueway

An issue tracker that needs only git. Issues are Markdown files on their own branch, `issues`, of your repository, so they are cloned, pushed and reviewed like
everything else. It is made for repositories with several projects: each has its own prefix and numbers (`WEB-12`, `API-3`).

- No server, no account. Issues add nothing to your working tree.
- GitHub issues beside them, when you want: read, written and linked through `gh`.
- Numbers stay unique across clones, also after offline work.
- Plain text you can read and edit.

## Install

Linux and macOS:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/NyxWays/issueway/releases/latest/download/issueway-installer.sh | sh
```

Windows (PowerShell):

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/NyxWays/issueway/releases/latest/download/issueway-installer.ps1 | iex"
```

Or take an archive for your system from the [releases](https://github.com/NyxWays/issueway/releases) and put `issueway` on your `PATH`; each archive has a checksum file.

With Rust:

```sh
cargo install --git https://github.com/NyxWays/issueway --locked
```

git 2.31 or later is needed.

## Update

```sh
issueway update            # or --check to only ask
```

A copy from the install script is replaced by the newest release. Any other copy is left as it is, and the command says how to update it. Version 0.1.0 has no
`update`; run the install script again once.

## Quick start

```sh
issueway init
issueway new --priority 2 --kind bug --area parser Crash on an empty file    # prints REPO-1
issueway list
issueway show 1
git switch -c fix/empty-file
issueway start 1
issueway move 1 done
issueway sync                                                                # with a remote
```

## GitHub issues

With [`gh`](https://cli.github.com) installed and logged in, for the repository of `origin`:

```sh
issueway list --github                      # or: search <words> --github
issueway show GH-12
issueway new <title> --github --body-file body.md
issueway set GH-12 --title <title>          # or --body-file
issueway comment GH-12 <text>
issueway move GH-12 done                    # or dropped, open
issueway publish 3                          # REPO-3 as a GitHub issue; again to update it
```

`GH-12` also goes in `--waits-on` and `--refs`, and `TODO(#GH-N)` comments are checked. In a commit message write `#12`: it is the form GitHub links.

## Use with coding agents

Several agents and people can work on one repository:

- `ready` gives work that is not blocked and not already started.
- `start N` marks an issue as taken, with its branch and who took it. Sessions that share a clone give each its own name in `ISSUEWAY_USER`.
- `new` gives numbers that do not collide across clones.
- What an agent finds or puts off stays in the repository after its session ends.
- `--json` and paged lists keep the output small.

### Skill

```sh
issueway skill install                   # for the agents whose folders are in the repository
issueway skill install --agent claude,codex
issueway skill list
issueway skill uninstall
```

It writes the skill of your issueway version into the repository; commit it to share it. With `--user`, `install`, `uninstall` and `list` use your home folder
instead, for all your repositories. Run `install` again after an update. A file you changed is kept
unless you give `--force`.

| `--agent` | In the repository | With `--user` |
|---|---|---|
| `claude` | `.claude/skills` | `~/.claude/skills` (`CLAUDE_CONFIG_DIR` if set) |
| `codex`, `gemini`, `cursor`, `pi` | `.agents/skills` | `~/.agents/skills` |
| `copilot`, `omp` | either of the two | `~/.agents/skills` |
| `opencode` | either of the two | either of the two |

### Instructions file

Or add this to `AGENTS.md` or `CLAUDE.md`:

```md
## Issues

Tasks, bugs and put-off work are issues, kept with `issueway`.

- Before choosing work: `issueway ready`. Before adding an issue: `issueway search <words>`.
- Before working: `issueway start <N>`.
- Something found on the way: `issueway new` at once, not a note for later.
- A commit for an issue has the line `Refs: #PREFIX-N`; after the last one, `issueway move <N> done`.
```

## Projects

The root of the repository is a project (prefix `REPO`). Add others in `issues.toml`. To edit it, check the branch out, commit, and remove the checkout:

```sh
git worktree add ../issues-view issues
# edit ../issues-view/issues.toml
git -C ../issues-view commit -am "chore: add projects"
git worktree remove ../issues-view
```

A command run in a project's folder means that project. At the root, lists cover all projects and `new` uses the root project. `-p` takes prefixes or folders
(`-p WEB,API`, `-p 'apps/*'`); `-a` means all. An issue is `PREFIX-N`; a bare `N` is in the project of the current folder. In commits, documents and code write
`#PREFIX-N` or `TODO(#PREFIX-N)`; `issueway check` verifies the `TODO`s.

## issues.toml

```toml
format = 2                  # required; written by init
default_prefix = "REPO"     # prefix of the root project

[projects]
discover = ["apps/*/*", "libs/*"]   # each matching folder is a project

[projects."gateway"]
path = "gateway"            # optional; the key is the path when it is left out
prefix = "GW"

[projects."apps/web/shop"]
prefix = "SHOP"

[priorities]                # optional: what 1..4 mean
1 = "now"
2 = "next"
```

A project's prefix is made from its folder name unless given; the first issue of a project writes it here, so it does not change later. Unknown keys are errors.

## Commands

| Command | Does |
|---|---|
| `init` | Makes the `issues` branch. |
| `new <title> --priority 1..4 --kind K --area A` | Adds an issue. Also `-p`, `--parent`, `--waits-on`, `--tags`, `--refs`, `--why`, `--done`. |
| `list`, `tree` | Issues that are not closed; filter with `--status`, `--priority`, `--area`, `--kind`, `--tag`, `--under`. |
| `search <text>` | Searches titles and bodies. |
| `show N`, `log N` | One issue; its history. |
| `ready`, `top`, `deps N`, `blocks N` | What can be worked on, and what waits on what. |
| `start N` | Records your branch and name (`ISSUEWAY_USER`, else `git config issueway.user`, else `user.name`). |
| `move N open\|waiting\|done\|dropped` | Changes the state. |
| `move N -p PROJECT` | Moves to another project; the old name keeps working. |
| `set N`, `edit N` | Changes fields or text. |
| `projects`, `tags`, `stat` | Overviews. |
| `check` | Finds problems in the issues and in `TODO(#...)` comments. |
| `sync` | Exchanges changes with `origin`. |
| `migrate` | Converts a branch of an older format. |
| `publish N` | Makes or updates the GitHub issue of N. |
| `comment GH-N` | Comments on a GitHub issue. |
| `update [--check]` | Updates a copy from the install script. |
| `export DIR`, `import DIR` | Writes the files out and reads them back. |
| `skill install`, `uninstall`, `list` | The agent skill in this repository, or with `--user` for you. |

Kinds: `bug`, `design`, `feature`, `perf`, `research`, `debt`, `docs`, `tracking`. `--json` works on `list`, `ready`, `show`, `search` and `projects`.
Long lists show 40 lines: `--limit`, `--offset`, `--all`.

## A branch for each issue

`start` works on any branch, the default one too. To require a branch other than the default one:

```sh
git config issueway.branchPerIssue true
```

## Remotes

When `origin` has the `issues` branch, `new` publishes the issue before it prints the name, and other changes are pushed after the command. The first
`issueway sync` publishes the branch. Offline work is kept and `sync` sends it, renumbering an issue whose number was taken. Nothing is force pushed.
`git config issueway.push false` turns the automatic exchange off.

## Versions

`format` in `issues.toml` is the version of the data. A tool refuses a newer format (update issueway) and does not write an older one (run `issueway migrate`).
`issueway --version` shows the format it writes.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
