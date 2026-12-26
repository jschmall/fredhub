#!/usr/bin/env python3
"""Make a rail data pack from the two files of a line, and check a pack.

    scripts/data-pack.py make --waysides waysides.tsv --lines lines.tsv --license TEXT --source TEXT -o pack.json
    scripts/data-pack.py check pack.json

The two files are those of the export (Signals, Rail information, Export a line) or of the import
(docs/line-data.md). The format of the pack is in docs/technical/data-packs.md. `make` also does
the check, and writes no file if it finds an error. The script opens no network connection.

The files do not have the source of each value, so `make` needs it: `--source TEXT` is for all values,
`--source milepost=TEXT` for one kind (name, milepost, position, layout, signal_directions, line).
A position keeps the text of its column `position_source`.

Confidence: `confirmed` only if the file says so (layout_status, position_confidence, status of the line),
or with `--confirmed name,milepost`, which is your statement for all values of that kind without `~`.
All other values are `inferred`.

The check: the rules of the import (numbers, positions in the area, a source for each value), the order of the
mileposts, no text that looks like an email or an internal address, and no field that the format does not have.
Exit code: 0 correct, 1 not correct, 2 wrong use. Python 3, standard library only.
"""
import argparse
import csv
import json
import math
import re
import sys

MAX_BYTES, MAX_SITES, MAX_SOURCES, MAX_ATTRIBUTION, MAX_EQUATIONS, MAX_TEXT = 2 * 1024 * 1024, 2000, 50, 20, 100, 200
KINDS = ("name", "milepost", "position", "layout", "signal_directions")
LINE_KINDS = ("rising", "falling", "first_signal", "equations")
CONFIDENCE = ("confirmed", "inferred", "unknown")
WAYS = ("rising", "falling")
FIELDS = {"format", "kind", "revision", "license", "attribution", "railroad", "line", "name", "area", "sources", "any_order", "sites", *LINE_KINDS}
NEEDED = ("format", "kind", "revision", "license", "railroad", "line", "name", "area", "sources", "sites")
SITE_FIELDS = {"wiu", *KINDS}
OSM = "© OpenStreetMap contributors"
# control and invisible characters, and those that change the direction of the text (as in the hub)
BAD_CHARS = re.compile("[\x00-\x1f\x7f-\x9f<>\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff]")
PRIVATE = [
    ("an email address", re.compile(r"[^\s@]+@[^\s@]+\.[^\s@]+")),
    ("an IP address", re.compile(r"(?<![\d.])(?:\d{1,3}\.){3}\d{1,3}(?![\d.])|\b(?:fe80|f[cd][0-9a-f]{2}):[0-9a-f:]+", re.I)),
    ("a hardware address", re.compile(r"\b[0-9a-f]{2}(?:[:-][0-9a-f]{2}){5}\b", re.I)),
    ("an internal host name", re.compile(r"\blocalhost\b|\b[\w-]+\.(?:local|lan|internal|intranet|localdomain|home|corp|home\.arpa)\b", re.I)),
    ("a private web address", re.compile(r"\bhttps?://(?:[^/\s]*@|[^/\s.]+(?:[:/]|$))", re.I)),
    ("a path on a computer", re.compile(r"(?:^|[\s\"'(=])(?:/(?:home|users|root|srv|mnt|tmp)/|~/|[a-z]:\\)|\bfile://", re.I)),
]


class Wrong(Exception):
    """The files or the options cannot make a pack."""


# ---------------------------------------------------------------- check

def is_number(x):
    return isinstance(x, (int, float)) and not isinstance(x, bool) and math.isfinite(x)


def is_int(x, low, high):
    return isinstance(x, int) and not isinstance(x, bool) and low <= x <= high


def miles(a, b):
    """Distance of two positions."""
    la, lb = math.radians(a[0]), math.radians(b[0])
    h = math.sin((lb - la) / 2) ** 2 + math.cos(la) * math.cos(lb) * math.sin(math.radians(b[1] - a[1]) / 2) ** 2
    return 3958.8 * 2 * math.asin(math.sqrt(min(1, h)))


