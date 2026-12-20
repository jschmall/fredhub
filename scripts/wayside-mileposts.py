#!/usr/bin/env python3
"""Estimate the milepost of waysides without one from the times trains pass them.

    scripts/wayside-mileposts.py --hub http://HUB:8080 --known WIU_A=MP_A --known WIU_B=MP_B \\
        --unknown WIU_X --unknown WIU_Y [--days 8] [--steady 0.15] [--json]
    scripts/wayside-mileposts.py --test

Reads a hub's joined train records (`/api/trains`, GET only): the head passage time of each wayside
a train's track passed. For every train that passes the two known waysides A and B either side of
an unknown wayside X at a steady speed (the speed between A and B within `--steady` of the speed
on a leg just outside A or B, from the record's other waysides with a milepost), X's milepost is
interpolated linearly from its passage time:

    mp = mp_A + (t_X - t_A) / (t_B - t_A) * (mp_B - mp_A)

Reported per wayside: the median, the spread (max - min) and standard deviation of the estimates,
and the number of trains. An estimate is trusted with at least `--min-trains` trains and a spread
of at most `--max-spread` miles. Standard library only; the self-test uses made-up data.
"""
import argparse
import json
import statistics
import sys
import time
import urllib.request

DAY = 86_400_000


def get(hub, path):
    return json.load(urllib.request.urlopen(f"{hub.rstrip('/')}/api/{path}", timeout=120))


def fetch(hub, days):
    """The joined train records of the last `days` days."""
    now = int(time.time() * 1000)
    since = now - days * DAY
    recs, off = [], 0
    while True:
        r = get(hub, f"trains?since={since}&until={now}&limit=1000&offset={off}&class=train")
        recs += r["trains"]
        off += len(r["trains"])
        if len(r["trains"]) < 1000:
            break
    return recs


def heads(rec):
    """wiu -> (head_ms, milepost) of a record's waysides."""
    out = {}
    for w in rec.get("waysides") or []:
        if w.get("head_ms") is not None:
            out.setdefault(str(w["wiu"]), (w["head_ms"], w.get("milepost")))
    return out


def steady(rec, a, b, mp_a, mp_b, tol):
    """Speed A-B (mph) and whether a leg just outside A or B has a speed within `tol` of it."""
    hs = heads(rec)
    ta, tb = hs[a][0], hs[b][0]
    if tb == ta:
        return None, False
    v = abs(mp_b - mp_a) / (abs(tb - ta) / 3_600_000)
    lo, hi = min(mp_a, mp_b), max(mp_a, mp_b)
    outside = [(t, mp) for w, (t, mp) in hs.items() if mp is not None and w not in (a, b) and (mp < lo - 0.05 or mp > hi + 0.05)]
    ok = False
    for t, mp in outside:
        # the leg from the nearer known wayside to this one
        near_t, near_mp = (ta, mp_a) if abs(mp - mp_a) < abs(mp - mp_b) else (tb, mp_b)
        if t == near_t or abs(mp - near_mp) < 0.3:
            continue
        v2 = abs(mp - near_mp) / (abs(t - near_t) / 3_600_000)
        if abs(v2 - v) <= tol * v:
            ok = True
    return v, ok


def estimate(recs, known, unknown, tol=0.15, min_mph=10.0):
    """Per unknown wayside: estimates [(mp, direction, record id)] and the trains skipped, by reason."""
    (a, mp_a), (b, mp_b) = known
    result = {w: {"estimates": [], "skipped": {}} for w in unknown}
    for rec in recs:
        hs = heads(rec)
        if a not in hs or b not in hs:
            continue
        ta, tb = hs[a][0], hs[b][0]
        v, ok = steady(rec, a, b, mp_a, mp_b, tol)
        why = "same time" if v is None else "slow" if v < min_mph else None if ok else "not steady"
        for w in unknown:
            t = hs.get(w, (None,))[0]
            if why is None and (t is None or not min(ta, tb) < t < max(ta, tb)):
                why_w = "not passed between"
            else:
                why_w = why
            if why_w:
                result[w]["skipped"][why_w] = result[w]["skipped"].get(why_w, 0) + 1
                continue
            mp = mp_a + (t - ta) / (tb - ta) * (mp_b - mp_a)
            result[w]["estimates"].append((mp, "a_to_b" if tb > ta else "b_to_a", rec.get("id")))
    return result


