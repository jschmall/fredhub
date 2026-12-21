// Writes docs/glossary.html from the words of the web pages (crates/hub/static/js/words.js) and the
// terms that are only in the documentation (glossary-data.mjs).
// Usage: node scripts/js/build-glossary.mjs [--check]     --check: fail if the file is not up to date
import fs from "node:fs";
import { fileURLToPath } from "node:url";
import { esc } from "../../crates/hub/static/js/fmt.js";
import { TYPE_NAMES } from "../../crates/hub/static/js/itc-model.js";
import { TRAIN_SVG, termsHtml } from "../../crates/hub/static/js/words-model.js";
import { PAGE_WORDS, RECEIVERS, SIGNALS, rxName } from "../../crates/hub/static/js/words.js";
import { CODES, DOC_TERMS, PAGE_TEXTS, RECEIVER_MORE, STATS, STEPS } from "./glossary-data.mjs";

export const FILE = fileURLToPath(new URL("../../docs/glossary.html", import.meta.url));

const CSS = `
:root{color-scheme:light dark;--bg:light-dark(#f4f5f7,#0e1114);--panel:light-dark(#fff,#161a1f);--text:light-dark(#15191e,#e7eaee);--muted:light-dark(#5b6674,#9aa5b1);--line:light-dark(#dfe3e8,#2a3038);--accent:light-dark(#c2410c,#fb923c);
--src-eot:light-dark(#1d4ed8,#7aa7ff);--src-hot:light-dark(#0f766e,#2dd4bf);--src-dpu:light-dark(#a16207,#f5c04a);--src-itc:light-dark(#7c3aed,#b79cff);
--asp-clear:light-dark(#16a34a,#4ade80);--asp-approach:light-dark(#ca8a04,#facc15);--asp-diverging:light-dark(#0891b2,#22d3ee);--asp-restricting:light-dark(#ea580c,#fb923c);--asp-stop:light-dark(#dc2626,#f87171)}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:15px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:1080px;margin:0 auto;padding:24px 16px 60px}h1{font-size:26px;margin:0 0 8px}h2{font-size:20px;margin:36px 0 8px}section section h2,h3{font-size:16px;margin:22px 0 8px}
p{max-width:75ch;margin:0 0 10px}a{color:var(--accent)}.muted{color:var(--muted)}nav{display:flex;flex-wrap:wrap;gap:6px 16px;margin:14px 0}
.card{background:var(--panel);border:1px solid var(--line);border-radius:10px;padding:10px 14px}.draw{overflow-x:auto}.draw svg{display:block;width:100%;min-width:600px;max-width:760px}
.draw text{font-size:13px;font-weight:600;fill:var(--text)}.draw text.s{font-size:11px;font-weight:400;fill:var(--muted)}
.find{position:sticky;top:0;z-index:5;background:var(--bg);padding:8px 0}input{font:inherit;width:min(420px,100%);padding:8px 12px;border:1px solid var(--line);border-radius:8px;background:var(--panel);color:var(--text)}
dl.terms{margin:0;display:grid;grid-template-columns:repeat(auto-fill,minmax(min(340px,100%),1fr));gap:10px}.w{scroll-margin-top:70px}.w:target{border-color:var(--accent)}
dt{font-weight:650}dt small{font-weight:400;color:var(--muted);margin-left:6px}dd{margin:4px 0 0}dd.x{font-size:12.5px;color:var(--muted)}
.scroll{overflow-x:auto}table{border-collapse:collapse;width:100%}th,td{text-align:left;vertical-align:top;padding:7px 10px;border-bottom:1px solid var(--line)}th{font-size:12.5px;color:var(--muted)}td:first-child{font-weight:600}
.asp{display:inline-block;width:12px;height:12px;border-radius:50%;margin-right:8px;vertical-align:-1px;border:2px solid var(--muted)}
.asp.clear,.asp.approach,.asp.diverging,.asp.restricting,.asp.stop{border:0;background:var(--c)}.asp.clear{--c:var(--asp-clear)}.asp.approach{--c:var(--asp-approach)}.asp.diverging{--c:var(--asp-diverging)}
.asp.restricting{--c:var(--asp-restricting);border-radius:0;transform:rotate(45deg) scale(.8)}.asp.stop{--c:var(--asp-stop);border-radius:2px}.asp.unknown,.asp.none{border-style:dashed}
.rx{border-left:4px solid var(--c)}[hidden]{display:none!important}@media(max-width:600px){th,td{padding:6px}td:first-child{overflow-wrap:anywhere}}`.trim();

const SCRIPT = `
const q=document.getElementById("find"),none=document.getElementById("none");
q.addEventListener("input",()=>{const s=q.value.trim().toLowerCase();let n=0;
for(const e of document.querySelectorAll("[data-find]")){const on=!s||e.dataset.find.includes(s);e.hidden=!on;n+=on}
for(const e of document.querySelectorAll("section[data-topic]"))e.hidden=!e.querySelector("[data-find]:not([hidden])");none.hidden=n>0});`.trim();