def continuous(mp, equations):
    """The possible continuous mileposts, as `Line::cont` of the hub. Two when the number is there twice (back above ahead)."""
    out = {mp}
    for back, ahead in equations:
        if mp >= ahead:
            moved = {x - (ahead - back) for x in out}
            out = out | moved if mp <= back else moved
    return sorted(out)


def out_of_order(rows, equations):
    """`rows`: (wiu, milepost) in the order of the groups. The first pair that is not in order, for the direction of most pairs; None: all are."""
    first = {}
    for sign in (1, -1):
        last, first[sign] = None, None
        for i, (_, mp) in enumerate(rows):
            fits = [x for x in sorted(sign * c for c in continuous(mp, equations)) if last is None or x >= last - 1e-9]
            if not fits:
                first[sign] = (rows[i - 1], rows[i])
                break
            last = fits[0]
    if None in first.values():
        return None
    up = sum((b > a) - (b < a) for (_, a), (_, b) in zip(rows, rows[1:]))
    return first[1 if up >= 0 else -1]


class Check:
    """Errors make the pack wrong. Warnings are for the person who reviews it."""

    def __init__(self, pack, any_order=False):
        self.errors, self.warnings, self.pack, self.any_order = [], [], pack, any_order
        if not isinstance(pack, dict):
            self.errors.append("this is not a data pack: it is not a JSON object")
            return
        self.top()
        self.private("pack", pack)

    def need(self, ok, text):
        if not ok:
            self.errors.append(text)
        return bool(ok)

    def text(self, where, s):
        if self.need(isinstance(s, str) and s.strip(), f"{where}: a text is necessary"):
            self.need(len(s) <= MAX_TEXT, f"{where}: longer than {MAX_TEXT} characters")
            self.need(not BAD_CHARS.search(s), f"{where}: a character that is not allowed")

    def private(self, where, x):
        if isinstance(x, dict):
            for k, v in x.items():
                self.private(where, k)
                self.private(f"site {x['wiu']}, {k}" if "wiu" in x else k if where == "pack" else where if k == "value" else f"{where}, {k}", v)
        elif isinstance(x, list):
            for v in x:
                self.private(where, v)
        elif isinstance(x, str):
            for what, rx in PRIVATE:
                if m := rx.search(x):
                    self.errors.append(f"{where}: {m.group(0).strip()!r} looks like {what}. Remove it")

    def item(self, where, v, extra=()):
        """The parts of a value that are the same for all of them. The value if it can be examined, else None."""
        if v is None:
            return None
        if not self.need(isinstance(v, dict) and "value" in v, f"{where}: an object with value, confidence and source is necessary"):
            return None
        for k in sorted(set(v) - {"value", "confidence", "source", "error", "error_m"}):
            self.errors.append(f"{where}: the format has no field {k!r}")
        self.need(v.get("confidence") in CONFIDENCE, f"{where}: the confidence is confirmed, inferred or unknown")
        src = v.get("source")
        if self.need(isinstance(src, str) and src, f"{where}: it has no source"):
            self.need(src in self.sources, f"{where}: the source {src[:40]!r} is not in the list of sources")
        for k in ("error", "error_m"):
            if v.get(k) is not None:
                self.need(is_number(v[k]) and 0 <= v[k] <= 1e6, f"{where}: {k} is a number from 0 to 1000000")
        return v["value"]

    def milepost(self, where, x):
        return self.need(is_number(x) and 0 <= x < 10_000, f"{where}: a milepost is a number from 0 to 9999")

    def top(self):
        p, need = self.pack, self.need
        missing = [k for k in NEEDED if k not in p]
        need(isinstance(p.get("any_order", False), bool), "any_order: true or false")
        self.any_order = self.any_order or p.get("any_order") is True
        need(not missing, f"missing: {', '.join(missing)}")
        for k in sorted(set(p) - FIELDS):
            self.errors.append(f"the format has no field {k!r}")
        need(p.get("format") == 1 and is_int(p.get("format"), 1, 1), "format: this script knows only format 1")
        need(p.get("kind") == "line", "kind: a pack of a line has the kind \"line\"")
        need(is_int(p.get("revision"), 1, 2**32 - 1), "revision: a whole number from 1")
        for k in ("railroad", "line"):
            need(is_int(p.get(k), 0, 999), f"{k}: a whole number from 0 to 999")
        for k in ("name", "license"):
            self.text(k, p.get(k))
        attribution = p.get("attribution", [])
        if need(isinstance(attribution, list) and len(attribution) <= MAX_ATTRIBUTION, f"attribution: a list of at most {MAX_ATTRIBUTION} texts"):
            for a in attribution:
                self.text("attribution", a)
        self.sources = p.get("sources")
        if not need(isinstance(self.sources, dict), "sources: an object with texts"):
            self.sources = {}
        need(len(self.sources) <= MAX_SOURCES, f"sources: more than {MAX_SOURCES}")
        for k, s in self.sources.items():
            self.text("sources", k)
            self.text(f"sources {k}", s)
        a = p.get("area")
        self.area = a if need(isinstance(a, list) and len(a) == 4 and all(map(is_number, a)) and -90 <= a[0] < a[2] <= 90 and -180 <= a[1] < a[3] <= 180,
                              "area: [south, west, north, east] in degrees") else None
        self.directions()
        sites = p.get("sites")
        if need(isinstance(sites, list) and sites, "sites: the pack has no signal site"):
            need(len(sites) <= MAX_SITES, f"sites: more than {MAX_SITES}")
            self.sites(sites)
        text = json.dumps(self.sources, ensure_ascii=False).lower() if self.sources else ""
        if "osm" in text or "openstreetmap" in text:
            need(isinstance(attribution, list) and any("openstreetmap" in str(x).lower() for x in attribution),
                 "attribution: a source names OpenStreetMap, so OpenStreetMap contributors must be in the list")
            if "odbl" not in str(p.get("license")).lower():
                self.warnings.append("a source names OpenStreetMap, whose license is ODbL 1.0, and the license of the pack is a different one")

    def directions(self):
        p, need = self.pack, self.need
        v = {k: self.item(k, p.get(k)) for k in LINE_KINDS}
        for k in ("rising", "falling"):
            if v[k] is not None:
                need(isinstance(v[k], str) and re.fullmatch("[a-z]{1,20}", v[k]), f"{k}: one word in small letters, such as north")
        need(v["rising"] is None or v["rising"] != v["falling"], "rising and falling are the same")
        need(v["first_signal"] is None or v["first_signal"] in WAYS, "first_signal: rising or falling")
        there = [p.get(k) is not None for k in LINE_KINDS]
        need(all(there[:3]) or not any(there), "rising, falling and first_signal: all three are necessary, or none (then also no equations)")
        self.equations = []
        if v["equations"] is not None:
            if need(isinstance(v["equations"], list) and len(v["equations"]) <= MAX_EQUATIONS, f"equations: a list of at most {MAX_EQUATIONS}"):
                for q in v["equations"]:
                    if need(isinstance(q, dict) and set(q) == {"back", "ahead"}, "equations: back and ahead are necessary, and nothing else"):
                        if self.milepost("equations", q["back"]) & self.milepost("equations", q["ahead"]):
                            self.equations.append((q["back"], q["ahead"]))

    def sites(self, sites):
        p, need, seen, order, places = self.pack, self.need, set(), [], []
        start = f"7{p['railroad']:03}{p['line']:03}" if is_int(p.get("railroad"), 0, 999) and is_int(p.get("line"), 0, 999) else "7"
        for i, s in enumerate(sites, 1):
            w = s.get("wiu") if isinstance(s, dict) else None
            if not need(isinstance(w, str) and re.fullmatch("[0-9]{12}", w), f"site {i}: wiu is a text with 12 digits"):
                continue
            at = f"site {w}"
            need(w.startswith(start), f"{at}: it is not on railroad {p.get('railroad')}, line {p.get('line')}")
            need(w not in seen, f"{at}: it is there twice")
            seen.add(w)
            for k in sorted(set(s) - SITE_FIELDS):
                self.errors.append(f"{at}: the format has no field {k!r}")
            v = {k: self.item(f"{at}, {k}", s.get(k)) for k in KINDS}
            if not any(x is not None for x in v.values()):
                self.warnings.append(f"{at}: it has no value. It tells only that somebody heard it")
            if v["name"] is not None:
                self.text(f"{at}, name", v["name"])
            mp = v["milepost"]
            good = mp is not None and self.milepost(f"{at}, milepost", mp) and s["milepost"].get("confidence") != "unknown"
            if good:
                order.append((w, mp))
            pos = v["position"]
            if pos is not None and need(isinstance(pos, list) and len(pos) == 2 and all(map(is_number, pos)), f"{at}, position: [latitude, longitude] is necessary"):
                if self.area:
                    a = self.area
                    need(a[0] <= pos[0] <= a[2] and a[1] <= pos[1] <= a[3], f"{at}, position: it is not in the area of the pack")
                if good and s["position"].get("confidence") != "unknown":
                    err = s["position"].get("error_m")
                    places.append((w, mp, pos, err / 1609.344 if is_number(err) else 0))
            most = 12
            lay = v["layout"]
            if lay is not None and need(isinstance(lay, dict) and set(lay) == {"switches", "signals"} and is_int(lay["switches"], 0, 8) and is_int(lay["signals"], 1, 12),
                                        f"{at}, layout: at most 8 switches, and 1 to 12 signals"):
                most = lay["signals"]
            ways = v["signal_directions"]
            if ways is not None and need(isinstance(ways, list), f"{at}, signal_directions: a list is necessary"):
                numbers = set()
                for x in ways:
                    if need(isinstance(x, dict) and set(x) == {"n", "facing"} and is_int(x["n"], 1, most) and x["facing"] in WAYS,
                            f"{at}, signal_directions: a signal number from 1 to {most}, and rising or falling"):
                        need(x["n"] not in numbers, f"{at}, signal_directions: signal {x['n']} is there twice")
                        numbers.add(x["n"])
        # the group and device number in the wiu give the order along the track
        order.sort(key=lambda r: r[0][7:])
        bad = out_of_order(order, self.equations) if order else None
        if bad:
            (w1, m1), (w2, m2) = bad
            text = f"mileposts are not in the order of the group numbers: site {w1} has {m1:g}, and the next site {w2} has {m2:g}"
            (self.warnings if self.any_order else self.errors).append(text)
        places.sort(key=lambda r: r[0][7:])
        for (w1, m1, p1, e1), (w2, m2, p2, e2) in zip(places, places[1:]):
            along = max(abs(a - b) for a in continuous(m1, self.equations) for b in continuous(m2, self.equations))
            straight = miles(p1, p2)
            if straight > along * 1.05 + 0.5 + e1 + e2:
                self.warnings.append(f"sites {w1} and {w2} are {straight:.1f} miles apart, but their mileposts only {along:.1f}: is a position or a milepost wrong?")


