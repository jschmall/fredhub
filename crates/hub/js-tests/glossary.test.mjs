import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { FILE, build } from "../../../scripts/js/build-glossary.mjs";
import * as G from "../../../scripts/js/glossary-data.mjs";
import { TYPE_NAMES } from "../static/js/itc-model.js";
import { WORDS } from "../static/js/words.js";

test("docs/glossary.html agrees with the words of the web pages", () => {
  assert.ok(fs.readFileSync(FILE, "utf8") === build(), "run: node scripts/js/build-glossary.mjs");
});

test("each message type and each receiver has a text", () => {
  assert.deepEqual(Object.keys(G.CODES), Object.keys(TYPE_NAMES));
  assert.deepEqual(Object.keys(G.RECEIVER_MORE), ["eot", "hot", "dpu", "itc"]);
});

test("the documentation terms are not in words.js too, and follow the language rules", () => {
  const names = new Set(Object.values(WORDS).map((w) => w.name.toLowerCase()));
  for (const [n] of Object.values(G.DOC_TERMS).flat()) assert.ok(!names.has(n.toLowerCase()), `${n}: also in words.js`);
  const texts = [...G.STEPS.flat(), ...Object.values(G.RECEIVER_MORE).map((x) => x[1]), ...G.PAGE_TEXTS.map((x) => x[2]),
    ...Object.values(G.DOC_TERMS).flat().map((x) => x[1]), ...Object.values(G.CODES), ...G.STATS.map((x) => x[1])];
  for (const t of texts) {
    assert.match(t, /\.$/, t);
    assert.doesNotMatch(t, /\b\w+n['’]t\b|\b(?:it|that|there|what)['’]s\b/i, t);
    for (const s of t.split(/(?<=[.?!:])\s+(?=[A-Zf])/)) assert.ok(s.split(/\s+/).filter((w) => /\w/.test(w)).length <= 25, s);
  }
});
