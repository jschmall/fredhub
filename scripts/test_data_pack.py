#!/usr/bin/env python3
"""Tests of data-pack.py, with made-up lines. The hub reads the same pack in crates/hub/src/pack/tests.rs."""
import contextlib
import copy
import importlib.util
import io
import json
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True  # no __pycache__ in the repository
HERE = pathlib.Path(__file__).resolve().parent
MADE = HERE.parent / "crates/hub/src/pack/made"
spec = importlib.util.spec_from_file_location("data_pack", HERE / "data-pack.py")
dp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dp)

SITES, LINES = (MADE / "waysides.tsv").read_text("utf-8"), (MADE / "lines.tsv").read_text("utf-8")
GOOD = json.loads((MADE / "pack.json").read_text("utf-8"))
ARGS = ["--license", "ODbL-1.0", "--source", "Made up for the tests", "--source", "line=Order of 12 made-up trains", "--confirmed", "name", "--revision", "3"]


def run(*args):
    """Exit code, stdout and stderr."""
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        try:
            code = dp.main([str(a) for a in args])
        except SystemExit as e:
            code = e.code
    return code, out.getvalue(), err.getvalue()


def make(sites=SITES, lines=LINES, args=ARGS):
    """Exit code, the text of the pack (None: no file), and stderr."""
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        (d / "w.tsv").write_text(sites, "utf-8")
        (d / "l.tsv").write_text(lines or "", "utf-8")
        code, _, err = run("make", "--waysides", d / "w.tsv", *(["--lines", d / "l.tsv"] if lines else []), *args, "-o", d / "p.json")
        p = d / "p.json"
        return code, p.read_text("utf-8") if p.exists() else None, err


def check(pack, *args):
    with tempfile.TemporaryDirectory() as d:
        p = pathlib.Path(d) / "p.json"
        p.write_bytes(pack if isinstance(pack, bytes) else json.dumps(pack).encode())
        code, _, err = run("check", p, *args)
        return code, err


def changed(at, value):
    p = copy.deepcopy(GOOD)
    *path, last = at
    x = p
    for k in path:
        x = x[k]
    if value is KeyError:
        del x[last]
    else:
        x[last] = value
    return p


