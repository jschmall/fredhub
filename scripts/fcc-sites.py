#!/usr/bin/env python3
"""Draft the signal site file of a line from a public FCC radio site list.

PTC-220, LLC gave the FCC a list of its train-control radio sites for each AMTS region ("Schedule D PTC
Site Data", a PDF). A site number in the list is the first 10 digits of the 12-digit wayside number (WIU)
that fredhub receives. Two steps:

    scripts/fcc-sites.py read region-a.pdf region-b.pdf -o sites.tsv
    scripts/fcc-sites.py draft --sites sites.tsv --hub http://HUB:8080 --line 999:1 \\
        --railroad XX --mileposts rail-data/mileposts.csv -o waysides.tsv

`read` takes PDF files (it needs `pdftotext`, package poppler-utils) or their text (`pdftotext -layout`).

`draft` takes the waysides that the hub received (`--hub`, GET only, or `--waysides` with the saved answer
of `/api/itc/waysides`). For each one of the line without a position, it writes the position from the
list. With `--mileposts` it also estimates the milepost, from the whole mileposts of the FRA ("Rail
Mileposts" CSV, or `mileposts.csv` of `fetch-rail-data.py`):

1. Each pair of mileposts N and N+1 less than 2 miles apart is a piece of track. The pieces less than
   0.5 mile from the site are the candidates, each with the milepost at that point.
2. Near a junction, more than one railroad line can be close. The sites of the line, in the order of
   their numbers, select the candidates: the difference of the mileposts of two sites must agree with
   the distance between them.
3. If the selected milepost does not agree with a neighbor site, or if another candidate is almost as
   good, the milepost stays empty and the report tells it.

The output is the import format of the hub. It never has a value that the hub already has: a site with
a position is left out, and the known milepost of a site without a position is written again as it is.

The result is a DRAFT. The list shows planned radio sites, not signals: in a check with train times,
approximately 1 in 10 positions was 0.6 to 1.5 miles wrong. Thus each value is "inferred", with an error
of 1,600 m. Compare the mileposts with train times: scripts/wayside-mileposts.py.

Do not publish the list or a copy of it: the applicant wrote it, not the US government. Standard library only.
"""
import argparse
import csv
import json
import math
import re
import subprocess
import sys
import urllib.request

M_PER_MI = 1609.344
ERROR_M = 1600  # see the text above
NEAR_MI = 0.5
SITE_COLS = ["site", "lat", "lon", "place", "file"]
ROW = re.compile(
    r"\s*(?:\d{1,5}\s+)?(\d{10}(?:_\d+)?)\s+(?:[BW]\s+\S+\s+)?"
    r"(\d+)-\s*(\d+)-\s*([\d.]+)\s*([NS])\s+-?(\d+)-\s*(\d+)-\s*([\d.]+)\s*([EW])\s*(.*)$")


def miles(a, b):
    """Distance of two (lat, lon), for short distances."""
    x = (a[1] - b[1]) * math.cos(math.radians((a[0] + b[0]) / 2))
    return math.hypot(a[0] - b[0], x) * 69.09


# ---------------------------------------------------------------- read

def parse_list(text, name=""):
    """The sites of one list, and its lines that look like a site but cannot be read."""
    rows, bad = [], []
    for line in text.replace("\f", "\n").splitlines():
        m = ROW.match(line)
        if not m:
            if re.search(r"\d{10}", line):
                bad.append(line.strip())
            continue
        site, d1, m1, s1, ns, d2, m2, s2, ew, place = m.groups()
        lat = int(d1) + int(m1) / 60 + float(s1) / 3600
        lon = int(d2) + int(m2) / 60 + float(s2) / 3600
        # the lists round seconds up to 60.0
        if max(int(m1), int(m2)) > 59 or max(float(s1), float(s2)) > 60 or lat > 90 or lon > 180:
            bad.append(line.strip())
            continue
        rows.append({"site": site, "lat": round(-lat if ns == "S" else lat, 6), "lon": round(-lon if ew == "W" else lon, 6),
                     "place": ", ".join(re.split(r"\s{2,}", place.strip())), "file": name})
    return rows, bad