def no_duplicates(pairs):
    out = {}
    for k, v in pairs:
        if k in out:
            raise ValueError(f"{k!r} is there twice")
        out[k] = v
    return out


def not_a_number(x):
    raise ValueError(f"{x} is not a number")


def parse(data):
    """The pack in these bytes. Raises Wrong."""
    if len(data) > MAX_BYTES:
        raise Wrong(f"the file is larger than {MAX_BYTES >> 20} MB")
    try:
        return json.loads(data.decode("utf-8-sig"), object_pairs_hook=no_duplicates, parse_constant=not_a_number)
    except (ValueError, RecursionError) as e:
        raise Wrong(f"this is not a correct JSON file: {e}") from None


# ---------------------------------------------------------------- make

def table(path):
    """The rows of a TSV file as [(line number, {column: cell})], as the import of the hub reads it."""
    try:
        with open(path, encoding="utf-8-sig") as f:
            lines = [(n, s.rstrip("\r\n")) for n, s in enumerate(f, 1) if s.strip() and not s.startswith("#")]
    except (OSError, UnicodeDecodeError) as e:
        raise Wrong(f"{path}: {e}") from None
    if not lines:
        raise Wrong(f"{path}: the file is empty")
    rows = list(csv.reader((s for _, s in lines), delimiter="\t", quoting=csv.QUOTE_NONE))
    head = [c.strip() for c in rows[0]]
    if len(set(head)) != len(head):
        raise Wrong(f"{path}: a column is there twice")
    out = []
    for (n, _), r in zip(lines[1:], rows[1:]):
        if len(r) > len(head):
            raise Wrong(f"{path}, row {n}: more cells than columns")
        out.append((n, {k: c.strip() for k, c in zip(head, r)}))
    return out


