# Dependencies and advisories (`just deny`)

`just deny` runs `cargo deny check` against `deny.toml`: advisories, bans,
licenses and sources. It is part of `just ci`.

When `just deny` reports a new advisory:

1. Fix it first: update or replace the dependency (`cargo update -p <crate>`).
2. If it cannot be fixed, add it to `advisories.ignore` in `deny.toml` with the
   advisory ID, the reason, and a date to revisit. No ignore without all three.

A new duplicate crate version is a warning: avoid it, or add it to
`bans.skip` with a reason. A new license must be checked, then added to the
allow-list explicitly. Only crates.io is allowed as a source.

## Dependabot

Once a month, Dependabot ([`.github/dependabot.yml`](../.github/dependabot.yml))
opens one pull request for the Cargo dependencies, the rest of the lockfile
included, and one for the GitHub Actions. To handle one:

1. Merge it once CI is green and no date in `deny.toml` is in the past. For a
   past date, revisit the ignore: remove it, or give it a new date and a reason.
2. If CI fails, fix it on the pull request's branch. If one update needs more
   work than that, file an issue for it and add an `ignore` entry naming the
   issue to `.github/dependabot.yml`, in a separate pull request to `main`:
   Dependabot reads the file from `main` only. Once that is merged, comment
   `@dependabot recreate` on Dependabot's pull request. This discards the commits
   pushed to its branch.
3. In Dependabot's pull request, remove `advisories.ignore` and `bans.skip` entries
   in `deny.toml` that no longer match anything.

It leaves out two things, which are upgraded by hand:

- Bevy and its crates, as [the version policy](bevy.md#bevy-version-policy) pins
  them. That includes their security updates, so `just deny` is what reports an
  advisory on one.
- The `dtolnay/rust-toolchain` action. Its version is the Rust version, which
  changes together with `rust-toolchain.toml` and `rust-version` in `Cargo.toml`.
