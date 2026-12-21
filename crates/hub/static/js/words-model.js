// HTML of the page "What do these words mean?" from words.js. Pure: no DOM, testable with node.
// scripts/js/build-glossary.mjs uses the same parts for docs/glossary.html.

import { esc } from "./fmt.js";
import { PAGE_WORDS, RECEIVERS, SIGNALS, TOPICS, WORDS, cap } from "./words.js";

/** A train with the devices that fredhub hears. The colors are the source colors of the pages. */
export const TRAIN_SVG = `<svg viewBox="0 0 660 258" role="img" aria-label="A freight train. It has a front device in the lead locomotive, a remote locomotive in the middle and a rear device on the last car. A signal and a radio tower are next to the track.">
<line x1="10" y1="210" x2="630" y2="210" stroke="currentColor" stroke-width="3" opacity=".5"/>
<rect x="40" y="168" width="78" height="38" rx="5" fill="var(--src-hot)"/><rect x="96" y="158" width="22" height="14" rx="2" fill="var(--src-hot)"/>
<circle cx="56" cy="210" r="6" fill="currentColor"/><circle cx="102" cy="210" r="6" fill="currentColor"/>
<text x="40" y="232">Lead locomotive</text><text class="s" x="40" y="247">with the front device (HOT)</text>
<g fill="currentColor" opacity=".28"><rect x="124" y="176" width="60" height="30" rx="3"/><rect x="190" y="176" width="60" height="30" rx="3"/><rect x="342" y="176" width="60" height="30" rx="3"/><rect x="408" y="176" width="60" height="30" rx="3"/><rect x="474" y="176" width="60" height="30" rx="3"/><rect x="540" y="176" width="54" height="30" rx="3"/></g>
<rect x="256" y="168" width="80" height="38" rx="5" fill="var(--src-dpu)"/>
<text x="236" y="232">Remote locomotive (DPU)</text><text class="s" x="236" y="247">The lead locomotive controls it.</text>
<rect x="594" y="180" width="12" height="20" rx="2" fill="var(--src-eot)"/><circle cx="600" cy="174" r="4" fill="var(--asp-stop)"/>
<text x="484" y="232">Rear device (EOT)</text><text class="s" x="484" y="247">on the last car</text>
<g fill="none" stroke-width="2"><path d="M107 150a14 14 0 0 1 0-20M113 154a22 22 0 0 1 0-28" stroke="var(--src-hot)"/><path d="M290 160a14 14 0 0 1 0-20M296 164a22 22 0 0 1 0-28" stroke="var(--src-dpu)"/><path d="M596 166a14 14 0 0 0 0-20M602 170a22 22 0 0 0 0-28" stroke="var(--src-eot)"/></g>
<rect x="216" y="86" width="5" height="88" fill="currentColor" opacity=".6"/><rect x="208" y="70" width="21" height="34" rx="4" fill="#222"/><circle cx="218.5" cy="80" r="5" fill="var(--asp-stop)"/><circle cx="218.5" cy="94" r="5" fill="#444"/>
<path d="M238 76a14 14 0 0 1 0 20M244 70a22 22 0 0 1 0 32" fill="none" stroke="var(--src-itc)" stroke-width="2"/><text x="104" y="44">Signal site</text><text class="s" x="104" y="60">Its radio tells what the signals show.</text>
<path d="M430 40l-18 120h36z" fill="none" stroke="var(--src-itc)" stroke-width="3"/><circle cx="430" cy="36" r="5" fill="var(--src-itc)"/>
<path d="M444 30a18 18 0 0 1 0 14M452 24a28 28 0 0 1 0 26" fill="none" stroke="var(--src-itc)" stroke-width="2"/>
<text x="468" y="60">Radio tower</text><text class="s" x="468" y="76">sends messages to trains</text>
</svg>`;

const RX_TEXT = {
  eot: "It hears the rear device on the last car.", hot: "It hears the front device in the locomotive.",
  dpu: "It hears the radio between the lead locomotive and the remote locomotives.",
  itc: "It hears signals, locomotives and radio towers.",
};

/** One term as a card. */
export function termHtml(key, w = WORDS[key]) {
  const line = [w.old && `Old name: ${esc(w.old)}`, w.pages && `Pages: ${esc(w.pages)}`].filter(Boolean).join(" · ");
  return `<div class="card w" id="word-${esc(key)}" data-find="${esc([w.name, w.tech, w.old, w.text, w.more].filter(Boolean).join(" ").toLowerCase())}">`
    + `<dt>${esc(cap(w.name))}${w.tech ? `<small>${esc(w.tech)}</small>` : ""}</dt><dd>${esc(w.text)}${w.more ? ` ${esc(w.more)}` : ""}</dd>${line ? `<dd class="x">${line}</dd>` : ""}</div>`;
}

/** The terms of each topic. */
export const termsHtml = () => Object.entries(TOPICS).map(([t, title]) => `<section data-topic="${t}"><h2>${esc(title)}</h2><dl class="terms">${
  Object.entries(WORDS).filter(([, w]) => w.topic === t).map(([k, w]) => termHtml(k, w)).join("")}</dl></section>`).join("");

export function wordsHtml() {
  const rx = Object.entries(RECEIVERS).map(([k, r]) => `<li><span class="s ${k}">${r.tech}</span> <b>${esc(r.name)}</b>${esc(RX_TEXT[k])}</li>`).join("");
  const sig = Object.entries(SIGNALS).map(([k, s]) => `<li><span class="asp ${k}"></span><b>${esc(s.label)}</b>${esc(s.text)}</li>`).join("");
  const pages = Object.entries(PAGE_WORDS).filter(([k]) => k !== "words").map(([, p]) => `<li><b>${p.href ? `<a href="${p.href}">${esc(p.name)}</a>` : esc(p.name)}</b>${esc(p.text)}</li>`).join("");
  return `<div class="words">
<section><h2>A train and its radios</h2><p>fredhub only listens. It hears radio messages from trains, signals and radio towers, and it shows what they mean.</p><div class="card body-pad"><div class="draw">${TRAIN_SVG}</div></div></section>
<section><h2>The four receivers</h2><ul>${rx}</ul></section>
<section><h2>The colors of the signals</h2><p>The meanings are estimates. The railroad does not publish its signal codes.</p><ul>${sig}</ul></section>
<section><h2>The pages</h2><ul>${pages}</ul></section>
<section><h2>All words</h2><div class="find"><input class="input" type="search" id="word-find" placeholder="Find a word" aria-label="Find a word"></div><p id="word-none" class="muted" hidden>No word found.</p></section>
${termsHtml()}</div>`;
}
