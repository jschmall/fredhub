#!/usr/bin/env python3
"""Tests of github-releases.py with a made-up changelog, repository and `gh`. Nothing goes to GitHub."""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "github-releases.py"
CHANGELOG = """# Changelog

## [Unreleased]

## [0.10.0] - 2026-01-03

The third version,
with a long sentence.

### Added
- A thing with
  two lines.
- Another thing.

## [0.9.0] - 2026-01-02

The second version.

## [0.1.0] - 2026-01-01

The first version.

[Unreleased]: https://example.org/compare/v0.10.0...HEAD
[0.10.0]: https://example.org/compare/v0.9.0...v0.10.0
[0.9.0]: https://example.org/compare/v0.1.0...v0.9.0
[0.1.0]: https://example.org/releases/tag/v0.1.0
"""
FAKE_GH = """#!{python}
import json, os, sys
if sys.argv[1:3] == ["release", "list"]:
    print(json.dumps([{{"tagName": t}} for t in os.environ["HAVE"].split()]))
else:
    with open(os.environ["CALLS"], "a") as f:
        f.write(json.dumps([sys.argv[1:], sys.stdin.read()]) + "\\n")
"""


class GithubReleases(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        root = pathlib.Path(self.dir.name)
        (root / "scripts").mkdir()
        (root / "bin").mkdir()
        self.script = shutil.copy(SCRIPT, root / "scripts")
        self.changelog = root / "CHANGELOG.md"
        self.changelog.write_text(CHANGELOG, "utf-8")
        gh = root / "bin" / "gh"
        gh.write_text(FAKE_GH.format(python=sys.executable))
        gh.chmod(0o755)
        self.calls = root / "calls"
        self.root = root
        git = ["git", "-C", str(root), "-c", "user.name=t", "-c", "user.email=t@example.org",
               "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
        subprocess.run([*git, "init", "-q"], check=True)
        subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "x"], check=True)
        for t in ("v0.10.0", "v0.9.0", "v0.1.0", "vendor"):
            subprocess.run([*git, "tag", "-a", t, "-m", t], check=True)

    def run_script(self, *args, have=""):
        env = {**os.environ, "PATH": f"{self.root / 'bin'}:{os.environ['PATH']}", "HAVE": have, "CALLS": str(self.calls)}
        r = subprocess.run([sys.executable, self.script, "--pause", "0", *args], env=env, capture_output=True, text=True)
        calls = [json.loads(x) for x in self.calls.read_text().splitlines()] if self.calls.exists() else []
        return r, [(argv[2], next(a for a in argv if a.startswith("--latest"))) for argv, _ in calls], calls

    def test_text(self):
        r, *_ = self.run_script("--show", "0.10.0")
        self.assertEqual(r.stdout, "Version of 2026-01-03.\n\nThe third version, with a long sentence.\n\n### Added\n"
                         "- A thing with two lines.\n- Another thing.\n\n"
                         "[All changes in the code](https://example.org/compare/v0.9.0...v0.10.0)\n")

    def test_first_version_has_no_compare_link(self):
        r, *_ = self.run_script("--show", "0.1.0")
        self.assertEqual(r.stdout, "Version of 2026-01-01.\n\nThe first version.\n")

    def test_all_from_old_to_new(self):
        r, made, calls = self.run_script("--all")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(made, [("v0.1.0", "--latest=false"), ("v0.9.0", "--latest=false"), ("v0.10.0", "--latest=true")])
        self.assertTrue(all("--verify-tag" in argv for argv, _ in calls))
        self.assertIn("The first version.", calls[0][1])

    def test_existing_releases_stay(self):
        _, made, _ = self.run_script("--all", have="v0.1.0 v0.10.0")
        self.assertEqual(made, [("v0.9.0", "--latest=false")])

    def test_one_tag(self):
        _, made, _ = self.run_script("--tag", "v0.10.0")
        self.assertEqual(made, [("v0.10.0", "--latest=true")])

    def test_one_tag_that_has_a_release(self):
        r, made, _ = self.run_script("--tag", "v0.10.0", have="v0.10.0")
        self.assertEqual((r.returncode, made), (0, []))

    def test_dry_run_makes_nothing(self):
        r, made, _ = self.run_script("--dry-run")
        self.assertEqual(made, [])
        self.assertIn("3 releases missing", r.stdout)

    def test_unknown_tag(self):
        for tag in ("v9.9.9", "vendor"):
            r, made, _ = self.run_script("--tag", tag)
            self.assertEqual((r.returncode, made), (1, []))

    def test_missing_section_stops_before_the_first_release(self):
        self.changelog.write_text(CHANGELOG.replace("## [0.10.0]", "## [0.11.0]"), "utf-8")
        r, made, _ = self.run_script("--all")
        self.assertEqual((r.returncode, made), (1, []))
        self.assertIn("v0.10.0", r.stderr)


if __name__ == "__main__":
    unittest.main()
