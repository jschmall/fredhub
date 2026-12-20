// Raw data (#/raw/{kind}): stored frames, messages and packets newest first, paged by id, with
// the filters in the route's query (the ITC page links to #/raw/itc?type=0x05), and an opt-in
// live tail throttled to 10 rows a second (raw-model.js).

import { api, onLive } from "../api.js";
import { esc } from "../fmt.js";
import { sources } from "../store.js";
import {
  tabsShown, stateFromQuery, hashOf, apiPath, tailQuery, tailOffered, liveRow, matches, createThrottle,
  rowsHtml, HEADS, EMPTY, tabsHtml, filterText, ITC_TYPES, PAGE, TAIL_KEEP, dpuTrainsHtml,
} from "../raw-model.js";
import { storedOf } from "../decoders-model.js";

let el = null;
let st = null;
let rows = [];
let next = null;
let open = new Set();
let fresh = new Set();
let tail = null; // { throttle, timer, unsub, ws, skippedShown }
let paused = false;
let seq = 0;
let unsubSrc = null;
let trainKey = null;

const onScreen = () => el && el.isConnected && el.dataset.page === "raw";

function stopTail() {
  if (!tail) return;
  clearInterval(tail.timer);
  tail.unsub?.();
  if (tail.ws) { tail.ws.onclose = null; tail.ws.close(); }
  tail = null;
}

function stopAll() {
  stopTail();
  unsubSrc?.();
  unsubSrc = null;
}

