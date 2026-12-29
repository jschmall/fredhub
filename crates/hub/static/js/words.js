// The words of the web pages, each in one place (docs/technical/web-ui.md, "Words"). The pages take their
// labels from here, the text boxes (tips.js) their explanations, and the page "What do these words
// mean?" (#/words) and docs/glossary.html (scripts/js/build-glossary.mjs) their terms.
// The language is ASD-STE100: sentences of 25 words or fewer, active voice, no contractions, and one
// word for one thing. js-tests/words.test.mjs does a check of these rules and of retired terms.
// No DOM access, so `node --test` can load this module.

/** Topics of the words page, in order. */
export const TOPICS = {
  train: "Trains and devices",
  time: "Position and time",
  signal: "Signals and track",
  power: "Brakes and power",
  sure: "How sure fredhub is",
  itc: "Train-control radio",
  rx: "Receivers and messages",
};

/**
 * The terms. key: { topic, name, tech, old, text, more, pages }.
 * `name`: the plain name that the pages show. `tech`: the technical name. `old`: names in versions
 * before 0.25.0. `text`: one or two sentences for a text box. `more`: more text for the words page.
 */
export const WORDS = {
  "rear-device": { topic: "train", name: "rear device", tech: "EOT, end-of-train device, FRED", old: "EOT unit",
    text: "A radio box on the last car of a train. It sends the brake air pressure and tells if the car moves.",
    more: "It also has a red light that flashes. Railroads call it a FRED, and fredhub has its name from it. The device number belongs to the box, not to the train. The same box can be on a different train later.",
    pages: "Live, Trains, Train details, Equipment, Message log" },
  "front-device": { topic: "train", name: "front device", tech: "HOT, head-of-train device", old: "Head end, head-end link, polling",
    text: "A radio box in the locomotive at the front. It asks the rear device for its status.",
    more: "In an emergency, it can also tell the rear device to apply the brakes. When fredhub hears it, the locomotive and the rear device are parts of the same train.",
    pages: "Live, Trains, Train details, Equipment, Message log" },
  "remote-locomotive": { topic: "train", name: "remote locomotive", tech: "DPU, distributed power", old: "DPU unit, remote",
    text: "A locomotive farther back in the train, with no crew. The lead locomotive controls it by radio.",
    more: "Long trains use remote locomotives in the middle or at the rear. fredhub hears their radio, but the radio does not give a locomotive number.",
    pages: "Live, Trains, Train details, Message log" },
  "lead-locomotive": { topic: "train", name: "lead locomotive", tech: "DPU lead",
    text: "The locomotive that controls the remote locomotives of a train. It is usually at the front.",
    pages: "Live, Train details, Message log" },
  "locomotive-number": { topic: "train", name: "locomotive number", tech: "road number", old: "Road number",
    text: "The number on the side of a locomotive, after the initials of its railroad. For example: XR 4417.",
    more: "XR is an example, not a real railroad. Railroads use a number again after some years, so use the number and the date in a search.",
    pages: "Live, Trains, Train details, Equipment" },
  "radio-id": { topic: "train", name: "radio ID", old: "Radio",
    text: "The address of the train-control radio in a locomotive. It is not the locomotive number.",
    more: "fredhub learns which radio is in which locomotive. The radio history of a locomotive shows the changes.",
    pages: "Train details, Equipment, Message log" },
  "number-source": { topic: "train", name: "number source", old: "Number from, live handshake, import",
    text: "How fredhub knows the locomotive number: heard by radio, or from a list that a person imported.",
    more: "An estimated number comes from the radio ID and can be wrong. A number from a message replaces it.",
    pages: "Live, Trains, Train details, Equipment" },
  visit: { topic: "train", name: "visit", old: "Visit, pass, presence",
    text: "A time when fredhub heard a locomotive or a rear device without a long break.",
    more: "A visit does not always mean that the train passed the receiver.",
    pages: "Equipment, Message log" },
  "train-record": { topic: "train", name: "train record", old: "Passage, record",
    text: "All that fredhub knows about one train. The number is the number of the record in fredhub.",
    pages: "Train details" },
  "other-records": { topic: "train", name: "other records", old: "Locomotives only, polling, idle EOT, DPU only",
    text: "Radio messages that fredhub cannot match to a moving train. For example: a locomotive without a train, or a rear device that does not move.",
    pages: "Trains" },

  "on-the-way": { topic: "time", name: "On the way", old: "Approaching, soon",
    text: "The train comes nearer. Its front has not passed the receiver yet.",
    more: "The Live page shows trains up to 15 miles away, if your fredhub has no other distance set (FREDHUB_LIVE_DISTANCE_MI). It does not show a train that is more than 3 miles away and does not come nearer.",
    pages: "Live, Trains, Train details" },
  "here-now": { topic: "time", name: "Here now", old: "Passing, now",
    text: "The front of the train passed the receiver. The rear has not passed yet.",
    pages: "Live, Trains, Train details" },
  "just-passed": { topic: "time", name: "Just passed", old: "Leaving",
    text: "The rear of the train passed the receiver in the last 5 minutes.",
    more: "When fredhub has no data for the rear, it uses 3 minutes after the front.",
    pages: "Live, Trains, Train details" },
  "still-nearby": { topic: "time", name: "Still nearby",
    text: "The train passed the receiver and then stopped near it. fredhub still hears it.",
    more: "The train stays on the Live page until fredhub has not heard its rear device this near for 10 minutes. Copies from a repeater do not count.",
    pages: "Live, Trains, Train details" },
  parked: { topic: "time", name: "Parked",
    text: "The rear device of the train reported no motion for 30 minutes or more. fredhub still hears it.",
    more: "When the rear device reports motion, the train is not parked any more, but it stays on the list. It then shows as \"Moves away\" if it passed the receiver before. When fredhub does not hear the device for 10 minutes, the train leaves the list. A train without a rear device is never shown as parked. A rear device that is not on a train can also show as parked.",
    pages: "Live, Trains, Train details" },
  "moves-away": { topic: "time", name: "Moves away",
    text: "The train goes away from the receiver.",
    more: "There are two cases. fredhub first heard the train when it was already on the far side of the receiver. Or the train was parked, moves again, and fredhub still hears its rear device. A repeater can send the messages of a rear device on from many miles away.",
    pages: "Live, Trains, Train details" },
  "position-unknown": { topic: "time", name: "Position unknown", old: "In range, heard",
    text: "fredhub hears a radio on this train, but the radio does not tell where the train is.",
    pages: "Live, Trains, Train details" },
  distance: { topic: "time", name: "distance", old: "mi out",
    text: "The distance along the rail line from the front of the train to the receiver. It is an estimate.",
    pages: "Live" },
  direction: { topic: "time", name: "direction",
    text: "The direction of the train on this rail line. The railroad direction can be different from a compass.",
    more: "The names of the directions come from the line data. fredhub finds the direction from the order of the signal sites and the radio towers.",
    pages: "Live, Trains, Train details" },
  "front-passed": { topic: "time", name: "front passed", old: "Head at station, head passes",
    text: "The time when the front of the train passed. The signal behind the front changes at that time.",
    more: "fredhub estimates the time at the receiver from the signal sites on the two sides, or from the last signal site.",
    pages: "Live, Trains, Train details, Signals" },
  "rear-passed": { topic: "time", name: "rear passed", old: "Rear at station, EOT closest, block clear",
    text: "The time when the last car passed. It comes from the rear device, or from a signal that changes back.",
    pages: "Live, Train details, Signals" },
  speed: { topic: "time", name: "speed", old: "Wayside speed",
    text: "An estimate. fredhub divides the distance between signal sites by the time between them.",
    pages: "Live, Trains, Train details" },
  "rear-speed": { topic: "time", name: "speed from the rear device", tech: "Doppler speed", old: "Doppler",
    text: "A second estimate of the speed. The frequency of the rear device changes when it passes, as the sound of a siren does.",
    pages: "Trains, Train details" },
  length: { topic: "time", name: "length", old: "Block clearing",
    text: "An estimate. fredhub multiplies the speed by the time between the front and the rear at a signal.",
    more: "If a signal stays red for a different reason, the result is too long. A length of more than 4 miles shows as not reliable.",
    pages: "Live, Trains, Train details" },

  "signal-site": { topic: "signal", name: "signal site", tech: "wayside", old: "Wayside",
    text: "A place next to the track with signals, and sometimes switches. Its radio tells what the signals show.",
    pages: "Live, Train details, Signals, Message log" },
  "site-id": { topic: "signal", name: "site ID", tech: "WIU address (Wayside Interface Unit)", old: "WIU",
    text: "The radio address of a signal site.",
    more: "The 12 digits give the railroad, the line, the group and the site.",
    pages: "Signals, Message log" },
  signal: { topic: "signal", name: "signal", old: "Aspect",
    text: "A light next to the track that tells a train crew what to do. Each signal is for trains in one direction.",
    more: "The railroad does not publish its signal codes. fredhub estimated their meaning from train movements. A meaning can be incorrect.",
    pages: "Live, Train details, Signals" },
  switch: { topic: "signal", name: "switch", old: "N, R",
    text: "Track that moves, to send a train to the main route or to the other route.",
    more: "The main route is the usual position (normal). The other route is the second position (reverse).",
    pages: "Live, Signals" },
  "mile-marker": { topic: "signal", name: "mile marker", tech: "milepost, MP", old: "Milepost",
    text: "A number that gives a position on the rail line in miles, as on a highway.",
    pages: "Live, Train details, Signals" },
  "line-section": { topic: "signal", name: "line section", tech: "subdivision", old: "Subdivision",
    text: "The railroad name for one part of a rail line.",
    pages: "Live, Signals" },
  "track-diagram": { topic: "signal", name: "track diagram", old: "Line, line diagram",
    text: "The rail line as a straight line. It shows the signals and the trains in the order of the mile markers.",
    pages: "Live" },
  "site-equipment": { topic: "signal", name: "equipment at this site", old: "Layout, mismatch",
    text: "The number of switches and signals. If a report does not agree with the imported list, the page tells you.",
    pages: "Signals" },
  "late-change": { topic: "signal", name: "late signal change", old: "Late block clear",
    text: "The signal changed too late for the rear of this train. A different train or a different route kept it red.",
    more: "fredhub does not use a change that comes more than 3 times later than usual, and at least 10 minutes later.",
    pages: "Train details, Signals" },
  "not-rear": { topic: "signal", name: "not the rear of the train",
    text: "The signal behind the train changed back, but this time does not show where the rear of the train was.",
    more: "For example, the change was too late, or it does not agree with the other signals that the train passed. fredhub does not use it for the rear or for the length.",
    pages: "Train details, Signals" },
  "signal-change": { topic: "signal", name: "signal change", old: "Signal behind the head",
    text: "What the signal showed before and after the front of the train passed.",
    pages: "Train details, Signals" },

  "brake-air": { topic: "power", name: "brake air pressure", tech: "brake pipe pressure, BP", old: "Brake pipe",
    text: "The air pressure in the brake hose of the train. About 90 psi releases the brakes. A lower pressure applies them.",
    more: "The rear device measures this pressure at the last car. This shows that the air gets to the full length of the train.",
    pages: "Live, Trains, Train details, Equipment, Message log" },
  "train-brake": { topic: "power", name: "train brake", tech: "automatic brake", old: "Auto brake",
    text: "The brake for all cars. A larger reduction of the air pressure gives a stronger brake.",
    pages: "Train details, Message log" },
  "loco-brake": { topic: "power", name: "locomotive brake pressure", tech: "brake cylinder pressure, BC", old: "Brake cylinder, BC",
    text: "The air pressure that pushes the brakes of the locomotive. Zero means that they are released.",
    pages: "Train details, Message log" },
  "brake-setting": { topic: "power", name: "brake setting pressure", tech: "equalizing reservoir pressure, ER", old: "ER",
    text: "The pressure that the crew selects for the train brake. The brake air pressure follows it.",
    pages: "Message log" },
  "air-tank": { topic: "power", name: "air tank pressure", tech: "main reservoir pressure, MR", old: "Main reservoir, MR",
    text: "The pressure in the main air tank of the locomotive. It supplies the brakes.",
    pages: "Train details, Message log" },
  "power-level": { topic: "power", name: "power level", tech: "throttle notch, N1 to N8", old: "Throttle, N6",
    text: "The power of a locomotive, in steps from 1 (lowest) to 8 (highest).",
    pages: "Live, Train details, Message log" },
  "electric-brake": { topic: "power", name: "electric brake", tech: "dynamic brake", old: "Dynamic",
    text: "The motors of the locomotive make the train slow, without air.",
    pages: "Train details, Message log" },
  "loco-state": { topic: "power", name: "locomotive state", tech: "lead mode, remote mode", old: "Mode",
    text: "What the locomotive does: power, idle or electric brake.",
    pages: "Train details, Message log" },
  "radio-group": { topic: "power", name: "radio group", tech: "DPU train key", old: "Key",
    text: "A number that the lead locomotive and its remote locomotives send. fredhub uses it to keep trains apart.",
    more: "The true meaning of this number is unknown.",
    pages: "Train details" },

  likely: { topic: "sure", name: "Likely", old: "probable, ◐",
    text: "There is good evidence for this match, but it is not certain.",
    pages: "All pages" },
  possible: { topic: "sure", name: "Possible", old: "possible, ○",
    text: "This is a weak match. fredhub heard the two things at about the same time.",
    pages: "All pages" },
  estimated: { topic: "sure", name: "Estimated", tech: "±", old: "◇, estimated, inferred, interpolated, extrapolated",
    text: "fredhub calculated this value from other data. The number after ± is the usual size of the error.",
    more: "The true value can be outside this range.",
    pages: "All pages" },
  "no-data": { topic: "sure", name: "No data", tech: "—",
    text: "fredhub does not have this value. Select the mark to see the reason.",
    pages: "All pages" },
  disagree: { topic: "sure", name: "Two methods disagree", tech: "≠", old: "sources disagree",
    text: "Two methods gave different results. The page shows the result that fredhub uses.",
    pages: "Trains, Train details" },
  match: { topic: "sure", name: "match", old: "Joined, fits, ambiguous joins",
    text: "fredhub puts messages from different radios together as one train. It uses their time and place.",
    more: "If a part can belong to more than one train, fredhub does not match it. The train details list these uncertain matches.",
    pages: "Trains, Train details, Equipment" },

  "train-control": { topic: "itc", name: "train-control radio", tech: "ITC, Interoperable Train Control, 220 MHz", old: "ITC network",
    text: "The radio network of the railroad safety system (PTC). That system can stop a train automatically.",
    more: "fredhub gets the signals, the locomotive numbers, the direction, the speed and the length from this network.",
    pages: "Train-control radio, Receivers, Message log" },
  "radio-tower": { topic: "itc", name: "radio tower", tech: "base station", old: "Base, serving base",
    text: "A fixed station of the train-control radio. It sends messages to locomotives and signal sites.",
    pages: "Live, Train details, Equipment, Train-control radio" },
  "tower-change": { topic: "itc", name: "tower change", tech: "handover", old: "Handover",
    text: "A locomotive moves from one radio tower to the next. The order of the towers shows its direction.",
    pages: "Train details, Equipment" },
  "tower-message": { topic: "itc", name: "tower ID message", tech: "beacon", old: "Beacon",
    text: "A short message that a radio tower sends about every 18 seconds, with its position and channel.",
    pages: "Train-control radio, Message log" },
  "traffic-level": { topic: "itc", name: "traffic level", tech: "utilization", old: "Utilisation",
    text: "How much the tower is in use, from one value in its ID message. This meaning is not proven.",
    pages: "Live, Train-control radio" },
  "tower-timing": { topic: "itc", name: "tower timing", tech: "base timing", old: "Base timing",
    text: "A message that keeps the time of the radios the same. It has an offset and a sequence number.",
    pages: "Train-control radio, Message log" },
  "message-type": { topic: "itc", name: "message type", tech: "link type", old: "Link type",
    text: "The kind of train-control message. The railroads do not publish the types, so some names are not proven.",
    pages: "Train-control radio, Message log" },
  "channel-use": { topic: "itc", name: "channel in use", tech: "gate duty", old: "Gate duty",
    text: "The part of the time when the receiver heard a signal on the channel.",
    pages: "Train-control radio, Receivers" },
  noise: { topic: "itc", name: "background noise", tech: "noise floor", old: "Floor",
    text: "The signal level of a channel when no radio transmits.",
    pages: "Train-control radio, Receivers" },
  "frequency-error": { topic: "itc", name: "frequency error", tech: "receiver offset, carrier offset", old: "Receiver offset",
    text: "The difference between the frequency of the receiver and the frequency of the radio towers.",
    pages: "Train-control radio, Receivers" },

  receiver: { topic: "rx", name: "receiver", tech: "decoder, fredd", old: "Decoder",
    text: "A radio and its program. It changes radio signals to messages. fredhub uses four kinds of receiver.",
    pages: "All pages" },
  "receiver-state": { topic: "rx", name: "On, Late report, No report, Disabled", old: "live, late, not live, disabled",
    text: "On: the receiver sent a report in the last 5 minutes. No report: fredhub got no report for 5 minutes.",
    pages: "Receivers" },
  "processing-speed": { topic: "rx", name: "processing speed", tech: "realtime", old: "Realtime",
    text: "The correct value is 1.0. A value below 0.9 means that the receiver loses data.",
    pages: "Receivers" },
  "lost-data": { topic: "rx", name: "lost data", tech: "overflows", old: "Overflows",
    text: "The number of times that the program was too slow for the radio.",
    pages: "Receivers" },
  "signal-level": { topic: "rx", name: "signal level", tech: "dBFS", old: "Power, level",
    text: "How strong a radio signal is. The value is negative, and a value nearer to zero is stronger.",
    pages: "Receivers, Message log" },
  damaged: { topic: "rx", name: "damaged messages", tech: "check failed, CRC fail", old: "Check failed, CRC fail",
    text: "Messages with too many errors. fredhub does not use them.",
    pages: "Train-control radio, Receivers" },
  repaired: { topic: "rx", name: "repaired messages", tech: "BCH, Reed-Solomon", old: "BCH-fixed, RS",
    text: "Messages with a small number of errors. The receiver corrected them.",
    pages: "Message log" },
  message: { topic: "rx", name: "message", tech: "frame, packet", old: "Frame, packet",
    text: "One set of data that a radio sends.",
    pages: "All pages" },
  transmission: { topic: "rx", name: "transmission", tech: "burst", old: "Burst",
    text: "A group of messages that one device sends in a short time.",
    pages: "Train details, Message log" },
  "test-channel": { topic: "rx", name: "test channel", tech: "probe", old: "Probe",
    text: "A different frequency where fredhub looks for similar messages. Their true meaning is unknown.",
    pages: "Receivers, Message log" },
  repeater: { topic: "rx", name: "repeater", old: "Second transmitter",
    text: "A radio on the ground that sends the messages of the rear device again, so that they go farther.",
    more: "A repeater does not move. For the speed and for the time when the rear passed, fredhub uses only the messages that come directly from the train.",
    pages: "Train details, Message log" },
  "rear-light": { topic: "rx", name: "rear light", tech: "marker light", old: "Marker",
    text: "The red light on the rear device. The message tells if it is on.",
    pages: "Message log" },
  paired: { topic: "rx", name: "paired with front device", tech: "arm status", old: "Arm",
    text: "A rear device obeys an emergency command only from the front device that it is paired with.",
    pages: "Message log" },
};

