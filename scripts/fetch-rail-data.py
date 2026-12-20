#!/usr/bin/env python3
"""Fetch the public rail data of one line into a folder (development tool; the hub never runs it).

    scripts/fetch-rail-data.py fetch --railroad UP --state 99 --subdivision example \\
        [--bbox S,W,N,E | --county 99001 ...] --out DIR [--max-age-h 24]
    scripts/fetch-rail-data.py sidings DIR --waysides waysides-import.tsv --subdiv 'EXAMPLE' [--near-m 800]
    scripts/fetch-rail-data.py --test

`fetch` writes to DIR (all sources are public and need no key):

- `crossings.json`: the FRA Highway-Rail Crossing Inventory (data.transportation.gov, Socrata dataset
  m2f8-22s6, "Crossing Inventory Data (Form 71) - Current"), rows of `--railroad` in `--state` whose
  `railroadsubdivision` contains `--subdivision` (any case). The format `wayside-positions.py --crossings` reads.
- `mileposts.csv`: the FRA Rail Mileposts points (Socrata dataset ugux-y9xm, the table behind the map view
  q97d-bh4x) of `--railroad` in `--state` and the area. Columns as in the FRA CSV export, so
  `wayside-positions.py --mileposts` reads it, plus `NTAD_SUBDIV`, `NTAD_NET`, `NTAD_OWNER` and `NTAD_DIST_M`:
  the subdivision, network type and owner of the nearest NTAD main line (`NET` M) within `--tag-max-m`.
  The milepost layer has no subdivision of its own; `wayside-positions.py --mileposts-subdiv` filters on this.
- `ntad-lines.geojson`: the NTAD North American Rail Network lines (BTS, ArcGIS FeatureServer) in the area
  that `--railroad` owns or has trackage rights on (`RROWNER1-3`, `TRKRGHTS1-9`), all fields.
- `ntad-nodes.geojson`: the NTAD nodes at the ends of those lines (topology points: junctions, siding
  ends, owner changes; not wayside units).
- `manifest.json`: per file the source, URL, query, time and row count.

The area is `--bbox` (south, west, north, east in degrees) or `--county` (5-digit state+county FIPS codes,
repeatable); without either, the crossings' extent plus `--margin` degrees. Requests are paged (Socrata
`$limit`/`$offset`, ArcGIS `resultOffset`, at most 2000 records a page there), retried with back-off on
network errors, 429 and 5xx, and cached in DIR/.cache for `--max-age-h` hours, so a rerun does not fetch
again. `--only` limits the run to some sources.

`sidings` reads a fetched folder: the NTAD siding tracks (`NET` S, joined into runs) and multi-track main
lines (`TRACKS` > 1) of the line, their end nodes with a milepost estimated from the tagged milepost
points, and per control point of `--waysides` (an import TSV with `lat`, `lon`, `milepost`, `switches`;
a control point has a switch) the nearest siding end; siding ends with no control point within `--near-m`
are listed with the waysides on either side by milepost. It only reports.

Standard library only. `--test` runs the unit tests (made-up responses, no network).
"""

import argparse
import csv
import datetime
import hashlib
import json
import math
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

CROSSINGS = "https://data.transportation.gov/resource/m2f8-22s6.json"
MILEPOSTS = "https://datahub.transportation.gov/resource/ugux-y9xm.json"
NTAD = "https://services.arcgis.com/xOi1kZaI0eWDREZv/ArcGIS/rest/services/NTAD_North_American_Rail_Network_"
NTAD_LINES = NTAD + "Lines/FeatureServer/0/query"
NTAD_NODES = NTAD + "Nodes/FeatureServer/0/query"
UA = "fredhub-fetch-rail-data/1 (python-urllib)"
M_PER_MI = 1609.344
CROSSING_FIELDS = ("crossingid,railroadcode,railroadsubdivision,railroadmilepostprefix,railroadmilepostnumber,"
                   "railroadmilepostsuffix,latitude,longitude,crossingposition,crossingclosed,crossingtype,street,"
                   "cityname,statecode,countycode,nearesttimetablestation,numberofmaintracks,numberofsidingtracks,"
                   "revisiondate")
MILEPOST_COLS = ["OBJECTID", "RAILROAD", "MILEPOST", "LAT", "LONG", "STFIPS", "STCYFIPS", "STATEAB", "SOURCE",
                 "COLLDATE", "NTAD_SUBDIV", "NTAD_NET", "NTAD_OWNER", "NTAD_DIST_M"]
OWNER_FIELDS = ["RROWNER%d" % i for i in range(1, 4)] + ["TRKRGHTS%d" % i for i in range(1, 10)]


# ---------------------------------------------------------------- HTTP: cache, retries

