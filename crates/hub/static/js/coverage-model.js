// The page "What can I hear?" (#/coverage): the railroads near a position, and what each receiver can
// probably hear there, also when the answer is "nothing". Pure: no DOM and no network, testable with node.
//
// The rail lines come from the North American Rail Network (NTAD, U.S. Department of Transportation,
// public domain). The browser asks for them only when the user selects the button (pages/coverage.js).
// The answer is an estimate from the distance to the main lines: it knows no hills, antennas or traffic.

import { esc } from "./fmt.js";
import { RECEIVERS, rxName } from "./words.js";

export const NTAD_URL = "https://services.arcgis.com/xOi1kZaI0eWDREZv/arcgis/rest/services/NTAD_North_American_Rail_Network_Lines/FeatureServer/0/query";
/** Search distance, and the distances for "likely" and "possible", in miles. Rules of thumb, not measurements. */
export const SEARCH_MI = 25;
export const NEAR_MI = { train: { likely: 3, possible: 10 }, itc: { likely: 15, possible: 25 } };
const M_PER_MI = 1609.344;
const TENANTS = [1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `TRKRGHTS${n}`);

/**
 * Railroads by the mark that NTAD uses. `itc`: does its train-control system use the ITC radio?
 * yes = I-ETMS, some = I-ETMS on a part of its lines or trains, no = a different system.
 * `passenger`: its own trains are passenger trains, so a line needs a different user to have freight trains.
 * A railroad that is not here, or has no `itc`, is "unknown": never fill one in without a source.
 * Sources: Class I railroads, and Amtrak's ITCS in Michigan: 86 FR 40154 (2021-07-27), footnote 8.
 * Commuter railroads: GAO-24-106329, table 2. Conrail and the terminal railroads: 90 FR 36279 (2025-08-01).
 * Florida East Coast and Brightline: 91 FR 4783 (2026-02-02).
 * docs/railroads.md has the same railroads for the reader: change both (a test compares them).
 */
export const RAILROADS = {
  BNSF: { name: "BNSF Railway", itc: "yes" },
  CN: { name: "Canadian National", itc: "yes" },
  CPKC: { name: "Canadian Pacific Kansas City", itc: "yes" },
  CSXT: { name: "CSX", itc: "yes" },
  NS: { name: "Norfolk Southern", itc: "yes" },
  UP: { name: "Union Pacific", itc: "yes", codes: true },
  CSAO: { name: "Conrail Shared Assets", itc: "yes" },
  BRC: { name: "Belt Railway of Chicago", itc: "yes" },
  FEC: { name: "Florida East Coast", itc: "yes" },
  // The rail map has no KCT. Timetable of the KCT, 2026-08-14: KCTL = its "switching operations handled by Kaw River railroad".
  KCTL: { name: "Kansas City Terminal", itc: "yes" },
  TRRA: { name: "Terminal Railroad Association of St. Louis", itc: "yes" },
  AMTK: { name: "Amtrak", itc: "some", passenger: true },
  ACEX: { name: "ACE (Altamont Corridor Express)", itc: "yes", passenger: true },
  ARR: { name: "Alaska Railroad", itc: "yes" },
  BLF: { name: "Brightline", itc: "yes", passenger: true },
  CFCR: { name: "SunRail", itc: "yes", passenger: true },
  DRTD: { name: "Denver RTD", itc: "yes", passenger: true },
  JPBX: { name: "Caltrain", itc: "yes", passenger: true },
  NICD: { name: "South Shore Line", itc: "yes", passenger: true },
  NIRC: { name: "Metra", itc: "yes", passenger: true },
  NMRX: { name: "Rail Runner Express", itc: "yes", passenger: true },
  SCAX: { name: "Metrolink", itc: "yes", passenger: true },
  SDNR: { name: "COASTER (North County Transit District)", itc: "yes", passenger: true },
  SDRX: { name: "Sounder", itc: "yes", passenger: true },
  SFRC: { name: "Tri-Rail", itc: "yes", passenger: true },
  TEXR: { name: "TEXRail", itc: "yes", passenger: true },
  TRE: { name: "Trinity Railway Express", itc: "yes", passenger: true },
  VREX: { name: "Virginia Railway Express", itc: "yes", passenger: true },
  MARC: { name: "MARC", itc: "some", passenger: true },
  NJT: { name: "NJ Transit", itc: "some", passenger: true },
  SEPA: { name: "SEPTA", itc: "some", passenger: true },
  LI: { name: "Long Island Rail Road", itc: "no", passenger: true },
  MBTA: { name: "MBTA", itc: "no", passenger: true },
  MNCW: { name: "Metro-North", itc: "no", passenger: true },
  PATH: { name: "PATH", itc: "no", passenger: true },
  SMRT: { name: "SMART", itc: "no", passenger: true },
  UTF: { name: "FrontRunner", itc: "no", passenger: true },
};
/**
 * Train-control radio on one line. Canada: "BNSF is currently the only railroad operating with PTC in Canada"
 * (BNSF, 2025-12-09), so `none` for the others. Mexico: no source, so unknown.
 */
