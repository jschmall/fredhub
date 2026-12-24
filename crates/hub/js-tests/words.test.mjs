import { test } from "node:test";
import assert from "node:assert/strict";
import * as W from "../static/js/words.js";
import { REASONS } from "../static/js/fmt.js";
import { wordsHtml, termHtml } from "../static/js/words-model.js";
import { literals, readable, uiText } from "./ui-text.mjs";

// The language rules of the web pages (docs/technical/web-ui.md, "Words"). The first list has the terms
// of the versions before 0.25.0 that must not come back. The technical names stay in words.js
// (`tech`, `old`), on the technical pages, and after the plain name.
const RETIRED = [
  /\bwaysides?\b/i, /\bWIUs?\b(?!\))/, /\bmileposts?\b/i, /\bMP \d/, /\broad numbers?\b/i, /\bblock.clear/i, /\baspects?\b/i,
  /\bhead.end\b/i, /\bhead (?:at|passe[sd])\b/i, /\bEOT (?:units?|frames?|closest)\b/, /\bHOT (?:commands?|frames?|poll)/, /\bpoll(?:ing|s|ed)\b/i,
  /\bDPU (?:units?|trains?|messages?|only)\b/, /\bdistributed power\b/i, /\bdecoders?\b/i, /\bnot live\b/i, /\blive tail\b/i, /\bhandovers?\b/i,
  /\bbase (?:station|timing|ID)s?\b(?!\))/i, /\bbeacons?\b(?!\))/i, /\bbrake pipe\b/i, /\bthrottle\b/i, /\bdoppler\b/i, /\bpassages?\b/i,
  /\bgate duty\b/i, /\bCRC\b/, /\bBCH\b/, /\bgr[ae]yed\b/i, /\bLoading\b/, /\bambiguous joins?\b/i, /\bApproaching\b/, /\bPassing now\b/, /\bLeaving\b/,
  /\bProceed\b/, /\bRestricting\b/, /\binferred\b/i, /\bprobable\b/i, /\butili[sz]ation\b/i, /\brealtime\b/i, /\boverflows\b/i, /\bprobes?\b/i,
  /\bpackets?\b/i, /\bframes?\b/i, /\bin range\b/i, /\bmi out\b/, /\bcentre\b/, /\bcolour/i, /\bCPU\b/,
];
const CONTRACTION = /\b(?:\w+n['’]t|(?:it|that|there|what|who|where|he|she|let)['’]s|\w+['’](?:re|ve|ll|d|m))\b/i;

/** Texts that are data or names, not language: API values and technical names. */
const isData = (x) => x.file === "js/words.js" ? false : /^(?:[a-z]+(?:[_ -][a-z]+)*)$/.test(x.text) && !/ .* /.test(x.text);
const texts = uiText().filter((x) => !isData(x));
const at = (x) => `${x.file}:${x.line}: ${x.text}`;
const sentences = (t) => t.split(/(?<=[.?!:])\s+(?=[A-Z\u0001f])/);
const wordCount = (s) => s.split(/\s+/).filter((w) => /[\w\u0001]/.test(w)).length;

test("the text scanner finds text in strings, templates, and attributes, and skips code", () => {
  const src = 'const a = "One text."; // "not this"\nconst b = `<b title="Two words">Three ${x ? "four five" : ""} six</b>`; const r = /"no"/g;';
  assert.deepEqual(literals(src).map((l) => l.text), ["One text.", "four five", "", '<b title="Two words">Three \u0001 six</b>']);
  assert.deepEqual(readable('<b title="Two words">Three</b><p>Four</p>'), ["Two words", "Three", "Four"]);
  assert.ok(texts.length > 700, `only ${texts.length} texts found`);
});

test("no retired term is in a text of the pages", () => {
  // words.js has the old names on purpose: only its `name`, `text`, and `more` are checked below
  const bad = texts.filter((x) => x.file !== "js/words.js").flatMap((x) => RETIRED.filter((re) => re.test(x.text)).map((re) => `${at(x)}  [${re}]`));
  assert.deepEqual(bad, []);
});

test("no contractions, and no sentence of more than 25 words", () => {
  assert.deepEqual(texts.filter((x) => CONTRACTION.test(x.text)).map(at), []);
  assert.deepEqual(texts.flatMap((x) => sentences(x.text).filter((s) => wordCount(s) > 25).map((s) => `${x.file}:${x.line}: ${s}`)), []);
});

test("each term is complete and follows the rules", () => {
  const names = new Map();
  for (const [k, w] of Object.entries(W.WORDS)) {
    assert.ok(W.TOPICS[w.topic], `${k}: topic`);
    assert.ok(w.name && w.text && w.pages, `${k}: name, text, pages`);
    assert.ok(!names.has(w.name.toLowerCase()), `${k}: the same name as ${names.get(w.name.toLowerCase())}`);
    names.set(w.name.toLowerCase(), k);
    for (const t of [w.name, w.text, w.more].filter(Boolean)) {
      for (const re of RETIRED) assert.doesNotMatch(t, re, `${k}: ${t}`);
      assert.doesNotMatch(t, CONTRACTION, k);
      for (const s of sentences(t)) assert.ok(wordCount(s) <= 25, `${k}: ${s}`);
    }
    for (const p of w.pages.split(", ")) assert.ok(p === "All pages" || Object.values(W.PAGE_WORDS).some((x) => x.name === p), `${k}: no page with the name ${p}`);
  }
  for (const [k, t] of Object.entries(REASONS)) assert.match(t, /^[A-Zf].*\.$/, k);
});

test("the words page has every term, page, receiver, and signal", () => {
  const h = wordsHtml();
  for (const k of Object.keys(W.WORDS)) assert.ok(h.includes(`id="word-${k}"`), k);
  for (const p of Object.values(W.PAGE_WORDS).filter((x) => x.name !== W.PAGE_WORDS.words.name)) assert.ok(h.includes(p.name), p.name);
  for (const s of Object.values(W.SIGNALS)) assert.ok(h.includes(s.label), s.label);
  assert.match(termHtml("rear-device"), /Rear device<small>EOT, end-of-train device, FRED<\/small>/);
});

test("signals, counts, and power in words", () => {
  assert.equal(W.signalLabel("middle"), "Caution");
  assert.equal(W.signalLabel("diverging clear"), "Other track");
  assert.equal(W.signalLabel(null), "Unknown");
  assert.equal(W.count(1, "switch", "switches"), "1 switch");
  assert.equal(W.count(2300, "message"), "2,300 messages");
  assert.equal(W.powerText("N6"), "power level 6 of 8");
  assert.equal(W.trainPhrase({ value: "south" }), "Southbound train");
  assert.equal(W.trainPhrase({ value: null, towards: { wiu: "799900204003", name: "CP Hilltop" } }), "Train towards CP Hilltop");
  assert.equal(W.towards({ value: null, towards: { wiu: "799900204003", name: "intermediate" } }), "towards site 799900204003");
  assert.equal(W.towards({ value: "south", towards: { wiu: "799900204003", name: null } }), "", "imported names win");
  assert.equal(W.trainPhrase(null), "Train, direction unknown");
});