/** The explanation of a term, for a text box. */
export const wordText = (key) => WORDS[key]?.text || "";
export const cap = (s) => { const t = String(s ?? ""); return t.charAt(0).toUpperCase() + t.slice(1); };
/** The plain name of a term with a capital: "Rear device". */
export const Name = (key) => cap(WORDS[key]?.name || key);

/** The four kinds of receiver: `what` it hears, with the technical name. */
export const RECEIVERS = {
  eot: { name: "Rear devices", tech: "EOT", one: "Rear device", rx: "rear device receiver (EOT)", word: "rear-device" },
  hot: { name: "Front devices", tech: "HOT", one: "Front device", rx: "front device receiver (HOT)", word: "front-device" },
  dpu: { name: "Remote locomotives", tech: "DPU", one: "Remote locomotives", rx: "remote locomotive receiver (DPU)", word: "remote-locomotive" },
  itc: { name: "Train-control radio", tech: "ITC", one: "Train-control radio", rx: "train-control receiver (ITC)", word: "train-control" },
};
/** "Rear devices (EOT)". */
export const rxName = (k) => `${RECEIVERS[k].name} (${RECEIVERS[k].tech})`;

/** What a signal shows, by symbol class (waysides-model `aspectClass`): the label and what it means. */
export const SIGNALS = {
  clear: { label: "Clear", text: "The track ahead is clear." },
  approach: { label: "Caution", text: "The train must prepare to stop at a signal ahead." },
  diverging: { label: "Other track", text: "The train moves to a different track at the switch." },
  restricting: { label: "Very slow", text: "The train must move slowly and be ready to stop." },
  stop: { label: "Stop", text: "The train must not pass this signal." },
  dark: { label: "No light", text: "The signal shows no light. Some signals have light only when a train comes." },
  unknown: { label: "Unknown", text: "fredhub does not know the meaning of this signal code." },
  none: { label: "No data", text: "fredhub has not heard this signal." },
};
/** The symbol class of an aspect name of the hub ("diverging clear", "middle"), "unknown" without a name. */
export function signalClass(aspect) {
  const a = String(aspect || "");
  if (a === "approach" || a === "middle") return "approach";
  if (a.startsWith("diverging")) return "diverging";
  return ["clear", "restricting", "stop", "dark"].includes(a) ? a : "unknown";
}
export const signalLabel = (aspect) => SIGNALS[signalClass(aspect)].label;

