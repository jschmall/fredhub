// The colors of a railroad: text stays readable, colors with a meaning do not change, and the lists of codes agree.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import vm from "node:vm";
import { RAILROADS, applyRailroad } from "../static/js/railroads.js";

const url = (f) => new URL(`../static/${f}`, import.meta.url);
const read = (f) => readFileSync(url(f), "utf8");
const css = read("css/railroads.css"), first = read("js/first.js");
const codes = RAILROADS.map((r) => r[0]).filter(Boolean);

/** The tokens of each rule that starts with ":root" and has exactly this selector. */
function tokens(text, selector) {
  const out = {};
  for (const [, sel, body] of text.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/(:root[^{]*)\{([^}]*)\}/g)) {
    if (sel.trim() === selector) for (const [, k, v] of body.matchAll(/--([\w-]+):\s*([^;]+);/g)) out[k] = v.trim();
  }
  return out;
}
const base = read("css/fredhub.css");
const DARK = '[data-dark="1"]';
const look = (code, dark) => ({
  ...tokens(base, ":root"), ...(dark ? tokens(base, ":root" + DARK) : {}),
  ...tokens(css, ":root[data-railroad]"), ...(dark ? tokens(css, ":root[data-railroad]" + DARK) : {}),
  ...tokens(css, `:root[data-railroad="${code}"]`), ...(dark ? tokens(css, `:root[data-railroad="${code}"]${DARK}`) : {}),
});