class Http:
    """GET with a file cache (key: the full URL) and retries. `opener` and `sleep` are replaced in tests."""

    def __init__(self, cache_dir, max_age_s, retries=4, opener=None, sleep=time.sleep, log=None):
        self.cache_dir, self.max_age_s, self.retries = cache_dir, max_age_s, retries
        self.opener = opener or self._open
        self.sleep = sleep
        self.log = log or (lambda m: print(m, file=sys.stderr))
        self.requests = 0
        self.cached = 0

    @staticmethod
    def _open(url):
        req = urllib.request.Request(url, headers={"User-Agent": UA, "Accept": "application/json"})
        with urllib.request.urlopen(req, timeout=180) as r:
            return r.read()

    def path(self, url):
        return os.path.join(self.cache_dir, hashlib.sha256(url.encode()).hexdigest()[:32] + ".json")

    def get(self, url):
        p = self.path(url) if self.cache_dir else None
        if p and os.path.exists(p) and time.time() - os.path.getmtime(p) < self.max_age_s:
            self.cached += 1
            with open(p, "rb") as f:
                return f.read()
        delay = 2.0
        for attempt in range(self.retries + 1):
            try:
                self.requests += 1
                body = self.opener(url)
                break
            except urllib.error.HTTPError as e:
                if e.code != 429 and e.code < 500 or attempt == self.retries:
                    raise
                err = "HTTP %d" % e.code
            except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
                if attempt == self.retries:
                    raise
                err = str(e)
            self.log(f"retry {attempt + 1}/{self.retries} in {delay:.0f} s: {err}")
            self.sleep(delay)
            delay *= 2
        if p:
            os.makedirs(self.cache_dir, exist_ok=True)
            with open(p + ".tmp", "wb") as f:
                f.write(body)
            os.replace(p + ".tmp", p)
        return body

    def json(self, url):
        d = json.loads(self.get(url))
        if isinstance(d, dict) and d.get("error"):
            raise RuntimeError(f"{url}: {d['error']}")
        return d


# ---------------------------------------------------------------- queries

def code(s, what, pattern=r"[A-Za-z0-9]+"):
    """A code that goes into a query unquoted-safe: letters and digits only."""
    if not re.fullmatch(pattern, s or ""):
        sys.exit(f"bad {what}: {s!r}")
    return s


def q(s):
    """A SQL string literal (SoQL and ArcGIS both double the quote)."""
    return "'" + str(s).replace("'", "''") + "'"


def parse_bbox(s):
    v = [float(x) for x in s.split(",")]
    if len(v) != 4 or not (v[0] < v[2] and v[1] < v[3]):
        raise ValueError(f"bbox must be S,W,N,E with S<N and W<E: {s}")
    return tuple(v)


def crossings_params(railroad, state, subdivision, counties=()):
    w = [f"railroadcode={q(railroad)}"]
    if state:
        w.append(f"statecode={q(state)}")
    if subdivision:
        w.append(f"upper(railroadsubdivision) like {q('%' + subdivision.upper() + '%')}")
    if counties:
        w.append("countycode in (%s)" % ",".join(q(c) for c in counties))
    return {"$select": CROSSING_FIELDS, "$where": " AND ".join(w), "$order": "crossingid"}


def mileposts_params(railroad, state, bbox=None, counties=()):
    w = [f"railroad={q(railroad)}"]
    if state:
        w.append(f"stfips={q(state)}")
    if bbox:
        s, west, n, e = bbox
        w.append(f"within_box(the_geom, {n}, {west}, {s}, {e})")
    if counties:
        w.append("stcyfips in (%s)" % ",".join(q(c) for c in counties))
    return {"$where": " AND ".join(w), "$order": "objectid"}


def owner_where(railroad):
    return "(" + " OR ".join(f"{f}={q(railroad)}" for f in OWNER_FIELDS) + ")"


def lines_params(railroad, bbox=None, counties=()):
    w = [owner_where(railroad)]
    if counties:
        w.append("STCNTYFIPS in (%s)" % ",".join(q(c) for c in counties))
    p = {"where": " AND ".join(w), "outFields": "*", "returnGeometry": "true", "outSR": "4326", "f": "json",
         "orderByFields": "OBJECTID"}
    if bbox:
        s, west, n, e = bbox
        p.update(geometry=f"{west},{s},{e},{n}", geometryType="esriGeometryEnvelope", inSR="4326",
                 spatialRel="esriSpatialRelIntersects")
    return p


def nodes_params(ids):
    return {"where": "FRANODEID in (%s)" % ",".join(str(int(i)) for i in ids), "outFields": "*",
            "returnGeometry": "true", "outSR": "4326", "f": "json", "orderByFields": "OBJECTID"}


