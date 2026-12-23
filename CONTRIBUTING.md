# Contributing

## Checks

`sh tools/check.sh` runs the format check, clippy (warnings are errors) and the tests. It needs git and the toolchain named in `rust-toolchain.toml`.

## Commit messages

[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):

```text
<type>(<scope>): <description>
```

- Types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`.
- The scope is optional: `core`, `cli`.
- A breaking change has `!` after the type or scope and a `BREAKING CHANGE:` footer. A change of the data format is breaking.

## Changelog

A change a user notices adds a line to `CHANGELOG.md` under `[Unreleased]` in the same commit, in [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) style.
Internal changes are not listed.

## License

Contributions are dual licensed under MIT OR Apache-2.0, as the project is, without further terms.
