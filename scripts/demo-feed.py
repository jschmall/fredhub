#!/usr/bin/env python3
"""Feed a local fredhub made-up decoder traffic, for screenshots and UI checks (no real data).

    scripts/demo-feed.py [--hub 127.0.0.1:5550] [--seconds 60] [--down hot,itc]

Sends over UDP, as fredd would: stats every 10 s for three made-up decoders (fredd-eot with the
EOT and a 457 DPU channel, fredd-hot with HOT and a 452 DPU channel, fredd-itc with 3 ITC
channels), EOT bursts of an invented unit, HOT status requests, DPU messages and ITC packets
(CNTL, QSTAT, ACK and one link type that is not parsed). `--down` leaves out the stats of those
decoders, so the hub sees them as not live. Station "my-station", units, addresses and radio IDs
are invented. Standard library only.
"""
import argparse
import json
import random
import socket
import time
from datetime import datetime, timezone

ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
ap.add_argument("--hub", default="127.0.0.1:5550", help="the hub's UDP host:port")
ap.add_argument("--seconds", type=float, default=60, help="how long to send")
ap.add_argument("--down", default="", help="decoders whose stats are left out: eot,hot,itc")
args = ap.parse_args()
host, port = args.hub.rsplit(":", 1)
sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
down = {d.strip() for d in args.down.split(",") if d.strip()}
rnd = random.Random(7)
STATION = "my-station"
started = time.time()


def send(msg):
    msg = {"schema": 1, "time": datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z"),
           "station": STATION, **msg}
    sock.sendto(json.dumps(msg).encode(), (host, int(port)))


def stats(name, channel, input_, freq, centre, rate, gain, ppm, cpu, frames, extra=None):
    send({"type": "stats", "name": name, "enabled": True, "channel": channel, "input": input_,
          "freq_hz": freq, "center_hz": centre, "uptime_s": int(time.time() - started) + 7_200,
          "interval_s": 10.0, "audio_s": 0, "realtime": round(rnd.uniform(0.998, 1.002), 3),
          "bits": 0, "syncs": frames, "frames": frames, "hot_frames": frames if channel == "hot" else 0,
          "bch_corrected": 0, "bch_failed": rnd.randint(0, 3), "overflows": 0, "reconnects": 0,
          "power_mean_dbfs": round(rnd.uniform(-63, -60), 1), "power_peak_dbfs": round(rnd.uniform(-48, -38), 1),
          "sample_rate": rate, "gain_db": gain, "ppm": ppm, "cpu_pct": round(cpu + rnd.uniform(-2, 2), 1),
          **(extra or {})})


ITC_CH = [220_137_500, 220_412_500, 220_962_500]
itc_packets = [0, 0, 0]


