// fredhub on the Home Screen of a phone: the manifest, the icons, and the color of the system bar.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { paintSystemBar } from "../static/js/system-bar.js";

const url = (f) => new URL(`../static/${f}`, import.meta.url);
const html = readFileSync(url("index.html"), "utf8");
const manifest = JSON.parse(readFileSync(url("manifest.webmanifest"), "utf8"));

/** Width, height and color type of a PNG file (color type 2: no transparent parts). */
function png(f) {
  const b = readFileSync(url(f));
  assert.equal(b.toString("latin1", 1, 4), "PNG", f);
  return [b.readUInt32BE(16), b.readUInt32BE(20), b[25]];
}

test("the manifest opens fredhub without the bars of the browser, also below a path of a proxy", () => {
  assert.equal(manifest.display, "standalone");
  assert.equal(manifest.start_url, "./");
  assert.equal(manifest.scope, "./");
  assert.match(html, /<link rel="manifest" href="manifest\.webmanifest" crossorigin="use-credentials">/);
});

test("the icons are PNG files of the size that the manifest gives; iOS draws transparent parts black", () => {
  for (const i of manifest.icons) assert.deepEqual(png(i.src), [...i.sizes.split("x").map(Number), 2]);
  const apple = html.match(/<link rel="apple-touch-icon" href="([^"]+)">/)[1];
  assert.deepEqual(png(apple), [180, 180, 2]);
});

test("the page uses the full screen, and the CSS keeps the bars out of the notch and the home bar", () => {
  assert.match(html, /name="viewport" content="[^"]*viewport-fit=cover/);
  const css = readFileSync(url("css/fredhub.css"), "utf8");
  for (const side of ["top", "right", "bottom", "left"]) assert.ok(css.includes(`env(safe-area-inset-${side}`), side);
});

test("the system bar gets the color of the top bar", () => {
  const metas = [{ content: "" }, { content: "" }], bar = {};
  globalThis.document = { querySelector: (s) => (s === ".mob-top" ? bar : null), querySelectorAll: () => metas };
  globalThis.getComputedStyle = (el) => ({ backgroundColor: el === bar ? "rgb(255, 204, 0)" : "" });
  try {
    paintSystemBar();
    assert.deepEqual(metas.map((m) => m.content), ["rgb(255, 204, 0)", "rgb(255, 204, 0)"]);
  } finally { delete globalThis.document; delete globalThis.getComputedStyle; }
});
