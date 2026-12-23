# Changelog

All notable changes to this project are written here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

A change of the data format on the `issues` branch is marked **run `issueway migrate`**.

## [Unreleased]

### Added

- Issues kept as files on their own `issues` branch of a git repository, with data format 1.
- Several projects in one repository, each with its prefix and its own numbering (`PREFIX-N`); moves between projects keep the old name working.
- Numbers that stay unique across clones: `new` publishes before it prints the name, and `sync` renumbers what was made offline.
- Commands to list, show, search and relate issues, with `--json` output.
- `skill install`, which adds an agent skill to the repository, or with `--user` to your home folder, for Claude Code, Codex, Gemini CLI, Cursor, GitHub Copilot, OpenCode, pi and omp.
- `check`, which also verifies `TODO(#PREFIX-N)` comments in the code.
