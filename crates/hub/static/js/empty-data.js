// The facts for the reasons in js/empty.js. Loaded only while a page is empty, and at most once a
// minute: /api/stats counts every stored message.
import { api } from "./api.js";
import { sources } from "./store.js";
import { storedOf } from "./decoders-model.js";

const KEEP_MS = 60_000;
let facts = null;
let at = 0;
let pending = null;

async function load() {
  const get = (p) => api(p).catch(() => null);
  const [stats, w, line] = await Promise.all([get("api/stats"), get("api/itc/waysides"), get("api/itc/line")]);
  const itc = stats && sources.isLive("itc") && !storedOf(stats).itc ? await get("api/itc/stats?hours=24") : null;
  facts = { stats, waysides: w?.waysides ?? null, line, itc };
}

/** The last known facts (null at first). `done` is called when newer ones have arrived. */
export function emptyFacts(done) {
  if (!pending && Date.now() - at > KEEP_MS) {
    pending = load().finally(() => { at = Date.now(); pending = null; }).then(done);
  }
  return facts;
}