function lineItc(owner, country) {
  if (country === "CA" && owner !== "BNSF") return "none";
  return country === "MX" ? "unknown" : RAILROADS[owner]?.itc || "unknown";
}
const nameOf = (mark) => RAILROADS[mark]?.name || mark;

/** A position from text: "41.86, -87.95", "41.86 N 87.95 W". { lat, lon } or { error }. `world`: also outside the rail map. */
export function parsePosition(text, { world = false } = {}) {
  const m = String(text ?? "").trim().toUpperCase()
    .match(/^([+-]?\d+(?:\.\d+)?)\s*°?\s*([NS])?[\s,;]+([+-]?\d+(?:\.\d+)?)\s*°?\s*([EW])?$/);
  if (!m) return { error: `Write the latitude and the longitude as two numbers${world ? "" : ", a ZIP code, or an address in the United States"}. For example: 40.00, -100.00.` };
  const side = (v, s, minus) => (s ? Math.abs(+v) * (s === minus ? -1 : 1) : +v);
  const lat = side(m[1], m[2], "S"), lon = side(m[3], m[4], "W");
  if (Math.abs(lat) > 90 || Math.abs(lon) > 180) return { error: "This is not a position on the earth. Write the latitude first." };
  if (!world && (lat < 14 || lon > -50)) return { error: "The rail map has North America only. There, the longitude has a minus sign." };
  return { lat, lon };
}

/** A ZIP code from text ("60601", "60601-1234"): its five digits, else null. */
export const parseZip = (text) => String(text ?? "").trim().match(/^(\d{5})(?:-\d{4})?$/)?.[1] ?? null;

/** ZIP code areas of the U.S. Census Bureau (public domain). A ZIP code without an area, for example of post office boxes only, is not there. */
export const ZIP_URL = "https://tigerweb.geo.census.gov/arcgis/rest/services/TIGERweb/PUMA_TAD_TAZ_UGA_ZCTA/MapServer/1/query";
/** `zip`: from parseZip, so it has digits only. */
export const zipUrl = (zip) => `${ZIP_URL}?${new URLSearchParams({ where: `ZCTA5='${zip}'`, outFields: "INTPTLAT,INTPTLON", returnGeometry: "false", f: "json" })}`;
/** The position in the middle of the area, from the features of the answer. { lat, lon } or { error }. */
export function zipPosition(features) {
  const a = features?.[0]?.attributes, lat = parseFloat(a?.INTPTLAT), lon = parseFloat(a?.INTPTLON);
  return Number.isFinite(lat) && Number.isFinite(lon) ? { lat, lon } : { error: "The Census Bureau has no area for this ZIP code. Write a position, or a different ZIP code near you." };
}

/** Is this text a street address? Only when it is no position and no ZIP code. */
export const isAddress = (text) => /\p{L}{2}/u.test(text) && !parseZip(text) && !!parsePosition(text, { world: true }).error;
/** The answer of the hub for an address (/api/place), as { lat, lon, matched } or { error }. */
export function addressPosition(status, body) {
  if (status === 200) return body;
  if (status === 404) return { error: "The Census Bureau does not know this address. Write the number, the street, the city and the state. Or write the ZIP code." };
  if (status === 429) return { error: "fredhub looks for a different address now. Try again in some seconds." };
  if (status === 400) return { error: "This address is too long." };
  throw new Error(`address: ${status}`);
}

/** The address of one page of the answer: main lines within SEARCH_MI, simplified to about 50 m. */
export function queryUrl({ lat, lon }, offset = 0) {
  return `${NTAD_URL}?${new URLSearchParams({
    where: "NET='M'", geometry: `${lon.toFixed(4)},${lat.toFixed(4)}`, geometryType: "esriGeometryPoint",
    inSR: "4326", outSR: "4326", distance: String(Math.round(SEARCH_MI * M_PER_MI)), units: "esriSRUnit_Meter",
    outFields: ["RROWNER1", "RROWNER2", "RROWNER3", ...TENANTS, "PASSNGR", "SUBDIV", "COUNTRY"].join(","),
    geometryPrecision: "4", maxAllowableOffset: "0.0005", orderByFields: "OBJECTID", resultOffset: String(offset), f: "json",
  })}`;
}

