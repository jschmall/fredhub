// New files on the hub (js/update.js, js/first.js), and the code of the pages (js/pages.js).
import assert from "node:assert/strict";
import { mock, test } from "node:test";
import { readFileSync } from "node:fs";
import vm from "node:vm";

mock.timers.enable({ apis: ["setTimeout", "setInterval"] }); // the modules start clocks, and node waits for them
globalThis.window = globalThis;
globalThis.addEventListener = () => {};
globalThis.localStorage = { getItem: () => null, setItem() {} };
globalThis.matchMedia = () => ({ matches: false, addEventListener() {} });
globalThis.document = { addEventListener() {}, getElementById: () => null, querySelector: () => null, querySelectorAll: () => [] };
const { checkFiles, hashOf, isOld, loadNew } = await import("../static/js/update.js");
const { PAGES } = await import("../static/js/pages.js");

const A = "0123456789abcdef", B = "fedcba9876543210";

test("a page knows the hash of its files, also below a path of a proxy", () => {
  assert.equal(hashOf(`https://hub.example.com/trains/f/${A}/js/update.js`), A);
  assert.equal(hashOf("http://127.0.0.1:8090/js/update.js"), null);
  assert.equal(isOld(A, A), false);
  assert.equal(isOld(B, A), true);
  assert.equal(isOld(undefined, A), true); // back to a hub before 0.39.0
  assert.equal(isOld(B, null), false); // scripts/ui-dev.sh
  checkFiles(B);
  assert.equal(loadNew(), false);
});

/** js/first.js in a made-up browser. */
function browser() {
  const on = {}, store = new Map(), b = { reloads: 0, now: 1e6 };
  const g = {
    URLSearchParams, JSON, String,
    Date: { now: () => b.now },
    location: { search: "", reload() { b.reloads++; } },
    localStorage: { getItem: () => null },
    sessionStorage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
    matchMedia: () => ({ matches: false }),
    document: { documentElement: { dataset: {} } },
    addEventListener: (k, f, capture) => { on[`${k}${capture ? " capture" : ""}`] = f; },
  };
  g.window = g;
  vm.runInNewContext(readFileSync(new URL("../static/js/first.js", import.meta.url), "utf8"), g);
  return Object.assign(b, { on, g });
}

test("a missing file loads the page again, once", () => {
  const b = browser();
  const fails = (tagName, rel) => b.on["error capture"]({ target: { tagName, rel } });
  fails("IMG");
  fails("LINK", "icon");
  assert.equal(b.reloads, 0);
  fails("SCRIPT");
  fails("LINK", "stylesheet");
  assert.equal(b.reloads, 1);
  assert.equal(b.g.fredhubReload(`files ${B}`), true); // a different reason
  assert.equal(b.g.fredhubReload(`files ${B}`), false);
  b.now += 600_000;
  assert.equal(b.g.fredhubReload(`files ${B}`), true);
});

test("the code of each page loads when it opens, and draws only if the page is still on screen", async () => {
  const main = readFileSync(new URL("../static/js/main.js", import.meta.url), "utf8") + readFileSync(new URL("../static/js/pages.js", import.meta.url), "utf8");
  assert.doesNotMatch(main, /^import .*"\.\/pages\//m);
  for (const [k, p] of Object.entries(PAGES)) {
    if (k === "train-lookup") continue;
    assert.ok(Object.keys(await p.load()).some((f) => f.startsWith("render")), k);
    await p.render({}, {}, { isConnected: false });
  }
});