class Make(unittest.TestCase):
    def test_the_pack_in_the_repository(self):
        """After a change of the script: write the new pack to made/pack.json, so that the Rust test reads it too."""
        code, text, err = make()
        self.assertEqual(code, 0, err)
        self.assertEqual(text, (MADE / "pack.json").read_text("utf-8"))
        self.assertIn("it can show where you live", err)
        self.assertNotIn("warning", err)
        self.assertEqual(check(GOOD), (0, ""))

    def test_values_and_evidence(self):
        s = {x["wiu"][7:10]: x for x in GOOD["sites"]}
        self.assertEqual((s["001"]["milepost"]["value"], s["001"]["milepost"]["confidence"]), (116.5, "inferred"))
        self.assertEqual(s["001"]["layout"]["confidence"], "confirmed")
        self.assertEqual(s["003"]["layout"]["confidence"], "inferred")
        self.assertEqual(s["001"]["signal_directions"]["value"], [{"n": 2, "facing": "falling"}])
        self.assertEqual(GOOD["sources"][s["001"]["position"]["source"]], "fra-crossings+osm")
        self.assertEqual(GOOD["sources"][s["003"]["position"]["source"]], "by hand")
        self.assertEqual(s["003"]["position"]["confidence"], "confirmed")
        self.assertEqual(GOOD["attribution"], ["© OpenStreetMap contributors"])
        self.assertEqual(GOOD["rising"]["confidence"], "confirmed")
        self.assertEqual(GOOD["area"], [40.05, -100.25, 40.22, -100.15])

    def test_a_milepost_with_a_tilde_is_never_confirmed(self):
        _, text, _ = make(args=ARGS + ["--confirmed", "milepost"])
        self.assertEqual([s["milepost"]["confidence"] for s in json.loads(text)["sites"]], ["confirmed", "inferred", "confirmed", "confirmed"])

    def test_the_license_and_the_sources_are_necessary(self):
        code, text, err = make(args=["--source", "x"])
        self.assertEqual((code, text), (2, None))
        self.assertIn("--license", err)
        code, text, err = make(args=["--license", "x", "--source", "milepost=y"])
        self.assertEqual((code, text), (1, None))
        self.assertIn("no source for: layout, line, name, signal_directions", err)
        code, _, err = make(args=["--license", "", "--source", "x"])
        self.assertEqual(code, 1)
        self.assertIn("license: a text is necessary", err)

    def test_what_stays_out(self):
        lines = LINES.replace("status\n", "status\tevidence\n").replace("confirmed\n", "confirmed\tseen from my house\n")
        code, text, err = make(SITES + "799900100503\t\t\t\t\t\t\t\t\t\t\t\t\n", lines)
        self.assertEqual(code, 0, err)
        self.assertNotIn("my house", text)
        self.assertIn("evidence", err)
        self.assertNotIn("799900100503", text)
        self.assertIn("1 signal sites without a value", err)

    def test_without_directions(self):
        code, text, err = make(lines=None)
        # without the equation, 118 after 116.5 and 120.3 after 119.25 are still in order
        self.assertEqual(code, 0, err)
        self.assertNotIn("rising", json.loads(text))
        self.assertIn("no directions", err)

    def test_one_line_of_many(self):
        two = SITES + "799900200103\tOther\tOther Sub\t5\t\t\t\t\t\t\t\t\t\n"
        code, _, err = make(two)
        self.assertEqual(code, 1)
        self.assertIn("999:1, 999:2. Select one with --line", err)
        code, text, _ = make(two, args=ARGS + ["--line", "999:1"])
        self.assertEqual((code, json.loads(text)), (0, GOOD))
        self.assertIn("one row for railroad 999, line 2", make(two, args=ARGS + ["--line", "999:2", "--area=40,-101,41,-100"])[2])

    def test_wrong_files(self):
        site = lambda a, b: make(SITES.replace(a, b, 1))
        for (code, text, err), want in [
            (site("116.5", "116,5"), "row 4, milepost: '116,5' is not a number"),
            (site("116.5", "nan"), "is not a number"),
            (site("\t-100.2\t", "\t\t"), "lat and lon are both necessary"),
            (site("\t1\t3\t", "\t1\t\t"), "switches and signals are both necessary"),
            (site("2=falling", "2"), "has no ="),
            (site("2=falling", "2=north"), "rising or falling"),
            (site("2=falling", "4=falling"), "from 1 to 3"),
            (site("799900100103", "79990010010"), "row 4: the column wiu"),
            (site("799900100203", "799900100103"), "it is there twice"),
            (site("\t116.5\t", "\t119.9\t"), "not in the order"),
            (site("\t40.1\t", "\t41.1\t"), None),
            (site("CP Example", "CP someone@example.org"), "looks like an email"),
            (site("fra-crossings+osm", "from 192.0.2.7"), "looks like an IP address"),
            (make(lines=LINES.replace("falling\t120", "up\t120")), "first_signal"),
            (make(lines=LINES.replace("120.5=", "120.5:")), "has no ="),
            (make(lines=LINES.replace("999\t1", "999\t2")), "it has 0"),
            (make(sites="wiu\n"), "no signal site"),
            (make(sites=""), "the file is empty"),
            (make(SITES.replace("Example Sub", "Other Sub", 1)), "--name"),
        ]:
            if want is None:  # a far position is for the reviewer: a warning
                self.assertEqual(code, 0, err)
                self.assertIn("is a position or a milepost wrong?", err)
            else:
                self.assertEqual((code, text), (1, None), err)
                self.assertIn(want, err)

    def test_an_existing_file_stays_when_the_pack_is_wrong(self):
        with tempfile.TemporaryDirectory() as d:
            p = pathlib.Path(d) / "p.json"
            p.write_text("old")
            code, _, _ = run("make", "--waysides", MADE / "waysides.tsv", "--license", "x", "-o", p)
            self.assertEqual((code, p.read_text()), (1, "old"))


