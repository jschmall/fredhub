#!/usr/bin/env python3
"""Replay a decoded ITC capture (JSON lines with t, channel_hz, mode, type, len, payload, ok) into a
fredhub hub as fredd `itc_packet` messages over UDP, at its own pace, with the current time, so the
Live page sees a train appear, pass and leave. The hub parses the fields from the payload.

  itc-replay.py LOG                          send to 127.0.0.1:5550 from the first packet
  itc-replay.py LOG --from 2026-12-10T22:06:00Z --to 2026-12-10T22:35:00Z
  itc-replay.py LOG --speed 2                twice as fast (times are compressed too: speeds double)
  itc-replay.py LOG --stats eot,hot,itc      also send decoder stats every 10 s for these channels,
                                             so the hub counts them as live (full view needs all three)
  itc-replay.py LOG --hub 127.0.0.1:5551

Python 3 standard library only.
"""
import argparse
import json
import socket
import sys
import time
from datetime import datetime, timezone


def utc(s):
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def stamp(t):
    return datetime.fromtimestamp(t, timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("log")
    ap.add_argument("--hub", default="127.0.0.1:5550")
    ap.add_argument("--from", dest="start")
    ap.add_argument("--to", dest="end")
    ap.add_argument("--speed", type=float, default=1.0)
    ap.add_argument("--stats", default="", help="channels to report as live decoders, e.g. eot,hot,itc")
    a = ap.parse_args()
    host, port = a.hub.rsplit(":", 1)
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    lo = utc(a.start).timestamp() if a.start else None
    hi = utc(a.end).timestamp() if a.end else None
    rows = []
    with open(a.log) as f:
        for line in f:
            r = json.loads(line)
            if not r.get("ok") or r.get("type") is None or r["type"] > 255 or not r.get("payload"):
                continue
            t = utc(r["t"]).timestamp()
            if (lo is None or t >= lo) and (hi is None or t <= hi):
                rows.append((t, r))
    rows.sort(key=lambda x: x[0])
    if not rows:
        sys.exit("no packets in that window")
    chans = [c for c in a.stats.split(",") if c]
    t0, wall0 = rows[0][0], time.time()
    next_stats, sent = 0.0, 0
    print(f"{len(rows)} packets over {(rows[-1][0] - t0) / 60:.1f} min of log, speed {a.speed}", flush=True)
    for t, r in rows:
        due = wall0 + (t - t0) / a.speed
        while True:
            now = time.time()
            if chans and now >= next_stats:
                for c in chans:
                    st = {"schema": 1, "type": "stats", "station": "replay", "name": c, "channel": c,
                          "enabled": True, "uptime_s": int(now - wall0) + 1, "interval_s": 10.0, "frames": sent,
                          "realtime": 1.0, "overflows": 0}
                    sock.sendto(json.dumps(st).encode(), (host, int(port)))
                next_stats = now + 10
            if now >= due:
                break
            time.sleep(min(due - now, 0.5))
        msg = {"schema": 1, "type": "itc_packet", "time": stamp(time.time()), "channel_hz": r["channel_hz"],
               "mode": r.get("mode", "FR"), "link_type": r["type"], "len": r.get("len", len(r["payload"]) // 2),
               "payload": r["payload"], "tail": "", "rs": [0]}
        sock.sendto(json.dumps(msg).encode(), (host, int(port)))
        sent += 1
        if sent % 5000 == 0:
            print(f"{sent} sent, log time {stamp(t)}", flush=True)
    print(f"done: {sent} packets", flush=True)


if __name__ == "__main__":
    main()
