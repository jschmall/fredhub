// Hidden tabs (js/hidden.js) and the live socket at the return (js/api.js), with a made-up document.
import assert from "node:assert/strict";
import { test, mock } from "node:test";

const doc = Object.assign(new EventTarget(), { hidden: false });
globalThis.document = doc;
globalThis.location = { pathname: "/", protocol: "http:", host: "hub" };
const sockets = [];
globalThis.WebSocket = class {
  constructor(url) { this.url = url; this.open = true; sockets.push(this); }
  close() { this.open = false; this.onclose?.(); }
};
mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now: 1_000_000 });
const { every, reloader, whenShown, onVisibility } = await import("../static/js/hidden.js");
const { api, connectLive, onLive, onLiveState, onReconnect } = await import("../static/js/api.js");

// in steps: a timer that is set again counts from the end of a tick
const pass = (ms) => { for (; ms > 0; ms -= 1000) mock.timers.tick(Math.min(ms, 1000)); };
const see = (hidden) => { doc.hidden = hidden; doc.dispatchEvent(new Event("visibilitychange")); };
const away = (ms) => { see(true); pass(ms); see(false); };
const counter = () => { const f = () => { f.n++; }; f.n = 0; return f; };

test("every: stops in a hidden tab and makes up for one call", () => {
  const f = counter();
  const stop = every(f, 1000);
  pass(3000);
  assert.equal(f.n, 3);
  see(true);
  pass(20_000);
  assert.equal(f.n, 3);
  see(false);
  assert.equal(f.n, 4);
  pass(999);
  assert.equal(f.n, 4);
  pass(1);
  assert.equal(f.n, 5);
  stop();
  away(5000);
  pass(5000);
  assert.equal(f.n, 5);
});

test("every: a short look away does not move the next call", () => {
  const f = counter();
  const stop = every(f, 10_000);
  for (let i = 0; i < 4; i++) { pass(1000); away(1000); }
  assert.equal(f.n, 0);
  pass(2000);
  assert.equal(f.n, 1);
  stop();
});

test("every: reloads leaves the call after a long time to the page", () => {
  const f = counter();
  const stop = every(f, 10_000, { reloads: true });
  away(29_000);
  assert.equal(f.n, 1);
  away(31_000);
  assert.equal(f.n, 1);
  pass(10_000);
  assert.equal(f.n, 2);
  stop();
});

test("whenShown: any number of redraws become one", () => {
  let n = 0;
  const draw = () => { if (whenShown(draw)) return; n++; };
  draw();
  assert.equal(n, 1);
  see(true);
  draw(); draw(); draw();
  assert.equal(n, 1);
  see(false);
  assert.equal(n, 2);
  away(100);
  assert.equal(n, 2);
});

test("reloader: one load for many messages, and one at the return", () => {
  const f = counter();
  const r = reloader(f);
  r.soon(5000); r.soon(5000);
  pass(5000);
  assert.equal(f.n, 1);
  see(true);
  r.soon(5000);
  pass(6000);
  r.soon(5000);
  assert.equal(f.n, 1);
  see(false);
  assert.equal(f.n, 2);
  pass(20_000);
  assert.equal(f.n, 2);
  // stop() also forgets a load that waits for the return
  see(true); r.soon(10); pass(10); r.stop(); see(false);
  pass(20_000);
  assert.equal(f.n, 2);
});

test("reloader: after a long time the load of the new connection is enough", () => {
  const f = counter();
  const r = reloader(f);
  see(true); r.soon(5000); pass(60_000); see(false);
  assert.equal(f.n, 0);
  r.now();
  pass(20_000);
  assert.equal(f.n, 1);
  // no new connection: it loads by itself
  see(true); r.soon(5000); pass(60_000); see(false);
  pass(3000);
  assert.equal(f.n, 2);
});

test("a watcher that fails does not stop the others", () => {
  const f = counter();
  const err = mock.method(console, "error", () => {});
  const off = [onVisibility({ show() { throw new Error("x"); } }), onVisibility({ show: f })];
  away(10);
  assert.equal(f.n, 1);
  assert.equal(err.mock.callCount(), 1);
  off.forEach((o) => o());
  err.mock.restore();
});

test("live socket: messages come in while hidden; a new socket after a long time", () => {
  const got = [], states = [], again = counter();
  onLive((m) => got.push(m.n));
  onLiveState((up) => states.push(up));
  onReconnect(again);
  connectLive();
  sockets[0].onopen();
  see(true);
  sockets[0].onmessage({ data: '{"n":1}' });
  pass(5000);
  see(false);
  assert.deepEqual([sockets.length, again.n, got], [1, 0, [1]]);
  // long: the old one can be dead, so a new one replaces it and the pages load again
  away(60_000);
  assert.equal(sockets.length, 2);
  assert.equal(sockets[0].open, false);
  assert.equal(sockets[0].onmessage, null);
  assert.equal(again.n, 0);
  sockets[1].onopen();
  assert.equal(again.n, 1);
  assert.deepEqual(states, [false, true, true]); // never "Not connected" in between
});

test("live socket: lost while hidden, it opens at the return and not before", () => {
  const n = sockets.length;
  see(true);
  sockets.at(-1).close();
  pass(20_000);
  assert.equal(sockets.length, n);
  see(false);
  assert.equal(sockets.length, n + 1);
  // the hub is away: every 3 s, as in a tab that stayed in sight
  sockets.at(-1).close();
  pass(3000);
  assert.equal(sockets.length, n + 2);
});

test("live socket: a connection that dies without a sign is seen and replaced", async () => {
  const states = [], again = counter(), got = counter();
  const off = [onLiveState((up) => states.push(up)), onReconnect(again), onLive(got)];
  states.length = 0;
  const alive = () => sockets.at(-1).onmessage({ data: '{"kind":"alive"}' });
  connectLive();
  sockets.at(-1).onopen();
  const n = sockets.length;
  // an older hub sends no `alive`: a quiet connection stays
  pass(120_000);
  assert.equal(sockets.length, n);
  again.n = 0;
  states.length = 0;
  for (let i = 0; i < 6; i++) { alive(); pass(10_000); }
  assert.deepEqual([sockets.length, states.length, got.n], [n, 0, 0]); // pages do not get `alive`
  // a request that hangs in the dead connection
  globalThis.fetch = (path, { signal }) => new Promise((ok, no) => signal.addEventListener("abort", () => no(signal.reason)));
  const hangs = api("api/x").then(() => "answer", (e) => e.name);
  pass(25_000);
  assert.deepEqual([sockets.length, states], [n + 1, [false]]);
  assert.equal(sockets.at(-2).open, false);
  // the new one does not open either: another one, and the text does not change
  pass(25_000);
  assert.deepEqual([sockets.length, states, again.n], [n + 2, [false], 0]);
  sockets.at(-1).onopen();
  assert.deepEqual([states, again.n], [[false, true], 1]);
  assert.equal(await hangs, "AbortError");
  off.forEach((f) => f());
});
