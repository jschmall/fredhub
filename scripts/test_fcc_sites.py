#!/usr/bin/env python3
"""Tests of fcc-sites.py, with made-up sites, mileposts and waysides."""
import contextlib
import csv
import importlib.util
import io
import json
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True  # no __pycache__ in the repository
HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("fcc_sites", HERE / "fcc-sites.py")
fs = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fs)

MI = 1 / 69.09  # one mile in degrees of latitude: the made-up line runs north at longitude -100

# the three forms of the lists: numbered with owner, plain, and with a minus and "W"
LIST = """                 Schedule D PTC Site Data - Region 0
#    Cell Site ID   Wayside Railroad     Lat                Lon              City     State      County
1    7999001010       W       XXXX     40-2-10.5 N    100-0-0.0 W   Hill Town        ZZ     Example
2    3999001001       B       XXXX     40-0-60.0 N    100-0-0.0 W   Hill Town        ZZ     Example
7999001020     40-04-21.0 N   100-00-00.0 W      Hilltop          ZZ     Example
7999001030   40-6-31.5 N   -100-0-0 W     Hilltop   ZZ   Example County   AMT000
7999001040   40-75-31.5 N   -100-0-0 W     Hilltop   ZZ   Example County   AMT000
                              1 of 1
"""


def lat(mp):
    return 40 + (mp - 100) * MI


def way(group, mp=None, pos=None, c=None):
    return {"wiu": f"7999001{group:03}01", "railroad": 999, "line": 1, "milepost": mp, "milepost_c": c,
            "lat": pos, "lon": None if pos is None else -100.0}


def site(group, mp, lon=-100.0):
    s = f"7999001{group:03}"
    return s, {"site": s, "lat": lat(mp), "lon": lon, "place": "Hilltop, ZZ", "file": "made up"}


LINE = [(n, lat(n), -100.0) for n in range(95, 126)]


def drafted(ways, sites, points):
    rows, report = fs.draft(ways, dict(sites), points, "made up")
    return {r["wiu"][7:10]: r for r in rows}, "\n".join(report)


class Read(unittest.TestCase):
    def test_all_three_forms(self):
        rows, bad = fs.parse_list(LIST)
        self.assertEqual([r["site"] for r in rows], ["7999001010", "3999001001", "7999001020", "7999001030"])
        self.assertAlmostEqual(rows[0]["lat"], 40 + 2 / 60 + 10.5 / 3600, 5)
        self.assertEqual([r["lon"] for r in rows], [-100.0] * 4)
        self.assertEqual(rows[0]["place"], "Hill Town, ZZ, Example")

    def test_seconds_rounded_to_60_are_read_and_75_minutes_are_reported(self):
        rows, bad = fs.parse_list(LIST)
        self.assertAlmostEqual(rows[1]["lat"], 40 + 1 / 60, 5)
        self.assertEqual(len(bad), 1)
        self.assertIn("7999001040", bad[0])


class Mileposts(unittest.TestCase):
    def test_a_milepost_is_estimated_and_marked_as_approximate(self):
        rows, _ = drafted([way(10), way(20)], [site(10, 102.5), site(20, 104.3)], LINE)
        self.assertEqual([rows[g]["milepost"] for g in ("010", "020")], ["~102.5", "~104.3"])
        self.assertEqual((rows["010"]["position_confidence"], rows["010"]["position_error_m"]), ("inferred", "1600"))

    def test_the_neighbor_sites_select_the_line_at_a_junction(self):
        other = [(n, lat(101.9), -100.0 + (n - 700.45) * MI * 1.3) for n in range(695, 706)]
        rows, _ = drafted([way(10), way(20), way(30)], [site(10, 102.0), site(20, 104.3), site(30, 106.6)], LINE + other)
        self.assertEqual(rows["010"]["milepost"], "~102.0")

    def test_two_possible_lines_give_no_milepost(self):
        twin = [(n + 300, la, -100.001) for n, la, _ in LINE]
        rows, report = drafted([way(10), way(20)], [site(10, 102.5), site(20, 104.3)], LINE + twin)
        self.assertEqual(rows["010"]["milepost"], "")
        self.assertIn("two lines are possible", report)

    def test_a_milepost_that_does_not_fit_its_neighbors_is_left_out(self):
        bad = [(500, lat(104), -100.0), (501, lat(105), -100.0)]
        points = [p for p in LINE if p[0] not in (104, 105)] + bad
        rows, report = drafted([way(g) for g in (10, 20, 30)], [site(10, 102.5), site(20, 104.5), site(30, 106.5)], points)
        self.assertEqual([rows[g]["milepost"] for g in ("010", "020", "030")], ["~102.5", "", "~106.5"])
        self.assertIn("does not agree", report)

    def test_two_sites_that_disagree_both_lose_their_milepost(self):
        points = [p for p in LINE if p[0] < 104] + [(500, lat(104), -100.0), (501, lat(105), -100.0)]
        rows, _ = drafted([way(10), way(20)], [site(10, 102.5), site(20, 104.5)], points)
        self.assertEqual([rows[g]["milepost"] for g in ("010", "020")], ["", ""])

    def test_no_mileposts_near_a_site(self):
        rows, report = drafted([way(10)], [site(10, 102.5, -99.0)], LINE)
        self.assertEqual(rows["010"]["milepost"], "")
        self.assertIn("no mileposts of this railroad near it", report)


