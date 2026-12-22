# fredhub

Rust workspace: `crates/core` (DSP + EOT/HOT protocols, no I/O), `crates/fredd` (decoder binary),
`crates/hub` (web hub binary `fredhub`). Documents: `docs/README.md` (index);
architecture and frame formats are in `docs/technical/`, old plans in `docs/archive/`.

- No local Rust toolchain is assumed: `scripts/cargo.sh <args>` runs cargo in the `rust:1-bookworm` image
  (cache in `~/.cache/fredhub-cargo`). Example: `scripts/cargo.sh test --release --workspace`.
- `fixtures/fetch.sh` downloads third-party samples into `fixtures/thirdparty/` (gitignored, never commit:
  GPL source, this repo is MIT). Tests that need them print SKIP when absent.
- License MIT. Do not copy code from PyEOT (GPL) or EOTDecode (its decoder files are PyEOT-derived);
  protocol facts are documented in `docs/technical/protocols.md`.
- Keep host names and site details out of tracked files (they go in `CLAUDE.local.md`).
- Settings are documented in `docs/configuration.md`: change it with every new or changed variable. Keep the README short.

## Versions and releases

- SemVer (0.x), one version for the whole workspace (`version` in the root `Cargo.toml`).
- Every user-visible change adds a line under `## Unreleased` in `CHANGELOG.md`, in the same commit.
- Release: rename `Unreleased` to `## X.Y.Z - date`, bump `Cargo.toml` (and `Cargo.lock`), commit
  "Release X.Y.Z", annotated tag `vX.Y.Z`, push branch and tag to `origin` (Forgejo).
- The JSON `schema` number changes only when the message format breaks.

## Publishing

- Public on GitHub only through the Forgejo push mirror; never push to GitHub directly.
- Nothing identifying in tracked files or commit metadata: no host names, internal IPs, device serials,
  station names, emails, tokens. Use `192.0.2.x` / `my-station` in examples; screenshots come from demo data.
- Commit identity for this repo is set in `.git/config` (GitHub noreply address).
