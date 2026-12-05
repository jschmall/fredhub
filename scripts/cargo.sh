#!/bin/sh
# Run cargo inside a Rust container, for machines without a local toolchain.
# Usage: scripts/cargo.sh test --workspace
# Builds a small local image (rust:1-bookworm + clippy + rustfmt) on first use.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
image=fredhub-rust:local
cache=${FREDHUB_CARGO_CACHE:-$HOME/.cache/fredhub-cargo}
if ! docker image inspect "$image" >/dev/null 2>&1; then
  printf 'FROM rust:1-bookworm\nRUN rustup component add clippy rustfmt\n' | docker build -q -t "$image" - >/dev/null
fi
mkdir -p "$cache"
tty=""; [ -t 0 ] && tty="-t"
exec docker run --rm -i $tty -u "$(id -u):$(id -g)" \
  -v "$root:/src" -v "$cache:/cargo" -e CARGO_HOME=/cargo -w /src \
  ${FREDHUB_DOCKER_ARGS:-} "$image" cargo "$@"
