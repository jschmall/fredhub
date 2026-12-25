import { test } from "node:test";
import assert from "node:assert/strict";
import { RAILROADS, hear, milesTo, parsePosition, parseZip, queryUrl, railroadsNear, resultHtml, signalNotes, summary, zipPosition, zipUrl } from "../static/js/coverage-model.js";

const P = { lat: 40, lon: -100 };
/** A north-south line `mi` miles east of P. */
const line = (mi, owner, extra = {}) => {
  const lon = P.lon + mi / (69.09 * Math.cos(P.lat * Math.PI / 180));
  return { attributes: { RROWNER1: owner, ...extra }, geometry: { paths: [[[lon, 39.9], [lon, 40.1]]] } };
};
const near = (...f) => railroadsNear(P, f);
const verdicts = (l) => Object.fromEntries(Object.entries(hear(l)).map(([k, x]) => [k, x.v]));

test("a position from text", () => {
  for (const t of ["40, -100", " 40.0 -100.0 ", "40N 100W", "40° n, 100° w"]) assert.deepEqual(parsePosition(t), P, t);
  for (const t of ["", "Hilltop", "40", "95, -100", "40, 100", "-100, 40"]) assert.ok(parsePosition(t).error, t);
});

test("a ZIP code: its five digits, the request, and the middle of its area", () => {
  assert.equal(parseZip(" 60601 "), "60601");
  assert.equal(parseZip("60601-1234"), "60601");
  for (const t of ["", "6060", "606011", "40, -100", "60601' OR 1=1", "Hilltop"]) assert.equal(parseZip(t), null, t);
  assert.equal(new URL(zipUrl("60601")).searchParams.get("where"), "ZCTA5='60601'");
  assert.deepEqual(zipPosition([{ attributes: { INTPTLAT: "+41.8851550", INTPTLON: "-087.6215122" } }]), { lat: 41.885155, lon: -87.6215122 });
  assert.match(zipPosition([]).error, /no area for this ZIP code/);
});

test("the request has the position, main lines only, and the page offset", () => {
  const q = new URL(queryUrl(P, 2000)).searchParams;
  assert.equal(q.get("geometry"), "-100.0000,40.0000");
  assert.equal(q.get("where"), "NET='M'");
  assert.equal(q.get("resultOffset"), "2000");
});

test("railroads: the nearest line of each owner, with the other users", () => {
  assert.ok(Math.abs(milesTo(P, line(5, "UP").geometry.paths[0]) - 5) < 0.01);
  const l = near(line(8, "UP"), line(2, "XR", { TRKRGHTS1: "BNSF", TRKRGHTS2: "XR", TRKRGHTS3: " " }), line(4, "UP", { SUBDIV: "HILLTOP" }), line(40, "NS"), line(1, "XXXX"), line(1, null));
  assert.deepEqual(l.map((r) => [r.mark, Math.round(r.mi)]), [["XR", 2], ["UP", 4]]);
  assert.deepEqual(l[0].tenants, ["BNSF"]);
  assert.equal(l[1].line, "HILLTOP");
});

test("nothing near: each receiver says no, and the page says nothing", () => {
  assert.deepEqual(verdicts([]), { eot: "no", hot: "no", dpu: "no", itc: "no" });
  assert.match(summary([]), /^Nothing:/);
  assert.match(resultHtml([]), /no main line within 25 miles/);
  assert.doesNotMatch(resultHtml([]), /<table/);
});

test("the answer follows the distance", () => {
  assert.deepEqual(verdicts(near(line(1, "UP"))), { eot: "likely", hot: "likely", dpu: "possible", itc: "likely" });
  assert.deepEqual(verdicts(near(line(8, "UP"))), { eot: "possible", hot: "possible", dpu: "possible", itc: "likely" });
  assert.deepEqual(verdicts(near(line(20, "UP"))), { eot: "unlikely", hot: "unlikely", dpu: "unlikely", itc: "possible" });
});

test("train-control radio: a railroad without a source is unknown, a different system is no", () => {
  assert.equal(hear(near(line(1, "XR"))).itc.v, "unknown");
  assert.equal(hear(near(line(1, "LI"))).itc.v, "no");
  assert.equal(hear(near(line(1, "AMTK"))).itc.v, "possible");
  assert.equal(hear(near(line(1, "XR"), line(9, "NS"))).itc.v, "likely"); // the known one decides
  for (const r of Object.values(RAILROADS)) assert.ok([undefined, "yes", "some", "no"].includes(r.itc) && r.name);
});

test("rapid transit has no freight trains; a freight line next to it still counts", () => {
  assert.deepEqual(verdicts(near(line(1, "XT", { PASSNGR: "R" }))), { eot: "no", hot: "no", dpu: "no", itc: "no" });
  assert.equal(hear(near(line(1, "PATH"), line(2, "CSXT"))).eot.v, "likely");
  assert.equal(hear(near(line(1, "XT", { PASSNGR: "R" }), line(2, "XT"))).eot.v, "likely");
});

test("a passenger line counts for freight only when a freight railroad uses it", () => {
  assert.deepEqual(verdicts(near(line(1, "MNCW", { TRKRGHTS1: "AMTK" }))), { eot: "no", hot: "no", dpu: "no", itc: "no" });
  const h = hear(near(line(1, "NIRC"), line(8, "NIRC", { TRKRGHTS1: "UP" })));
  assert.equal(h.eot.v, "possible");
  assert.match(h.eot.text, /^Metra: 8\.0 miles away/);
});

test("signals: only Union Pacific has estimated codes", () => {
  assert.deepEqual(Object.entries(RAILROADS).filter(([, r]) => r.codes).map(([k]) => k), ["UP"]);
  assert.match(signalNotes(near(line(1, "NS")))[0], /^Norfolk Southern: fredhub does not know/);
  assert.deepEqual(signalNotes(near(line(1, "XR"))), []);
});

test("names from the rail map are escaped", () => {
  assert.doesNotMatch(resultHtml(near(line(1, "<img>", { SUBDIV: "<b>x", TRKRGHTS1: "<i>" }))), /<img>|<b>x|<i>/);
});
