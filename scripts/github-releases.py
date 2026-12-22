#!/usr/bin/env python3
"""Make the GitHub releases of the version tags, with the text of CHANGELOG.md. .github/workflows/releases.yml runs it.

    scripts/github-releases.py --show 0.25.0     # print the text of one release
    scripts/github-releases.py --dry-run         # list the releases that are missing (needs gh, reads only)
    scripts/github-releases.py --tag v0.26.0     # make the release of one tag
    scripts/github-releases.py --all             # make every missing release, from old to new

A release that exists stays as it is. Only the highest version is marked as "latest".
"""
import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
TAG = re.compile(r"v(\d+)\.(\d+)\.(\d+)")


def number(tag):
    return tuple(int(x) for x in TAG.fullmatch(tag).groups())


def unwrap(text):
    """One line for each paragraph and entry: GitHub shows a line break in a release as a new line."""
    out = []
    for line in text.strip().splitlines():
        new = not line.strip() or not out or not out[-1] or line.startswith(("- ", "#")) or out[-1].startswith("#")
        if new:
            out.append(line.strip())
        else:
            out[-1] += " " + line.strip()
    return "\n".join(out)


def notes(changelog, version):
    """The text of one release: date, section and compare link. None if the version has no section."""
    v = re.escape(version)
    m = re.search(rf"^## \[{v}\] - (\S+)\n(.*?)(?=^## |^\[[^\]]+\]: |\Z)", changelog, re.M | re.S)
    if not m:
        return None
    link = re.search(rf"^\[{v}\]: (\S+/compare/\S+)$", changelog, re.M)
    text = f"Version of {m[1]}.\n\n{unwrap(m[2])}\n"
    return text + (f"\n[All changes in the code]({link[1]})\n" if link else "")


def run(*cmd, **kw):
    return subprocess.run(cmd, check=True, text=True, stdout=subprocess.PIPE, cwd=ROOT, **kw).stdout


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    what = ap.add_mutually_exclusive_group(required=True)
    what.add_argument("--show", metavar="X.Y.Z")
    what.add_argument("--dry-run", action="store_true")
    what.add_argument("--tag")
    what.add_argument("--all", action="store_true")
    ap.add_argument("--changelog", type=pathlib.Path, default=ROOT / "CHANGELOG.md")
    ap.add_argument("--pause", type=float, default=3, help="seconds between two releases (GitHub limits the speed)")
    args = ap.parse_args()
    changelog = args.changelog.read_text("utf-8")

    if args.show:
        text = notes(changelog, args.show)
        if text is None:
            sys.exit(f"{args.show} has no section in the changelog")
        print(text, end="")
        return

    tags = sorted((t for t in run("git", "tag", "--list", "v*").split() if TAG.fullmatch(t)), key=number)
    if args.tag and args.tag not in tags:
        sys.exit(f"{args.tag} is not a version tag of this repository")
    repo = ["--repo", os.environ.get("GITHUB_REPOSITORY", "jschmall/fredhub")]
    have = {r["tagName"] for r in json.loads(run("gh", "release", "list", *repo, "--limit", "1000", "--json", "tagName"))}
    todo = [t for t in ([args.tag] if args.tag else tags) if t not in have]
    texts = {t: notes(changelog, t[1:]) for t in todo}
    if missing := [t for t, text in texts.items() if text is None]:
        sys.exit(f"no section in the changelog: {', '.join(missing)}")  # before the first release is made
    for i, t in enumerate(todo):
        latest = t == tags[-1]
        print(f"{t}{' (latest)' if latest else ''}{': missing' if args.dry_run else ''}", flush=True)
        if args.dry_run:
            continue
        if i:
            time.sleep(args.pause)
        run("gh", "release", "create", t, *repo, "--verify-tag", "--title", t,
            f"--latest={'true' if latest else 'false'}", "--notes-file", "-", input=texts[t])
    print(f"{len(todo)} releases {'missing' if args.dry_run else 'made'}, {len(have)} exist already")


if __name__ == "__main__":
    main()
