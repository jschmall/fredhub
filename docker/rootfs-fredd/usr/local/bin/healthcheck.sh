#!/bin/bash
# Healthy while fredd keeps refreshing its status file (it does so every FREDD_STATS_INTERVAL seconds).
f=${FREDD_STATUS_FILE:-/run/fredd/status.json}
max=$(( ${FREDD_STATS_INTERVAL:-60} * 3 ))
[[ -f "$f" ]] || { echo "no status file yet"; exit 1; }
age=$(( $(date +%s) - $(stat -c %Y "$f") ))
(( age <= max )) || { echo "status file is ${age}s old"; exit 1; }
cat "$f"