/** The state of a train that is active now: label and term. */
export const STATES = {
  approaching: { label: "On the way", word: "on-the-way" },
  passing: { label: "Here now", word: "here-now" },
  leaving: { label: "Just passed", word: "just-passed" },
  nearby: { label: "Still nearby", word: "still-nearby" },
  parked: { label: "Parked", word: "parked" },
  away: { label: "Moves away", word: "moves-away" },
  heard: { label: "Position unknown", word: "position-unknown" },
};

/** The hub's confidence words. */
export const CONFIDENCE = { confirmed: "Certain", probable: "Likely", possible: "Possible", inferred: "Estimated", estimated: "Estimated", unknown: "Unknown" };
export const confidence = (c) => CONFIDENCE[c] || cap(c);

/** Record classes of the Trains list. */
export const CLASS_LABEL = {
  train: "Trains", locos_only: "Locomotives only", polling: "Front devices only",
  idle: "Rear devices that do not move", dpu_only: "Remote locomotives only",
};

/** "Southbound": the direction name comes from the line data. */
export const bound = (dir) => (dir ? `${cap(dir)}bound` : "");
/** The imported name of a signal site, but not "intermediate", which many have; else "". */
export const ownName = (w) => { const n = String(w?.name || "").trim(); return /^intermediate\b/i.test(n) ? "" : n; };
/**
 * The number of a signal site without a name: its group number on the line ("799900204003" -> "40"). It is a part of the
 * address, so it does not change when fredhub learns more of the line. Two lines can have the same number.
 */
