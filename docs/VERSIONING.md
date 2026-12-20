# Versioning

Nordath Control follows [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html) strictly.

## The one source of truth

The repo-root `VERSION` file holds the release number and nothing else: one line, `MAJOR.MINOR.PATCH`.
The build reads it (`rust/crates/control/build.rs`) and stamps it into the exe; builds never write it. Do not hardcode a version anywhere else.

## Format

- Three non-negative integers separated by dots, no leading zeros (`0.1.4`, never `0.01.4`).
- No `v` prefix, no whitespace, no fourth component, no pre-release or build suffix.

## When to bump

While MAJOR is `0`, MINOR plays the role of "breaking".

| Bump | When |
| --- | --- |
| MAJOR | Stable release, or an intentional full break (1.0.0 and after) |
| MINOR | A new feature |
| PATCH | Bug fix or internal change |

A bump increases exactly one component and resets the ones to its right to `0`. Versions only go up; a published version is never reused or edited.

## Releasing

Releases are cut by CI from a tag. Do not build or upload the exe by hand.

1. Edit `VERSION` (one valid bump of the latest release) and merge it to `main` with the title `chore: version X.Y.Z`.
2. Tag that commit `X.Y.Z` (bare version, no `v`) and push the tag.
3. `.github/workflows/release.yml` checks the tag is on `main`, equals `VERSION` and is a valid bump, runs every gate (format, lints, tests),
   builds `setup-X.Y.Z.exe` (the setup, which carries the program: the only file of a release) and publishes the release. The notes are the changelog only, generated from the `feat` / `fix` / `perf` /
   `refactor` commits since the previous release (`tools/New-ReleaseNotes.ps1`).

`.github/workflows/ci.yml` runs on every push and pull request: `tools/Test-VersionPolicy.ps1`, the Rust format, lint and test gates, and a build
of the exe.

Commit titles follow Conventional Commits (`feat:`, `fix:`, `perf:`, `refactor:`, `chore:`, `docs:`, `test:`, `ci:`), because the changelog is
derived from them.
