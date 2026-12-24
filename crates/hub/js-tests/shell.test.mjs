// The version of the hub shows in the sidebar (desktop) and in the "More" sheet (phone).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { renderVersion } from "../static/js/shell.js";

const read = (f) => readFileSync(new URL(`../static/${f}`, import.meta.url), "utf8");

test("the sidebar and the More sheet have a place for the version", () => {
  const html = read("index.html");
  const [side, sheet] = [html.indexOf('class="side"'), html.indexOf('class="more-sheet"')];
  assert.match(html.slice(side, html.indexOf("</aside>", side)), / data-ver>/);
  assert.match(html.slice(sheet, html.indexOf('id="tabbar"', sheet)), / data-ver>/);
  // without a version the empty element must not leave a gap in the sheet
  assert.ok(read("css/fredhub.css").includes(".more-sheet [data-ver]:empty { display: none; }"));
});

test("renderVersion fills every place, and clears it without a version", () => {
  const els = [{ textContent: "" }, { textContent: "" }];
  globalThis.document = { querySelectorAll: (sel) => (sel === "[data-ver]" ? els : []) };
  try {
    renderVersion("1.2.3");
    assert.deepEqual(els.map((e) => e.textContent), ["v1.2.3", "v1.2.3"]);
    renderVersion(undefined);
    assert.deepEqual(els.map((e) => e.textContent), ["", ""]);
  } finally { delete globalThis.document; }
});
