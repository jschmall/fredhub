// REST and the live socket. Paths are relative, so the hub also works behind a path prefix.

import { LONG_MS, every, isHidden, onVisibility } from "./hidden.js";

let calls = new AbortController(); // of the requests that wait for an answer

export async function api(path) {
  const r = await fetch(path, { signal: calls.signal });
  if (!r.ok) throw Object.assign(new Error(`${path}: ${r.status}`), { status: r.status });
  return r.json();
}

const handlers = new Set();
const states = new Set();
const again = new Set();
let up = false;
let socket = null;
let opened = false; // it was open before
let retry = null;

// A connection can end without a sign, for example when a phone changes its network. A hub since 0.39.0 sends
// `alive` every 10 s, also when no train is near. A hub that sends none is not watched.
const SILENT_MS = 30_000;
/** How long a new connection may take to open. */
const OPEN_MS = 20_000;
let watched = false; // this connection sent `alive`
let heardAt = 0; // the last message, or the start of a connection that is not open yet
let lost = false; // it ended without a sign

/** Every message of /api/live (parsed JSON) goes to `f`; returns an unsubscribe function. */
export function onLive(f) { handlers.add(f); return () => handlers.delete(f); }

/** `f(up)` on each connect and disconnect. */
export function onLiveState(f) { states.add(f); f(up); return () => states.delete(f); }

/** `f()` each time the socket opens again: the messages in between are lost, so the page loads again. */
export function onReconnect(f) { again.add(f); return () => again.delete(f); }

export const liveUp = () => up;

/** Open the WebSocket; reconnect 3 s after it closes (as before 0.12.0), or when a hidden tab comes back. */
export function connectLive() {
  clearTimeout(retry);
  if (socket) { socket.onopen = socket.onclose = socket.onmessage = null; socket.close(); }
  const base = location.pathname.replace(/[^/]*$/, "");
  const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}${base}api/live`);
  socket = ws;
  watched = false;
  heardAt = Date.now();
  ws.onopen = () => {
    up = true;
    if (lost) {
      // requests from before can wait for minutes, and a browser sends only 6 to one hub at a time
      lost = false;
      calls.abort();
      calls = new AbortController();
    }
    states.forEach((f) => f(true));
    if (opened) again.forEach((f) => f());
    opened = true;
  };
  ws.onclose = () => {
    socket = null;
    up = false;
    states.forEach((f) => f(false));
    if (!isHidden()) retry = setTimeout(connectLive, 3000);
  };
  ws.onmessage = (ev) => {
    heardAt = Date.now();
    let m;
    try { m = JSON.parse(ev.data); } catch (_) { return; }
    if (m.kind === "alive") { watched = true; return; }
    for (const f of handlers) { try { f(m); } catch (e) { console.error(e); } }
  };
}

/** No message for too long: say so, and try a new connection. */
function check() {
  if (!socket || Date.now() - heardAt < (up ? SILENT_MS : OPEN_MS) || (up && !watched)) return;
  lost = true;
  const was = up;
  up = false;
  connectLive();
  if (was) states.forEach((f) => f(false));
}
// back after a long time: a new socket, because the old one can be dead without a sign
onVisibility({ show(ms) { if (opened && (!socket || ms > LONG_MS)) connectLive(); } });
every(check, 5_000); // after the line above: a tab that comes back gets one new connection, not two
