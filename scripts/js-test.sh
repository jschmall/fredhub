#!/usr/bin/env bash
# Browser-code tests, no npm packages:
#   scripts/js-test.sh                 node --test for crates/hub/js-tests (format helpers, router redirects, hide rule)
#   scripts/js-test.sh --smoke URL     also open every route of a hub or ui-dev server in headless Chromium
#   scripts/js-test.sh --smoke URL --shots DIR   ... and write shell screenshots (desktop/phone, light/dark) to DIR
# Uses the host's node (20+) if there is one, else the node:20 image (like scripts/cargo.sh).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
node_run() {
  if command -v node >/dev/null 2>&1 && [ "$(node -p 'process.versions.node.split(".")[0]')" -ge 20 ]; then
    (cd "$here" && node "$@")
  else
    docker run --rm -v "$here:/src:ro" -w /src node:20-slim node "$@"
  fi
}
cd "$here"
# the files, not the folder: Node 22 takes a folder as one test file, and fails
node_run --test crates/hub/js-tests/*.test.mjs
if [ "${1:-}" = "--smoke" ]; then
  shift
  # Chromium is not in node:20-slim: the smoke test needs the host's node and a Chromium
  (cd "$here" && node scripts/js/smoke.mjs "$@")
fi