function startTail() {
  stopTail();
  const throttle = createThrottle({ rate: 10, burst: 10, queueMax: 50 });
  const push = (m) => {
    if (paused) return;
    const r = liveRow(st.kind, m);
    if (r && matches(st, r, { trainKey })) throttle.push(r);
  };
  tail = { throttle, timer: null, unsub: null, ws: null };
  if (st.kind === "itc") {
    const base = location.pathname.replace(/[^/]*$/, "");
    const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}${base}api/live?${tailQuery(st)}`);
    ws.onmessage = (ev) => { try { const m = JSON.parse(ev.data); if (m.kind === "itc_packet") push(m); } catch (_) {} };
    ws.onclose = () => { if (tail?.ws === ws) { tail.ws = null; status("the live socket closed; turn the tail on again"); } };
    tail.ws = ws;
  } else {
    tail.unsub = onLive(push);
  }
  tail.timer = setInterval(() => {
    if (!onScreen()) return stopAll();
    const add = throttle.take(Date.now());
    if (add.length) {
      add.reverse();
      fresh = new Set(add.map((r) => r.id ?? `t${r.ts_ms}`));
      rows = add.concat(rows);
      if (rows.length > TAIL_KEEP) {
        rows.length = TAIL_KEEP;
        next = rows[rows.length - 1].id ?? next;
      }
      drawRows();
    }
    status();
  }, 250);
  status();
}

function status(note) {
  const s = document.getElementById("raw-tail-state");
  if (!s) return;
  if (!tail) { s.innerHTML = note ? `<span class="muted">${esc(note)}</span>` : ""; return; }
  const sk = tail.throttle.skipped();
  s.innerHTML = `<span class="chip on">● live${paused ? " · paused" : ""}</span>${sk ? ` <span class="muted" title="the tail shows at most 10 rows a second">${sk.toLocaleString("en-US")} skipped</span>` : ""}`;
}

function drawRows() {
  const t = el.querySelector("#raw-table");
  if (!t) return;
  t.innerHTML = rows.length
    ? `<div class="scroll"><table class="cards raw-${st.kind}"><thead>${HEADS[st.kind]}</thead><tbody>${rowsHtml(st.kind, rows, { open, fresh })}</tbody></table></div>`
    : `<div class="body muted">${esc(EMPTY[st.kind])}</div>`;
  el.querySelector("#raw-older").hidden = next == null;
}

function filtersHtml() {
  const f = st.f;
  const input = (key, ph, w = 150) => `<input class="input" data-f="${key}" placeholder="${esc(ph)}" value="${esc(f[key] || "")}" style="width:${w}px" aria-label="${esc(ph)}">`;
  const parts = [];
  if (st.kind === "itc") {
    parts.push(input("id", "Radio ID, WIU or address", 200));
    parts.push(`<span class="seg seg-wrap" role="group" aria-label="Link type">${ITC_TYPES.map((t) => `<button data-type="${t.key}"${(f.type || "") === t.key ? ` class="on"` : ""}>${esc(t.label)}</button>`).join("")}${f.type && !ITC_TYPES.some((t) => t.key === f.type) ? `<button class="on" data-type="${esc(f.type)}">${esc(f.type)}</button>` : ""}</span>`);
    parts.push(input("channel", "Channel MHz", 110));
  } else if (st.kind === "eot" || st.kind === "hot") {
    parts.push(input("unit", "EOT unit", 110));
  } else if (st.kind === "dpu") {
    parts.push(`<span class="seg" role="group" aria-label="DPU view"><button data-by=""${st.by ? "" : ` class="on"`}>Messages</button><button data-by="train"${st.by ? ` class="on"` : ""}>Trains</button></span>`);
    if (!st.by) { parts.push(input("addr", "Radio address", 120)); parts.push(input("channel", "Channel MHz", 110)); }
  } else {
    parts.push(input("channel", "Channel MHz", 110));
    parts.push(input("unit", "Unit", 90));
  }
  const ft = filterText(st);
  const any = Object.keys(f).length > 0;
  if (ft) parts.push(`<span class="muted" style="font-size:12px">${ft}</span>`);
  if (any) parts.push(`<button class="btn" data-clear>Clear filters</button>`);
  return parts.join("");
}

async function loadFirst() {
  const n = ++seq;
  rows = []; next = null; open = new Set(); fresh = new Set(); trainKey = null;
  if (st.by) {
    const d = await api("api/dpu?hours=168");
    if (n !== seq || !onScreen()) return;
    el.querySelector("#raw-table").innerHTML = dpuTrainsHtml(d.trains);
    el.querySelector("#raw-older").hidden = true;
    return;
  }
  const r = await api(apiPath(st));
  if (n !== seq || !onScreen()) return;
  rows = r.items; next = r.next_before;
  if (st.kind === "dpu" && st.f.train && rows[0]) trainKey = `${rows[0].freq_hz}:${rows[0].train_key}`;
  drawRows();
}

function go(next) {
  history.replaceState(null, "", hashOf(next));
  st = next;
  if (tail) startTail(); // new filters: the ITC socket needs the new topic filter
  draw();
}

function draw() {
  el.querySelector("#raw-filters").innerHTML = filtersHtml();
  const offered = tailOffered(st, sources) && !st.by;
  const btn = document.getElementById("raw-tail");
  btn.hidden = !offered;
  btn.textContent = tail ? "Stop live tail" : "Live tail";
  btn.setAttribute("aria-pressed", String(!!tail));
  const pz = document.getElementById("raw-pause");
  pz.hidden = !tail;
  pz.textContent = paused ? "Resume" : "Pause";
  if (!offered) stopTail();
  loadFirst().catch(showError);
}

function showError(e) {
  if (onScreen()) el.querySelector("#raw-table").innerHTML = `<div class="body err-box">${esc(e?.message || e)}</div>`;
}

export async function renderRaw(page, kind, q = {}) {
  stopAll();
  el = page;
  el.dataset.page = "raw";
  paused = false;
  st = stateFromQuery(kind, q);
  document.getElementById("page-sub").textContent = "every decoded frame, message and packet, newest first";
  const [stats, decs] = await Promise.all([api("api/stats").catch(() => null), api("api/decoders").catch(() => [])]);
  const probing = decs.some((d) => String(d.stats?.channel || "").startsWith("probe-"));
  const tabs = tabsShown(sources, storedOf(stats), { probing, current: st.kind });
  const right = document.getElementById("page-right");
  right.innerHTML = `<span id="raw-tail-state"></span><button class="btn" id="raw-tail" aria-pressed="false">Live tail</button><button class="btn" id="raw-pause" hidden>Pause</button>`;
  right.onclick = (e) => {
    if (e.target.closest("#raw-tail")) { tail ? stopTail() : startTail(); paused = false; draw(); }
    else if (e.target.closest("#raw-pause")) { paused = !paused; if (paused) tail?.throttle.clear(); draw(); }
  };
  el.innerHTML = `<section class="card raw-card">${tabsHtml(tabs, st, sources)}
<div class="filters" id="raw-filters"></div>
<div id="raw-table"><p class="body muted">Loading…</p></div>
<div class="filters raw-foot"><span class="muted" style="font-size:12px">newest first · ${PAGE} a page · the live tail shows at most 10 rows a second</span>
<button class="btn" id="raw-newest" style="margin-left:auto">Newest</button><button class="btn" id="raw-older" hidden>Older →</button></div></section>`;

  el.addEventListener("click", (e) => {
    const t = e.target;
    if (t.closest("#raw-newest")) { loadFirst().catch(showError); return; }
    if (t.closest("#raw-older")) {
      const n = seq;
      api(apiPath(st, next)).then((r) => {
        if (n !== seq) return;
        rows = rows.concat(r.items); next = r.next_before; fresh = new Set(); drawRows();
      }, showError);
      return;
    }
    const ty = t.closest("button[data-type]");
    if (ty) { const f = { ...st.f }; if (ty.dataset.type) f.type = ty.dataset.type; else delete f.type; go({ ...st, f }); return; }
    const by = t.closest("button[data-by]");
    if (by) { go({ ...st, by: by.dataset.by || null }); return; }
    if (t.closest("[data-clear]")) { go({ ...st, f: {} }); return; }
    if (t.closest("a")) return;
    const b = t.closest("tr[data-burst]");
    if (b) { const k = b.dataset.burst; open.has(k) ? open.delete(k) : open.add(k); fresh = new Set(); drawRows(); return; }
    const p = t.closest("tr[data-pk]");
    if (p) { const k = p.dataset.pk; open.has(k) ? open.delete(k) : open.add(k); fresh = new Set(); drawRows(); }
  });
  el.addEventListener("change", (e) => {
    const i = e.target.closest("input[data-f]");
    if (!i) return;
    const f = { ...st.f };
    const v = i.value.trim();
    if (v) f[i.dataset.f] = v; else delete f[i.dataset.f];
    go({ ...st, f });
  });
  unsubSrc = sources.subscribe(() => { if (!onScreen()) return stopAll(); if (tail && !tailOffered(st, sources)) { stopTail(); draw(); status("the decoder is not live: tail stopped"); } });
  draw();
}
