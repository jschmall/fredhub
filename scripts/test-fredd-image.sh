#!/usr/bin/env bash
# Test a fredd image without a dongle: start, stop, restart, health check, tools and a decode.
#   scripts/test-fredd-image.sh fredd:latest
# Takes about two minutes. It removes its own containers. The decode needs the public recording (fixtures/fetch.sh), else SKIP.
set -uo pipefail
image=${1:?usage: scripts/test-fredd-image.sh IMAGE}
here=$(cd "$(dirname "$0")/.." && pwd)
wav=$here/fixtures/thirdparty/demo3eot.wav
expected=$here/fixtures/demo3eot.expected.json
c=fredd-image-test-$$
failed=0

fake=$(mktemp)
cleanup() { docker rm -f "$c" >/dev/null 2>&1; }
trap 'cleanup; rm -f "$fake"' EXIT
trap 'exit 130' INT TERM

ok() { echo "ok    $*"; }
fail() { echo "FAIL  $*"; failed=$((failed + 1)); }
# check TEXT COMMAND...: ok if the command succeeds
check() { local text=$1; shift; if "$@" >/dev/null 2>&1; then ok "$text"; else fail "$text"; fi; }
start() { cleanup; docker run -d --name "$c" --network none "$@" >/dev/null || fail "docker run $*"; }
ms() { date +%s%3N; }
state() { docker inspect -f "{{.State.$1}}" "$c"; }
logs() { docker logs "$c" 2>&1; }
# until_ok SECONDS COMMAND...: try until the command succeeds
until_ok() {
  local end=$(($(ms) + $1 * 1000)); shift
  until "$@" >/dev/null 2>&1; do [ "$(ms)" -lt "$end" ] || return 1; sleep 0.2; done
}
same_container() { [ "$(docker inspect -f '{{.RestartCount}} {{.State.Running}}' "$c")" = "0 true" ]; }
healthy() { [ "$(docker inspect -f '{{.State.Health.Status}}' "$c")" = healthy ]; }
log_has() { logs | grep -q -- "$1"; }
# Lines that fredd writes once at each start
starts() { logs | grep -c "$1"; }
starts_at_least() { [ "$(starts "$1")" -ge "$2" ]; }
# Process number of fredd in the container (the image has no ps)
fredd_pid() {
  docker exec "$c" sh -c 'for p in /proc/[0-9]*; do
    case "$(tr "\0" " " < "$p/cmdline")" in *"/usr/local/bin/fredd ") echo "${p#/proc/}"; exit 0 ;; esac; done; exit 1' 2>/dev/null
}
# stop_check TEXT: a stop takes less than 3 s and ends with code 0
stop_check() {
  local t code; t=$(ms); docker stop "$c" >/dev/null; t=$(($(ms) - t)); code=$(state ExitCode)
  if [ "$t" -lt 3000 ] && [ "$code" = 0 ]; then ok "$1: stops in $t ms, exit code 0"; else fail "$1: $t ms, exit code $code"; fi
}

echo "== $image"

start -e FREDD_ENABLED=false "$image"
t=$(ms)
if until_ok 60 healthy; then ok "FREDD_ENABLED=false: healthy after $((($(ms) - t) / 1000)) s"; else fail "not healthy within 60 s"; fi
stop_check "FREDD_ENABLED=false"

# SIGKILL of fredd: the same container starts it again
start -e FREDD_ENABLED=false "$image"
until_ok 20 fredd_pid
old=$(fredd_pid)
t=$(ms)
docker exec "$c" sh -c "kill -9 $old"
new_fredd() { local p; p=$(fredd_pid) && [ "$p" != "$old" ]; }
if until_ok 12 new_fredd; then
  t=$(($(ms) - t))
  if [ "$t" -ge 3500 ] && [ "$t" -le 7500 ]; then ok "fredd killed: back after $t ms"; else fail "fredd killed: back after $t ms"; fi
else
  fail "fredd killed: not back within 12 s"
fi
check "the container did not restart" same_container
stop_check "after the kill"

# No dongle: fredd ends with an error, the container stays and tries again about every 5 s
start "$image"
sleep 18
n=$(starts '^Error: ')
if [ "$n" -ge 3 ] && [ "$n" -le 5 ]; then ok "no dongle: $n tries in 18 s"; else fail "no dongle: $n tries in 18 s"; fi
check "no dongle: the container stays up" same_container
until_ok 8 starts_at_least '^Error: ' $((n + 1)) # just after a try: the wait has begun
sleep 1
stop_check "stop during the wait"

