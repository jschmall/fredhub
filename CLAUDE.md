# fredhub

Rust workspace: `crates/core` (DSP + EOT/HOT protocols, no I/O), `crates/mqtt` (small MQTT client, std only),
`crates/fredd` (decoder binary),
`crates/hub` (web hub binary `fredhub`). Documents: `docs/README.md` (index);
architecture and frame formats are in `docs/technical/`, old plans in `docs/archive/`.

- Build and test with plain `cargo`. Example: `cargo test --release --workspace`. On a computer without Rust, `scripts/cargo.sh <args>`
  runs cargo in the `rust:1-bookworm` image (cache in `~/.cache/fredhub-cargo`); it does not work with rootless Docker.
- Before you call a change ready, run `just check` (`justfile`): formatting, clippy, Rust tests, browser code, changelog.
- `fixtures/fetch.sh` downloads third-party samples into `fixtures/thirdparty/` (gitignored, never commit:
  GPL source, this repo is MIT). Tests that need them print SKIP when absent.
- License MIT. Do not copy code from PyEOT (GPL) or EOTDecode (its decoder files are PyEOT-derived);
  protocol facts are documented in `docs/technical/protocols.md`.
- Keep host names and site details out of tracked files (they go in `CLAUDE.local.md`).
- Settings are documented in `docs/configuration.md`: change it with every new or changed variable. Keep the README short.

## Versions and releases

- SemVer (0.x), one version for the whole workspace (`version` in the root `Cargo.toml`).
- Changelog (full rules: `docs/development.md`, "Changelog"): every change that a user, an operator or an API user can notice
  adds its entry under `## [Unreleased]` in `CHANGELOG.md`, **in the same commit**. No entry for refactors, tests or lint.
  - Groups: Added, Changed, Deprecated, Removed, Fixed, Security. No others ("Docs" is not a group).
  - Marks at the start of an entry: `**Breaking:**`, `**Database:**` (say if a rollback is possible), `**Setting:**`, `**Update:**`.
  - Work of another person (pull request, issue, recording): thank them in the entry with `@` and their GitHub name, and link the pull
    request or issue that they opened with the full GitHub address.
  - Plain words, short sentences. No private issue numbers (`#8`), no site details, no guesses.
- Only the owner merges to `main` and makes tags. Never push to `main`, never merge, never create a tag.
- Release, only when the owner asks (all steps: `docs/development.md`, "Releases"). On a branch: heading `## [X.Y.Z] - YYYY-MM-DD` with one
  summary sentence, compare link at the end of the file, version in `Cargo.toml`, `Cargo.lock` and the `image:` lines of
  `docker-compose.example.yml`, renew `DEBIAN` and `SNAPSHOT` in `docker/Dockerfile` together (`docs/development.md`, "Images"), run
  `scripts/test-fredd-image.sh` and `scripts/test-fredhub-image.sh` on the new images, run the tests and `scripts/check-changelog.py`,
  commit "Release X.Y.Z", push the branch to `origin` (Forgejo) and open a pull request there. After the merge, ask the owner for the
  annotated tag `vX.Y.Z` and give the commit. Never move or delete a pushed tag.
- The JSON `schema` number changes only when the message format breaks.

## Publishing

- Public on GitHub only through the Forgejo push mirror; never push to GitHub directly.
- Nothing identifying in tracked files or commit metadata: no host names, internal IPs, device serials,
  station names, emails, tokens. Use `192.0.2.x` / `my-station` in examples; screenshots come from demo data.
- Commit identity for this repo is set in `.git/config` (GitHub noreply address).