class Draft(unittest.TestCase):
    def test_a_site_with_a_position_is_left_out(self):
        rows, report = drafted([way(10, 102.0, lat(102)), way(20)], [site(10, 103), site(20, 104.3)], LINE)
        self.assertEqual(list(rows), ["020"])
        self.assertIn("left out, 1.0 mi from the list", report)

    def test_a_known_milepost_stays_as_it_is(self):
        # an empty cell would delete it in the hub
        rows, _ = drafted([way(10, 102.75), way(20, 104, c="inferred")], [site(10, 102.5), site(20, 104.3)], [])
        self.assertEqual([rows[g]["milepost"] for g in ("010", "020")], ["102.75", "~104"])

    def test_a_site_that_is_not_in_the_list(self):
        rows, report = drafted([way(10), way(50)], [site(10, 102.5)], LINE)
        self.assertEqual(list(rows), ["010"])
        self.assertIn("799900105001  not in the list", report)


class Commands(unittest.TestCase):
    def run_main(self, *args):
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            try:
                fs.main([str(a) for a in args])
            except SystemExit as e:
                return e.code, err.getvalue()
        return 0, err.getvalue()

    def test_read_then_draft(self):
        with tempfile.TemporaryDirectory() as t:
            t = pathlib.Path(t)
            (t / "list.txt").write_text(LIST, "utf-8")
            (t / "hub.json").write_text(json.dumps({"waysides": [way(10), {**way(20), "line": 2}]}), "utf-8")
            with open(t / "mp.csv", "w", newline="", encoding="utf-8") as f:
                w = csv.writer(f)
                w.writerow(["RAILROAD", "MILEPOST", "LAT", "LONG"])
                w.writerows([["XX", n, la, lo] for n, la, lo in LINE] + [["YY", 5, 40.03, -100.0]])
            self.assertEqual(self.run_main("read", t / "list.txt", "-o", t / "sites.tsv")[0], 0)
            args = ["draft", "--sites", t / "sites.tsv", "--waysides", t / "hub.json", "-o", t / "out.tsv", "--line"]
            code, err = self.run_main(*args, "999:1", "--railroad", "xx", "--mileposts", t / "mp.csv")
            self.assertEqual(code, 0, err)
            out = (t / "out.tsv").read_text("utf-8").splitlines()
            self.assertEqual(out[0].split("\t"), ["wiu", "milepost", "lat", "lon", "position_source", "position_confidence", "position_error_m"])
            self.assertEqual(len(out), 2)
            self.assertTrue(out[1].startswith("799900101001\t~102.5\t"), out[1])
            # without mileposts there is no such column: an empty cell would delete the value in the hub
            self.assertEqual(self.run_main(*args, "999:1")[0], 0)
            self.assertNotIn("milepost\t", (t / "out.tsv").read_text("utf-8"))
            self.assertIn("no waysides of the line", self.run_main(*args, "999:7")[0])
            self.assertIn("belong together", self.run_main(*args, "999:1", "--railroad", "XX")[0])

    def test_a_file_without_sites_is_refused(self):
        with tempfile.TemporaryDirectory() as t:
            p = pathlib.Path(t) / "x.txt"
            p.write_text("nothing here\n", "utf-8")
            self.assertIn("no sites found", self.run_main("read", p, "-o", pathlib.Path(t) / "o.tsv")[0])


if __name__ == "__main__":
    unittest.main()
