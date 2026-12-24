# issueway

A git-only issue tracker for a repository with several projects. Design: [`docs/design.md`](docs/design.md).

- Code, docs, comments, output and commit messages are English.
- `crates/issueway-core` is pure (no files, processes, clocks, environment); `crates/issueway` does the effects.
- No `unsafe`, no new `unwrap`/`expect`/`panic`. No BSL, SSPL or AGPL dependencies.
- Text a user reads says only what they need for the next step.
- Comments state reasons.
- A change of what is written on the `issues` branch raises the format number and adds a migration step (`docs/design.md`).
- A change a user notices adds a line to `CHANGELOG.md` under `[Unreleased]` in the same commit.
- Commit messages follow Conventional Commits ([`CONTRIBUTING.md`](CONTRIBUTING.md)).
- Tasks, bugs and put-off work are issues, kept with this checkout's `issueway` (`cargo run -q -p issueway -- …`).
- Before a commit: `sh tools/check.sh`.