class Check(unittest.TestCase):
    def test_a_wrong_pack(self):
        item = lambda v: {"value": v, "confidence": "inferred", "source": "s1"}
        first = ("sites", 0)
        for at, value, want in [
            (("format",), 2, "format"), (("format",), True, "format"), (("kind",), "codes", "kind"), (("revision",), 0, "revision"), (("revision",), 1.5, "revision"),
            (("railroad",), 998, "not on railroad 998"), (("railroad",), 1000, "from 0 to 999"), (("license",), KeyError, "missing: license"), (("license",), " ", "license"),
            (("name",), "<b>x</b>", "not allowed"), (("name",), "a\u202eb", "not allowed"), (("name",), "x" * 201, "longer than 200"),
            (("attribution",), [], "OpenStreetMap contributors must be"), (("sources", "s1"), "", "sources s1"), (("sources",), [], "sources"),
            (("area",), [40.0, -100.5, 39.0, -100.0], "area"), (("area",), [40.0, -100.5], "area"), (("area",), [40.0, -100.5, 40.11, -100.0], "not in the area"),
            (("rising", "value"), "south", "the same"), (("rising", "value"), "North", "one word"), (("rising", "source"), "s9", "list of sources"),
            (("rising", "source"), KeyError, "rising: it has no source"), (("rising", "confidence"), "sure", "confidence"), (("falling",), KeyError, "all three"),
            (("first_signal", "value"), "up", "first_signal"), (("equations", "value"), [{"back": -1, "ahead": 2}], "equations"), (("sites",), [], "no signal site"),
            ((*first, "wiu"), GOOD["sites"][1]["wiu"], "there twice"), ((*first, "wiu"), 799900100103, "12 digits"),
            ((*first, "milepost", "value"), "100", "milepost"), ((*first, "milepost", "value"), 1e9, "milepost"), ((*first, "milepost", "source"), "", "has no source"),
            ((*first, "milepost", "value"), 119.9, "not in the order"), ((*first, "position", "value"), [91, 0], "not in the area"), ((*first, "position", "error_m"), -5, "error_m"),
            ((*first, "layout", "value", "signals"), 13, "layout"), ((*first, "signal_directions"), item([{"n": 2, "facing": "rising"}] * 2), "signal 2 is there twice"),
            ((*first, "signal_directions"), item([{"n": 4, "facing": "rising"}]), "from 1 to 3"),
            (("receiver",), "x", "no field 'receiver'"), ((*first, "heard"), 12, "no field 'heard'"), ((*first, "name", "by"), "me", "no field 'by'"),
        ]:
            code, err = check(changed(at, value))
            self.assertEqual(code, 1, (at, value))
            self.assertIn(want, err, (at, value))

    def test_private_text(self):
        for text, what in [("from me@example.org", "an email"), ("hub 192.0.2.10", "an IP address"), ("fd12:3456::1", "an IP address"), ("02:00:5e:10:00:01", "a hardware"),
                           ("seen on hub.lan", "an internal host"), ("printer.home.arpa", "an internal host"), ("http://hub:8080/x", "a private web"), ("https://u:p@example.org/", "a private web"),
                           ("/home/me/x.tsv", "a path"), ("C:\\Users\\me", "a path")]:
            for at in [("sources", "s1"), ("license",), ("sites", 0, "name", "value"), ("attribution", 0)]:
                self.assertIn(f"looks like {what}", check(changed(at, text))[1], (text, at))
        for text in ["FRA crossing inventory, version 2.1.3", "https://www.openstreetmap.org/copyright", "CP Home 12.5", "Order of the codes 14/15 behind 12 trains", "fra-crossings+osm", "Mile 1.2, at 10:20"]:
            self.assertNotIn("looks like", check(changed(("sources", "s1"), text))[1], text)

    def test_the_order_of_the_mileposts(self):
        order = lambda mps, eqs=(): dp.out_of_order([(str(i), m) for i, m in enumerate(mps)], list(eqs))
        self.assertIsNone(order([1, 2, 2, 3]))
        self.assertIsNone(order([3, 2, 1]), "the numbers can go down")
        self.assertEqual(order([1, 2, 5, 4, 6]), (("2", 5), ("3", 4)))
        self.assertEqual(order([9, 2, 3, 4]), (("0", 9), ("1", 2)), "the error is in the first one")
        self.assertEqual(order([6, 5, 7, 4]), (("1", 5), ("2", 7)))
        # the numbers jump back: 118.25 to 120.5 are there twice
        self.assertIsNone(order([117, 119, 120, 118.5, 121], [(120.5, 118.25)]))
        self.assertIsNotNone(order([117, 119, 120, 118.5, 121]))
        self.assertIsNone(order([121, 118.5, 120, 119, 117], [(120.5, 118.25)]))
        self.assertIsNotNone(order([117, 119, 116, 121], [(120.5, 118.25)]))
        # a gap in the numbers
        self.assertIsNone(order([129, 132], [(130, 131.75)]))
        # not every line has its groups in order: a person can say so
        bad = changed(("sites", 0, "milepost", "value"), 119.9)
        code, err = check(bad, "--any-order")
        self.assertEqual(code, 0)
        self.assertIn("warning: mileposts are not in the order", err)
        self.assertEqual(check(bad)[0], 1)
        code, err = check({**bad, "any_order": True})
        self.assertEqual(code, 0, "the pack says so itself")
        self.assertIn("warning: mileposts are not in the order", err)
        self.assertEqual(check({**bad, "any_order": 1})[0], 1)
        # a value that is unknown is not used
        bad["sites"][0]["milepost"]["confidence"] = "unknown"
        self.assertEqual(check(bad)[0], 0)

    def test_not_a_pack(self):
        good = json.dumps(GOOD).encode()
        for data, want in [(b"", "JSON"), (b"wiu\tname\n", "JSON"), (b"[]", "not a JSON object"), (good[:-1], "JSON"), (b"\xff\xfe", "JSON"), (good.replace(b"116.5", b"NaN"), "not a number"),
                           (good.replace(b'"revision": 3', b'"revision": 3, "revision": 4'), "there twice"), (b" " * (dp.MAX_BYTES + 1), "larger than"), (b"[" * 100_000, "JSON"),
                           (json.dumps(changed(("sites",), [None, 5, {"wiu": GOOD["sites"][0]["wiu"], "name": 5}])).encode(), "12 digits")]:
            code, err = check(data)
            self.assertEqual(code, 1)
            self.assertIn(want, err)
        self.assertEqual(run("check", "/does/not/exist")[0], 1)

    def test_a_license_that_does_not_fit(self):
        code, err = check(changed(("license",), "CC0-1.0"))
        self.assertEqual(code, 0)
        self.assertIn("warning: a source names OpenStreetMap", err)


if __name__ == "__main__":
    unittest.main()
