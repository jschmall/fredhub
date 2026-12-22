// Message log (#/raw/{kind}): stored frames, messages and packets newest first, paged by id, with
// the filters in the route's query (the ITC page links to #/raw/itc?type=0x05), and an opt-in
// live tail throttled to 10 rows a second (raw-model.js).

import { api, onLive } from "../api.js";
import { esc, errorHtml } from "../fmt.js";
import { sources } from "../store.js";
import { emptyHtml, receiverReason } from "../empty.js";
import { emptyFacts } from "../empty-data.js";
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
    ws.onclose = () => { if (tail?.ws === ws) { tail.ws = null; status("The connection stopped. Select “Show new messages” again."); } };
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
  s.innerHTML = `<span class="chip on">${paused ? "Paused" : "● New messages"}</span>${sk ? ` <span class="muted">${sk.toLocaleString("en-US")} not shown</span>` : ""}`;
}

/** The reason of the receiver of this tab; the test channels have none. */
const why = (again) => (st.kind === "probe" ? null : receiverReason(sources, st.kind, emptyFacts(() => { if (onScreen()) again(); })));

/** An empty table: the filters hide the messages, or the receiver gives the reason. `again` draws it with newer facts. */
function noneHtml(again) {
  if (Object.keys(st.f).length) return emptyHtml(`${esc(EMPTY[st.kind])} for these filters.`);
  return emptyHtml(`${esc(EMPTY[st.kind])}.`, [why(again)]);
}

function dpuNone() {
  const again = () => { if (st.by && el.querySelector("#raw-table .empty-list")) el.querySelector("#raw-table").innerHTML = dpuNone(); };
  return emptyHtml("fredhub heard no trains with remote locomotives in the last 7 days.", [why(again)]);
}

function drawRows() {
  const t = el.querySelector("#raw-table");
  if (!t) return;
  t.innerHTML = rows.length
    ? `<div class="scroll"><table class="cards raw-${st.kind}"><thead>${HEADS[st.kind]}</thead><tbody>${rowsHtml(st.kind, rows, { open, fresh })}</tbody></table></div>`
    : noneHtml(() => rows.length || drawRows());
  el.querySelector("#raw-older").hidden = next == null;
}

/** Open or close the details of a row; the focus stays on its button. */
function flip(k, sel) {
  open.has(k) ? open.delete(k) : open.add(k);
  fresh = new Set();
  drawRows();
  el.querySelector(`${sel} .tog`)?.focus({ preventScroll: true });
}

function filtersHtml() {
  const f = st.f;
  const input = (key, ph, w = 150) => `<input class="input" data-f="${key}" placeholder="${esc(ph)}" value="${esc(f[key] || "")}" style="width:${w}px" aria-label="${esc(ph)}">`;
  const parts = [];
  if (st.kind === "itc") {
    parts.push(input("id", "Radio ID, site ID or address", 200));
    parts.push(`<span class="seg seg-wrap" role="group" aria-label="Message type">${ITC_TYPES.map((t) => `<button data-type="${t.key}"${(f.type || "") === t.key ? ` class="on"` : ""}>${esc(t.label)}</button>`).join("")}${f.type && !ITC_TYPES.some((t) => t.key === f.type) ? `<button class="on" data-type="${esc(f.type)}">${esc(f.type)}</button>` : ""}</span>`);
    parts.push(input("channel", "Channel (MHz)", 110));
  } else if (st.kind === "eot" || st.kind === "hot") {
    parts.push(input("unit", "Rear device", 120));
  } else if (st.kind === "dpu") {
    parts.push(`<span class="seg" role="group" aria-label="View"><button data-by=""${st.by ? "" : ` class="on"`}>Messages</button><button data-by="train"${st.by ? ` class="on"` : ""}>Trains</button></span>`);
    if (!st.by) { parts.push(input("addr", "Radio address", 120)); parts.push(input("channel", "Channel (MHz)", 110)); }
  } else {
    parts.push(input("channel", "Channel (MHz)", 110));
    parts.push(input("unit", "Device number", 130));
  }
  const ft = filterText(st);
  const any = Object.keys(f).length > 0;
  if (ft) parts.push(`<span class="muted" style="font-size:12px">${ft}</span>`);
  if (any) parts.push(`<button class="btn" data-clear>Remove filters</button>`);
  return parts.join("");
}

async function loadFirst() {
  const n = ++seq;
  rows = []; next = null; open = new Set(); fresh = new Set(); trainKey = null;
  if (st.by) {
    const d = await api("api/dpu?hours=168");
    if (n !== seq || !onScreen()) return;
    el.querySelector("#raw-table").innerHTML = d.trains?.length ? dpuTrainsHtml(d.trains) : dpuNone();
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
  btn.textContent = tail ? "Stop" : "Show new messages";
  btn.setAttribute("aria-pressed", String(!!tail));
  const pz = document.getElementById("raw-pause");
  pz.hidden = !tail;
  pz.textContent = paused ? "Continue" : "Pause";
  if (!offered) stopTail();
  loadFirst().catch(showError);
}

function showError(e) {
  if (onScreen()) el.querySelector("#raw-table").innerHTML = errorHtml(e);
}

export async function renderRaw(page, kind, q = {}) {
  stopAll();
  el = page;
  el.dataset.page = "raw";
  paused = false;
  st = stateFromQuery(kind, q);
  const [stats, decs] = await Promise.all([api("api/stats").catch(() => null), api("api/decoders").catch(() => [])]);
  const probing = decs.some((d) => String(d.stats?.channel || "").startsWith("probe-"));
  const tabs = tabsShown(sources, storedOf(stats), { probing, current: st.kind });
  const right = document.getElementById("page-right");
  right.innerHTML = `<span id="raw-tail-state"></span><button class="btn" id="raw-tail" aria-pressed="false">Show new messages</button><button class="btn" id="raw-pause" hidden>Pause</button>`;
  right.onclick = (e) => {
    if (e.target.closest("#raw-tail")) { tail ? stopTail() : startTail(); paused = false; draw(); }
    else if (e.target.closest("#raw-pause")) { paused = !paused; if (paused) tail?.throttle.clear(); draw(); }
  };
  el.innerHTML = `<section class="card raw-card">${tabsHtml(tabs, st, sources)}
<div class="filters" id="raw-filters"></div>
<div id="raw-table"><p class="body muted">Please wait…</p></div>
<div class="filters raw-foot"><span class="muted" style="font-size:12px">${PAGE} messages on each page. New messages: 10 each second at most.</span>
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
    if (b) { const k = b.dataset.burst; flip(k, `tr[data-burst="${CSS.escape(k)}"]`); return; }
    const p = t.closest("tr[data-pk]");
    if (p) { const k = p.dataset.pk; flip(k, `tr[data-pk="${CSS.escape(k)}"]`); }
  });
  el.addEventListener("change", (e) => {
    const i = e.target.closest("input[data-f]");
    if (!i) return;
    const f = { ...st.f };
    const v = i.value.trim();
    if (v) f[i.dataset.f] = v; else delete f[i.dataset.f];
    go({ ...st, f });
  });
  unsubSrc = sources.subscribe(() => { if (!onScreen()) return stopAll(); if (tail && !tailOffered(st, sources)) { stopTail(); draw(); status("This receiver does not report now."); } });
  draw();
}