export const siteNo = (w) => { const s = String(w?.wiu || "?"); return /^\d{12}$/.test(s) ? String(+s.slice(7, 10)) : s; };
/** A signal site inside a sentence: "CP Hilltop", or "site 40". */
export const siteWord = (w) => ownName(w) || `site ${siteNo(w)}`;
/** The name of a signal site: its own name (a control point), else "Mile 246.1", else "Signal site 40". */
export const siteName = (w) => ownName(w) || (w?.milepost != null ? `Mile ${+(+w.milepost).toFixed(1)}` : `Signal site ${siteNo(w)}`);
/** "towards CP Hilltop": a direction (`direction` of a train) that fredhub learned from the trains, without a compass; else "". */
export const towards = (d) => (!d?.value && d?.towards ? `towards ${siteWord(d.towards)}` : "");
/** "Southbound train", "Train towards CP Hilltop", or "Train, direction unknown". `d`: `direction` of the train. */
export const trainPhrase = (d) => (d?.value ? `${bound(d.value)} train` : towards(d) ? `Train ${towards(d)}` : "Train, direction unknown");

/** "1 message", "2 messages". */
export const count = (n, one, many = `${one}s`) => `${Number(n).toLocaleString("en-US")} ${Number(n) === 1 ? one : many}`;