def list_text(path):
    with open(path, "rb") as f:
        data = f.read()
    if not data.startswith(b"%PDF"):
        return data.decode("utf-8", "replace")
    try:
        r = subprocess.run(["pdftotext", "-layout", path, "-"], capture_output=True, check=True)
    except FileNotFoundError:
        sys.exit("pdftotext is not installed (Debian and Ubuntu: apt install poppler-utils)")
    except subprocess.CalledProcessError as e:
        sys.exit(f"{path}: pdftotext: {e.stderr.decode(errors='replace').strip()}")
    return r.stdout.decode("utf-8", "replace")


def cmd_read(a):
    sites = {}
    for path in a.files:
        name = re.sub(r"[\t\r\n]", " ", path.replace("\\", "/").rsplit("/", 1)[-1])
        rows, bad = parse_list(list_text(path), name)
        if not rows:
            sys.exit(f"{path}: no sites found. Is this a \"Schedule D PTC Site Data\" file?")
        print(f"{path}: {len(rows)} sites", file=sys.stderr)
        for b in bad:
            print(f"  cannot read: {b}", file=sys.stderr)
        for r in rows:
            old = sites.setdefault(r["site"], r)
            if old is not r:
                d = miles((old["lat"], old["lon"]), (r["lat"], r["lon"])) * M_PER_MI
                if d > 100:
                    print(f"  {r['site']}: {d:.0f} m from its position in {old['file']}, which is used", file=sys.stderr)
    with open(a.output, "w", encoding="utf-8", newline="") as f:
        w = csv.DictWriter(f, SITE_COLS, delimiter="\t", lineterminator="\n")
        w.writeheader()
        w.writerows(sites[k] for k in sorted(sites))
    n = sum(s.startswith("7") for s in sites)
    print(f"{a.output}: {len(sites)} sites, {n} of them waysides", file=sys.stderr)


# ---------------------------------------------------------------- mileposts

def read_mileposts(paths, railroads):
    """(milepost, lat, lon) of the whole mileposts of these railroads."""
    want = {r.upper() for r in railroads}
    out, seen = [], set()
    for path in paths:
        with open(path, encoding="utf-8-sig", newline="") as f:
            for r in csv.DictReader(f):
                if (r.get("RAILROAD") or "").strip().upper() not in want:
                    continue
                try:
                    mp, lat, lon = float(r["MILEPOST"]), float(r["LAT"]), float(r["LONG"])
                except (KeyError, TypeError, ValueError):
                    continue
                key = (mp, round(lat, 5), round(lon, 5))
                if mp == int(mp) and lat and lon and key not in seen:
                    seen.add(key)
                    out.append((int(mp), lat, lon))
    return out


def pieces(points, near):
    """Pieces of track between the mileposts N and N+1, for the mileposts close to one of `near`."""
    points = [p for p in points if any(abs(p[1] - n[0]) < 0.05 and abs(p[2] - n[1]) < 0.08 for n in near)]
    by = {}
    for p in points:
        by.setdefault(p[0], []).append(p)
    out = []
    for p in points:
        for q in by.get(p[0] + 1, ()):
            if 0.5 < miles(p[1:], q[1:]) < 2:
                out.append((p, q))
    return out


def candidates(site, segs):
    """(distance in miles, milepost) of the pieces near a site, the nearest first."""
    k = math.cos(math.radians(site[0]))
    out = []
    for (n, la, lo), (_, lb, lp) in segs:
        ax, ay, bx, by = (lo - site[1]) * k, la - site[0], (lp - site[1]) * k, lb - site[0]
        dx, dy = bx - ax, by - ay
        t = max(0.0, min(1.0, -(ax * dx + ay * dy) / (dx * dx + dy * dy)))
        off = math.hypot(ax + t * dx, ay + t * dy) * 69.09
        if off <= NEAR_MI:
            # on a curve, the two distances to the mileposts are better than the straight line
            a, b = math.hypot(ax, ay), math.hypot(bx, by)
            out.append((off, n + (a / (a + b) if 0 < t < 1 else t)))
    out.sort()
    keep = []
    for c in out:
        if all(abs(c[1] - o[1]) > 0.5 for o in keep):
            keep.append(c)
    return keep