def number(where, s):
    if not re.fullmatch(r"[+-]?\d+(\.\d*)?|[+-]?\.\d+", s):
        raise Wrong(f"{where}: {s!r} is not a number")
    x = float(s)
    return int(x) if x.is_integer() else x


def whole(where, s):
    if not re.fullmatch(r"\d{1,9}", s):
        raise Wrong(f"{where}: {s!r} is not a whole number")
    return int(s)


def pairs(where, s):
    """The cell `a=b;c=d`."""
    out = []
    for part in filter(None, map(str.strip, s.split(";"))):
        a, eq, b = part.partition("=")
        if not eq:
            raise Wrong(f"{where}: {part!r} has no =")
        out.append((a.strip(), b.strip()))
    return out


class Sources:
    """The texts of the sources, with a key for each."""

    def __init__(self, options):
        self.default, self.kinds, self.keys, self.missing = None, {}, {}, set()
        for o in options:
            kind, eq, text = o.partition("=")
            if eq and kind in (*KINDS, "line"):
                self.kinds[kind] = text.strip()
            else:
                self.default = o.strip()

    def key(self, kind, text=None):
        text = text or self.kinds.get(kind) or self.default
        if not text:
            self.missing.add(kind)
            return ""
        return self.keys.setdefault(text, f"s{len(self.keys) + 1}")