# A program that fredd leaves behind (an rtl_sdr that hangs) must be gone at the next start. This stand-in for fredd
# leaves a `sleep 300` that ignores TERM, and prints how many there are when it starts.
cat > "$fake" <<'EOS'
#!/bin/sh
echo "left: $(grep -lz '^300$' /proc/[0-9]*/cmdline 2>/dev/null | wc -l) zombies: $(cat /proc/[0-9]*/stat 2>/dev/null | grep -c ') Z ')"
(trap '' TERM; exec sleep 300) &
sleep 0.5
exit 1
EOS
chmod 755 "$fake"
start -v "$fake:/usr/local/bin/fredd:ro" "$image"
sleep 13
n=$(starts '^left: ')
if [ "$n" -ge 2 ] && [ "$(starts '^left: 0 zombies: 0$')" = "$n" ]; then ok "leftover program: gone at each of $n starts"
else fail "leftover program: $(logs | grep '^left: ' | tr '\n' ';')"; fi

# A stop at any time after the start, also before fredd runs
bad=0
for d in 0 0.02 0.05 0.1 0.2 0.4; do
  start -e FREDD_ENABLED=false "$image"
  sleep "$d"
  t=$(ms); docker stop "$c" >/dev/null; t=$(($(ms) - t))
  if [ "$t" -ge 3000 ] || [ "$(state ExitCode)" != 0 ]; then
    bad=1; echo "      stop $d s after the start: $t ms, exit code $(state ExitCode)"
  fi
done
check "stop 0 to 0.4 s after the start" test "$bad" = 0

start -e FREDD_ENABLED=false -e FREDD_STATUS_FILE=/tmp/a/b/status.json "$image"
check "FREDD_STATUS_FILE in another folder" until_ok 20 docker exec "$c" test -s /tmp/a/b/status.json
check "the health check uses it" docker exec "$c" /usr/local/bin/healthcheck.sh
cleanup

# Tools in place of fredd. Without a dongle they say so.
tool() { docker run --rm --network none "$@" 2>&1; }
check "--entrypoint rtl_eeprom" grep -q 'No supported devices' <(tool --entrypoint rtl_eeprom "$image" -d 0)
check "--entrypoint rtl_test" grep -q 'No supported devices' <(tool --entrypoint rtl_test "$image" -t)
check "--entrypoint sh" grep -qx hello <(tool --entrypoint sh "$image" -c 'echo hello')
check "a command after the image name" grep -q 'No supported devices' <(tool "$image" rtl_test -t)
check "SoapySDR: Airspy and remote" grep -qE 'factories.*airspy.*remote' <(tool --entrypoint SoapySDRUtil "$image" --info)

check "license and source version of rtl-sdr" tool --entrypoint sh "$image" -c 'cd /usr/share/doc/rtl-sdr && test -s COPYING && grep commit SOURCE'
check "license texts of fredd and its Rust libraries" tool --entrypoint sh "$image" -c 'cd /usr/share/doc/fredd && test -s LICENSE && test -s LICENSES.md && test -s NOTICE.md && test -s rust-libraries.txt'
# shellcheck disable=SC2016 # the shell in the container fills in $p
check "license texts of the Debian packages" tool --entrypoint sh "$image" -c 'for p in $(dpkg-query -W -f "\${Package} "); do
  test -s "/usr/share/doc/$p/copyright" || { echo "$p"; exit 1; }; done'

if [ -f "$wav" ]; then
  # The recording ends, so fredd ends with code 0 and starts again after about 1 s
  start -v "$wav:/rec.wav:ro" -e FREDD_INPUT=wav:/rec.wav "$image"
  check "input that ends: third start within 9 s" until_ok 9 starts_at_least 'input wav' 3
  cleanup
  # One pass: the same messages (raw bits), in the same order
  raws() { grep -oE '"raw": ?"[0-9a-f]+"' "$@" | tr -d ' '; }
  got=$(docker run --rm --network none -v "$wav:/rec.wav:ro" --entrypoint /usr/local/bin/fredd "$image" -i wav:/rec.wav 2>/dev/null | raws)
  check "decode of the public recording: $(echo "$got" | grep -c raw) messages" test "$got" = "$(raws "$expected")"
else
  echo "SKIP  decode: no $wav (run fixtures/fetch.sh)"
fi

if [ "$failed" = 0 ]; then echo "OK: $image"; else echo "$failed FAILED: $image"; exit 1; fi