/** WCAG 2 contrast of two #rrggbb colors. */
function contrast(a, b) {
  const lum = (c) => {
    assert.match(c, /^#[0-9a-f]{6}$/);
    const [r, g, bl] = [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

test("contrast formula", () => {
  assert.equal(contrast("#000000", "#ffffff"), 21);
  assert.equal(contrast("#767676", "#ffffff").toFixed(2), "4.54");
});

const PAIRS = [["on-header", "header"], ["on-side", "header"], ["group", "header"], ["on-fill", "fill"], ["on-foot", "foot"], ["accent", "bg"], ["accent", "panel"], ["accent", "panel-2"], ["accent", "accent-bg"],
  ["text", "bg"], ["text", "accent-bg"], ["muted", "bg"], ["muted", "accent-bg"],
  // the train cards (a parked train: muted on panel-2) and the Playback page: its texts, and the marks Measured and Estimated
  ["text", "panel"], ["muted", "panel"], ["muted", "panel-2"], ["passing", "panel"], ["passing", "passing-bg"]];
for (const code of codes) for (const dark of [false, true]) {
  test(`text contrast is 4.5 or more: ${code} ${dark ? "dark" : "light"}`, (t) => {
    const c = look(code, dark);
    const all = PAIRS.map(([a, b]) => [contrast(c[a], c[b]), `${a} on ${b}`]).sort((p, q) => p[0] - q[0]);
    t.diagnostic(`lowest: ${all[0][0].toFixed(2)} (${all[0][1]})`);
    for (const [v, name] of all) assert.ok(v >= 4.5, `${name}: ${v.toFixed(2)}`);
  });
}

test("the gray line of Norfolk Southern is visible on its header and on the page", () => {
  const c = look("ns", false);
  assert.ok(contrast(c.trim, c.header) >= 3 && contrast(c.trim, c.bg) >= 3);
});

test("the entry of the open page and the stripe are visible on the sidebar", () => {
  for (const code of codes) {
    const c = look(code, false);
    assert.ok(contrast(c.fill, c.header) >= 3, `${code}: fill ${contrast(c.fill, c.header).toFixed(2)}`);
    assert.notEqual(c.stripe, c.header, code);
    assert.notEqual(c.foot, c.header, code);
  }
});

test("a railroad changes only the tokens of the shell", () => {
  const allowed = new Set(["header", "on-header", "on-side", "group", "trim", "font", "fill", "on-fill", "stripe", "foot", "on-foot", "accent", "accent-bg", "bg", "text"]);
  const set = [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/[{;]\s*--([\w-]+):/g)].map((m) => m[1]);
  assert.ok(set.length > 50);
  assert.deepEqual([...new Set(set)].filter((k) => !allowed.has(k)), []);
});

test("states, receivers and the map do not use the accent, which a railroad changes", () => {
  for (const line of base.split("\n")) {
    if (/^\s*(\.state\.|path\.|\.band-head|\.ld-train|\.chip\.cov-|\.leaflet-tooltip\.band)/.test(line)) assert.ok(!line.includes("var(--accent"), line);
  }
  assert.ok(!read("js/charts.js").includes("var(--accent"));
});

test("Playback: the marks of a train do not use the accent, only its buttons and the focus do", () => {
  const rules = [...read("css/playback.css").replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => [sel.trim(), body]);
  const uses = (token) => rules.filter(([, body]) => body.includes(`var(--${token})`)).map(([sel]) => sel);
  for (const sel of uses("accent")) assert.match(sel, /^\.pb-play$|^\.pb-bar input$|:focus-visible$/);
  for (const sel of [".pb-mark.sure", ".pb-mark.est", ".pb-head i", ".pb-head.est", "path.pb-band", ".leaflet-tooltip.pb-lbl", ".pb-train path", ".pb-train .pb-tail"]) {
    assert.ok(uses("passing").includes(sel), sel);
  }
  for (const f of ["js/playback-map.js", "js/playback-model.js", "js/pages/playback.js", "js/crossings.js"]) assert.ok(!read(f).includes("--accent"), f);
});

test("the boxes of the map stay white, so their links do not take the accent of a railroad", () => {
  assert.match(base, /\n\.leaflet-popup \{[^}]*--accent: #[0-9a-f]{6};/);
});

test("each railroad has its colors, a font in the hub, and the license of the font", () => {
  assert.equal(codes.length, 7);
  for (const code of codes) {
    const light = tokens(css, `:root[data-railroad="${code}"]`), dark = tokens(css, `:root[data-railroad="${code}"]${DARK}`);
    assert.deepEqual(Object.keys(light).sort(), ["accent", "accent-bg", "fill", "font", "foot", "group", "header", "on-fill", "on-foot", "on-header", "on-side", "stripe", "trim"], code);
    // the sidebar is the same in light and dark
    assert.deepEqual(Object.keys(dark).sort(), ["accent", "accent-bg"], code);
    const file = css.match(new RegExp(`font-family: ${light.font}; src: url\\("\\.\\./(vendor/fonts/[a-z]+)\\.(woff2?)"\\)`));
    assert.ok(file, `${code}: no @font-face for ${light.font}`);
    assert.ok(existsSync(url(`${file[1]}.${file[2]}`)));
    assert.match(read(`${file[1]}-OFL.txt`), /SIL Open Font License, Version 1\.1/);
  }
  assert.ok(!/https?:|@import/.test(css), "nothing comes from another server");
});

/** Runs js/first.js as the browser does; returns data-railroad. */
function paint(search, stored) {
  const dataset = {};
  vm.runInNewContext(first, {
    URLSearchParams, location: { search }, document: { documentElement: { dataset } }, matchMedia: () => ({ matches: false }), addEventListener() {},
    localStorage: { getItem: (k) => { if (k === "fredhub-railroad" && stored instanceof Error) throw stored; return k === "fredhub-railroad" ? stored : null; } },
  });
  return dataset.railroad;
}

test("before the first paint: the saved railroad, or the look of fredhub", () => {
  for (const code of codes) assert.equal(paint("", code), code);
  for (const bad of [null, "", "UP", "up ", "dark", "constructor"]) assert.equal(paint("", bad), undefined);
  assert.equal(paint("", new Error("no storage")), undefined);
  assert.equal(paint("?railroad=ns", "up"), "ns");
  assert.equal(paint("?railroad=none", "up"), undefined);
});

test("applyRailroad sets the attribute and each list; a wrong code gives the look of fredhub", () => {
  const dataset = {}, lists = [{ value: "" }, { value: "" }];
  globalThis.document = { documentElement: { dataset }, querySelectorAll: () => lists, querySelector: () => null };
  try {
    assert.equal(applyRailroad("cn"), "cn");
    assert.equal(dataset.railroad, "cn");
    assert.deepEqual(lists.map((l) => l.value), ["cn", "cn"]);
    assert.equal(applyRailroad("xx"), "");
    assert.ok(!("railroad" in dataset));
    assert.deepEqual(lists.map((l) => l.value), ["", ""]);
  } finally { delete globalThis.document; }
});

test("the sidebar and the More sheet have the list and the notice", () => {
  const html = read("index.html");
  assert.equal(html.match(/data-railroad-pick/g).length, 2);
  assert.equal(html.match(/Not affiliated with any railroad/g).length, 2);
});
