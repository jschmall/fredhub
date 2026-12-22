// REST and the live socket. Paths are relative, so the hub also works behind a path prefix.

import { LONG_MS, isHidden, onVisibility } from "./hidden.js";

export async function api(path) {
  const r = await fetch(path);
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
  ws.onopen = () => {
    up = true;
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
    let m;
    try { m = JSON.parse(ev.data); } catch (_) { return; }
    for (const f of handlers) { try { f(m); } catch (e) { console.error(e); } }
  };
}

// back after a long time: a new socket, because the old one can be dead without a sign
onVisibility({ show(ms) { if (opened && (!socket || ms > LONG_MS)) connectLive(); } });
