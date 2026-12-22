#!/bin/sh
# Start command of the fredhub image (tini runs it). With arguments (docker run IMAGE sh) it runs that command instead.
set -e
[ $# -eq 0 ] || exec "$@"
mkdir -p "$(dirname "${FREDHUB_DB:-/data/fredhub.sqlite}")"
exec /usr/local/bin/fredhub
