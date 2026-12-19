#!/usr/bin/env bash
# Serve the hub's static files (crates/hub/static/) on 127.0.0.1 and proxy /api, REST and the
# live WebSocket, to a running hub: try a page against real data without building or deploying.
#   scripts/ui-dev.sh http://192.0.2.10:8083          # read-only: only GET reaches the hub
#   scripts/ui-dev.sh http://127.0.0.1:8080 8091 --allow-writes
# Edit a file under crates/hub/static/ and reload the page. Uses the host's node if there is one,
# else the node:20 image (as scripts/js-test.sh).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
if command -v node >/dev/null 2>&1; then
  exec node "$here/scripts/js/ui-dev.mjs" "$@"
fi
exec docker run --rm -it --network host -v "$here:/src:ro" -w /src node:20-slim node scripts/js/ui-dev.mjs "$@"
