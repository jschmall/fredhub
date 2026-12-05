# fredhub

Rust workspace: `crates/core` (DSP + EOT protocol, no I/O), `crates/fredd` (decoder binary),
`crates/hub` (web hub binary `fredhub`). Design and frame format: `docs/design.md`.

- No local Rust toolchain is assumed: `scripts/cargo.sh <args>` runs cargo in the `rust:1-bookworm` image
  (cache in `~/.cache/fredhub-cargo`). Example: `scripts/cargo.sh test --release --workspace`.
- `fixtures/fetch.sh` downloads third-party samples into `fixtures/thirdparty/` (gitignored, never commit:
  GPL source, this repo is MIT). Tests that need them print SKIP when absent.
- License MIT. Do not copy code from PyEOT (GPL) or EOTDecode (its decoder files are PyEOT-derived);
  protocol facts are documented in `docs/design.md`.
- Keep host names and site details out of tracked files (they go in `CLAUDE.local.md`).
