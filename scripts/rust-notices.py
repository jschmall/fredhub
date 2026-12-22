#!/usr/bin/env python3
"""Print the licence texts of the Rust libraries that a package of a Cargo workspace contains.

    scripts/rust-notices.py PACKAGE [TARGET]      # in the workspace, with the libraries already downloaded

TARGET is the Rust target that the program is compiled for. Without it: this computer.

It fails when a library names no licence. The Dockerfile runs it, and the text goes into the image.
"""
import json
import pathlib
import subprocess
import sys

NAMES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")


def out(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def main():
    root = sys.argv[1]
    target = sys.argv[2] if len(sys.argv) > 2 else next(x.split()[1] for x in out("rustc", "-vV").splitlines() if x.startswith("host:"))
    meta = json.loads(out("cargo", "metadata", "--locked", "--offline", "--format-version", "1", "--filter-platform", target))
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo, seen = [i for i, p in packages.items() if p["name"] == root and p["source"] is None], set()
    if not todo:
        sys.exit(f"no package {root} in this workspace")
    while todo:
        i = todo.pop()
        if i not in seen:
            seen.add(i)
            todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    for p in sorted((packages[i] for i in seen if packages[i]["source"]), key=lambda p: (p["name"], p["version"])):
        if not (p["license"] or p["license_file"]):
            sys.exit(f"{p['name']} {p['version']} names no licence")
        print(f"{'=' * 80}\n{p['name']} {p['version']}\nLicence: {p['license'] or p['license_file']}\n"
              f"Source: https://crates.io/crates/{p['name']}/{p['version']}\nAuthors: {', '.join(p['authors']) or '(not named)'}")
        folder = pathlib.Path(p["manifest_path"]).parent
        for f in sorted(folder.iterdir()):
            if f.is_file() and f.name.upper().startswith(NAMES):
                print(f"\n--- {f.name}\n{f.read_text('utf-8', 'replace').strip()}")
        print()
    print(f"{'=' * 80}\nThe Rust standard library, MIT or Apache-2.0\nSource: https://github.com/rust-lang/rust")
    print(out("rustc", "--version"))


if __name__ == "__main__":
    main()
