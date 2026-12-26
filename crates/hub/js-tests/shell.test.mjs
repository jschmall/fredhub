// The version of the hub shows in the sidebar (desktop) and in the "More" sheet (phone). The "Map off" chip.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { renderConn, renderSources, renderVersion, setActive } from "../static/js/shell.js";
import { fromConfig } from "../static/js/sources.js";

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

test("the chip \"Map off\" does not show on Playback, which has a map of its own", () => {
  const chip = { textContent: "" };
  globalThis.document = { querySelectorAll: (sel) => (sel === "[data-mode-chip]" ? [chip] : []), getElementById: () => ({}), body: { dataset: {} } };
  const now = Date.now(), on = { live: true, last_ms: now };
  const state = (hot) => fromConfig({ now_ms: now, source_live_ms: 300000, sources: { eot: on, itc: on, ...(hot ? { hot: on } : {}) } }, now);
  try {
    setActive("live");
    renderSources(state(false));
    assert.equal(chip.textContent, "Map off");
    setActive("playback");
    assert.equal(chip.textContent, "");
    renderSources(state(false)); // the next look at the receivers does not bring it back
    assert.equal(chip.textContent, "");
    setActive("trains");
    assert.equal(chip.textContent, "Map off");
    renderSources(state(true));
    assert.equal(chip.textContent, "");
  } finally { delete globalThis.document; }
});

test("without a connection the status says so, not that the receivers are on", () => {
  const top = { innerHTML: "" };
  globalThis.document = { querySelectorAll: (sel) => (sel === "[data-srcs]" ? [top] : []), getElementById: () => ({}), body: { dataset: {} } };
  const now = Date.now(), on = { live: true, last_ms: now };
  try {
    renderSources(fromConfig({ now_ms: now, source_live_ms: 300000, sources: { eot: on, itc: on, hot: on } }, now));
    assert.match(top.innerHTML, /All receivers are on/);
    renderConn(false);
    assert.match(top.innerHTML, /class="src down".*>No connection</);
    renderConn(true);
    assert.match(top.innerHTML, /All receivers are on/);
  } finally { delete globalThis.document; }
});
