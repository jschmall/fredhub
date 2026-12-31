// Classes the map code sets must have rules in fredhub.css (#4: the ITC base symbols lost theirs
// when legacy.css went in 0.20.0 and drew black).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../static/css/fredhub.css", import.meta.url), "utf8");

test("map classes have CSS rules", () => {
  for (const sel of [".beacon ", ".beacon .disc", ".beacon-fit", ".map-home", ".beacon .ring", "@keyframes sonar", ".mapnote", ".tiles-dark"]) {
    assert.ok(css.includes(sel), `fredhub.css has no rule for ${sel}`);
  }
});

test("the labels in the boxes of the map are readable on white, in dark mode too", () => {
  const rule = css.match(/\n\.leaflet-popup \{([^}]*)\}/)[1];
  const lum = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255)
    .map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)).reduce((a, c, i) => a + c * [0.2126, 0.7152, 0.0722][i], 0);
  for (const v of ["text", "muted", "faint"]) {
    const color = rule.match(new RegExp(`--${v}: (#[0-9a-f]{6})`))[1];
    assert.ok(1.05 / (lum(color) + 0.05) >= 4.5, `${v} ${color}`);
  }
});

// js/map.js parks the map at the end of the document with this class. On a phone #mapbox has a height on
// every page, so without this rule the map shows below the other pages.
test("the parked map does not show on other pages", () => {
  assert.match(css, /#mapbox\.hidden \{[^}]*display: none/);
});