/** Locomotive power and state in words: "N6" -> "power level 6 of 8". */
export function powerText(v) {
  const s = String(v ?? "");
  const m = /^N([1-8])$/.exec(s);
  if (m) return `power level ${m[1]} of 8`;
  return { dynamic: "electric brake", dynamic_setup: "electric brake ready", idle: "idle", power: "power" }[s] || s.replace(/_/g, " ");
}

/** The pages: menu label and title, the line under the title, the old name, and what the page tells. */
export const PAGE_WORDS = {
  live: { name: "Live", href: "#/", intro: "Trains near the station now, and trains that passed today.",
    text: "The trains that are near now, a map, a track diagram and the trains that passed today." },
  trains: { name: "Trains", href: "#/trains", intro: "Each row is one train that fredhub heard.",
    text: "A list of trains with their time, direction, locomotives, speed and length." },
  playback: { name: "Playback", href: "#/playback", intro: "The trains of the last 24 hours again, on a map. Places between two signal sites are estimates.",
    text: "Shows where the trains of one rail line were in the last 24 hours, with a time bar and four speeds." },
  train: { name: "Train details", old: "Train", intro: "",
    text: "All data about one train. Select a train on a different page to open this page." },
  equipment: { name: "Equipment", href: "#/equipment/locos", intro: "Locomotives and rear devices that fredhub heard.",
    text: "Each locomotive and each rear device, with the trains that it was on." },
  waysides: { name: "Signals", old: "Waysides", href: "#/waysides", intro: "What each signal on the line shows now, and in the last hours.",
    text: "The signals and the switches of the rail line, now and in the last 24 hours." },
  itc: { name: "Train-control radio", old: "ITC network", href: "#/itc",
    intro: "Railroads use this radio network to control train safety systems (PTC). This page shows the network for radio experts.",
    text: "For radio experts: the radio towers, the channels and the types of message." },
  decoders: { name: "Receivers", old: "Decoders", href: "#/decoders",
    intro: "fredhub uses four radio receivers. This page shows if they operate correctly.",
    text: "Shows if each radio receiver operates correctly. Look here when data is missing." },
  raw: { name: "Message log", old: "Raw data", href: "#/raw/eot",
    intro: "All radio messages that fredhub received. The newest message is first. This page is for radio experts.",
    text: "For radio experts: each radio message that fredhub received." },
  setup: { name: "Setup", href: "#/setup",
    intro: "Settings of fredhub, and a check of your receivers after the installation.",
    text: "The position, the name, the time zone, the map and the speed units. It also shows which receivers send reports." },
  coverage: { name: "What can I hear?", href: "#/coverage",
    intro: "Find the railroads near a position, and what each radio receiver can probably hear there.",
    text: "The railroads near a position, and what each radio receiver can probably hear there. Use it before you buy a receiver." },
  words: { name: "What do these words mean?", href: "#/words", intro: "The words that these pages use, with their technical names.",
    text: "This page." },
};
