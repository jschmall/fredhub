#!/usr/bin/env python3
"""Place waysides (or anything with a railroad milepost) on the map.

Fits milepost -> position along one railroad subdivision from the FRA Highway-Rail Crossing
Inventory (public: railroad, subdivision, railroad milepost and lat/lon of each crossing) and
the rail line geometry from OpenStreetMap (Overpass JSON, the same source the hub uses):

1. Each crossing is snapped to the nearest rail line. Crossings far from the line, without a
   milepost, or out of order along the line are dropped.
2. A wayside at milepost m lies between the two kept crossings whose mileposts bracket m. Its
   position is the point at the same fraction of the path along the rail between them
   (shortest path over the OSM lines), so curves are followed.
3. Error estimate per wayside: distance (miles of milepost) to the nearest crossing; the
   leave-one-out residual of the two bracketing crossings (each predicted from its neighbours,
   in metres); the scale of the bracket (path length / milepost difference); the snap distance;
   and the milepost's own uncertainty (input column `milepost_error_mi`). `position_error_m`
   combines them: sqrt(fit^2 + milepost^2), fit = max(LOO residuals, |scale-1| x distance to the
   nearer crossing).

Input TSV (header row, `#` lines skipped): `wiu_address` or `wiu`, `milepost` (a leading `~` is
allowed), optional `name`, `status`, `milepost_error_mi`, `switches`, `signals`, `layout_status`,
`signal_directions` (goes to the output as it is; without the column, the output has none).
Output TSV: the hub's wayside import format (`fredhub --import-waysides FILE`), plus a report
of every crossing on stderr or in `--report`.

Example (made-up subdivision "Example", state code 99, one milepost equation):
  scripts/wayside-positions.py --railroad UP --state 99 --subdivision 'example' \
      --osm-name 'Example Subdivision' --equation 120.50=118.25 \
      --subdivision-name 'UP Example Sub' waysides.tsv -o waysides-import.tsv

FRA milepost points (`--mileposts CSV`, the FRA "Rail Mileposts" layer as CSV: columns RAILROAD,
MILEPOST, LAT, LONG, STFIPS, OBJECTID) add one point per whole milepost. That layer has no
subdivision column and milepost numbers repeat on other lines, so only the points of
`--railroad` (and `--state`, as STFIPS) that snap to the rail line and run in order along it are
kept, like the crossings. `--mileposts-for approx` uses them only for waysides whose milepost is
approximate (a leading `~`); the others keep the crossings-only fit. `--test` checks the reader
on made-up rows.

`--fetched DIR` reads a folder written by `scripts/fetch-rail-data.py fetch`: its `crossings.json`
(unless `--crossings`) and `mileposts.csv` (unless `--mileposts`). That milepost file carries the
subdivision of the nearest NTAD main line (`NTAD_SUBDIV`); `--mileposts-subdiv REGEX` keeps only the
points whose `NTAD_SUBDIV` matches, before the snap and order filters.

Downloads are cached beside the output (`--cache DIR`). Only the standard library is used.
"""

import argparse
import csv
import heapq
import json
import math
import os
import re
import sys
import urllib.parse
import urllib.request

FRA = "https://data.transportation.gov/resource/m2f8-22s6.json"
OVERPASS = "https://overpass-api.de/api/interpreter"
UA = "fredhub-wayside-positions/1 (+https://github.com/jschmall/fredhub)"
M_PER_MI = 1609.344


def fetch(url, data=None):
    req = urllib.request.Request(url, data=data, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=300) as r:
        return r.read()


def fra_crossings(a, cache):
    path = os.path.join(cache, f"fra-{a.railroad}-{a.state}-{re.sub(r'[^a-z0-9]+', '_', a.subdivision.lower())}.json")
    if a.crossings:
        path = a.crossings
    elif not os.path.exists(path):
        where = f"railroadcode='{a.railroad}'"
        if a.state:
            where += f" AND statecode='{a.state}'"
        where += f" AND upper(railroadsubdivision) like '%{a.subdivision.upper()}%'"
        q = urllib.parse.urlencode({
            "$select": "crossingid,railroadcode,railroadsubdivision,railroadmilepostprefix,"
                       "railroadmilepostnumber,latitude,longitude,crossingposition,crossingclosed",
            "$where": where,
            "$limit": "50000",
        })
        open(path, "wb").write(fetch(f"{FRA}?{q}"))
    rows = json.load(open(path))
    out = []
    for r in rows:
        try:
            mp = float(r["railroadmilepostnumber"])
            lat, lon = float(r["latitude"]), float(r["longitude"])
        except (KeyError, TypeError, ValueError):
            continue
        if lat == 0 or lon == 0 or mp == 0:
            continue
        out.append({"id": r.get("crossingid", "?"), "mp": mp, "lat": lat, "lon": lon,
                    "kind": r.get("crossingposition", ""), "closed": r.get("crossingclosed", "")})
    return out, path


