// The page Setup (#/setup): the settings that fredhub can save, what each receiver reports, and the
// text to copy for the compose file. Pure: no DOM and no network, testable with node.

import { ago, esc, num } from "./fmt.js";
import { parsePosition } from "./coverage-model.js";
import { chName, chTotal, instances } from "./decoders-model.js";
import { count } from "./words.js";
import { copyHtml } from "./copy.js";

/** What the select offers; other combinations from the compose file are added when they are in use. */
export const UNITS = { "mph,kmh": "mph, and km/h in small text", "kmh,mph": "km/h, and mph in small text", mph: "mph only", kmh: "km/h only", ms: "m/s only" };
export const MAX_LABEL = 60;

const posText = (p) => (p ? `${num(p.lat, 6)}, ${num(p.lon, 6)}` : "");

/**
 * The values of the form from /api/setup `settings`. `map` is "" while the user has not decided:
 * the page asks before it saves a position.
 */
export function formOf(s) {
  const undecided = s.map.source === "default" && !s.position.fixed;
  return {
    position: posText(s.position.value), map: undecided ? "" : s.map.value, station_label: s.station_label.value,
    timezone: s.timezone.value, speed_units: s.speed_units.value.join(","),
  };
}

const knownZone = (tz) => { try { return !!new Intl.DateTimeFormat("en-US", { timeZone: tz }); } catch (_) { return false; } };

/** The body of POST /api/setup: only what the user changed. { body } or { error, field }. */
export function changesOf(form, s) {
  const was = formOf(s), body = {};
  const changed = (k) => !s[k].fixed && form[k].trim() !== was[k];
  if (changed("position")) {
    if (!form.position.trim()) body.position = null;
    else {
      const p = parsePosition(form.position, { world: true });
      if (p.error) return { error: p.error, field: "position" };
      body.position = { lat: p.lat, lon: p.lon };
      if (!s.map.fixed && !form.map) return { error: "Select first if fredhub can use the map.", field: "map" };
    }
  }
  if (changed("map")) body.map = form.map;
  if (changed("station_label")) {
    const t = form.station_label.trim();
    if (t.length > MAX_LABEL) return { error: `The name can have ${MAX_LABEL} characters or fewer.`, field: "station_label" };
    body.station_label = t || null;
  }
  if (changed("timezone")) {
    const t = form.timezone.trim();
    if (t && !knownZone(t)) return { error: "This time zone is unknown. For example: America/Chicago.", field: "timezone" };
    body.timezone = t || null;
  }
  if (changed("speed_units")) body.speed_units = form.speed_units.split(",");
  return Object.keys(body).length ? { body } : { error: "You did not change a setting." };
}

/** What the page says when the hub refuses to save. */
export function refusal(status, text = "") {
  if (status === 401) return "The setup code is not correct. fredhub did not save the settings. A code works for one save: use the newest line of the log.";
  if (status === 429) return "Too many requests with a setup code. Try again in one minute.";
  if (status === 409) return "The compose file sets one of these values. fredhub did not save the settings.";
  return `fredhub did not save the settings.${text ? ` Its answer: ${text}` : ""}`;
}

const FIXED = "Set in the compose file. To change it here, remove it there.";
const field = (k, label, input, help, fixed) => `<div class="su-f" data-field="${k}"><label for="su-${k}">${label}</label><div>${input}
<p class="muted">${fixed ? `<b>${FIXED}</b> ` : ""}${help}</p></div></div>`;

/** The form. `geo`: the browser can give its position (a secure page only). */
export function formHtml(s, { geo = false, zones = [] } = {}) {
  const f = formOf(s);
  const off = (k) => (s[k].fixed ? " disabled" : "");
  const text = (k, more = "") => `<input class="input" id="su-${k}" name="${k}" autocomplete="off" value="${esc(f[k])}"${more}${off(k)}>`;
  const radio = (v, label) => `<label class="su-r"><input type="radio" name="map" value="${v}"${f.map === v ? " checked" : ""}${off("map")}> ${label}</label>`;
  const units = f.speed_units in UNITS ? UNITS : { ...UNITS, [f.speed_units]: f.speed_units };
  return `<section class="card"><h2>Settings</h2><form id="su-form" class="su">
${field("map", "Map", `<div class="su-radios" id="su-map" role="radiogroup" aria-label="Map">${radio("on", "On")}${radio("off", "Off: no request to other servers")}</div>`,
    "With the map on, fredhub sends the position to a public server (Overpass) to get the rail lines. It sends the approximate area to servers with U.S. government data to get the rail crossings and the mile markers. Each browser gets map pictures of your area from other servers.", s.map.fixed)}
${field("position", "Position of your antenna", `<span class="su-row">${text("position", ` placeholder="40.00, -100.00"`)}${geo && !s.position.fixed ? `<button type="button" class="btn" id="su-geo">Use the location of this browser</button>` : ""}</span>`,
    "Latitude, then longitude. fredhub has no login, so each visitor of these pages can see the position. A new position is for new trains and for the trains of the last 24 hours. Older trains do not change.", s.position.fixed)}
${field("station_label", "Name of this place", text("station_label", ` maxlength="${MAX_LABEL}" placeholder="Hilltop"`), "For texts such as “12 miles from Hilltop”. Without a name, the pages say “the receiver”.", s.station_label.fixed)}
${field("timezone", "Time zone", `${text("timezone", ` list="su-zones" placeholder="America/Chicago"`)}<datalist id="su-zones">${zones.map((z) => `<option value="${esc(z)}">`).join("")}</datalist>`,
    "Without a time zone, each browser shows its own time.", s.timezone.fixed)}
${field("speed_units", "Speed", `<select class="input" id="su-speed_units" name="speed_units"${off("speed_units")}>${Object.entries(units).map(([v, t]) => `<option value="${esc(v)}"${v === f.speed_units ? " selected" : ""}>${esc(t)}</option>`).join("")}</select>`,
    "The unit of speed on the pages.", s.speed_units.fixed)}
${field("code", "Setup code", `<input class="input mono" id="su-code" name="code" autocomplete="off" autocapitalize="characters" spellcheck="false" placeholder="ABCDE-FGHJK">`,
    `The code is in the log of fredhub. It shows that you operate this computer.</p>${copyHtml("su-cmd-code", 'docker compose logs fredhub | grep "setup code"')}<p class="muted">fredhub writes the code to the log at each start. A code works for one save. Then fredhub makes a new one: use the newest line.`, false)}
<div class="su-end"><button class="btn su-save">Save and restart fredhub</button><span id="su-msg" role="status"></span></div>
</form></section>`;
}