def misfit(mp_a, mp_b, dist):
    """How much two mileposts disagree with the straight distance between their sites, in miles.
    The track is longer than the straight line: up to 40% more is no misfit."""
    d = abs(mp_a - mp_b)
    return dist - d if d < dist else max(0.0, d - 1.4 * dist)


def choose(sites, cands, fixed):
    """The milepost of each site (None: not known) and the reason for each None. `sites` are
    (lat, lon) in the order of the numbers, `fixed` the mileposts that are already known."""
    n = len(sites)
    opts = [[(0.0, fixed[i])] if fixed[i] is not None else cands[i] for i in range(n)]
    idx = [i for i in range(n) if opts[i]]
    out, why = [None] * n, ["" if opts[i] else "no mileposts of this railroad near it" for i in range(n)]
    if not idx:
        return out, why

    def step(i, a, j, b):
        return min(5.0, misfit(a[1], b[1], miles(sites[i], sites[j])))

    def sweep(order):
        """Best cost of each option, from the start of `order` up to and with that option."""
        cost, prev = {}, None
        for i in order:
            for x, o in enumerate(opts[i]):
                before = 0.0 if prev is None else min(cost[prev, y] + step(prev, p, i, o) for y, p in enumerate(opts[prev]))
                cost[i, x] = before + o[0]
            prev = i
        return cost

    up, down = sweep(idx), sweep(idx[::-1])
    for i in idx:
        total = sorted((up[i, x] + down[i, x] - o[0], o[1]) for x, o in enumerate(opts[i]))
        if len(total) > 1 and total[1][0] - total[0][0] < 0.5:
            why[i] = f"two lines are possible: milepost {total[0][1]:.1f} or {total[1][1]:.1f}"
        else:
            out[i] = total[0][1]
    while True:  # take away the worst one, then look again: one wrong milepost puts its neighbors in doubt
        known = [i for i in idx if out[i] is not None]
        doubt = {}
        for k, i in enumerate(known):
            off = [misfit(out[i], out[j], miles(sites[i], sites[j])) for j in known[max(0, k - 1):k + 2] if j != i]
            if fixed[i] is None and off and min(off) > 1:
                doubt[i] = sum(off)
        if not doubt:
            break
        worst = max(doubt.values())
        for i in [i for i in doubt if doubt[i] > worst - 0.01]:  # two alone: no way to tell which one is wrong
            why[i], out[i] = f"milepost {out[i]:.1f} does not agree with the sites beside it", None
    return out, why


# ---------------------------------------------------------------- draft

def load_waysides(a):
    if a.waysides:
        with open(a.waysides, encoding="utf-8") as f:
            return json.load(f)["waysides"]
    with urllib.request.urlopen(f"{a.hub.rstrip('/')}/api/itc/waysides", timeout=60) as r:
        return json.load(r)["waysides"]


def draft(waysides, listed, points, source):
    """Rows of the import file, and one report line for each wayside of the line."""
    waysides = sorted(waysides, key=lambda w: w["wiu"])
    spot = []
    for w in waysides:
        s = listed.get(w["wiu"][:10])
        if w.get("lat") is not None and w.get("lon") is not None:
            spot.append((w["lat"], w["lon"]))
        else:
            spot.append((s["lat"], s["lon"]) if s else None)
    use = [i for i, p in enumerate(spot) if p]
    sites = [spot[i] for i in use]
    fixed = [waysides[i].get("milepost") for i in use]
    segs = pieces(points, sites)
    got, why = choose(sites, [candidates(p, segs) for p in sites], fixed)
    mps, reasons = dict(zip(use, got)), dict(zip(use, why))
    rows, report = [], []
    for i, w in enumerate(waysides):
        wiu, s = w["wiu"], listed.get(w["wiu"][:10])
        if w.get("lat") is not None and w.get("lon") is not None:
            away = f", {miles(spot[i], (s['lat'], s['lon'])):.1f} mi from the list" if s else ", not in the list"
            report.append(f"{wiu}  has a position, left out{away}")
            continue
        if not s:
            report.append(f"{wiu}  not in the list")
            continue
        known = w.get("milepost")
        if known is not None:
            mark = "~" if w.get("milepost_c") == "inferred" else ""
            mp, note = f"{mark}{known:g}", f"milepost {mark}{known:g} from the hub"
        elif mps.get(i) is not None:
            mp = f"~{mps[i]:.1f}"
            note = f"milepost {mp}"
        else:
            mp, note = "", "no milepost" + (f": {reasons[i]}" if points else "")
        rows.append({"wiu": wiu, "milepost": mp, "lat": f"{s['lat']:.6f}", "lon": f"{s['lon']:.6f}",
                     "position_source": source, "position_confidence": "inferred", "position_error_m": str(ERROR_M)})
        report.append(f"{wiu}  {note}  ({s['place']})")
    return rows, report