def confidence(s):
    return "confirmed" if s.lower() == "confirmed" else "inferred"


def make(a):
    confirmed = {k.strip() for k in a.confirmed.split(",") if k.strip()}
    if confirmed - {"name", "milepost", "signal_directions"}:
        raise Wrong("--confirmed: name, milepost and signal_directions are possible. The files have a column for the other values")
    src = Sources(a.source)
    rows = []
    for n, r in table(a.waysides):
        w = r.get("wiu") or r.get("wiu_address") or ""
        if not re.fullmatch(r"7\d{11}", w):
            raise Wrong(f"{a.waysides}, row {n}: the column wiu needs 12 digits that start with 7")
        rows.append((n, w, r))
    lines = sorted({(int(w[1:4]), int(w[4:7])) for _, w, _ in rows})
    if a.line:
        if not re.fullmatch(r"\d{1,3}:\d{1,3}", a.line):
            raise Wrong("--line: railroad:line, for example 999:1")
        lines = [tuple(map(int, a.line.split(":")))]
    if len(lines) != 1:
        raise Wrong("the file has " + (f"the lines {', '.join(f'{r}:{x}' for r, x in lines)}. Select one with --line" if lines else "no signal site"))
    railroad, line = lines[0]
    rows = [x for x in rows if x[1][1:7] == f"{railroad:03}{line:03}"]

    sites, empty, positions, subdivisions = [], 0, [], set()
    for n, w, r in rows:
        at, site = f"{a.waysides}, row {n}", {"wiu": w}
        cell = lambda k: r.get(k) or ""
        if cell("subdivision"):
            subdivisions.add(cell("subdivision"))

        def put(kind, value, conf, text=None, **more):
            site[kind] = {"value": value, "confidence": conf, "source": src.key(kind, text), **more}

        if cell("milepost"):
            about = cell("milepost").startswith("~")
            put("milepost", number(f"{at}, milepost", cell("milepost").lstrip("~").strip()), "confirmed" if "milepost" in confirmed and not about else "inferred")
        if cell("lat") or cell("lon"):
            if not (cell("lat") and cell("lon")):
                raise Wrong(f"{at}: lat and lon are both necessary, or none")
            pos = [number(f"{at}, {k}", cell(k)) for k in ("lat", "lon")]
            positions.append(pos)
            err = {"error_m": number(f"{at}, position_error_m", cell("position_error_m"))} if cell("position_error_m") else {}
            put("position", pos, confidence(cell("position_confidence")), cell("position_source"), **err)
        if cell("name"):
            put("name", cell("name"), "confirmed" if "name" in confirmed else "inferred")
        if cell("switches") or cell("signals"):
            if not (cell("switches") and cell("signals")):
                raise Wrong(f"{at}: switches and signals are both necessary, or none")
            put("layout", {k: whole(f"{at}, {k}", cell(k)) for k in ("switches", "signals")}, confidence(cell("layout_status")))
        if cell("signal_directions"):
            d = [{"n": whole(f"{at}, signal_directions", x), "facing": y} for x, y in pairs(f"{at}, signal_directions", cell("signal_directions"))]
            put("signal_directions", d, "confirmed" if "signal_directions" in confirmed else "inferred")
        if len(site) > 1:
            sites.append(site)
        else:
            empty += 1
    sites.sort(key=lambda s: s["wiu"][7:])

    name = a.name or (subdivisions.pop() if len(subdivisions) == 1 else None)
    if not name:
        raise Wrong("the name of the line is necessary: --name" + (f" (the file has {len(subdivisions)} subdivisions)" if subdivisions else ""))
    if a.area:
        area = [number("--area", x.strip()) for x in a.area.split(",")]
    elif positions:
        # 0.05 degrees (about 3 miles) more on each side, in steps of 0.01
        lat, lon = zip(*positions)
        area = [math.floor(min(lat) * 100 - 5) / 100, math.floor(min(lon) * 100 - 5) / 100, math.ceil(max(lat) * 100 + 5) / 100, math.ceil(max(lon) * 100 + 5) / 100]
    else:
        raise Wrong("no signal site has a position, so --area SOUTH,WEST,NORTH,EAST is necessary")

    notes = []
    pack = {"format": 1, "kind": "line", "revision": a.revision, "license": a.license, "attribution": [], "railroad": railroad, "line": line,
            "name": name, "area": area, "sources": {}}
    if a.lines:
        at = [(n, r) for n, r in table(a.lines) if (r.get("railroad"), r.get("line")) != ("", "")
              and (whole(f"{a.lines}, row {n}", r.get("railroad", "")), whole(f"{a.lines}, row {n}", r.get("line", ""))) == (railroad, line)]
        if len(at) != 1:
            raise Wrong(f"{a.lines}: one row for railroad {railroad}, line {line} is necessary, and it has {len(at)}")
        n, r = at[0]
        where, item = f"{a.lines}, row {n}", lambda v: {"value": v, "confidence": confidence(r.get("status") or ""), "source": src.key("line")}
        for k in ("rising", "falling", "first_signal"):
            if not r.get(k):
                raise Wrong(f"{where}: {k} is necessary")
            pack[k] = item(r[k])
        if r.get("equations"):
            pack["equations"] = item([{"back": number(where, x), "ahead": number(where, y)} for x, y in pairs(f"{where}, equations", r["equations"])])
        if r.get("evidence"):
            notes.append("the note of the line (evidence) is not in the pack. If it is a source for others, write it with --source line=TEXT")
    else:
        notes.append("no --lines file: the pack has no directions")
    if src.missing:
        raise Wrong(f"no source for: {', '.join(sorted(src.missing))}. Write --source TEXT for all values, or for example --source {sorted(src.missing)[0]}=TEXT")
    pack["sources"] = {k: t for t, k in src.keys.items()}
    pack["attribution"] = list(dict.fromkeys(([OSM] if re.search("osm|openstreetmap", " ".join(src.keys), re.I) else []) + a.attribution))
    if a.any_order:
        pack["any_order"] = True
    pack["sites"] = sites
    if empty:
        notes.append(f"{empty} signal sites without a value are not in the pack")
    return pack, notes


