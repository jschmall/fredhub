#!/bin/sh
# Start command of the fredd image (tini runs it). Keeps fredd running: when fredd ends by itself, starts it again.
# TERM or INT (docker stop, Ctrl-C) stops fredd, and the container ends with fredd's exit code.
# With arguments (docker run IMAGE rtl_test -t) it runs that command instead of fredd.
[ $# -eq 0 ] || exec "$@"

stop=0 # 1 after TERM or INT
pid=   # what runs now: fredd, or the sleep between two starts

# Send TERM until the process has ended. Once is not enough: a new background process loses a signal that arrives before
# the shell has made it into the program. INT is off in background processes, so it is always TERM.
end_child() {
  kill -TERM "$pid" 2>/dev/null
  (while sleep 0.3 && kill -TERM "$pid"; do :; done) >/dev/null 2>&1 &
}

# shellcheck disable=SC2317 # the trap calls it
on_signal() {
  stop=1 woke=1
  [ -z "$pid" ] || end_child
}
trap on_signal TERM INT

# Run a command until it ends; its exit code goes to $code, its process number to $last. A signal ends it early.
run() {
  "$@" &
  pid=$!
  last=$pid
  [ "$stop" = 0 ] || end_child # the signal came before $pid was known
  code=127
  while :; do
    woke=0
    wait "$pid"
    c=$?
    [ "$c" = 127 ] || code=$c # 127: the wait before already had the exit code
    [ "$woke" = 1 ] || break  # a signal ends `wait` early: wait again
  done
  pid=
}

while [ "$stop" = 0 ]; do
  mkdir -p "$(dirname "${FREDD_STATUS_FILE:-/run/fredd/status.json}")"
  # In its own process group (setsid), so that an rtl_sdr that outlives fredd can be found.
  run setsid /usr/local/bin/fredd
  group=$last
  [ "$stop" = 0 ] || break
  # A leftover rtl_sdr holds the dongle: ask it to close it, and kill it before the next start.
  kill -s TERM -- "-$group" 2>/dev/null
  if [ "$code" = 0 ]; then pause=1; else pause=5; fi # 0: the input ended (a file)
  echo "fredd ended with exit code $code, starting it again in $pause s" >&2
  fredd_code=$code
  run sleep "$pause"
  code=$fredd_code
  kill -s KILL -- "-$group" 2>/dev/null
  [ "$stop" = 0 ] || exit 0 # nothing was running
done
# 143: fredd got TERM before it was ready to handle it. That is a clean stop too.
[ "$code" != 143 ] || code=0
exit "${code:-0}"
