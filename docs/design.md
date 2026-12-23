# Design

Issues of one repository, kept as files on their own branch, `issues`. The branch has no history in common with the code and no working copy is needed.

## Projects and numbers

- A repository has projects. Each has a path and a prefix. The root is a project too (prefix `default_prefix`, `REPO` if unset).
- **Numbers are per project**, from 1. An issue is named `PREFIX-N`, written `#PREFIX-N` in commits and docs. `waits-on`, `parent` and `TODO(#PREFIX-N)` cross projects.
- A prefix is made from the folder name (upper case, `-` and `_` kept, other signs as `-`), unless `issues.toml` names one. The first issue of a project writes its
  prefix into `issues.toml`, so it never changes by itself. Two projects with one prefix are a `check` problem and `new` refuses, naming the line to add; a project
  whose prefix is written keeps working.
- A bare number means the project of the current folder.
- `move PREFIX-N -p OTHER` gives the issue the next number of OTHER and keeps the old name as an alias (field `aliases`). An alias is found everywhere a name is, and
  its number is never used again.

## Layout of the branch

```
issues.toml
REPO/open/0001-slug.md
WEB/working/0007-slug.md
```

States: open, working, waiting, done, dropped. An issue file is a front matter between `---` lines (`title`, `priority`, `kind`, `area`, and optionally `parent`,
`tags`, `waits-on`, `refs`, `aliases`, `owner`, `branch`) and a Markdown body. Slugs keep letters of any language.

## issues.toml

```toml
format = 1
default_prefix = "REPO"

[projects]
discover = ["games/*/*", "modules/*"]   # each matching folder of the code is a project

[projects."gateway"]
path = "gateway"
prefix = "GW"

[projects."games/studio/pebble-knights"]
prefix = "PK"

[priorities]            # optional: what 1..4 mean, shown in help and stat
1 = "now"
2 = "next"
```

A key with no `path` is its own path. In a pattern `*` and `?` match within one folder name; hidden folders are not projects. Unknown keys are errors.

## Format version

`format` is the version of everything written on the branch: layout, fields, keys of `issues.toml` and numbering rules. Any change to one of them raises it and adds a
step `N -> N+1` to the migration chain (`issueway-core`, `format::STEPS`).

- `init` writes it. A missing or invalid `format` is an error.
- Every command checks it before anything else. Newer than the tool: reads and writes are refused. Older than the tool: writes are refused; `issueway migrate` runs the
  steps and commits the result as one commit.
- What is fetched is checked too: `new` and `sync` never write on top of a newer format.
- Every commit of the branch has the trailer `Issueway-Version`.

## Choosing a project

- `-p` takes prefixes or paths, comma separated or repeated; a path may be a glob (`games/studio/*`).
- Without `-p`: in a project folder, that project; at the root, `list`/`tree`/`ready`/`top`/`stat`/`search`/`tags` cover all and `new` uses the default prefix.
  `-a` covers all from anywhere.

## Numbers across clones

When `origin` has the branch, `new` (and a move to another project) fetches, takes the number, commits and pushes, and prints the name only after the push; a
rejected push takes a new number and tries again. Offline it succeeds and says the number is not published. `sync` fetches, makes the local commits again on top of
the remote branch, renumbers unpublished issues whose number was taken (and the links to them), and pushes. Where both sides changed one field of an issue, the local
value is kept and named; the other is in the history. Nothing is forced.

Other changes are pushed after the command when the branch is on `origin`; `git config issueway.push false` turns the automatic exchange off.

## People

`start` records `owner`: `git config issueway.user`, else `user.name`. It records the branch; the worktree path is not stored in the issue.

## Commands

`init`, `new`, `list`, `tree`, `search`, `show`, `ready`, `top`, `deps`, `blocks`, `log`, `start`, `move`, `set`, `edit`, `projects`, `tags`, `stat`,
`check`, `sync`, `migrate`, `export`, `import`, `update`. `--json` on `list`, `ready`, `show`, `search`, `projects`.

