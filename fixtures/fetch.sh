#!/bin/sh
# Download third-party sample recordings into fixtures/thirdparty/ (gitignored).
# They are not committed: demo3eot.wav comes from PyEOT (GPL-3.0), this repo is MIT.
set -eu
dir=$(cd "$(dirname "$0")" && pwd)/thirdparty
mkdir -p "$dir"
fetch() { # url sha256 name
  if [ -f "$dir/$3" ] && echo "$2  $dir/$3" | sha256sum -c --quiet - 2>/dev/null; then return; fi
  curl -fsSL "$1" -o "$dir/$3.part"
  echo "$2  $dir/$3.part" | sha256sum -c --quiet -
  mv "$dir/$3.part" "$dir/$3"
  echo "fetched $3"
}
# Eric Reuter, PyEOT (https://github.com/ereuter/PyEOT), pinned to commit b4d2eab.
fetch https://raw.githubusercontent.com/ereuter/PyEOT/b4d2eabead2766155e09160892022c41a2301f07/demo3eot.wav \
  491ea18abc20fb6e6d652860b33f9e11739f1d5bd521e096073cdaf0cfc6e912 demo3eot.wav
