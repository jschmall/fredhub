// Hash router (docs/technical/web-ui.md, "Pages and navigation"). Pure: `resolve` turns a location hash
// into a page and its parameters, `redirectFor` maps every route of the pages before 0.12.0 to
// its new place, so old bookmarks keep working. The shell (main.js) does the navigation.

/** Split "#/raw/eot?pass=12" into ["raw", "eot"] and { pass: "12" }. */
export function parse(hash) {
  const h = String(hash || "").replace(/^#?\/?/, "");
  const [path, qs = ""] = h.split("?");
  const parts = path.split("/").filter(Boolean).map((p) => { try { return decodeURIComponent(p); } catch (_) { return p; } });
  const query = {};
  for (const [k, v] of new URLSearchParams(qs)) query[k] = v;
  return { parts, query };
}

const enc = encodeURIComponent;
const withQuery = (path, query) => {
  const q = new URLSearchParams(query).toString();
  return q ? `${path}?${q}` : path;
};

/** The new hash for a route of an older version (or an unknown one), else null. */
export function redirectFor(hash) {
  const { parts: [a, b, c], query } = parse(hash);
  // the pages before 0.20.0 were kept at ?view=old: the page itself now
  if (query.view === "old") {
    const { view, ...rest } = query;
    return withQuery(`#/${[a, b, c].filter((x) => x != null).map(enc).join("/")}`, rest);
  }
  switch (a) {
    case undefined: return null;
    case "dashboard": case "live": case "map": return "#/";
    case "eot": return b == null ? "#/raw/eot" : c == null ? null : "#/raw/eot";
    case "hot": return "#/raw/hot";
    case "passes": return "#/raw/eot";
    case "pass": return b == null ? "#/raw/eot" : `#/raw/eot?pass=${enc(b)}`;
    case "units": return "#/equipment/eot";
    case "unit": return b == null ? "#/equipment/eot" : `#/eot/${enc(b)}`;
    case "locos": return "#/equipment/locos";
    case "equipment": return ["locos", "eot", "dpu"].includes(b) && c == null ? null : "#/equipment/locos";
    case "dpu": return b == null ? "#/raw/dpu?by=train" : null; // dpu/{id}: looked up (see resolve)
    case "record": return b == null ? "#/trains" : withQuery(`#/train/${enc(b)}`, query);
    case "train": return b == null ? "#/trains" : null;
    case "raw":
      if (!["eot", "hot", "dpu", "itc", "probe"].includes(b)) return "#/raw/eot";
      // the passes list of the page before 0.20.0
      if (query.by === "pass") { const { by, ...rest } = query; return withQuery(`#/raw/${b}`, rest); }
      return null;
    case "trains":
      // the DPU trains list of the page before 0.20.0
      if (query.kind === "dpu") return "#/raw/dpu?by=train";
      return null;
    case "loco": case "waysides": case "wayside": case "itc": case "decoders": case "words": case "coverage": case "setup": case "playback": return null;
    default: return "#/";
  }
}

/** Which nav entry is lit for each page. */
export const NAV_OF = {
  live: "live", trains: "trains", train: "trains", "train-lookup": "trains",
  equipment: "equipment", loco: "equipment", "eot-unit": "equipment",
  waysides: "waysides", wayside: "waysides", itc: "itc", decoders: "decoders", raw: "raw", words: "words", coverage: "coverage", setup: "setup", playback: "playback",
};

/**
 * Page and parameters for a hash that needs no redirect. `train-lookup` is an old link to a part of
 * a record (`#/train/{unit}/{start}`, `#/dpu/{id}`): the page asks the hub for the record holding it.
 */
export function resolve(hash) {
  const { parts: [a, b, c], query } = parse(hash);
  const page = (name, params = {}) => ({ page: name, nav: NAV_OF[name], params, query });
  switch (a) {
    case undefined: return page("live");
    case "trains": return page("trains");
    case "train":
      return c != null
        ? page("train-lookup", { part: `eot:${b}:${c}`, t: +c || undefined, fallback: `#/eot/${enc(b)}` })
        : page("train", { id: b });
    case "dpu": return page("train-lookup", { part: `dpu:${b}`, fallback: `#/raw/dpu?train=${enc(b)}` });
    case "equipment": return page("equipment", { tab: b });
    case "loco": return page("loco", { radio: b });
    case "eot": return page("eot-unit", { addr: b });
    case "waysides": return page("waysides");
    case "wayside": return page("wayside", { wiu: b });
    case "itc": return page("itc");
    case "decoders": return page("decoders");
    case "words": return page("words", { key: b });
    case "coverage": return page("coverage");
    case "setup": return page("setup");
    case "playback": return page("playback");
    case "raw": return page("raw", { kind: b });
    default: return page("live");
  }
}

/** Follow redirects (at most a few) and resolve: { hash, route }. */
export function route(hash) {
  let h = hash || "#/";
  for (let i = 0; i < 4; i++) {
    const r = redirectFor(h);
    if (r == null) break;
    h = r;
  }
  return { hash: h, route: resolve(h) };
}
