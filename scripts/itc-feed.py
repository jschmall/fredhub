#!/usr/bin/env python3
"""Send the ITC beacons in an OpenITC monitor log to a fredhub hub (JSON over UDP).

  itc-feed.py LOG                      replay the log at its own pace to 127.0.0.1:5550. The messages get the
                                       current time, else the hub would show no rings (--keep-time: don't)
  itc-feed.py LOG --speed 10           ten times as fast
  itc-feed.py LOG --start 2026-12-10T18:00:00Z
  itc-feed.py LOG --follow             send new lines as they are written (live)
  itc-feed.py LOG --dry-run            print instead of sending
  itc-feed.py LOG --follow --post http://192.0.2.10:8080/api/ingest
                                       send over HTTP, with the hub's token from $FREDHUB_INGEST_TOKEN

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
import urllib.request
from datetime import datetime, timedelta, timezone

BEACON = re.compile(
    r"^(?P<stamp>\d{4}-\d\d-\d\dT[\d:.]+Z) \[(?P<air>\d\d:\d\d:\d\d(?:\.\d+)?)\] ch(?P<rx>\d+) \S+\s+"
    r"type=02 beacon\s.*?\bid=(?P<base>[0-9a-f]+) lat=(?P<lat>-?[\d.]+) lon=(?P<lon>-?[\d.]+)"
    r"(?: ch=(?P<ch>\d+))?(?: rate=(?P<rate>\d+))?(?: util=(?P<util>\d+))?(?: list=(?P<list>\d+(?:,\d+)*))?")


def utc(s):
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def stamp_text(t):
    return t.isoformat(timespec="milliseconds").replace("+00:00", "Z")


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
        itc = {"kind": "beacon", "base_id": m["base"], "lat": float(m["lat"]), "lon": float(m["lon"]), "channel": rx}
    except ValueError:
        return None
    if m["ch"]:
        itc["local_channel"] = int(m["ch"])
    if m["util"]:
        itc["util_raw"] = int(m["util"])
    if m["rate"]:
        itc["rate_raw"] = int(m["rate"])
    if m["list"]:
        itc["channels"] = [int(c) for c in m["list"].split(",")]
    msg = {"schema": 1, "type": "itc", "time": stamp_text(air),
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
    ap.add_argument("--post", metavar="URL", help="send to this /api/ingest URL instead of UDP")
    ap.add_argument("--keep-time", action="store_true", help="replay with the times in the log")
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
    token = os.environ.get("FREDHUB_INGEST_TOKEN", "")
    sent = 0
    try:
        for line in follow(a.log) if a.follow else replay(a.log, a.start, a.speed):
            p = parse(line, a.station)
            if not p:
                continue
            if not a.follow and not a.keep_time:
                p[1]["time"] = stamp_text(datetime.now(timezone.utc))
            out = json.dumps(p[1], separators=(",", ":"))
            if a.dry_run:
                print(out, flush=True)
            else:
                try:  # a message that can't be sent is dropped: an old beacon is of no use later
                    if a.post:
                        req = urllib.request.Request(a.post, out.encode(), {"Authorization": f"Bearer {token}"})
                        urllib.request.urlopen(req, timeout=3).close()
                    else:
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