/** Each receiver that sent a report: if it reports now, and if it has decoded a message. Only the counters, no guess. */
export function receiversHtml(decoders, { now = Date.now(), liveMs = 300_000 } = {}) {
  const rows = instances(decoders, { now, liveMs }).flatMap((i) => i.channels.map((c) => {
    const s = c.stats || {}, n = chTotal(s), when = esc(ago(c.received_ms, now).toLowerCase());
    const live = now - c.received_ms < liveMs;
    const report = s.enabled === false ? `Disabled <span class="muted">(FREDD_ENABLED)</span>` : live ? `<span class="ok">Yes</span>, ${when}` : `<span class="bad">Not now</span>, last report ${when}`;
    const got = s.enabled === false ? "—" : n == null ? "No data" : n > 0 ? `<span class="ok">Yes</span>, ${count(n, "message")}` : "No message";
    return `<tr class="row"><td class="c1"><b>${esc(chName(s))}</b></td><td data-l="Program">${esc(i.name)}</td><td data-l="Sends reports">${report}</td><td data-l="Decoded messages">${got}</td></tr>`;
  })).join("");
  return `<section class="card"><h2>Receivers <span class="right"><a href="#/decoders">See Receivers →</a></span></h2>
${rows ? `<div class="scroll"><table class="cards"><thead><tr><th>Receiver</th><th>Program</th><th>Sends reports</th><th>Decoded messages</th></tr></thead><tbody>${rows}</tbody></table></div>
<p class="card-intro su-note">The number of messages starts at 0 when the program of the receiver starts. No message can also mean that no train was near.</p>`
    : `<div class="body">No receiver sent a report after fredhub started.</div>`}
<div class="body su-help"><p>A receiver without its USB radio sends no report, so it is not in this list. Its log tells the problem:</p>${copyHtml("su-cmd-log", "docker logs --tail 20 fredd-eot")}</div></section>`;
}

/** The services of docker-compose.example.yml, and the start of their names in .env. */
export const ROLES = {
  eot: { service: "fredd-eot", env: "FREDD_EOT" },
  hot: { service: "fredd-hot", env: "FREDD_HOT" },
  itc: { service: "fredd-itc", env: "FREDD_ITC" },
};

/** The input of fredd. A serial number has letters, digits and few signs: the others are left out. Without one: the first USB radio. */
const inputOf = (serial) => `rtlsdr:${String(serial).replace(/[^\w.-]/g, "") || "index=0"}`;

/** The two lines for the file .env. */
export function envText(role, serial = "") {
  const { env } = ROLES[role] || ROLES.eot;
  return `${env}_ENABLED=true\n${env}_INPUT=${inputOf(serial)}`;
}

/** The same two values in a compose file that does not read them from .env. */
export const composeText = (serial = "") => `      FREDD_ENABLED: "true"\n      FREDD_INPUT: "${inputOf(serial)}"`;

export function composeHtml(names) {
  const mono = (t) => `<span class="mono">${t}</span>`;
  return `<section class="card"><h2>USB radios</h2><p class="card-intro">fredhub cannot change the receivers. Copy these lines into the file ${mono(".env")}, then start the receiver again.</p><div class="body su-help">
<div class="su-row"><label for="su-role">Receiver</label> <select class="input" id="su-role">${Object.keys(ROLES).map((k) => `<option value="${k}">${esc(names(k))}</option>`).join("")}</select>
<label for="su-serial">Serial number of its USB radio</label> <input class="input" id="su-serial" autocomplete="off" spellcheck="false" placeholder="00000101"></div>
<p>The log of a receiver lists the serial numbers of all USB radios. Without a serial number, the lines use the first USB radio (${mono("index=0")}). That is correct only if you have one.</p>${copyHtml("su-cmd-serial", "docker logs fredd-eot 2>&1 | grep rtlsdr")}
<p>Put these lines in the file ${mono(".env")}, in the folder of ${mono("docker-compose.yml")}. If the file has lines with these names, replace them:</p>${copyHtml("su-env", envText("eot"))}
<p>Then start it again:</p>${copyHtml("su-cmd-up", "docker compose up -d fredd-eot")}
<details class="su-old"><summary>For a compose file from version 0.38.1 or older</summary>
<p>It does not have the name <span class="mono" id="su-name">FREDD_EOT_INPUT</span>, so it does not read these lines. Change the compose file: find <span class="mono">environment:</span> of the service <b class="mono" id="su-service">fredd-eot</b>, and <b>replace</b> its lines ${mono("FREDD_ENABLED")} and ${mono("FREDD_INPUT")}. If a name is there two times, Docker cannot read the file.</p>${copyHtml("su-compose", composeText())}</details></div></section>`;
}