def summarise(est, min_trains=5, max_spread=1.0):
    """Median, spread, standard deviation, trains and whether the estimate is trusted."""
    use = [m for m, _, _ in est["estimates"]]
    if not use:
        return {"trains": 0, "trusted": False, "skipped": est["skipped"]}
    spread = max(use) - min(use)
    return {"milepost": round(statistics.median(use), 2), "spread_mi": round(spread, 2),
            "sd_mi": round(statistics.pstdev(use), 2) if len(use) > 1 else 0.0, "trains": len(use),
            "trusted": len(use) >= min_trains and spread <= max_spread, "skipped": est["skipped"]}


def selftest():
    """Made-up line: C at MP 98.0, A at 100.0, X at 103.0, Y at 106.5, B at 110.0, D at 112.0."""
    mp = {"C": 98.0, "A": 100.0, "X": 103.0, "Y": 106.5, "B": 110.0, "D": 112.0}
    recs = []
    t = 1_800_000_000_000
    for k in range(8):
        mph = 40 + 3 * k
        ms_per_mi = 3_600_000 / mph
        rising = k % 2 == 0
        first = "C" if rising else "D"
        times = {w: t + k * 3 * 3_600_000 + abs(mp[w] - mp[first]) * ms_per_mi + (k % 3 - 1) * 2_000 * (w in "XY") for w in mp}
        if k == 7:  # stopped for 20 min between A and B: not steady
            for w in mp:
                if (mp[w] > 104) == rising:
                    times[w] += 20 * 60_000
        ways = [{"wiu": w, "head_ms": int(times[w]), "milepost": None if w in "XY" else mp[w]} for w in mp if not (k == 6 and w == "Y")]
        recs.append({"id": k, "waysides": ways})
    est = estimate(recs, (("A", 100.0), ("B", 110.0)), ["X", "Y"])
    sx, sy = summarise(est["X"]), summarise(est["Y"])
    assert sx["trains"] == 7 and sy["trains"] == 6, (sx, sy)
    assert abs(sx["milepost"] - 103.0) < 0.1 and abs(sy["milepost"] - 106.5) < 0.1, (sx, sy)
    assert sx["trusted"] and sy["trusted"], (sx, sy)
    assert sx["skipped"] == {"not steady": 1} and sy["skipped"] == {"not steady": 1, "not passed between": 1}, (sx, sy)
    assert not summarise(est["X"], min_trains=8)["trusted"]
    assert not summarise(est["X"], max_spread=0.01)["trusted"]
    print("selftest ok:", json.dumps({"X": sx, "Y": sy}))


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--hub")
    ap.add_argument("--known", action="append", default=[], help="WIU=MILEPOST, twice: the waysides either side")
    ap.add_argument("--unknown", action="append", default=[], help="WIU of a wayside without a milepost")
    ap.add_argument("--days", type=int, default=8)
    ap.add_argument("--steady", type=float, default=0.15, help="speed tolerance, share of the A-B speed")
    ap.add_argument("--min-trains", type=int, default=5)
    ap.add_argument("--max-spread", type=float, default=1.0)
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--test", action="store_true", help="run on made-up data")
    a = ap.parse_args()
    if a.test:
        return selftest()
    if not a.hub or len(a.known) != 2 or not a.unknown:
        ap.error("--hub, two --known and at least one --unknown")
    known = tuple((k.split("=")[0], float(k.split("=")[1])) for k in a.known)
    recs = fetch(a.hub, a.days)
    est = estimate(recs, known, a.unknown, a.steady)
    out = {w: summarise(est[w], a.min_trains, a.max_spread) for w in a.unknown}
    pairs = sum(1 for r in recs if known[0][0] in heads(r) and known[1][0] in heads(r))
    if a.json:
        print(json.dumps({"records": len(recs), "trains_at_both": pairs, "waysides": out, "estimates": est}, indent=1))
    else:
        print(f"{len(recs)} train records, {pairs} pass both known waysides")
        for w, s in out.items():
            print(w, json.dumps(s))


if __name__ == "__main__":
    sys.exit(main())