def fra_mileposts(path, railroad, state, subdiv=""):
    """FRA milepost points (CSV) of one railroad (and state FIPS code, and NTAD subdivision regex
    when given): one dict per point, in the crossings' shape (kind "milepost"). Rows without a
    milepost or position are skipped."""
    out = []
    with open(path, newline="") as f:
        for r in csv.DictReader(f):
            if (r.get("RAILROAD") or "").strip().upper() != railroad.upper():
                continue
            if state and (r.get("STFIPS") or "").strip().lstrip("0") != state.lstrip("0"):
                continue
            if subdiv and not re.search(subdiv, r.get("NTAD_SUBDIV") or "", re.I):
                continue
            try:
                mp = float(r["MILEPOST"])
                lat, lon = float(r["LAT"]), float(r["LONG"])
            except (KeyError, TypeError, ValueError):
                continue
            if lat == 0 or lon == 0:
                continue
            oid = (r.get("OBJECTID") or "?").replace(",", "")
            out.append({"id": f"MP{oid}", "mp": mp, "lat": lat, "lon": lon, "kind": "milepost", "closed": ""})
    return out


def osm_lines(a, cache, bbox):
    path = a.osm or os.path.join(cache, "osm-rail-%.2f_%.2f_%.2f_%.2f.json" % bbox)
    if not os.path.exists(path):
        q = ('[out:json][timeout:180];way["railway"="rail"](%.4f,%.4f,%.4f,%.4f);out geom tags;' % bbox)
        open(path, "wb").write(fetch(OVERPASS, urllib.parse.urlencode({"data": q}).encode()))
    ways = []
    for w in json.load(open(path)).get("elements", []):
        t = w.get("tags", {})
        if a.osm_name:
            if not re.search(a.osm_name, t.get("name", ""), re.I):
                continue
        elif t.get("usage") not in ("main", "branch"):
            continue
        g = w.get("geometry") or []
        if len(g) >= 2:
            ways.append([(p["lat"], p["lon"]) for p in g])
    return ways, path