def cmd_draft(a):
    m = re.fullmatch(r"(\d{1,3}):(\d{1,3})", a.line)
    if not m:
        sys.exit("--line needs the numbers of the railroad and the line, for example 999:1")
    if bool(a.mileposts) != bool(a.railroad):
        sys.exit("--mileposts and --railroad belong together")
    rr, line = int(m[1]), int(m[2])
    with open(a.sites, encoding="utf-8", newline="") as f:
        listed = {r["site"]: {**r, "lat": float(r["lat"]), "lon": float(r["lon"])} for r in csv.DictReader(f, delimiter="\t")}
    ws = [w for w in load_waysides(a) if w["railroad"] == rr and w["line"] == line]
    if not ws:
        sys.exit(f"the hub has no waysides of the line {a.line}")
    points = read_mileposts(a.mileposts, a.railroad) if a.mileposts else []
    if a.mileposts and not points:
        sys.exit(f"no whole mileposts of {', '.join(a.railroad)} in these files")
    rows, report = draft(ws, listed, points, re.sub(r"[\t\r\n]+", " ", a.source).strip())
    print("\n".join(report), file=sys.stderr)
    if not rows:
        print("Nothing to add. No file is written.", file=sys.stderr)
        return
    cols = list(rows[0])
    if not a.mileposts and not any(r["milepost"] for r in rows):
        cols.remove("milepost")
    with open(a.output, "w", encoding="utf-8", newline="") as f:
        w = csv.DictWriter(f, cols, delimiter="\t", lineterminator="\n", extrasaction="ignore")
        w.writeheader()
        w.writerows(rows)
    print(f"{a.output}: {len(rows)} of {len(ws)} waysides, {sum(bool(r['milepost']) for r in rows)} with a milepost.\n"
          "This is a draft: approximately 1 in 10 positions of these lists is wrong. Compare it with train times.", file=sys.stderr)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("read", help="site lists (PDF or text) to one table")
    r.add_argument("files", nargs="+", help="the newest file goes first: it wins if a site is in two files")
    r.add_argument("-o", "--output", required=True, help="table to write (TSV)")
    r.set_defaults(run=cmd_read)
    d = sub.add_parser("draft", help="the received waysides of a line to an import file")
    d.add_argument("--sites", required=True, help="table from `read`")
    g = d.add_mutually_exclusive_group(required=True)
    g.add_argument("--hub", help="address of the hub, for example http://HUB:8080")
    g.add_argument("--waysides", help="saved answer of /api/itc/waysides")
    d.add_argument("--line", required=True, help="RAILROAD:LINE, as on the Signals page")
    d.add_argument("--mileposts", action="append", default=[], help="FRA milepost CSV, can be repeated")
    d.add_argument("--railroad", action="append", default=[], help="FRA railroad code of the mileposts, can be repeated")
    d.add_argument("--source", default="PTC-220 radio site list (FCC Schedule D)", help="text for position_source")
    d.add_argument("-o", "--output", required=True, help="import file to write (TSV)")
    d.set_defaults(run=cmd_draft)
    a = ap.parse_args(argv)
    a.run(a)
    return 0


if __name__ == "__main__":
    sys.exit(main())
