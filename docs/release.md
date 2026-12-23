# Release

A pushed tag `vX.Y.Z` runs `.github/workflows/release.yml` (written by [dist](https://axodotdev.github.io/cargo-dist/)): it builds the binaries, makes the GitHub Release
with checksums and the installers.

1. In `CHANGELOG.md`, move the `[Unreleased]` entries to `## [X.Y.Z] - YYYY-MM-DD` (the day of the release), leave an empty `[Unreleased]` above it. This section is
   the text of the GitHub Release.
2. Add the commit list to the end of that section: run `git cliff --unreleased` ([git-cliff](https://git-cliff.org) 2.14) and paste its output there.
3. Set `version` in `Cargo.toml` (`workspace.package`); run `sh tools/check.sh`.
4. `dist plan` (dist 0.34.0) shows what will be built.
5. Commit (`chore(release): X.Y.Z`), push, then push the tag:

```sh
git tag vX.Y.Z
git push origin vX.Y.Z
```

After a change to `dist-workspace.toml` or an update of dist, run `dist init` and commit what it writes. `release.yml` is not edited by hand.

A tag with a pre-release part (`v1.0.0-rc.1`) makes a pre-release.
