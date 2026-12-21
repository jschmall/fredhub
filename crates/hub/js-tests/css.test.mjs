// Classes the map code sets must have rules in fredhub.css (#4: the ITC base symbols lost theirs
// when legacy.css went in 0.20.0 and drew black).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../static/css/fredhub.css", import.meta.url), "utf8");

test("map classes have CSS rules", () => {
  for (const sel of [".beacon ", ".beacon .disc", ".beacon-fit", ".beacon .ring", "@keyframes sonar", ".mapnote", ".tiles-dark"]) {
    assert.ok(css.includes(sel), `fredhub.css has no rule for ${sel}`);
  }
});
