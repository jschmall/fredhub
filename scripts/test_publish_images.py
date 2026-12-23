#!/usr/bin/env python3
"""Tests of publish-images.sh with a stand-in for docker that keeps the registry in a JSON file."""
import json
import os
import pathlib
import subprocess
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "publish-images.sh"
TARGETS = ["fredd-source", "fredhub-source", "fredd", "fredhub"]
VERSION_NAMES = ["fredd:1.2.0-source", "fredhub:1.2.0-source", "fredd:1.2.0", "fredhub:1.2.0"]
LATEST = ["fredd:latest", "fredhub:latest"]
DOCKER = '''#!/usr/bin/env python3
import json, os, sys
path = os.environ["FAKE"]
state = json.load(open(path))
args = sys.argv[3:]
if args[0] == "inspect":
    ref = args[-1]
    if state["offline"]:
        sys.exit("ERROR: no route to host")
    if ref not in state["refs"]:
        sys.exit(f"ERROR: {ref}: not found")
    print(json.dumps({"manifests": [{"digest": d} for d in state["refs"][ref]]}))
else:
    name, sources = args[2], args[3:]
    if name == state["fail"]:
        sys.exit("ERROR: 500")
    state["refs"][name] = [s.split("@")[1] for s in sources]
    state["made"].append(name)
    json.dump(state, open(path, "w"))
'''


class Publish(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = pathlib.Path(folder.name)
        docker = self.dir / "docker"
        docker.write_text(DOCKER)
        docker.chmod(0o755)
        self.state = {"refs": {}, "made": [], "fail": "", "offline": False}
        self.upload("1")

    def upload(self, run):
        """Uploads of a new build: other digests for each run."""
        (self.dir / "digests").mkdir(exist_ok=True)
        for i, target in enumerate(TARGETS):
            for j, arch in enumerate(["amd64", "arm64"]):
                digest = "sha256:" + f"{run}{i}{j}".rjust(64, "0")
                (self.dir / "digests" / f"{target}-{arch}").write_text(digest + "\n")
                self.state["refs"][f"r/{target.removesuffix('-source')}@{digest}"] = [digest]

    def run_script(self, version="1.2.0", newest="1.2.0", **state):
        """Returns the exit code, the names made in this run and the output."""
        self.state.update({"made": [], "fail": "", "offline": False, **state})
        fake = self.dir / "state.json"
        fake.write_text(json.dumps(self.state))
        env = {**os.environ, "PATH": f"{self.dir}:{os.environ['PATH']}", "FAKE": str(fake), "REGISTRY": "r",
               "IMAGES": "fredd fredhub", "NEWEST": newest}
        done = subprocess.run([SCRIPT, version, self.dir / "digests"], env=env, text=True, capture_output=True)
        self.state = json.loads(fake.read_text())
        return done.returncode, [n.removeprefix("r/") for n in self.state["made"]], done.stdout + done.stderr

    def test_order(self):
        code, made, out = self.run_script()
        self.assertEqual((code, made), (0, VERSION_NAMES + LATEST), out)

    def test_missing_upload_names_nothing(self):
        digest = (self.dir / "digests/fredhub-source-arm64").read_text().strip()
        del self.state["refs"][f"r/fredhub@{digest}"]
        code, made, out = self.run_script()
        self.assertEqual((code, made), (1, []))
        self.assertIn("fredhub-source for arm64 is not in the registry", out)
        (self.dir / "digests/fredd-arm64").unlink()
        self.assertEqual(self.run_script()[:2], (1, []))

    def test_part_failure_then_again(self):
        names = VERSION_NAMES + LATEST
        for i, name in enumerate(names):
            with self.subTest(fails_at=name):
                self.state["refs"] = {k: v for k, v in self.state["refs"].items() if "@" in k}
                code, made, _ = self.run_script(fail=f"r/{name}")
                self.assertNotEqual(code, 0)
                self.assertEqual(made, names[:i])
                code, made, out = self.run_script()
                self.assertEqual(code, 0, out)
                self.assertEqual(made, names[i:] if i < 4 else LATEST)

    def test_part_failure_then_new_build(self):
        self.run_script(fail="r/fredhub:1.2.0")
        self.upload("2")
        code, made, out = self.run_script()
        self.assertEqual((code, made), (1, []))
        self.assertIn("never replaced", out)

    def test_published_version_stays(self):
        self.run_script()
        before = dict(self.state["refs"])
        self.upload("2")
        self.assertEqual(self.run_script()[:2], (1, []))
        for name, digests in before.items():
            self.assertEqual(self.state["refs"][name], digests)

    def test_registry_error_is_not_a_free_version(self):
        self.assertEqual(self.run_script(offline=True)[:2], (1, []))

    def test_older_version_does_not_become_latest(self):
        code, made, _ = self.run_script(newest="1.10.0")
        self.assertEqual((code, made), (0, VERSION_NAMES))

    def test_test_is_replaced_and_is_not_latest(self):
        names = [n.replace("1.2.0", "test") for n in VERSION_NAMES]
        self.assertEqual(self.run_script("test")[:2], (0, names))
        self.upload("2")
        self.assertEqual(self.run_script("test")[:2], (0, names))


if __name__ == "__main__":
    unittest.main()