class Graph:
    """Rail lines as a graph in a local flat projection (metres)."""

    def __init__(self, ways, lat0):
        self.kx = 111_320.0 * math.cos(math.radians(lat0))
        self.ky = 110_540.0
        self.ids, self.pts, self.adj, self.segs = {}, [], {}, []
        for w in ways:
            prev = None
            for lat, lon in w:
                n = self.node(lat, lon)
                if prev is not None and prev != n:
                    d = self.dist(self.pts[prev], self.pts[n])
                    self.adj.setdefault(prev, []).append((n, d))
                    self.adj.setdefault(n, []).append((prev, d))
                    self.segs.append((prev, n))
                prev = n
        self.grid = {}
        for i, (u, v) in enumerate(self.segs):
            (x1, y1), (x2, y2) = self.pts[u], self.pts[v]
            for gx in range(int(min(x1, x2) // 500), int(max(x1, x2) // 500) + 1):
                for gy in range(int(min(y1, y2) // 500), int(max(y1, y2) // 500) + 1):
                    self.grid.setdefault((gx, gy), []).append(i)

    def xy(self, lat, lon):
        return (lon * self.kx, lat * self.ky)

    def latlon(self, x, y):
        return (y / self.ky, x / self.kx)

    def node(self, lat, lon):
        k = (round(lat, 7), round(lon, 7))
        if k not in self.ids:
            self.ids[k] = len(self.pts)
            self.pts.append(self.xy(lat, lon))
        return self.ids[k]

    @staticmethod
    def dist(p, q):
        return math.hypot(p[0] - q[0], p[1] - q[1])

    def snap(self, lat, lon, max_m):
        """Nearest point on a line: (distance, segment, t along it, x, y), or None."""
        x, y = self.xy(lat, lon)
        best = None
        r = int(max_m // 500) + 1
        seen = set()
        for gx in range(int(x // 500) - r, int(x // 500) + r + 1):
            for gy in range(int(y // 500) - r, int(y // 500) + r + 1):
                for i in self.grid.get((gx, gy), ()):
                    if i in seen:
                        continue
                    seen.add(i)
                    u, v = self.segs[i]
                    (x1, y1), (x2, y2) = self.pts[u], self.pts[v]
                    dx, dy = x2 - x1, y2 - y1
                    L2 = dx * dx + dy * dy
                    t = 0.0 if L2 == 0 else max(0.0, min(1.0, ((x - x1) * dx + (y - y1) * dy) / L2))
                    px, py = x1 + t * dx, y1 + t * dy
                    d = math.hypot(x - px, y - py)
                    if best is None or d < best[0]:
                        best = (d, i, t, px, py)
        return best if best and best[0] <= max_m else None

    def path(self, a, b):
        """Shortest path between two snapped points: list of (x, y), length in metres."""
        _, ia, ta, ax, ay = a
        _, ib, tb, bx, by = b
        ua, va = self.segs[ia]
        ub, vb = self.segs[ib]
        if ia == ib:
            return [(ax, ay), (bx, by)], self.dist((ax, ay), (bx, by))
        la = self.dist(self.pts[ua], self.pts[va])
        lb = self.dist(self.pts[ub], self.pts[vb])
        start = {ua: ta * la, va: (1 - ta) * la}
        goal = {ub: tb * lb, vb: (1 - tb) * lb}
        dist, prev, heap = {}, {}, []
        for n, d in start.items():
            dist[n] = d
            heapq.heappush(heap, (d, n))
        best, end = math.inf, None
        while heap:
            d, n = heapq.heappop(heap)
            if d > dist.get(n, math.inf) or d >= best:
                continue
            if n in goal and d + goal[n] < best:
                best, end = d + goal[n], n
            for m, w in self.adj.get(n, ()):
                nd = d + w
                if nd < dist.get(m, math.inf):
                    dist[m], prev[m] = nd, n
                    heapq.heappush(heap, (nd, m))
        if end is None:
            return None, math.inf
        nodes = [end]
        while nodes[-1] in prev:
            nodes.append(prev[nodes[-1]])
        nodes.reverse()
        return [(ax, ay)] + [self.pts[n] for n in nodes] + [(bx, by)], best

    @staticmethod
    def walk(pts, s):
        for p, q in zip(pts, pts[1:]):
            d = math.hypot(q[0] - p[0], q[1] - p[1])
            if s <= d or q is pts[-1]:
                f = 0 if d == 0 else min(1.0, s / d)
                return (p[0] + f * (q[0] - p[0]), p[1] + f * (q[1] - p[1]))
            s -= d
        return pts[-1]


def linear(mp, eqs):
    """Milepost -> distance in miles from the subdivision's own origin, across equations.
    Returns None for a milepost inside an equation's gap."""
    d = mp
    for hi, lo in eqs:
        if lo < mp < hi:
            return None
        if mp >= hi:
            d -= hi - lo
    return d


def fit_points(xs, g, eqs, max_snap_m, max_scale_dev):
    """Snap the points to the line; drop far ones, those in an equation gap, duplicate
    mileposts and those out of order. Returns the kept points by milepost, each with its
    leave-one-out residual (`loo`) and the scale to the next one."""
    # snap, drop far ones and those in an equation gap
    for c in xs:
        c["d"] = linear(c["mp"], eqs)
        c["snap"] = g.snap(c["lat"], c["lon"], max_snap_m)
        c["drop"] = "" if c["snap"] else "far from line"
        if c["d"] is None:
            c["drop"] = "milepost in equation gap"
    keep = sorted((c for c in xs if not c["drop"]), key=lambda c: c["d"])
    # same milepost twice: keep the first
    dedup = []
    for c in keep:
        if dedup and abs(c["d"] - dedup[-1]["d"]) < 0.005:
            c["drop"] = "duplicate milepost"
        else:
            dedup.append(c)
    keep = dedup

    def scale(p, q):
        _, L = g.path(p["snap"], q["snap"])
        dm = (q["d"] - p["d"]) * M_PER_MI
        return L / dm if dm > 0 else math.inf

    # drop crossings that disagree with both neighbours, worst first, until none do
    while True:
        worst, wi = 0.0, None
        for i in range(1, len(keep) - 1):
            s1, s2 = scale(keep[i - 1], keep[i]), scale(keep[i], keep[i + 1])
            dev = min(abs(s1 - 1), abs(s2 - 1))
            if dev > max_scale_dev and dev > worst:
                worst, wi = dev, i
        for i in (0, len(keep) - 1):
            if len(keep) > 2:
                j = 1 if i == 0 else len(keep) - 2
                dev = abs(scale(keep[min(i, j)], keep[max(i, j)]) - 1)
                if dev > max_scale_dev and dev > worst:
                    worst, wi = dev, i
        if wi is None:
            break
        keep[wi]["drop"] = "out of order along the line (scale %+.0f%%)" % (worst * 100)
        keep.pop(wi)

    # leave-one-out residual of each kept point
    def place(p, q, d):
        return place_on(g, p, q, d)

    for i, c in enumerate(keep):
        c["loo"] = None
        if 0 < i < len(keep) - 1:
            (x, y), _ = place(keep[i - 1], keep[i + 1], c["d"])
            c["loo"] = math.hypot(x - c["snap"][3], y - c["snap"][4])
    for i, c in enumerate(keep[:-1]):
        c["scale_next"] = scale(c, keep[i + 1])

    return keep


def place_on(g, p, q, d):
    pts, L = g.path(p["snap"], q["snap"])
    f = (d - p["d"]) / (q["d"] - p["d"])
    return g.walk(pts, f * L), L


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("waysides", help="input TSV (wiu_address/wiu, milepost, ...)")
    ap.add_argument("-o", "--output", required=True, help="import TSV to write")
    ap.add_argument("--railroad", required=True, help="FRA railroad code, e.g. UP, BNSF")
    ap.add_argument("--state", default="", help="FRA state code (two digits, e.g. 06), optional")
    ap.add_argument("--subdivision", required=True, help="text the FRA subdivision field contains (any case)")
    ap.add_argument("--subdivision-name", default="", help="subdivision name written to the output")
    ap.add_argument("--osm-name", default="", help="regex on the OSM way name (default: usage=main/branch)")
    ap.add_argument("--equation", action="append", default=[],
                    help="milepost equation HIGH=LOW: the point where the mileposts jump from LOW to HIGH")
    ap.add_argument("--crossings", help="FRA crossings JSON already downloaded")
    ap.add_argument("--mileposts", help="FRA milepost points CSV (Rail Mileposts layer), added to the fit")
    ap.add_argument("--mileposts-for", choices=("all", "approx"), default="all",
                    help="waysides the milepost points are used for: all, or only approximate (~) mileposts")
    ap.add_argument("--fetched", help="folder from fetch-rail-data.py: crossings.json and mileposts.csv")
    ap.add_argument("--mileposts-subdiv", default="",
                    help="keep milepost points whose NTAD_SUBDIV (fetch-rail-data.py) matches this regex")
    ap.add_argument("--test", action="store_true", help="check the milepost reader on made-up rows and exit")
    ap.add_argument("--osm", help="Overpass JSON already downloaded (railway=rail ways with geometry)")
    ap.add_argument("--cache", help="download cache folder (default: beside the output)")
    ap.add_argument("--max-snap-m", type=float, default=150.0, help="drop crossings farther from the line")
    ap.add_argument("--max-scale-dev", type=float, default=0.2,
                    help="drop a crossing whose path/milepost scale to both neighbours is off by more than this")
    ap.add_argument("--report", help="per-crossing report TSV (default: stderr summary only)")
    if "--test" in sys.argv[1:]:
        self_test()
        return
    a = ap.parse_args()
    if a.fetched:
        a.crossings = a.crossings or os.path.join(a.fetched, "crossings.json")
        if not a.mileposts and os.path.exists(os.path.join(a.fetched, "mileposts.csv")):
            a.mileposts = os.path.join(a.fetched, "mileposts.csv")
    eqs = []
    for e in a.equation:
        hi, lo = (float(x) for x in e.split("="))
        if hi < lo:
            sys.exit(f"equation {e}: overlapping mileposts are not supported")
        eqs.append((hi, lo))
    cache = a.cache or os.path.dirname(os.path.abspath(a.output))
    os.makedirs(cache, exist_ok=True)

    xs, xpath = fra_crossings(a, cache)
    if not xs:
        sys.exit("no crossings with milepost and position")
    lat0 = sum(c["lat"] for c in xs) / len(xs)
    bbox = (min(c["lat"] for c in xs) - 0.05, min(c["lon"] for c in xs) - 0.05,
            max(c["lat"] for c in xs) + 0.05, max(c["lon"] for c in xs) + 0.05)
    ways, opath = osm_lines(a, cache, bbox)
    g = Graph(ways, lat0)
    print(f"crossings: {len(xs)} from {xpath}; rail ways: {len(ways)} from {opath}", file=sys.stderr)
    keep_x = None
    if a.mileposts:
        mps = fra_mileposts(a.mileposts, a.railroad, a.state, a.mileposts_subdiv)
        print(f"milepost points: {len(mps)} of {a.railroad}"
              + (f" on NTAD subdivision /{a.mileposts_subdiv}/" if a.mileposts_subdiv else "")
              + f" from {a.mileposts}", file=sys.stderr)
        if a.mileposts_for == "approx":
            keep_x = fit_points([dict(c) for c in xs], g, eqs, a.max_snap_m, a.max_scale_dev)
        xs = xs + mps

    keep = fit_points(xs, g, eqs, a.max_snap_m, a.max_scale_dev)
    loos = sorted(c["loo"] for c in keep if c["loo"] is not None)
    nm = sum(c["kind"] == "milepost" for c in keep)
    if a.mileposts:
        print(f"kept {nm} milepost points", file=sys.stderr)
    print(f"kept {len(keep)} of {len(xs)} points (milepost {keep[0]['mp']}-{keep[-1]['mp']}); "
          f"leave-one-out residual median {loos[len(loos) // 2]:.0f} m, 90% {loos[int(len(loos) * 0.9)]:.0f} m",
          file=sys.stderr)
    if a.report:
        with open(a.report, "w") as f:
            f.write("crossing\tmilepost\tlat\tlon\tkind\tclosed\tsnap_m\tloo_m\tscale_next\tdropped\n")
            for c in sorted(xs, key=lambda c: c["mp"]):
                f.write("\t".join(str(v) for v in (
                    c["id"], c["mp"], c["lat"], c["lon"], c["kind"], c["closed"],
                    "%.0f" % c["snap"][0] if c["snap"] else "",
                    "%.0f" % c["loo"] if c.get("loo") is not None else "",
                    "%.4f" % c["scale_next"] if c.get("scale_next") else "",
                    c["drop"])) + "\n")

    # waysides
    rows = []
    with open(a.waysides) as f:
        lines = [l.rstrip("\n") for l in f if l.strip() and not l.startswith("#")]
    head = lines[0].split("\t")
    for l in lines[1:]:
        rows.append(dict(zip(head, l.split("\t"))))
    out = []
    for r in rows:
        wiu = r.get("wiu") or r.get("wiu_address")
        mps = (r.get("milepost") or "").strip()
        o = {"wiu": wiu, "name": r.get("name", ""), "subdivision": a.subdivision_name, "milepost": "",
             "lat": "", "lon": "", "position_source": "", "position_confidence": "", "position_error_m": "",
             "switches": r.get("switches", ""), "signals": r.get("signals", ""),
             "layout_status": r.get("layout_status", ""), "signal_directions": r.get("signal_directions", ""), "notes": ""}
        try:
            mp = float(mps.lstrip("~"))
        except ValueError:
            o["notes"] = "no milepost"
            out.append(o)
            continue
        o["milepost"] = "%g" % mp
        mp_err = float(r.get("milepost_error_mi") or 0) * M_PER_MI
        d = linear(mp, eqs)
        pts = keep_x if keep_x is not None and not mps.startswith("~") else keep
        lo = max((c for c in pts if c["d"] <= d), key=lambda c: c["d"], default=None) if d is not None else None
        hi = min((c for c in pts if c["d"] > d), key=lambda c: c["d"], default=None) if d is not None else None
        if lo is None or hi is None:
            o["notes"] = "outside the crossings' milepost range" if d is not None else "milepost in equation gap"
            out.append(o)
            continue
        (x, y), L = place_on(g, lo, hi, d)
        lat, lon = g.latlon(x, y)
        near = min(d - lo["d"], hi["d"] - d)
        sc = L / ((hi["d"] - lo["d"]) * M_PER_MI)
        fit = max(lo.get("loo") or 0, hi.get("loo") or 0, abs(sc - 1) * near * M_PER_MI)
        err = math.hypot(fit, mp_err)
        o.update(lat="%.6f" % lat, lon="%.6f" % lon,
                 position_source=f"{source(lo, hi)} ({lo['id']} MP {lo['mp']} - {hi['id']} MP {hi['mp']})",
                 position_confidence=r.get("status", ""), position_error_m="%.0f" % err,
                 notes=("nearest %s %.2f mi; fit %.0f m; scale %.3f; milepost +-%.0f m"
                        % ("point" if a.mileposts else "crossing", near, fit, sc, mp_err)))
        out.append(o)
    cols = ["wiu", "name", "subdivision", "milepost", "lat", "lon", "position_source", "position_confidence",
            "position_error_m", "switches", "signals", "layout_status", "notes"]
    # an empty column would delete the values in the hub
    if "signal_directions" in head:
        cols.insert(-1, "signal_directions")
    with open(a.output, "w") as f:
        f.write("# fredhub wayside import; made by scripts/wayside-positions.py from the FRA crossing inventory"
                + (" and milepost points" if a.mileposts else "") + " and OpenStreetMap\n")
        f.write("\t".join(cols) + "\n")
        for o in out:
            f.write("\t".join(str(o[k]).replace("\t", " ") for k in cols) + "\n")
    placed = [o for o in out if o["lat"]]
    print(f"waysides: {len(placed)} of {len(out)} placed -> {a.output}", file=sys.stderr)


def source(lo, hi):
    """Position source of a wayside placed between two points."""
    k = {lo["kind"] == "milepost", hi["kind"] == "milepost"}
    return {frozenset({False}): "fra-crossings+osm", frozenset({True}): "fra-mileposts+osm"}.get(
        frozenset(k), "fra-crossings+mileposts+osm")


def self_test():
    """The milepost reader on made-up rows (railroad XX, state 99)."""
    import tempfile
    rows = (
        '"the_geom","OBJECTID","COLLDATE","RAILROAD","MILEPOST","SOURCE","LAT","STFIPS","LONG","STCYFIPS","STATEAB","NTAD_SUBDIV"\n'
        '"POINT (-100.1 45.1)","1,001",,"XX","120","T","45.1","99","-100.1","99001","ZZ"\n'
        '"POINT (-100.2 45.2)","1002",,"xx","121.5","T","45.2","99","-100.2","99001","ZZ","EXAMPLE (XX)"\n'
        '"POINT (-100.3 45.3)","1003",,"YY","122","T","45.3","99","-100.3","99001","ZZ"\n'
        '"POINT (-100.4 45.4)","1004",,"XX","123","T","45.4","98","-100.4","98001","YY"\n'
        '"POINT (0 0)","1005",,"XX","124","T","0","99","0","99001","ZZ"\n'
        '"POINT (-100.6 45.6)","1006",,"XX","","T","45.6","99","-100.6","99001","ZZ"\n'
    )
    with tempfile.NamedTemporaryFile("w", suffix=".csv", delete=False) as f:
        f.write(rows)
    try:
        got = fra_mileposts(f.name, "XX", "99")
        assert [(p["id"], p["mp"], p["lat"]) for p in got] == [("MP1001", 120.0, 45.1), ("MP1002", 121.5, 45.2)], got
        assert len(fra_mileposts(f.name, "XX", "")) == 3
        assert fra_mileposts(f.name, "XX", "099")[0]["kind"] == "milepost"
        assert [p["id"] for p in fra_mileposts(f.name, "XX", "99", "example")] == ["MP1002"]
        a, b, c = ({"kind": k} for k in ("milepost", "At Grade", "milepost"))
        assert source(a, c) == "fra-mileposts+osm" and source(a, b) == "fra-crossings+mileposts+osm"
        assert source(b, b) == "fra-crossings+osm"
    finally:
        os.unlink(f.name)
    print("ok")


if __name__ == "__main__":
    main()
