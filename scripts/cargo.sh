#!/bin/sh
# Run cargo inside the official Rust image, for machines without a local toolchain.
# Usage: scripts/cargo.sh test --workspace
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cache=${FREDHUB_CARGO_CACHE:-$HOME/.cache/fredhub-cargo}
mkdir -p "$cache"
tty=""; [ -t 0 ] && tty="-t"
exec docker run --rm -i $tty -u "$(id -u):$(id -g)" \
  -v "$root:/src" -v "$cache:/cargo" -e CARGO_HOME=/cargo -w /src \
  ${FREDHUB_DOCKER_ARGS:-} rust:1-bookworm cargo "$@"
