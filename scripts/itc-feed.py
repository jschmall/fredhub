#!/usr/bin/env python3
"""Send the ITC beacons in an OpenITC monitor log to a fredhub hub (JSON over UDP).

  itc-feed.py LOG                      replay the log at its own pace to 127.0.0.1:5550
  itc-feed.py LOG --speed 10           ten times as fast
  itc-feed.py LOG --start 2026-12-10T18:00:00Z
  itc-feed.py LOG --follow             send new lines as they are written (live)
  itc-feed.py LOG --dry-run            print instead of sending

Each log line must start with the UTC time it was written, e.g.
  2026-12-10T18:00:01.300Z [18:00:00.412] ch102 HR  type=02 beacon  len=25  id=aa0001 lat=45.5 lon=-100.25 ch=113 rate=1 util=5 ...
Lines that are not beacons with a position are ignored. Python 3 standard library only.
"""
import argparse
import json
import os
import re
import socket
import sys
import time
from datetime import datetime, timedelta, timezone

BEACON = re.compile(
    r"^(?P<stamp>\d{4}-\d\d-\d\dT[\d:.]+Z) \[(?P<air>\d\d:\d\d:\d\d(?:\.\d+)?)\] ch(?P<rx>\d+) \S+\s+"
    r"type=02 beacon\s.*?\bid=(?P<base>[0-9a-f]+) lat=(?P<lat>-?[\d.]+) lon=(?P<lon>-?[\d.]+)"
    r"(?: ch=(?P<ch>\d+))?(?:.*?\butil=(?P<util>\d+))?")


def utc(s):
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def parse(line, station):
    """(time on air, message) for a beacon line, else None."""
    m = BEACON.match(line)
    if not m:
        return None
    try:
        stamp = utc(m["stamp"])
        h, mi, s = m["air"].split(":")
        midnight = stamp.replace(hour=0, minute=0, second=0, microsecond=0)
        air = midnight + timedelta(hours=int(h), minutes=int(mi), seconds=float(s))
        if air - stamp > timedelta(hours=12):  # heard before midnight, written after
            air -= timedelta(days=1)
        rx = int(m["rx"])
        itc = {"kind": "beacon", "base": m["base"], "lat": float(m["lat"]), "lon": float(m["lon"]), "rx_channel": rx}
    except ValueError:
        return None
    if m["ch"]:
        itc["local_channel"] = int(m["ch"])
    if m["util"]:
        itc["util"] = int(m["util"])
    msg = {"schema": 1, "type": "itc", "time": air.isoformat(timespec="milliseconds").replace("+00:00", "Z"),
           "freq_hz": 220_112_500 + (rx - 101) * 25_000, "itc": itc}
    if station:
        msg["station"] = station
    return air, msg


def replay(path, start, speed):
    prev = None
    with open(path, errors="replace") as f:
        for line in f:
            yield_at = parse(line, None)
            if not yield_at or (start and yield_at[0] < start):
                continue
            air = yield_at[0]
            if prev is not None and air > prev:
                time.sleep((air - prev).total_seconds() / speed)
            prev = air if prev is None else max(prev, air)  # lines can be slightly out of order
            yield line


def follow(path):
    """Lines added to `path` from now on; reopens it when it is replaced or truncated."""
    f, partial, first = None, "", True
    while True:
        if f is None:
            try:
                f = open(path, errors="replace")
            except FileNotFoundError:
                time.sleep(1)
                continue
            if first:
                f.seek(0, os.SEEK_END)
            first, partial = False, ""
        chunk = f.readline()
        if chunk:
            partial += chunk
            if partial.endswith("\n"):
                yield partial
                partial = ""
            continue
        try:
            st = os.stat(path)
            if st.st_ino != os.fstat(f.fileno()).st_ino or st.st_size < f.tell():
                f.close()
                f = None
        except FileNotFoundError:
            f.close()
            f = None
        time.sleep(0.25)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("log")
    ap.add_argument("--hub", default="127.0.0.1:5550", help="hub UDP address, host:port")
    ap.add_argument("--station", help="station name to put in the messages")
    ap.add_argument("--follow", action="store_true", help="send new lines as they are written")
    ap.add_argument("--speed", type=float, default=1.0, help="replay speed")
    ap.add_argument("--start", type=utc, help="replay from this UTC time, e.g. 2026-12-10T18:00:00Z")
    ap.add_argument("--dry-run", action="store_true", help="print the messages instead of sending them")
    a = ap.parse_args()
    if a.speed <= 0:
        ap.error("--speed must be above 0")
    if a.start and a.start.tzinfo is None:
        a.start = a.start.replace(tzinfo=timezone.utc)
    host, _, port = a.hub.rpartition(":")
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sent = 0
    try:
        for line in follow(a.log) if a.follow else replay(a.log, a.start, a.speed):
            p = parse(line, a.station)
            if not p:
                continue
            out = json.dumps(p[1], separators=(",", ":"))
            if a.dry_run:
                print(out, flush=True)
            else:
                try:
                    sock.sendto(out.encode(), (host, int(port)))
                except OSError as e:
                    print(f"itc-feed: {e}", file=sys.stderr)
                    continue
            sent += 1
    except (KeyboardInterrupt, BrokenPipeError):
        pass
    print(f"itc-feed: {sent} beacons", file=sys.stderr)


if __name__ == "__main__":
    main()