/** Miles from a position to a line of [lon, lat] points (flat projection, good for tens of miles). */
export function milesTo({ lat, lon }, path) {
  const ky = 69.09, kx = ky * Math.cos(lat * Math.PI / 180);
  const pts = path.map(([x, y]) => [(x - lon) * kx, (y - lat) * ky]);
  let best = Infinity;
  for (let i = 0; i < pts.length; i++) {
    const [ax, ay] = pts[i], [bx, by] = pts[i + 1] || pts[i];
    const dx = bx - ax, dy = by - ay, l2 = dx * dx + dy * dy;
    const t = l2 ? Math.min(1, Math.max(0, -(ax * dx + ay * dy) / l2)) : 0;
    best = Math.min(best, Math.hypot(ax + t * dx, ay + t * dy));
  }
  return best;
}

const mark = (v) => { const t = String(v ?? "").trim(); return t && t !== "XXXX" ? t : null; };

/** Owners of main lines near a position, the nearest first, from the features of the answer. */
export function railroadsNear(pos, features) {
  const by = new Map();
  for (const { attributes: a = {}, geometry } of features || []) {
    const mi = Math.min(Infinity, ...(geometry?.paths || []).map((p) => milesTo(pos, p)));
    if (!(mi <= SEARCH_MI + 0.5)) continue;
    const owners = [...new Set([a.RROWNER1, a.RROWNER2, a.RROWNER3].map(mark).filter(Boolean))];
    const tenants = TENANTS.map((k) => mark(a[k])).filter((t) => t && !owners.includes(t));
    const transit = a.PASSNGR === "R"; // rapid transit and light rail
    const freight = !transit && [...owners, ...tenants].some((m) => !RAILROADS[m]?.passenger);
    for (const o of owners) {
      const r = by.get(o) || { mark: o, name: nameOf(o), mi: Infinity, freightMi: Infinity, line: null, tenants: new Set(), transit: true, itcs: {} };
      if (mi < r.mi) { r.mi = mi; r.line = String(a.SUBDIV ?? "").trim() || null; }
      r.transit &&= transit;
      const itc = lineItc(o, String(a.COUNTRY ?? "").trim());
      r.itcs[itc] = Math.min(r.itcs[itc] ?? Infinity, mi);
      if (freight) r.freightMi = Math.min(r.freightMi, mi);
      tenants.forEach((t) => r.tenants.add(t));
      by.set(o, r);
    }
  }
  // `itc`: the best of its lines here, `itcMi`: how far that line is, `notCanada`: it has other lines here, in Canada, without the radio
  return [...by.values()].sort((a, b) => a.mi - b.mi).map(({ itcs, ...r }) => {
    const itc = r.transit ? "no" : ["yes", "some", "unknown", "no", "none"].find((k) => itcs[k] != null);
    return { ...r, tenants: [...r.tenants].sort(), itc, itcMi: r.transit ? r.mi : itcs[itc], notCanada: !r.transit && itc !== "none" && itcs.none != null, codes: !!RAILROADS[r.mark]?.codes };
  });
}

/** "0.4 miles", "12 miles". */
export const milesText = (mi) => { if (mi < 0.1) return "less than 0.1 miles"; const t = mi < 10 ? mi.toFixed(1) : String(Math.round(mi)); return `${t} ${t === "1.0" ? "mile" : "miles"}`; };
const place = (r, mi = r.mi) => `${r.name}: ${milesText(mi)} away.`;

/** What each receiver can probably hear: { eot, hot, dpu, itc }, each { v, text }. */
export function hear(list) {
  const none = `There is no main line within ${SEARCH_MI} miles.`;
  const f = list.filter((r) => r.freightMi < Infinity).sort((a, b) => a.freightMi - b.freightMi)[0], T = NEAR_MI.train, I = NEAR_MI.itc;
  const train = (what) => {
    if (!f) return { v: "no", text: list.length ? "There is no line with freight trains near this position." : none };
    if (f.freightMi <= T.likely) return { v: "likely", text: `${place(f, f.freightMi)} ${what}` };
    if (f.freightMi <= T.possible) return { v: "possible", text: `${place(f, f.freightMi)} You need a good antenna in a high place.` };
    return { v: "unlikely", text: `${place(f, f.freightMi)} This is too far for the small radios on a train.` };
  };
  const eot = train("Most freight trains have a rear device.");
  const hot = train("The locomotive asks the rear device for its status.");
  const dpu = train("Only some trains have remote locomotives.");
  if (dpu.v === "likely") dpu.v = "possible";

  const first = (k, mi) => list.filter((r) => r.itc === k && r.itcMi <= mi).sort((a, b) => a.itcMi - b.itcMi)[0];
  const yes = first("yes", I.possible), some = first("some", I.possible), what = first("unknown", I.possible), no = first("no", Infinity), none_ = first("none", Infinity);
  let itc;
  if (yes) itc = yes.itcMi <= I.likely ? { v: "likely", text: `${place(yes, yes.itcMi)} This railroad uses the radio, but not on each line.` }
    : { v: "possible", text: `${place(yes, yes.itcMi)} You need a good antenna in a high place.` };
  else if (some) itc = { v: "possible", text: `${place(some, some.itcMi)} This railroad uses the radio on some lines only.` };
  else if (what) itc = { v: "unknown", text: `${place(what, what.itcMi)} fredhub does not know if this railroad uses the radio.` };
  else if (no) itc = { v: "no", text: `${place(no, no.itcMi)} It uses a different system, and fredhub cannot read it.` };
  else if (none_) itc = { v: "no", text: `${place(none_, none_.itcMi)} In Canada, only BNSF uses this radio.` };
  else itc = { v: "no", text: none };
  return { eot, hot, dpu, itc };
}