def all_stats(n):
    if "eot" not in down:
        stats("fredd-eot", "eot", "rtlsdr:serial=DEMO-A", 457_937_500, 457_650_000, 1_024_000, 40.2, 0, 18, 40 + n)
        stats("fredd-eot", "dpu-457925000", "rtlsdr:serial=DEMO-A", 457_925_000, 457_650_000, 1_024_000, 40.2, 0, 18, 12 + n)
    if "hot" not in down:
        stats("fredd-hot", "hot", "rtlsdr:serial=DEMO-B", 452_937_500, 453_200_000, 1_024_000, None, 0, 15, 3 + n // 6)
        stats("fredd-hot", "dpu-452925000", "rtlsdr:serial=DEMO-B", 452_925_000, 453_200_000, 1_024_000, None, 0, 15, 2)
    if "itc" not in down:
        chans = [{"freq_hz": f, "packets": itc_packets[i] + 900 * (i + 1), "crc_fail": 3 + i, "floor_dbfs": -80.5 + i,
                  "gate_opens": 40 + i, "duty": round(0.35 + 0.05 * i, 3)} for i, f in enumerate(ITC_CH)]
        stats("fredd-itc", "itc", "rtlsdr:serial=DEMO-C", None, 221_056_250, 2_400_000, 40.2, 5, 24, 0, {
            "itc_packets": sum(c["packets"] for c in chans), "itc_crc_fail": sum(c["crc_fail"] for c in chans),
            "itc_offset_hz": 38.0, "itc_offset_beacons": 24, "itc_gate_duty": 0.4, "itc_channels": chans})


def eot_burst(unit, psi):
    for k in range(rnd.randint(4, 8)):
        # the train sends its message twice, then a repeater sends the copies
        send({"type": "eot", "repeater": k > 1, "level_dbfs": round(rnd.uniform(-24, -18), 1), "rf_dbfs": round(rnd.uniform(-52, -44), 1),
              "freq_offset_hz": round(rnd.uniform(-60, 60), 1), "freq_quality": round(rnd.uniform(0.8, 0.98), 2), "raw": "%016x" % rnd.getrandbits(64),
              "eot": {"unit_addr": unit, "pressure_psig": psi, "motion": True, "marker_light": True,
                      "battery_cond": "ok", "battery_charge_raw": 0, "arm_status": "armed"}})


def itc(kind, payload, channel):
    t = {"cntl": 0x05, "qstat": 0x01, "ack": 0x03, "other": 0x4B}[kind]
    send({"type": "itc_packet", "channel_hz": channel, "mode": "FR", "link_type": t, "len": len(payload) // 2,
          "payload": payload, "tail": "", "rs": [0, rnd.randint(0, 2)], "sync_errors": rnd.randint(0, 2), "header_errors": 0,
          "level_dbfs": round(rnd.uniform(-50, -38), 1), "freq_offset_hz": round(rnd.uniform(30, 45), 1)})
    itc_packets[ITC_CH.index(channel)] += 1


n = 0
next_stats = 0.0
while time.time() - started < args.seconds:
    now = time.time()
    if now >= next_stats:
        all_stats(n)
        next_stats = now + 10
    if n % 20 == 0 and "eot" not in down:
        eot_burst(12345, 88 - n // 20 % 8)
    if n % 45 == 5 and "hot" not in down:
        send({"type": "hot", "level_dbfs": -30.5, "raw": "%016x" % rnd.getrandbits(64),
              "hot": {"unit_addr": 12345, "command": "status_request", "command_code": 0, "header": 3, "parity_ok": True}})
    if n % 15 == 3 and "eot" not in down:
        for role, kind, addr in (("lead", "command", "0A01"), ("remote", "status", "0B02")):
            body = {"throttle": "N4", "throttle_raw": 4}
            body.update({"lead_mode": "motoring", "auto_brake_psi": 0} if kind == "command" else
                        {"mode": "motoring", "brake_pipe_psi": 89.5, "equalizing_psi": 90.0, "brake_cylinder_psi": 0.0, "main_reservoir_psi": 140})
            send({"type": "dpu", "freq_hz": 457_925_000, "level_dbfs": -25.0,
                  "dpu": {"role": role, "kind": kind, "addr": addr, "train_key": "demo1", "seq": n, kind: body}})
    if "itc" not in down:
        for _ in range(3):
            ch = rnd.choice(ITC_CH)
            r = rnd.random()
            if r < 0.5:
                # byte 3 varies (as on the air); kept off the radio ID prefixes so it reads as no ID
                b3 = rnd.choice([x for x in range(256) if x not in (0x48, 0x49, 0x4C, 0x83)])
                itc("cntl", "48ff10" + "%02x" % b3 + "002a" + "49ff07" + "00" * 8, ch)
            elif r < 0.8:
                itc("qstat", "48ff12" + "49ff70" + "49ff11", ch)
            elif r < 0.95:
                itc("ack", "4c2100" + "000000" + "%02x" % rnd.choice(range(0x10, 0x40)) + "0011", ch)
            else:
                itc("other", "%036x" % rnd.getrandbits(144), ch)
    n += 1
    time.sleep(0.5)
print(f"sent {n} rounds to {args.hub}")