def url(base, params):
    return base + "?" + urllib.parse.urlencode(params)


# ---------------------------------------------------------------- paging

def socrata_rows(http, base, params, page=5000):
    """All rows of a SoQL query, `page` at a time. Returns (rows, pages)."""
    rows, n = [], 0
    while True:
        p = dict(params, **{"$limit": str(page), "$offset": str(len(rows))})
        got = http.json(url(base, p))
        n += 1
        if not isinstance(got, list):
            raise RuntimeError(f"{base}: not a row list: {str(got)[:200]}")
        rows.extend(got)
        if len(got) < page:
            return rows, n


def arcgis_features(http, base, params, page=2000):
    """All features of an ArcGIS query, paged with resultOffset. Stops when a page is short and the
    service does not say `exceededTransferLimit`. Returns (features, pages)."""
    feats, n = [], 0
    while True:
        p = dict(params, resultOffset=str(len(feats)), resultRecordCount=str(page))
        got = http.json(url(base, p))
        n += 1
        fs = got.get("features") or []
        feats.extend(fs)
        if not fs or (len(fs) < page and not got.get("exceededTransferLimit")):
            return feats, n


# ---------------------------------------------------------------- parsing

def esri_to_geojson(f):
    """One ArcGIS JSON feature (point or polyline, WGS84) as a GeoJSON feature."""
    g = f.get("geometry") or {}
    if "paths" in g:
        paths = g["paths"]
        geom = ({"type": "LineString", "coordinates": paths[0]} if len(paths) == 1
                else {"type": "MultiLineString", "coordinates": paths})
    elif "x" in g:
        geom = {"type": "Point", "coordinates": [g["x"], g["y"]]}
    else:
        geom = None
    return {"type": "Feature", "properties": f.get("attributes", {}), "geometry": geom}


def line_paths(feature):
    g = feature.get("geometry") or {}
    if g.get("type") == "LineString":
        return [g["coordinates"]]
    if g.get("type") == "MultiLineString":
        return g["coordinates"]
    return []


def milepost_row(r):
    """A Socrata milepost row in the FRA CSV's column names."""
    return {"OBJECTID": r.get("objectid", ""), "RAILROAD": r.get("railroad", ""), "MILEPOST": r.get("milepost", ""),
            "LAT": r.get("lat", ""), "LONG": r.get("long", ""), "STFIPS": r.get("stfips", ""),
            "STCYFIPS": r.get("stcyfips", ""), "STATEAB": r.get("stateab", ""), "SOURCE": r.get("source", ""),
            "COLLDATE": r.get("colldate", "")}


class Proj:
    """Local flat projection (metres) around a latitude."""

    def __init__(self, lat0):
        self.kx = 111_320.0 * math.cos(math.radians(lat0))
        self.ky = 110_540.0

    def xy(self, lat, lon):
        return lon * self.kx, lat * self.ky


def seg_dist(p, a, b):
    (x, y), (x1, y1), (x2, y2) = p, a, b
    dx, dy = x2 - x1, y2 - y1
    L2 = dx * dx + dy * dy
    t = 0.0 if L2 == 0 else max(0.0, min(1.0, ((x - x1) * dx + (y - y1) * dy) / L2))
    return math.hypot(x - x1 - t * dx, y - y1 - t * dy)


