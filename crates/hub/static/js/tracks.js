// The railway lines around the station (/api/tracks), fetched once for the Live page's header and
// its map. A failed request (404 until the hub has fetched them) is not kept: the next call asks again.
import { api } from "./api.js";

let got = null;
let pending = null;

/** The /api/tracks response, or null while it is not loaded. */
export const tracks = () => got;

export async function loadTracks() {
  if (got) return got;
  pending ??= api("api/tracks").then((t) => (got = t)).finally(() => { pending = null; });
  return pending;
}
