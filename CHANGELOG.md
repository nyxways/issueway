# Changelog

All notable changes to this project are written here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

A change of the data format on the `issues` branch is marked **run `issueway migrate`**.

## [Unreleased]

## [0.3.1] - 2026-12-27

### Changed

- Commands are faster in a repository with many issues, those that change an issue and `log` most of all, and `check` also in one with many files.

### Commits

#### Performance

- core: follow links by place and not by name (54e6678)
- check: read the files of the code on several threads (80f5376)
- store: start git once for a command that lists issues (0f72d1b)
- search: keep the texts of the issues (4a1bfb8)
- store: start git at once and make a commit with one run (dd2d918)

## [0.3.0] - 2026-12-27

### Added

- `ISSUEWAY_USER` names who `start` records, so that sessions sharing a clone are told apart.

### Changed

- `start` works on the default branch too. `git config issueway.branchPerIssue true` refuses it as before.

### Commits

#### Features

- cli: let start work on the default branch and name sessions (e0d146e)

## [0.2.0] - 2026-12-24

### Added

- GitHub issues through the installed `gh`: `list --github`, `search --github`, `show GH-N`, `new --github`, `set`, `comment` and `move` on `GH-N`.
- `publish`, which makes a GitHub issue of an issue and updates it when run again.
- `GH-N` in `--waits-on` and `--refs`: `show` gives their state and `check` reports those that are closed.

### Changed

- Data format 2, in which `GH-N` names a GitHub issue and no project has the prefix `GH`: **run `issueway migrate`**.

### Commits

#### Features

- cli!: read, write and link GitHub issues through gh (f1c4dbc)

#### Other

- keep the issues of this repository with issueway (fa6f1a7)
- keep the README example out of the TODO check (308a179)

## [0.1.1] - 2026-12-24

### Added

- `update`, which replaces a copy from the install script with the newest release, and `update --check`.

### Commits

#### Features

- cli: add update for copies from the install script (a7a6056)

#### Fixes

- cli: run the install script of an update from a file (0f1f0ef)

#### Other

- run the copied program again while Linux holds it busy (471ef38)

## [0.1.0] - 2026-12-23

### Added

- Issues kept as files on their own `issues` branch of a git repository, with data format 1.
- Several projects in one repository, each with its prefix and its own numbering (`PREFIX-N`); moves between projects keep the old name working.
- Numbers that stay unique across clones: `new` publishes before it prints the name, and `sync` renumbers what was made offline.
- Commands to list, show, search and relate issues, with `--json` output.
- `skill install`, which adds an agent skill to the repository, or with `--user` to your home folder, for Claude Code, Codex, Gemini CLI, Cursor, GitHub Copilot, OpenCode, pi and omp.
- `check`, which also verifies `TODO(#PREFIX-N)` comments in the code.

### Commits

#### Features

- core: read, check and merge issues of projects with their own numbers (69c14b3)
- cli: add the issueway command (c137c32)
- cli: add skill install, list and uninstall for coding agents (ce1ee16)
- cli: add --user to the skill commands (1076c89)

#### Fixes

- cli: commit on the state a change was planned from (d9f868d)

#### Other

- add the design, the usage and the contribution rules (55d6594)
- check on Linux, Windows and macOS (084facc)
- release binaries and installers through GitHub Releases (bf9a1f7)
- describe use with coding agents (d3efcb4)
- create the home folders of the skill tests on every system (a1febba)