/** What the pages can show from the train-control radio of these railroads, as sentences. */
export function signalNotes(list) {
  const r = list.filter((x) => ["yes", "some"].includes(x.itc));
  if (!r.length) return [];
  const out = [];
  if (r.some((x) => x.codes)) out.push("Union Pacific: fredhub estimated the meaning of the signal codes from the trains on one line. A different line can be different.");
  const others = r.filter((x) => !x.codes);
  if (others.length) out.push(`${others.map((x) => x.name).join(", ")}: fredhub does not know what the signal codes mean. The pages show the code numbers.`);
  out.push("Positions, arrival times and the track diagram need rail information for the line. fredhub does not have it for a new line.");
  return out;
}

export const VERDICT = { likely: "Likely", possible: "Possible", unlikely: "Not likely", no: "No", unknown: "Unknown" };
const ITC_WORD = { yes: "Yes", some: "On some lines", no: "Different system", none: "Not in Canada", unknown: "Unknown" };

/** One sentence for the top of the result. */
export function summary(list) {
  if (!list.length) return `Nothing: there is no main line within ${SEARCH_MI} miles of this position.`;
  const h = hear(list), n = list.length;
  const good = Object.values(h).some((x) => x.v === "likely") ? "You can probably hear trains here."
    : Object.values(h).some((x) => x.v === "possible") ? "You can possibly hear trains here."
      : h.itc.v === "unknown" ? "fredhub does not know what you can hear here." : "You will probably hear nothing here.";
  return `${good} There ${n === 1 ? "is 1 railroad" : `are ${n} railroads`} with a main line within ${SEARCH_MI} miles.`;
}

export function resultHtml(list) {
  const h = hear(list);
  const rx = Object.keys(RECEIVERS).map((k) => `<li><span class="chip cov-${h[k].v}">${VERDICT[h[k].v]}</span><div><b>${esc(rxName(k))}</b><span>${esc(h[k].text)}</span></div></li>`).join("");
  const rows = list.map((r) => `<tr class="row"><td class="c1"><b>${esc(r.name)}</b>${r.name === r.mark ? "" : ` <span class="faint">${esc(r.mark)}</span>`}</td>
<td data-l="Nearest main line">${esc(milesText(r.mi))}${r.line ? ` <span class="faint">${esc(r.line)}</span>` : ""}</td>
<td data-l="Train-control radio">${esc(ITC_WORD[r.itc])}${r.notCanada ? ", but not in Canada" : ""}</td>
<td class="wrap" data-l="Other railroads on its lines">${r.tenants.length ? esc(r.tenants.map(nameOf).join(", ")) : "—"}</td></tr>`).join("");
  const notes = signalNotes(list).map((t) => `<li>${esc(t)}</li>`).join("");
  return `<section class="card"><h2>What you can hear</h2><p class="card-intro cov-sum">${esc(summary(list))}</p><ul class="cov-rx">${rx}</ul>
<p class="card-intro cov-foot">These answers are estimates from the distance only. Hills, buildings, your antenna and the number of trains are also important.</p></section>
${list.length ? `<section class="card"><h2>Railroads near this position</h2><div class="scroll"><table class="cards"><thead><tr><th>Railroad</th><th>Nearest main line</th><th>Train-control radio</th><th>Other railroads on its lines</th></tr></thead><tbody>${rows}</tbody></table></div></section>` : ""}
${notes ? `<section class="card"><h2>Signals and positions</h2><ul class="cov-notes">${notes}</ul></section>` : ""}
<p class="muted cov-src">Rail lines: North American Rail Network, U.S. Department of Transportation. Railroads with only other tracks near you are not in the list.</p>`;
}