def text(pack):
    """The file: one line for each site, so that a change is easy to see."""
    j = lambda x: json.dumps(x, ensure_ascii=False, allow_nan=False)
    top = [f" {j(k)}: {j(v)}" for k, v in pack.items() if k != "sites"]
    return "{\n" + ",\n".join(top) + ',\n "sites": [\n' + ",\n".join(f"  {j(s)}" for s in pack["sites"]) + "\n ]\n}\n"


# ---------------------------------------------------------------- commands

def report(c):
    for e in dict.fromkeys(c.errors):
        print(f"error: {e}", file=sys.stderr)
    for w in dict.fromkeys(c.warnings):
        print(f"warning: {w}", file=sys.stderr)
    return not c.errors


def summary(pack):
    items = [pack[k] for k in LINE_KINDS if pack.get(k)] + [s[k] for s in pack["sites"] for k in KINDS if s.get(k)]
    n = {c: sum(i["confidence"] == c for i in items) for c in CONFIDENCE}
    return (f"railroad {pack['railroad']}, line {pack['line']}, {pack['name']}, revision {pack['revision']}, license {pack['license']}: {len(pack['sites'])} signal sites, "
            + ", ".join(f"{v} {k}" for k, v in n.items() if v or k != "unknown") + " values")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("make", help="make a pack from the files of a line")
    m.add_argument("--waysides", required=True, help="the file of the signal sites (TSV)")
    m.add_argument("--lines", help="the file of the directions (TSV)")
    m.add_argument("--license", required=True, help="the license of the pack. There is no default: the person who gives the data selects it")
    m.add_argument("--source", action="append", default=[], metavar="[KIND=]TEXT", help="where the values come from (see above); can be there more than one time")
    m.add_argument("--confirmed", default="", metavar="KINDS", help="name, milepost, signal_directions: these values are confirmed")
    m.add_argument("--attribution", action="append", default=[], metavar="TEXT", help="a text that a license asks for. OpenStreetMap is added if a source names it")
    m.add_argument("--revision", type=int, default=1, help="1 for the first pack, then one more for each change")
    m.add_argument("--name", help="name of the line (default: the subdivision in the file)")
    m.add_argument("--line", metavar="RAILROAD:LINE", help="necessary if the file has more than one line")
    m.add_argument("--area", metavar="S,W,N,E", help="area of the line in degrees, as --area=40.0,-100.5,40.4,-100.0 (default: around the positions)")
    m.add_argument("-o", "--out", required=True, help="the pack (JSON)")
    c = sub.add_parser("check", help="check a pack")
    c.add_argument("pack")
    for p in (m, c):
        p.add_argument("--any-order", action="store_true", help="mileposts that are not in the order of the group numbers are only a warning. The pack says so, and fredhub accepts it")
    a = ap.parse_args(argv)
    try:
        if a.cmd == "make":
            pack, notes = make(a)
            data = text(pack).encode()
        else:
            try:
                with open(a.pack, "rb") as f:
                    data = f.read(MAX_BYTES + 1)
            except OSError as e:
                raise Wrong(str(e)) from None
            notes = []
        pack = parse(data)
    except Wrong as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    for n in notes:
        print(f"note: {n}", file=sys.stderr)
    if not report(Check(pack, a.any_order)):
        print("The pack is not correct." + (" No file was written." if a.cmd == "make" else ""), file=sys.stderr)
        return 1
    if a.cmd == "make":
        with open(a.out, "wb") as f:
            f.write(data)
        print("Read the file before you give it to someone. The line passes near your receiver, so it can show where you live.", file=sys.stderr)
    print(f"correct: {summary(pack)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