class LineIndex:
    """Nearest NTAD line to a point (grid of 1 km cells)."""

    def __init__(self, features, proj, keep=lambda p: True):
        self.proj, self.grid, self.segs = proj, {}, []
        for f in features:
            if not keep(f["properties"]):
                continue
            for path in line_paths(f):
                pts = [proj.xy(lat, lon) for lon, lat in path]
                for a, b in zip(pts, pts[1:]):
                    i = len(self.segs)
                    self.segs.append((a, b, f["properties"]))
                    for gx in range(int(min(a[0], b[0]) // 1000), int(max(a[0], b[0]) // 1000) + 1):
                        for gy in range(int(min(a[1], b[1]) // 1000), int(max(a[1], b[1]) // 1000) + 1):
                            self.grid.setdefault((gx, gy), []).append(i)

    def nearest(self, lat, lon, max_m):
        p = self.proj.xy(lat, lon)
        r = int(max_m // 1000) + 1
        best = None
        for gx in range(int(p[0] // 1000) - r, int(p[0] // 1000) + r + 1):
            for gy in range(int(p[1] // 1000) - r, int(p[1] // 1000) + r + 1):
                for i in self.grid.get((gx, gy), ()):
                    a, b, props = self.segs[i]
                    d = seg_dist(p, a, b)
                    if d <= max_m and (best is None or d < best[0]):
                        best = (d, props)
        return best


def owners(props):
    return "/".join(props[f] for f in ("RROWNER1", "RROWNER2", "RROWNER3") if props.get(f))


def tag_mileposts(rows, lines, max_m):
    """Add NTAD_* columns from the nearest main line (NET M) within max_m metres."""
    if not rows:
        return rows
    lats = [float(r["LAT"]) for r in rows if r.get("LAT")]
    idx = LineIndex(lines, Proj(sum(lats) / len(lats)), keep=lambda p: p.get("NET") == "M")
    for r in rows:
        r.update(NTAD_SUBDIV="", NTAD_NET="", NTAD_OWNER="", NTAD_DIST_M="")
        try:
            lat, lon = float(r["LAT"]), float(r["LONG"])
        except (KeyError, ValueError):
            continue
        hit = idx.nearest(lat, lon, max_m)
        if hit:
            d, p = hit
            r.update(NTAD_SUBDIV=p.get("SUBDIV") or "", NTAD_NET=p.get("NET") or "", NTAD_OWNER=owners(p),
                     NTAD_DIST_M="%.0f" % d)
    return rows


def crossings_bbox(rows, margin):
    pts = []
    for r in rows:
        try:
            lat, lon = float(r["latitude"]), float(r["longitude"])
        except (KeyError, TypeError, ValueError):
            continue
        if lat and lon:
            pts.append((lat, lon))
    if not pts:
        return None
    return (min(p[0] for p in pts) - margin, min(p[1] for p in pts) - margin,
            max(p[0] for p in pts) + margin, max(p[1] for p in pts) + margin)


# ---------------------------------------------------------------- fetch

def now_iso():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def write_json(path, obj):
    with open(path + ".tmp", "w") as f:
        json.dump(obj, f, indent=1)
        f.write("\n")
    os.replace(path + ".tmp", path)


def geojson(features, meta):
    return {"type": "FeatureCollection", "metadata": meta, "features": features}


def fetch(a, http):
    os.makedirs(a.out, exist_ok=True)
    only = set(a.only.split(",")) if a.only else {"crossings", "mileposts", "lines", "nodes"}
    railroad = code(a.railroad, "railroad")
    state = code(a.state, "state", r"\d{2}") if a.state else ""
    counties = [code(c, "county", r"\d{5}") for c in a.county]
    bbox = parse_bbox(a.bbox) if a.bbox else None
    man_path = os.path.join(a.out, "manifest.json")
    manifest = json.load(open(man_path)) if os.path.exists(man_path) else {"files": {}}
    manifest.update(tool="scripts/fetch-rail-data.py", made=now_iso(),
                    args={"railroad": railroad, "state": state, "subdivision": a.subdivision, "bbox": a.bbox or "",
                          "county": counties, "margin": a.margin, "tag_max_m": a.tag_max_m})

    def note(name, source, base, params, rows, pages):
        manifest["files"][name] = {"source": source, "url": base, "query": params, "fetched": now_iso(),
                                   "rows": rows, "pages": pages}
        print(f"{name}: {rows} rows ({pages} pages)", file=sys.stderr)

    crossings = None
    cpath = os.path.join(a.out, "crossings.json")
    if "crossings" in only:
        p = crossings_params(railroad, state, a.subdivision, counties)
        crossings, n = socrata_rows(http, CROSSINGS, p)
        write_json(cpath, crossings)
        note("crossings.json", "FRA Crossing Inventory (Form 71) - Current, Socrata m2f8-22s6", CROSSINGS, p,
             len(crossings), n)
    elif os.path.exists(cpath):
        crossings = json.load(open(cpath))
    if not bbox and not counties:
        bbox = crossings_bbox(crossings or [], a.margin)
        if not bbox:
            sys.exit("no area: give --bbox or --county (no crossings to take the extent from)")
        bbox = tuple(round(v, 4) for v in bbox)
        manifest["args"]["bbox_from_crossings"] = ",".join(str(v) for v in bbox)

    lines = None
    lpath = os.path.join(a.out, "ntad-lines.geojson")
    if "lines" in only:
        p = lines_params(railroad, bbox, counties)
        feats, n = arcgis_features(http, NTAD_LINES, p)
        lines = [esri_to_geojson(f) for f in feats]
        write_json(lpath, geojson(lines, {"source": NTAD_LINES, "query": p}))
        note("ntad-lines.geojson", "NTAD North American Rail Network Lines (BTS)", NTAD_LINES, p, len(lines), n)
    elif os.path.exists(lpath):
        lines = json.load(open(lpath))["features"]

    if "nodes" in only and lines is not None:
        ids = sorted({int(f["properties"][k]) for f in lines for k in ("FRFRANODE", "TOFRANODE")
                      if f["properties"].get(k) is not None})
        nodes, pages = [], 0
        for i in range(0, len(ids), 200):
            p = nodes_params(ids[i:i + 200])
            feats, n = arcgis_features(http, NTAD_NODES, p)
            nodes += [esri_to_geojson(f) for f in feats]
            pages += n
        write_json(os.path.join(a.out, "ntad-nodes.geojson"), geojson(nodes, {"source": NTAD_NODES}))
        note("ntad-nodes.geojson", "NTAD North American Rail Network Nodes (BTS)", NTAD_NODES,
             {"where": "FRANODEID in (end nodes of ntad-lines.geojson)", "ids": len(ids)}, len(nodes), pages)

    if "mileposts" in only:
        p = mileposts_params(railroad, state, bbox, counties)
        rows, n = socrata_rows(http, MILEPOSTS, p)
        rows = [milepost_row(r) for r in rows]
        tag_mileposts(rows, lines or [], a.tag_max_m)
        with open(os.path.join(a.out, "mileposts.csv"), "w", newline="") as f:
            w = csv.DictWriter(f, MILEPOST_COLS)
            w.writeheader()
            w.writerows(rows)
        note("mileposts.csv", "FRA Rail Mileposts, Socrata ugux-y9xm (map view q97d-bh4x)", MILEPOSTS, p,
             len(rows), n)
        tagged = {}
        for r in rows:
            tagged[r["NTAD_SUBDIV"] or "(none within %g m)" % a.tag_max_m] = \
                tagged.get(r["NTAD_SUBDIV"] or "(none within %g m)" % a.tag_max_m, 0) + 1
        manifest["files"]["mileposts.csv"]["by_ntad_subdiv"] = tagged

    write_json(man_path, manifest)
    print(f"requests {http.requests}, from cache {http.cached} -> {a.out}", file=sys.stderr)


# ---------------------------------------------------------------- sidings report

def mp_index(mileposts, subdiv_re, proj):
    pts = []
    for r in mileposts:
        if subdiv_re and not re.search(subdiv_re, r.get("NTAD_SUBDIV") or "", re.I):
            continue
        try:
            pts.append((float(r["MILEPOST"]), proj.xy(float(r["LAT"]), float(r["LONG"]))))
        except (KeyError, ValueError):
            continue
    return pts


def estimate_mp(pts, xy):
    """Milepost at a point from the nearest milepost point and its nearest neighbour one milepost away:
    interpolated by the distances to the two. Returns (mp, distance to the nearest point in m) or None."""
    if not pts:
        return None
    by = sorted(pts, key=lambda p: math.dist(p[1], xy))
    m1, p1 = by[0]
    d1 = math.dist(p1, xy)
    for m2, p2 in by[1:6]:
        if 0 < abs(m2 - m1) <= 1.5:
            d2 = math.dist(p2, xy)
            return m1 + (m2 - m1) * d1 / (d1 + d2), d1
    return m1, d1


def siding_runs(lines, subdiv_re):
    """Siding tracks (NET S) joined by shared nodes into runs, and multi-track main lines (TRACKS > 1).
    A run's ends are its nodes used once inside the run. Only runs touching a main line of the subdivision
    (or, without subdiv_re, any main line) are kept. Returns [(kind, [end node ids], miles, n segments)]."""
    main_nodes = set()
    for f in lines:
        p = f["properties"]
        if p.get("NET") == "M" and (not subdiv_re or re.search(subdiv_re, p.get("SUBDIV") or "", re.I)):
            main_nodes.update((p.get("FRFRANODE"), p.get("TOFRANODE")))
    sid = [f["properties"] for f in lines if f["properties"].get("NET") == "S"]
    parent = {}

    def find(x):
        while parent.setdefault(x, x) != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    for p in sid:
        parent[find(p["FRFRANODE"])] = find(p["TOFRANODE"])
    runs = {}
    for p in sid:
        runs.setdefault(find(p["FRFRANODE"]), []).append(p)
    out = []
    for segs in runs.values():
        use = {}
        for p in segs:
            for k in ("FRFRANODE", "TOFRANODE"):
                use[p[k]] = use.get(p[k], 0) + 1
        ends = sorted(n for n, c in use.items() if c == 1)
        if not any(n in main_nodes for n in use):
            continue
        out.append(("siding", ends, sum(p.get("MILES") or 0 for p in segs), len(segs)))
    for f in lines:
        p = f["properties"]
        if p.get("NET") == "M" and (p.get("TRACKS") or 0) > 1 and (
                not subdiv_re or re.search(subdiv_re, p.get("SUBDIV") or "", re.I)):
            out.append(("tracks=%d" % p["TRACKS"], [p["FRFRANODE"], p["TOFRANODE"]], p.get("MILES") or 0, 1))
    return out


def read_tsv(path):
    with open(path) as f:
        lines = [l.rstrip("\n") for l in f if l.strip() and not l.startswith("#")]
    head = lines[0].split("\t")
    return [dict(zip(head, l.split("\t"))) for l in lines[1:]]


def sidings(a):
    lines = json.load(open(os.path.join(a.dir, "ntad-lines.geojson")))["features"]
    nodes = {f["properties"]["FRANODEID"]: f["geometry"]["coordinates"]
             for f in json.load(open(os.path.join(a.dir, "ntad-nodes.geojson")))["features"] if f.get("geometry")}
    with open(os.path.join(a.dir, "mileposts.csv"), newline="") as f:
        mps = list(csv.DictReader(f))
    lat0 = sum(c[1] for c in nodes.values()) / max(1, len(nodes))
    proj = Proj(lat0)
    pts = mp_index(mps, a.subdiv, proj)
    runs = siding_runs(lines, a.subdiv)
    ends = {}
    print("kind\tnodes\tmiles\tsegments\tend mileposts (est.)")
    for kind, en, miles, n in sorted(runs, key=lambda r: min((mp_of(nodes, pts, proj, e) or 0) for e in r[1])):
        ests = []
        for e in en:
            m = mp_of(nodes, pts, proj, e)
            ests.append("?" if m is None else "%.2f" % m)
            ends[e] = m
        print(f"{kind}\t{'-'.join(str(e) for e in en)}\t{miles:.2f}\t{n}\t{' / '.join(ests)}")
    if not a.waysides:
        return
    ws = read_tsv(a.waysides)
    placed = []
    for w in ws:
        try:
            placed.append((w, proj.xy(float(w["lat"]), float(w["lon"]))))
        except (KeyError, ValueError):
            pass
    cps = [(w, xy) for w, xy in placed if int(w.get("switches") or 0) > 0]
    print(f"\ncontrol points (switches > 0): {len(cps)} of {len(placed)} placed waysides")
    print("wayside\tmilepost\tnearest siding end\tdistance_m\tend milepost (est.)")
    for w, xy in sorted(cps, key=lambda c: float(c[0].get("milepost") or 0)):
        best = min(((math.dist(proj.xy(nodes[e][1], nodes[e][0]), xy), e) for e in ends if e in nodes), default=None)
        if best:
            m = ends[best[1]]
            print(f"{w.get('wiu')}\t{w.get('milepost')}\t{best[1]}\t{best[0]:.0f}\t{'' if m is None else '%.2f' % m}")
    print(f"\nsiding ends with no control point within {a.near_m:g} m")
    print("node\tmilepost (est.)\tnearest control point\tdistance_m\twaysides either side (by milepost)")
    by_mp = sorted(((float(w["milepost"].lstrip("~")), w) for w in ws if (w.get("milepost") or "").strip()),
                   key=lambda t: t[0])
    for e, m in sorted(ends.items(), key=lambda t: t[1] or 0):
        if e not in nodes:
            continue
        exy = proj.xy(nodes[e][1], nodes[e][0])
        best = min(((math.dist(exy, xy), w) for w, xy in cps), default=None, key=lambda t: t[0])
        if best and best[0] <= a.near_m:
            continue
        lo = max((t for t in by_mp if m is not None and t[0] <= m), default=None, key=lambda t: t[0])
        hi = min((t for t in by_mp if m is not None and t[0] > m), default=None, key=lambda t: t[0])
        side = " | ".join(f"{t[1].get('wiu')} MP {t[0]:g}" for t in (lo, hi) if t)
        print(f"{e}\t{'' if m is None else '%.2f' % m}\t{best[1].get('wiu') if best else ''}\t"
              f"{'%.0f' % best[0] if best else ''}\t{side}")


def mp_of(nodes, pts, proj, e):
    if e not in nodes:
        return None
    lon, lat = nodes[e]
    r = estimate_mp(pts, proj.xy(lat, lon))
    return r[0] if r else None


# ---------------------------------------------------------------- tests

def self_test():
    import io
    import tempfile
    import unittest

    class FakeNet:
        def __init__(self, pages, fail=0, code=503):
            self.pages, self.fail, self.code, self.urls = list(pages), fail, code, []

        def __call__(self, u):
            self.urls.append(u)
            if self.fail:
                self.fail -= 1
                raise urllib.error.HTTPError(u, self.code, "x", {}, io.BytesIO(b""))
            return json.dumps(self.pages.pop(0)).encode()

    def http(net, cache=None):
        return Http(cache, 3600, retries=3, opener=net, sleep=lambda s: None, log=lambda m: None)

    def qs(u):
        return dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(u).query))

    class T(unittest.TestCase):
        def test_crossings_query(self):
            p = crossings_params("XX", "99", "example", ["99001"])
            self.assertEqual(p["$where"], "railroadcode='XX' AND statecode='99' AND "
                             "upper(railroadsubdivision) like '%EXAMPLE%' AND countycode in ('99001')")
            self.assertIn("railroadmilepostnumber", p["$select"])
            self.assertEqual(crossings_params("XX", "", "o'k")["$where"],
                             "railroadcode='XX' AND upper(railroadsubdivision) like '%O''K%'")

        def test_mileposts_query(self):
            p = mileposts_params("XX", "99", (45.0, -101.0, 46.0, -100.0))
            self.assertEqual(p["$where"], "railroad='XX' AND stfips='99' AND "
                             "within_box(the_geom, 46.0, -101.0, 45.0, -100.0)")
            self.assertEqual(mileposts_params("XX", "", None, ["99001", "99003"])["$where"],
                             "railroad='XX' AND stcyfips in ('99001','99003')")

        def test_lines_query(self):
            p = lines_params("XX", (45.0, -101.0, 46.0, -100.0))
            self.assertEqual(p["geometry"], "-101.0,45.0,-100.0,46.0")
            self.assertIn("RROWNER1='XX' OR", p["where"])
            self.assertIn("TRKRGHTS9='XX'", p["where"])
            self.assertEqual(nodes_params([3, 1])["where"], "FRANODEID in (3,1)")
            with self.assertRaises(ValueError):
                parse_bbox("46,-101,45,-100")

        def test_socrata_paging(self):
            net = FakeNet([[{"i": 1}, {"i": 2}], [{"i": 3}, {"i": 4}], [{"i": 5}]])
            rows, n = socrata_rows(http(net), "https://example.invalid/r.json", {"$where": "a='b'"}, page=2)
            self.assertEqual([r["i"] for r in rows], [1, 2, 3, 4, 5])
            self.assertEqual(n, 3)
            self.assertEqual([qs(u)["$offset"] for u in net.urls], ["0", "2", "4"])
            self.assertEqual(qs(net.urls[0])["$limit"], "2")
            net = FakeNet([[{"i": 1}, {"i": 2}], []])
            self.assertEqual(len(socrata_rows(http(net), "https://example.invalid/r.json", {}, page=2)[0]), 2)

        def test_arcgis_paging(self):
            f = {"attributes": {"OBJECTID": 1}, "geometry": {"x": -100.0, "y": 45.0}}
            # a short page that still says exceededTransferLimit (server cap below ours) goes on
            net = FakeNet([{"features": [f, f], "exceededTransferLimit": True},
                           {"features": [f], "exceededTransferLimit": True}, {"features": [f]}])
            feats, n = arcgis_features(http(net), "https://example.invalid/q", {"where": "1=1"}, page=2)
            self.assertEqual((len(feats), n), (4, 3))
            self.assertEqual([qs(u)["resultOffset"] for u in net.urls], ["0", "2", "3"])
            net = FakeNet([{"features": []}])
            self.assertEqual(arcgis_features(http(net), "https://example.invalid/q", {})[0], [])
            net = FakeNet([{"error": {"code": 400, "message": "bad"}}])
            with self.assertRaises(RuntimeError):
                arcgis_features(http(net), "https://example.invalid/q", {})

        def test_retry_and_cache(self):
            with tempfile.TemporaryDirectory() as d:
                net = FakeNet([[{"i": 1}]], fail=2)
                h = http(net, d)
                self.assertEqual(h.json("https://example.invalid/a"), [{"i": 1}])
                self.assertEqual(len(net.urls), 3)
                self.assertEqual(h.json("https://example.invalid/a"), [{"i": 1}])  # from the cache
                self.assertEqual((len(net.urls), h.cached), (3, 1))
                net = FakeNet([], fail=1, code=404)
                with self.assertRaises(urllib.error.HTTPError):
                    http(net, d).get("https://example.invalid/b")
                self.assertEqual(len(net.urls), 1)  # a 404 is not retried

        def test_parse(self):
            g = esri_to_geojson({"attributes": {"A": 1}, "geometry": {"paths": [[[-100, 45], [-100.1, 45.1]]]}})
            self.assertEqual(g["geometry"]["type"], "LineString")
            g2 = esri_to_geojson({"attributes": {}, "geometry": {"paths": [[[0, 0], [1, 1]], [[2, 2], [3, 3]]]}})
            self.assertEqual(len(line_paths(g2)), 2)
            self.assertEqual(esri_to_geojson({"attributes": {}, "geometry": {"x": 1, "y": 2}})["geometry"],
                             {"type": "Point", "coordinates": [1, 2]})
            r = milepost_row({"objectid": "7", "railroad": "XX", "milepost": "12", "lat": "45.0", "long": "-100.0",
                              "stfips": "99", "the_geom": {}})
            self.assertEqual((r["OBJECTID"], r["MILEPOST"], r["LONG"], r["COLLDATE"]), ("7", "12", "-100.0", ""))
            self.assertEqual(crossings_bbox([{"latitude": "45", "longitude": "-100"},
                                             {"latitude": "0", "longitude": "0"}], 0.1), (44.9, -100.1, 45.1, -99.9))

        def line(self, props, coords):
            return {"type": "Feature", "properties": props, "geometry": {"type": "LineString", "coordinates": coords}}

        def test_tag_mileposts(self):
            main = self.line({"NET": "M", "SUBDIV": "EXAMPLE", "RROWNER1": "XX"}, [[-100.0, 45.0], [-100.0, 45.2]])
            sid = self.line({"NET": "S", "SUBDIV": None, "RROWNER1": "XX"}, [[-100.0005, 45.0], [-100.0005, 45.2]])
            rows = [{"LAT": "45.1", "LONG": "-100.0006"}, {"LAT": "45.1", "LONG": "-100.05"}]
            tag_mileposts(rows, [main, sid], 100)
            self.assertEqual((rows[0]["NTAD_SUBDIV"], rows[0]["NTAD_NET"], rows[0]["NTAD_DIST_M"]),
                             ("EXAMPLE", "M", "47"))
            self.assertEqual(rows[1]["NTAD_SUBDIV"], "")

        def test_sidings(self):
            P = lambda a, b, net, sub="EXAMPLE", tr=1: {"FRFRANODE": a, "TOFRANODE": b, "NET": net, "SUBDIV": sub,
                                                       "TRACKS": tr, "MILES": 1.0}
            ls = [self.line(p, []) for p in (P(1, 2, "M"), P(2, 3, "M"), P(3, 4, "M", tr=2),
                                             P(2, 10, "S", None), P(10, 3, "S", None), P(20, 21, "S", None))]
            got = sorted(siding_runs(ls, "EXAMPLE"))
            self.assertEqual(got, [("siding", [2, 3], 2.0, 2), ("tracks=2", [3, 4], 1.0, 1)])
            proj = Proj(45.0)
            pts = [(10.0, proj.xy(45.0, -100.0)), (11.0, proj.xy(45.0145, -100.0)), (30.0, proj.xy(46.0, -100.0))]
            m, d = estimate_mp(pts, proj.xy(45.00725, -100.0))
            self.assertAlmostEqual(m, 10.5, places=2)

    r = unittest.TextTestRunner(verbosity=1).run(unittest.defaultTestLoader.loadTestsFromTestCase(T))
    sys.exit(0 if r.wasSuccessful() else 1)


# ---------------------------------------------------------------- main

def main():
    if "--test" in sys.argv[1:]:
        self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    f = sub.add_parser("fetch", help="fetch a line's public data into --out")
    f.add_argument("--railroad", required=True, help="FRA railroad code (crossings, mileposts, NTAD owner), e.g. UP")
    f.add_argument("--state", default="", help="2-digit state FIPS code (crossings statecode, mileposts STFIPS)")
    f.add_argument("--subdivision", default="", help="text the crossings' subdivision field contains (any case)")
    f.add_argument("--bbox", help="area S,W,N,E in degrees (mileposts, NTAD)")
    f.add_argument("--county", action="append", default=[], help="5-digit state+county FIPS code, repeatable")
    f.add_argument("--margin", type=float, default=0.05, help="degrees around the crossings without --bbox/--county")
    f.add_argument("--tag-max-m", type=float, default=150.0, help="milepost point to NTAD main line, at most")
    f.add_argument("--only", help="comma list of crossings,mileposts,lines,nodes")
    f.add_argument("--out", required=True, help="output folder")
    f.add_argument("--max-age-h", type=float, default=24.0, help="cache age in hours (0: always fetch)")
    s = sub.add_parser("sidings", help="siding ends of a fetched line vs the control points of a wayside file")
    s.add_argument("dir", help="folder written by fetch")
    s.add_argument("--waysides", help="wayside import TSV (wiu, milepost, lat, lon, switches)")
    s.add_argument("--subdiv", default="", help="regex on NTAD SUBDIV of the main line")
    s.add_argument("--near-m", type=float, default=800.0, help="a siding end farther from every control point is listed")
    a = ap.parse_args()
    if a.cmd == "fetch":
        fetch(a, Http(os.path.join(a.out, ".cache"), a.max_age_h * 3600))
    else:
        sidings(a)


if __name__ == "__main__":
    main()
