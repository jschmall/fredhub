#!/bin/sh
# Test a fredhub image without a radio: start it, send made-up messages, stop it, start it again.
#   scripts/test-fredhub-image.sh IMAGE          needs docker, curl and python3
# It makes one container and one volume and removes them at the end.
set -eu
image=$1
here=$(cd "$(dirname "$0")/.." && pwd)
name=fredhub-test-$$
fail() { echo "FAILED: $*" >&2; docker logs --tail 20 "$name" >&2 || true; exit 1; }
trap 'docker rm -f "$name" >/dev/null 2>&1; docker volume rm -f "$name" >/dev/null 2>&1' EXIT

start() {
  docker run -d --name "$name" -v "$name:/data" -e FREDHUB_MAP=off -p 127.0.0.1::8080 -p 127.0.0.1::5550/udp "$image" >/dev/null
  http=$(docker port "$name" 8080/tcp | head -n 1)
  udp=$(docker port "$name" 5550/udp | head -n 1)
  n=0
  until curl -fsS "http://$http/healthz" >/dev/null 2>&1; do
    n=$((n + 1)); [ "$n" -lt 60 ] || fail "no answer after 60 s"
    sleep 1
  done
}
messages() { curl -fsS "http://$http/api/stats" | python3 -c 'import json, sys; print(json.load(sys.stdin)["totals"]["frames"])'; }
stop() { # a clean stop: exit code 0, before docker kills the program after 10 s
  docker stop -t 10 "$name" >/dev/null
  code=$(docker inspect -f '{{.State.ExitCode}}' "$name")
  [ "$code" = 0 ] || fail "exit code $code after docker stop"
  docker rm "$name" >/dev/null
}

start
docker exec "$name" /usr/local/bin/fredhub --healthcheck || fail "the health check"
python3 "$here/scripts/demo-feed.py" --hub "$udp" --seconds 12
sleep 2
before=$(messages)
[ "$before" -gt 0 ] || fail "no messages in the database"
docker exec "$name" sh -c 'test "$(stat -c %u /data/fredhub.sqlite)" = 0' || fail "the database does not belong to root"
docker exec "$name" sh -c 'cd /usr/share/doc && test -s fredhub/LICENSE && test -s fredhub/NOTICE.md && test -s fredhub/LICENSES.md &&
  test -s fredhub/leaflet.txt && test "$(grep -c "^== " fredhub/fonts.txt)" = 7 && grep -q "^rusqlite " fredhub/rust-libraries.txt && test -s tini/copyright' || fail "a licence text is missing"
stop
start
after=$(messages)
[ "$after" -ge "$before" ] || fail "$before messages before the second start, $after after it"
stop
echo "OK: $image ($after messages)"