`skill` is below. Not in this version: web UI, comments, notifications.

## Update

`issueway update` replaces only a copy that the install scripts put there. The [dist](https://axodotdev.github.io/cargo-dist/) installers write an install receipt
(`issueway/issueway-receipt.json` in `XDG_CONFIG_HOME`, else `%LOCALAPPDATA%` or `~/.config`), also with `install-updater = false`. A copy is theirs when it is in the
`bin` folder of the folder the receipt names.

- The newest version is the highest `vX.Y.Z` tag that `git ls-remote --tags` lists; pre-releases are not counted.
- The install script of that release is run as the README says (`sh` with `curl`, or PowerShell with `irm`), into the folder of the receipt.
- The running program is renamed to `*.old` first, because Windows does not let the script write over it, and is renamed back when the script fails or leaves no
  program. On Windows the `.old` file can only be removed by the next `update`.

With no receipt, one that cannot be read, or one of another copy, nothing is changed: a copy in cargo's `bin` folder is told the `cargo install --git` command, any
other the releases page. `--check` asks for the newest release for every copy and changes nothing. Neither needs a repository.

An install script run with `ISSUEWAY_DISABLE_UPDATE` or `ISSUEWAY_UNMANAGED_INSTALL` writes no receipt.

## Agent skill

`skills/issueway/SKILL.md` ([Agent Skills](https://agentskills.io/specification): `name` and `description`) is built into the binary, so it matches the tool.
`issueway skill install|uninstall|list` works on the working tree at the top of the repository, needs no `issues` branch and commits nothing. With `--user` it works on
the home folder instead, also outside a repository.

| Agent | Reads | Found by | Documentation |
|---|---|---|---|
| `claude` | `.claude/skills` | `.claude` | <https://code.claude.com/docs/en/skills> |
| `codex` | `.agents/skills` | `.agents` | <https://developers.openai.com/codex/skills> |
| `gemini` | `.agents/skills` | `.gemini` | <https://geminicli.com/docs/cli/skills/> |
| `cursor` | `.agents/skills` | `.cursor` | <https://cursor.com/docs/context/skills> |
| `copilot` | `.claude/skills` or `.agents/skills` | `.github/skills` | <https://docs.github.com/en/copilot/concepts/agents/about-agent-skills> |
| `opencode` | `.claude/skills` or `.agents/skills` | `.opencode` | <https://opencode.ai/docs/skills/> |
| `pi` | `.agents/skills` | `.pi` | <https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/skills.md> |
| `omp` | `.claude/skills` or `.agents/skills` | `.omp` | <https://github.com/can1357/oh-my-pi/blob/main/docs/skills.md> |

Without `--agent`, the agents are those whose folder is there. The fewest folders that serve them all are written, so a folder that several agents read is written once.
`uninstall` without `--agent` covers both folders.

With `--user`:

| Agent | Reads | Found by (in the home folder) |
|---|---|---|
| `claude` | `~/.claude/skills` | `.claude` |
| `codex` | `~/.agents/skills` | `.codex`, `.agents` |
| `gemini` | `~/.agents/skills` | `.gemini` |
| `cursor` | `~/.agents/skills` | `.cursor` |
| `copilot` | `~/.agents/skills` | `.copilot` |
| `opencode` | `~/.claude/skills` or `~/.agents/skills` | `.config/opencode` |
| `pi` | `~/.agents/skills` | `.pi` |
| `omp` | `~/.agents/skills` | `.omp` |

When `CLAUDE_CONFIG_DIR` ([Claude Code](https://code.claude.com/docs/en/env-vars)) names another folder than `~/.claude`, it takes its place, and `opencode`,
which does not follow it, uses `~/.agents/skills`.

The last line of an installed file names the version that wrote it and a checksum of the rest; line ends do not count. A file that matches its checksum is unchanged:
an older one is updated and removed freely. A file that was changed, or one of a newer version, is replaced only with `--force`; a changed one is removed only with
`--force`. When one file is refused, none is written or removed.
