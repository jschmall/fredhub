#!/usr/bin/env python3
"""Tests of check-changelog.py. Each test makes a small git repository in a temporary folder."""
import pathlib
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "check-changelog.py"
CARGO = '[workspace]\nmembers = ["a"]\n\n[workspace.package]\nversion = "0.2.0"\n\n[workspace.dependencies]\nx = { version = "9.9.9" }\n'
GOOD = """# Changelog

## [Unreleased]

## [0.2.0] - 2026-01-02

The second version.

### Added
- A thing.

### Fixed
- Another thing.

## [0.1.0] - 2026-01-01

The first version.

[Unreleased]: https://example.org/compare/v0.2.0...HEAD
"""


class CheckChangelog(unittest.TestCase):
    def run_check(self, changelog=GOOD, cargo=CARGO, tags=("v0.1.0", "v0.2.0")):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            (root / "CHANGELOG.md").write_text(changelog, "utf-8")
            (root / "Cargo.toml").write_text(cargo, "utf-8")
            git = ["git", "-C", d, "-c", "user.name=t", "-c", "user.email=t@example.org",
                   "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
            subprocess.run([*git, "init", "-q"], check=True)
            subprocess.run([*git, "add", "."], check=True)
            subprocess.run([*git, "commit", "-q", "-m", "x"], check=True)
            for t in tags:
                subprocess.run([*git, "tag", "-a", t, "-m", t], check=True)
            r = subprocess.run([sys.executable, str(SCRIPT), "--root", d], capture_output=True, text=True)
            return r.returncode, r.stderr

    def assert_fails(self, message, **kw):
        code, err = self.run_check(**kw)
        self.assertEqual(code, 1, err)
        self.assertIn(message, err)
        self.assertEqual(len(err.splitlines()), 1, err)

    def test_good(self):
        self.assertEqual(self.run_check(), (0, ""))

    def test_release_before_its_tag(self):
        self.assertEqual(self.run_check(tags=("v0.1.0",)), (0, ""))

    def test_other_tags_are_ignored(self):
        self.assertEqual(self.run_check(tags=("v0.1.0", "v0.2.0", "vendor-1", "test")), (0, ""))

    def test_tag_without_section(self):
        self.assert_fails("tag v0.1.5 has no section", tags=("v0.1.0", "v0.1.5", "v0.2.0"))

    def test_cargo_is_newer(self):
        self.assert_fails("Cargo.toml has version 0.3.0, but the newest section is 0.2.0",
                          cargo=CARGO.replace("0.2.0", "0.3.0"))

    def test_section_is_newer(self):
        self.assert_fails("Cargo.toml has version 0.2.0, but the newest section is 0.3.0",
                          changelog=GOOD.replace("## [0.2.0]", "## [0.3.0] - 2026-01-03\n\n## [0.2.0]"))

    def test_group_name(self):
        self.assert_fails('group "Docs" is not allowed', changelog=GOOD.replace("### Added", "### Docs"))

    def test_date_is_missing(self):
        self.assert_fails("version 0.1.0 has no date", changelog=GOOD.replace(" - 2026-01-01", ""))

    def test_date_is_not_valid(self):
        self.assert_fails("is not a date", changelog=GOOD.replace("2026-01-01", "2026-02-30"))

    def test_heading_without_brackets(self):
        self.assert_fails("is not \"[X.Y.Z] - YYYY-MM-DD\"",
                          changelog=GOOD + "\n## 0.0.9 - 2025-12-31\n")

    def test_two_sections(self):
        self.assert_fails("version 0.1.0 has two sections", changelog=GOOD + "\n## [0.1.0] - 2026-01-01\n")

    def test_unreleased_is_first(self):
        self.assert_fails("must come before all versions", changelog=GOOD + "\n## [Unreleased]\n")

    def test_no_tags(self):
        self.assert_fails("no version tags", tags=())


if __name__ == "__main__":
    unittest.main()