const table = (head, rows, cls = "") => `<div class="scroll"><table${cls}><thead><tr>${head.map((h) => `<th>${esc(h)}</th>`).join("")}</tr></thead><tbody>\n${
  rows.map((r) => `<tr>${r.map((c) => `<td>${c}</td>`).join("")}</tr>`).join("\n")}\n</tbody></table></div>`;
const e = (rows) => rows.map((r) => r.map(esc));
const hex = (n) => `0x${Number(n).toString(16).padStart(2, "0")}`;

export function build() {
  const rx = Object.keys(RECEIVERS).map((k) => `<div class="card rx" style="--c:var(--src-${k})"><dt>${esc(rxName(k))}<small>${esc(RECEIVER_MORE[k][0])}</small></dt><dd>${esc(RECEIVER_MORE[k][1])}</dd></div>`).join("\n");
  const pages = Object.values(PAGE_WORDS).filter((p) => p !== PAGE_WORDS.words).map((p) => [p.name, p.text, p.old || ""]);
  const doc = Object.entries(DOC_TERMS).map(([t, rows], i) => `<section data-topic="doc${i}"><h2>${esc(t)}</h2><dl class="terms">${
    rows.map(([n, x]) => `<div class="card" data-find="${esc(`${n} ${x}`.toLowerCase())}"><dt>${esc(n)}</dt><dd>${esc(x)}</dd></div>`).join("\n")}</dl></section>`).join("\n");
  return `<!DOCTYPE html>
<!-- Made by scripts/js/build-glossary.mjs from crates/hub/static/js/words.js and scripts/js/glossary-data.mjs. Do not edit this file. -->
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>fredhub: what the words mean</title>
<style>
${CSS}
</style>
</head>
<body>
<main>
<h1>fredhub: what the words mean</h1>
<p>fredhub listens to the radio messages of trains, signals, and radio towers near a rail line. It shows which trains are near, where they go, how fast and how long they are, and what the signals show.</p>
<p class="muted">The first part explains the words of the web pages. The page "${esc(PAGE_WORDS.words.name)}" of fredhub has the same words. The second part explains the technical terms of the documentation and of the data.</p>
<nav aria-label="Sections"><a href="#train">A train and its radios</a><a href="#pages">The pages</a><a href="#signals">Signal colors</a><a href="#words">All words</a><a href="#technical">Technical terms</a><a href="#codes">Message types</a><a href="#stats">Statistics</a></nav>

<section id="train"><h2>A train and its radios</h2>
<div class="card draw">${TRAIN_SVG}</div>
<h3>The four receivers</h3>
<dl class="terms">
${rx}
</dl>
<h3>How fredhub finds a train</h3>
<ol>
${STEPS.map(([a, b]) => `<li><b>${esc(a)}</b> ${esc(b)}</li>`).join("\n")}
</ol></section>

<section id="pages"><h2>The pages</h2>
${table(["Page", "What it shows", "Old name"], e(pages))}
<h3>Other texts on the pages</h3>
${table(["Text", "Where", "What it means"], e(PAGE_TEXTS))}</section>

<section id="signals"><h2>The colors of the signals</h2>
<p>The meanings are estimates. The railroad does not publish its signal codes.</p>
${table(["Signal", "What it means"], Object.entries(SIGNALS).map(([k, s]) => [`<span class="asp ${k}"></span>${esc(s.label)}`, esc(s.text)]))}</section>

<section id="words"><h2>All words</h2>
<div class="find"><input type="search" id="find" placeholder="Find a word" aria-label="Find a word"></div>
<p id="none" class="muted" hidden>No word found.</p>
${termsHtml().replaceAll('<div class="card w"', '\n<div class="card w"').replaceAll("<section", "\n<section")}</section>

<section id="technical"><h2>Technical terms</h2>
<p>These terms are in the documentation, in the settings, or in the data for experts. The main pages do not use them.</p>
${doc}</section>

<section id="codes"><h2>Types of train-control message</h2>
<p>Each message has a type number in hex. The pages "${esc(PAGE_WORDS.itc.name)}" and "${esc(PAGE_WORDS.raw.name)}" show the number after the name. The railroads do not publish the types.</p>
${table(["Code", "Name", "What it is"], Object.entries(CODES).map(([n, x]) => [`<code>${hex(n)}</code>`, esc(TYPE_NAMES[n]), esc(x)]))}</section>

<section id="stats"><h2>Statistics of the hub</h2>
<p>These fields are in <code>/api/stats</code>. The page "${esc(PAGE_WORDS.decoders.name)}" shows the totals.</p>
${table(["Field", "What it counts"], STATS.map(([n, x]) => [`<code>${esc(n)}</code>`, esc(x)]))}</section>
</main>
<script>
${SCRIPT}
</script>
</body>
</html>
`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const html = build();
  if (process.argv.includes("--check")) {
    if (fs.readFileSync(FILE, "utf8") !== html) { console.error("docs/glossary.html is not up to date: run node scripts/js/build-glossary.mjs"); process.exit(1); }
  } else fs.writeFileSync(FILE, html);
}
