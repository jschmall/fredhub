#!/usr/bin/env python3
"""Check CHANGELOG.md against the version tags and Cargo.toml. The rules are in docs/development.md, "Changelog".

    scripts/check-changelog.py            # this repository
    scripts/check-changelog.py --root DIR

It fails when a version tag has no section, when the newest section and Cargo.toml do not agree, when a group name is
not allowed, or when a version has no valid date. A newest section without a tag is correct: the tag comes last.
It needs the git tags: in a shallow clone, run `git fetch --tags` first.
"""
import argparse
import datetime
import pathlib
import re
import subprocess
import sys

GROUPS = ("Added", "Changed", "Deprecated", "Removed", "Fixed", "Security")
VERSION = r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?"
TAG = re.compile(rf"v({VERSION})")
SECTION = re.compile(rf"\[({VERSION})\](?: - (\S+))?")


def parse(text):
    """The versions of the changelog in file order, and the errors in its headings."""
    versions, errors = [], []
    for n, line in enumerate(text.splitlines(), 1):
        if line.startswith("### "):
            group = line[4:].strip()
            if group not in GROUPS:
                errors.append(f"line {n}: group \"{group}\" is not allowed (use {', '.join(GROUPS)})")
        elif line.startswith("## "):
            title = line[3:].strip()
            if title in ("Unreleased", "[Unreleased]"):
                if versions:
                    errors.append(f"line {n}: \"Unreleased\" must come before all versions")
                continue
            m = SECTION.fullmatch(title)
            if not m:
                errors.append(f"line {n}: \"{title}\" is not \"[X.Y.Z] - YYYY-MM-DD\"")
                continue
            version, date = m.groups()
            if version in versions:
                errors.append(f"line {n}: version {version} has two sections")
            versions.append(version)
            if date is None:
                errors.append(f"line {n}: version {version} has no date")
            elif not valid_date(date):
                errors.append(f"line {n}: version {version}: \"{date}\" is not a date (YYYY-MM-DD)")
    return versions, errors


def valid_date(text):
    try:
        return datetime.date.fromisoformat(text).isoformat() == text
    except ValueError:
        return False


def cargo_version(text):
    """`version` of [workspace.package] or [package] in the root Cargo.toml."""
    table = ""
    for line in text.splitlines():
        if m := re.match(r"\s*\[([^\[\]]+)\]", line):
            table = m[1].strip()
        elif table in ("workspace.package", "package") and (m := re.match(r'\s*version\s*=\s*"([^"]+)"', line)):
            return m[1]
    return None


def check(changelog, cargo, tags):
    versions, errors = parse(changelog)
    tagged = [m[1] for t in tags if (m := TAG.fullmatch(t))]
    if not tagged:
        errors.append("this clone has no version tags: run `git fetch --tags`")
    errors += [f"tag v{v} has no section" for v in tagged if v not in versions]
    want = cargo_version(cargo)
    newest = versions[0] if versions else None
    if want is None:
        errors.append("Cargo.toml has no version")
    elif newest != want:
        errors.append(f"Cargo.toml has version {want}, but the newest section is {newest or 'missing'}")
    return errors


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parent.parent)
    root = ap.parse_args().root
    tags = subprocess.run(["git", "-C", str(root), "tag", "--list", "v*", "--sort=v:refname"],
                          check=True, capture_output=True, text=True).stdout.split()
    errors = check((root / "CHANGELOG.md").read_text("utf-8"), (root / "Cargo.toml").read_text("utf-8"), tags)
    for e in errors:
        print(f"CHANGELOG: {e}", file=sys.stderr)
    if errors:
        return 1
    print(f"CHANGELOG: correct, {len(tags)} version tags")
    return 0


if __name__ == "__main__":
    sys.exit(main())
