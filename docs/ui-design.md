# fredhub UI redesign (design, for approval)

Status: **approved by the owner on 2026-12-18** (all [open questions](#open-questions-for-the-owner) as
recommended); built one step per release in the order of the [build plan](#build-plan). Built so far: the shell and
foundations (0.12.0), Live table view (0.13.0), Live full view with the map, train bands and line diagram (0.14.0),
the other pages (0.15.0 to 0.20.0).

**Since 0.25.0 the pages use plain words** ([Words](#words)): page names, labels and details moved. The sections
Words, Pages and navigation, Confidence display, Pages and Signal aspects tell the current state. The field matrix,
API changes, build plan and session notes keep the technical names and the page names of their time, and the
[mockups](#mockups) show the old words.

## Goals

1. **Live**: the road number of every passing locomotive, and everything else that can be recorded about each train:
   direction, speed, length, EOT / HOT / DPU, the wayside track. The train symbol is not on the air and is never shown.
2. **Show everything the site records, hide what the running decoders cannot supply** (owner rule):
   `/api/config` `sources` says which decoders are live; the map is shown only while ITC, EOT and HOT are all live,
   otherwise the pages are tables.
3. **One product**: today's pages grew one release at a time (dashboard, trains, EOT / HOT decodes, passes, units,
   DPU, locomotives, waysides, decoders). The redesign gives them one shell, one vocabulary and one visual system.

Design principles that follow from these:

- **Road number first.** A train is named by its locomotives (`XR 4417 +3`), not by an EOT address or a record id.
  Where no road number is known, the next best name is used: EOT unit, then DPU train key, then the time.
- **Every value says where it came from and how sure it is.** The train model (0.11.0) already gives each value a
  `source` and a `confidence`; the UI shows both the same way everywhere ([Confidence](#confidence-display)).
- **Three states for a field, never a guess:** a value; "—" (the decoder is live but did not measure it here, with
  the reason on hover or tap); hidden (the decoder that supplies it is not live).
- **Live by default.** The landing page is Live. Lists update in place; nothing needs a reload.

## Words

The reader is a person who lives near a rail line and knows nothing about radio or railroads. The language is
ASD-STE100: active voice, simple tenses, no contractions, sentences of 25 words or fewer (20 for instructions), one
word for one thing, American spelling.

- **One place.** Shared words are in `js/words.js`: `WORDS` (terms with the plain name, the technical name, the old
  name and the explanation), `RECEIVERS`, `SIGNALS`, `STATES`, `CONFIDENCE`, `CLASS_LABEL`, `PAGE_WORDS`. The hub sends
  codes only; the reasons for missing values are `REASONS` in `js/fmt.js`. A page does not make its own word for a term.
- **Three levels.** (1) Live, Trains, Signals and Equipment use plain words. (2) Values for experts are one click or tap
  away: a text box, a "Technical details" section, "Show technical columns". (3) Train-control radio, Receivers and
  Message log keep technical data, with a short introduction and the technical name after the plain name.
- **Text boxes.** `tip(text, {word})` and `term(key, html)` make a label with an explanation (`js/tips.js`: hover, focus
  or tap). The box has a link to the term on the page `#/words`.
- **No more than the data supports.** A value is measured, estimated ("about", "±", "Estimated") or unknown ("No data"
  with the reason). "Likely" and "Possible" are for matches.
- **The receiver's place** has the name `FREDHUB_STATION_LABEL`; without it, texts say "the receiver" (`withStation()`).
  Line, place and direction names come from the data, never from the code.
- **Checks.** `js-tests/words.test.mjs` reads all text in the static files and fails on a retired term, a contraction or
  a long sentence. `docs/glossary.html` comes from the same words: `node scripts/js/build-glossary.mjs` writes it, and
  `js-tests/glossary.test.mjs` fails when it is not up to date.

## What the data looks like (prod, 0.11.0, 2026-12-18)

Read from the read-only API, to size the pages:

| Item | Volume | Consequence for the UI |
|---|---|---|
| `/api/trains?hours=24` | 48 records: 15 `train`, 7 `polling`, 24 `itc`, 2 `dpu`; 1 record with all four sources | Most `itc` records are a single locomotive visit that fitted no train (no waysides, not at the station). They go in their own list, "Locomotives heard, not on a train", not between the trains. |
| Source mixes | eot+hot 11, itc 24, hot 7, eot+hot+dpu 2, eot+hot+itc+dpu 1 | The joined record is still rare: every page must look right with any subset. |
| Waysides | 52 heard, 48 with a position | The line diagram and the map have enough points. |
| Locomotives | 101 radios with a road number (86 imported) | The Equipment list needs search and a "heard 24 h" filter. |
| Bases | 9 from beacons | Fits one table. |
| ITC packets | ~870 a minute; CNTL 45%, wayside 41%, QSTAT 7% | Never sent to the browser one by one, except on the Raw data page when asked. |
| Live socket | `/api/live` is a **WebSocket** (not SSE), with `kind` = frame (EOT/HOT), `dpu`, `itc` (beacon ping), `probe`, `decoder` | No event for train records, wayside changes or locomotive visits yet: [API changes](#api-changes-for-the-build-sessions) A3. |

## Information architecture

### Pages and navigation

| # | Page | Route | Purpose | Name before 0.25.0 |
|---|---|---|---|---|
| 1 | **Live** | `#/` | Trains near now, map and track diagram, or a table while the map is off; the trains of today | |
| 2 | **Trains** | `#/trains` | One row for each train, with filters and search | |
| 3 | **Train details** | `#/train/{id}` | One joined record: what each receiver added, with the evidence | Train |
| 4 | **Equipment** | `#/equipment/{locos,eot,dpu}`, `#/loco/{radio}`, `#/eot/{addr}` | Every locomotive and rear device heard | |
| 5 | **Signals** | `#/waysides`, `#/wayside/{wiu}` | Signals and switches now and over time | Waysides |
| 6 | **Train-control radio** | `#/itc` | Radio towers, channels, message rates by type | ITC network |
| 7 | **Receivers** | `#/decoders` | Receiver health, and which data the pages show because of it | Decoders |
| 8 | **Message log** | `#/raw/{eot,hot,dpu,itc,probe}` | Every message, newest first, with new messages as they arrive | Raw data |
| 9 | **What do these words mean?** | `#/words`, `#/words/{term}` | The terms, the receivers and the signal colors | (new) |

Navigation, in four groups:

- **Trains**: Live, Trains, Equipment
- **Railroad**: Signals
- **Technical**: Train-control radio, Receivers, Message log
- **Help**: What do these words mean?

Desktop (≥ 760 px): a left sidebar (212 px) with the groups, and at the bottom the **receiver status** (one text: "All
receivers are on", or how many do not report; its box names them), "Map off" while the map is off, the connection state
with the time, and the theme switch. Phone (< 760 px): a top bar with the brand and the receiver status, and a **bottom
tab bar** with Live, Trains, Equipment, Signals and More (the other pages and the theme switch).

Old routes keep working: `#/dashboard`, `#/live` → `#/`; `#/eot`, `#/hot` → `#/raw/eot|hot`; `#/passes`,
`#/pass/{id}` → `#/raw/eot` (filtered); `#/units`, `#/unit/{a}` → `#/equipment/eot`, `#/eot/{a}`; `#/locos` →
`#/equipment/locos`; `#/dpu`, `#/dpu/{id}` → `#/trains?kind=dpu`, the joined record that holds the DPU train;
`#/record/{id}` → `#/train/{id}`; `#/train/{unit}/{start}` → the record whose EOT part it is.

### The source rule

The shell reads `/api/config` `sources` at start and every 30 s, and updates it at once from each `decoder` event on
the live socket (a decoder counts as live while it has sent stats in the last 5 minutes, as the hub does now).

The text on the pages is "On", "Late report", "No report" and "Disabled" for a receiver, and "Map off" for table view.

- **Mode**: *full view* while ITC, EOT and HOT are all live; else *table view*. Full view adds the map, the line
  diagram and train positions on Live. All other pages look the same in both modes; only their fields change.
- **Field visibility**: each field names the sources it needs ([matrix](#field--source-matrix)). A field whose
  sources are not all live is **hidden**: the column, the tile or the row is left out, not shown empty. A field
  whose sources are live but which has no value for this train shows **"—"** with the reason (for example "no clear
  pass: slow, stopped or closest approach not heard").
- **Records from the past** keep what was recorded (see [open question 1](#open-questions-for-the-owner)): the Live
  page and the "now" rows follow the live sources strictly; the Trains list and a Train page show recorded values
  even if their decoder is down now, with the source chip drawn dashed ("HOT not live now").
- **Change of mode** while a page is open: a banner says what changed and when ("The map is off. The front
  device receiver (HOT) sent no report after 1:05 PM PST. The map comes back automatically."). The layout changes
  once, after the source has been down for the 5-minute window, so a short gap does not make the page jump.
- **DPU** is on two receivers (457 band on fredd-eot, 452 band on fredd-hot). The DPU source counts as live when
  either band is; the Decoders page says which band. DPU fields of a train are not hidden when one band is down,
  but the Decoders page and the train's DPU section say "452 band not live".

## Field → source matrix

Starting from Session 5's table in [design.md](design.md) (Train model), extended to every field the pages show.
"Hidden" means the field, column or section is left out while that source is not live.

| Field | API (record unless noted) | Source | Confidence the API gives | Shown on | When the source is not live |
|---|---|---|---|---|---|
| Road number, railroad | `locos[].number`, `.railroad` | ITC | per loco: `probable` / `possible` (join), number itself confirmed (handshake) | Live card, Trains, Train, Equipment | hidden; the train is named by its EOT unit |
| Locomotive radio ID, base handover | `locos[].radio_id`, `.handover` | ITC | as above | Train, Equipment | hidden |
| Direction | `direction.value`, `.sources[]`, `.disagree` | ITC | `inferred` (waysides), `probable` (handover), `possible` (base order) | Live, Trains, Train | hidden |
| Head at the station | `at_station.head_ms`, `.error_s` | ITC | `estimated` ± s | Live, Trains, Train | hidden; Trains sorts by EOT closest approach instead |
| Waysides passed, head / clear times, aspects | `waysides[]` | ITC | `inferred` (code tables) | Live card (count), Train | hidden |
| Leg speeds | `legs[]` | ITC | `estimated` ± mph | Train | hidden |
| Wayside speed | `speeds.wayside` | ITC | `estimated` ± mph | Live, Trains, Train | hidden |
| Length, block clearing | `length.block` | ITC | `estimated` ± mi | Live, Trains, Train | hidden |
| Train position, approaching / ETA | new: `position`, `state`, `eta_s` (A2) | ITC | `estimated` | Live (map, line diagram, card) | hidden; no map in table view anyway |
| Line, station milepost | `line`, `at_station.station_milepost` | ITC + line data | confirmed (site data) | Live, Train | hidden |
| Signals and switches now, history | `/api/itc/waysides`, `/{wiu}` | ITC | aspects `inferred`/`confirmed` per code table; layout `inferred`/`confirmed` | Waysides, Live (map, line diagram) | page shows "ITC not live: last known state at …" and greys the states |
| Bases, channels, packet rates | `/api/itc`, new A8 | ITC | beacon fields per docs/itc.md | ITC network, map | page shows the last known values, greyed, with the time |
| EOT unit address | `unit_addr`, `eot` | EOT | `eot.confidence` (`probable` when corroborated) | Live, Trains, Train, Equipment | hidden |
| Brake pipe (min, max, last), motion, marker, battery | `min_pressure`, `max_pressure`, `last_pressure`, `moving_frames`, bursts | EOT | confirmed (decoded) | Live, Trains, Train | hidden |
| EOT closest approach (rear at the station) | `eot.closest` | EOT | `possible` (RF peak), `probable` (Doppler fit) | Train | hidden |
| Doppler speed | `speed`, `speeds.doppler` | EOT | `estimated`, or `speed.none` reason | Trains, Train | hidden |
| Transmitters, bursts, carrier offset chart | `transmitters`, `/api/trains/{id}` bursts | EOT | confirmed / settled flags | Train (EOT section) | hidden |
| Length, EOT after head | `length.eot` | ITC + EOT | `estimated` ± mi | Train, Trains (second value) | hidden |
| Doppler vs wayside speed | `speeds.compare` | ITC + EOT | `disagree` flag | Live, Trains, Train | hidden |
| Head-end link (HOT polls this EOT) | `hot_frames`, HOT frames in `/api/trains/{id}` | HOT (+ EOT for the link) | confirmed | Live, Trains, Train | hidden |
| Polling records (HOT to an EOT not heard) | `kind: polling` | HOT | confirmed | Trains (filter) | the filter chip is hidden |
| DPU train: lead throttle, mode, brakes; remote BP, MR, BC | `dpu` | DPU | join `probable`; values confirmed | Live, Trains, Train | hidden (per band, see the source rule) |
| Joined record: parts, sources, notes | `parts`, `sources`, `notes` | each part's decoder | ambiguous joins listed in `notes` | Train (Notes), Trains (footer count) | the parts of a down decoder are kept for past records |
| Map with train positions | — | ITC + EOT + HOT | — | Live | table view |
| Receiver health | `/api/decoders` | any | — | Decoders, shell | always shown |

## Confidence display

The API uses six words. The pages show them as words, never as a mark or a color alone (`CONFIDENCE` in `js/words.js`,
one set of helpers in `js/fmt.js`).

| API value | On the pages | Example |
|---|---|---|
| `confirmed` | the value only | `13579` |
| `probable` | "likely" after the value | `XR 4402 likely` |
| `possible` | "possible" after the value | `XR 4402 possible` |
| `inferred` | "Estimated" in the text box or in the note at the foot of the page | `Very slow` |
| `estimated` | "about", or the size of the error in a small font | `47 mph (±4)` |
| `unknown` | "Unknown", with the code on the technical pages | `Unknown (code 22)` |
| *(no value, receiver on)* | "No data" in the faint color, dotted underline | the reason is in the text box |

- **Source chips** (`EOT` blue, `HOT` teal, `DPU` amber, `ITC` violet) are on Train details, with the technical columns
  of Trains, and on the technical pages. A chip is dashed when that receiver sends no report.
- A length over 4 miles shows "Not reliable": a signal that stays red for a different reason makes it too long.
- Hover, focus or tap on a label with a dotted underline opens its box; the next tap closes it.
- A note at the foot of the main pages explains "Likely", "Possible", "±" and "No data".

**Disagreement** (`direction.disagree`, `speeds.compare.disagree`, a locomotive whose visit goes the other way): the page
says that two methods disagree and gives both results. Train details has a table of the evidence for the direction. The
main value stays the model's choice; the UI never picks a side itself.

## Pages

Each page: purpose, layout, and what changes while a receiver is off. The labels are in [Words](#words), the sources of
the fields in the [matrix](#field--source-matrix). Links to a mockup show the layout, with the old words.

### Live

`#/` ([map on](ui-mockups/live.html), [map off](ui-mockups/live-table.html)). See what is near now, at a glance.

- **Header**: "Live - Nearest Line 850m (0.53 mi) - Example Subdivision" (the nearest main line in the OSM rail, else the
  nearest track; just "Live" without that data), then the number of trains in each state.
- **Map** (left): muted base tiles, the monitored line thicker than other rail, signal sites (two halves, one for each
  direction), the receiver, each train as a band from front to rear with an arrow and its first locomotive number.
  Controls: Map / Satellite, Radio towers. A key with the signal names.
- **Trains now** (right): one card for each train: direction, state, one or two sentences that tell where it is and when it
  arrives, then locomotives, speed and length, then what the rear of the train does. "Technical details" has the rest
  (mile markers, brake air pressure, front device, remote locomotives, signal sites passed).
- **States**: On the way, Here now, Just passed, Position unknown come from the API `state`. "Moves away" is made in the
  page: the API says `passing`, but the first signal site of the train is already past the receiver.
- **Track diagram** (full width): the line as a straight line in mile-marker order, the receiver as a dashed line, the
  signals for each direction above and below, the trains as bars. "Reverse" exchanges its ends.
- **Other locomotives**: heard, but on no train. **Earlier today**: the last trains.
- Map off (ITC, EOT or HOT sends no report): the banner, and "Trains now" as a table. Columns of a receiver that sends no
  report are left out, and a line under the table names them. The track diagram stays while ITC is on.
- Phone: cards first, then a 240 px map with its key below; the track diagram is hidden (too wide).

### Trains

`#/trains` ([mockup](ui-mockups/trains.html)). Find a train and compare trains.

- Time range (Today, 24 hours, 3 days, 7 days, Select dates), spreadsheet download (CSV of every record that passes the
  filters), search (locomotive, rear device, radio ID), direction. Pages of 100, grouped by day.
- Columns: time at the receiver (or "First heard"), direction, locomotives, speed, length. "Show technical columns" adds
  the columns of the EOT, HOT and DPU receivers with their chips; the browser keeps the choice.
- "Other records" opens the class filter: locomotives only, front devices only, rear devices that do not move, remote
  locomotives only.
- Receiver off: its columns are left out, unless a past row on the page has a value from it; then the chip is dashed.
  The class of an off receiver shows only while it counts records.
- Every record is listed, also the trains that Live does not show (`hidden` of `/api/trains/active` is not used here).
- Phone: each row is a block; cells without a value are left out.

### Train

`#/train/{id}` ([mockup](ui-mockups/train.html)), title "Train details". Everything known about one train, with the evidence.

- **Top card**: direction, locomotives, state, source chips, record number and date. **Tiles**: front passed, speed, length,
  rear passed, heard for; each with its error and one sentence about the method.
- **Movement of the train** (ITC): x = time, y = mile marker. Front line through the front points, rear line through the
  rear points, the shaded area between them is the train, the receiver is a dashed line, the time when the rear device
  was nearest is a diamond. A rear point more than 3 × the median delay (at least 10 min) after the front is drawn apart
  as a "late signal change" and is not used. Extrapolated parts are dashed, with their error.
- **Locomotives**, **Direction** (the evidence), **Rear of the train** (brake air pressure chart, rear device, speed from
  the rear device), front device and remote locomotives, **Signal sites passed**, how fredhub matched the parts, and
  why values are missing. Values for experts are in sections that open; they stay open when the page updates.
- For a past record, the sections of an off receiver stay when the record has a value from it (chip dashed).
- An ID that went away goes to the record that has the train now (`/api/trains/lookup?id=&t=`).

### Equipment

`#/equipment` ([mockup](ui-mockups/equipment.html)). Every locomotive and rear device heard, and its history.

- Tabs: Locomotives, Rear devices, Remote locomotives (a text only: their addresses do not stay with one unit, A10).
- Lists: number, last heard, number of trains. Filters: Last 24 hours, All, Never heard (only imported), railroad.
- Details (right panel, or a page on a phone): last heard, trains, visits by day with the radio towers. "Technical
  details" has the radio IDs over time, where the number came from and the message counts.
- A tab of an off receiver stays: it is history.

### Signals

`#/waysides` ([mockup](ui-mockups/waysides.html)). The signals and switches, now and over time.

- Line choice (from the line data), then **Signals now**: mile marker, name, signals, switches, last change, with a key.
  Filters: Last 24 hours, All, Changed in the last 10 minutes; "More filters" has the ones for experts.
- **History** after the list: one lane for each signal in mile-marker order, colored by state over time, with the trains.
- Site details: each signal with its direction, switches, the trains that passed; sections with all changes and with the
  technical data (site ID, equipment, position source).
- ITC off: the last known states, faint, with the time.

### Train-control radio

`#/itc` ([mockup](ui-mockups/itc.html)). The health and shape of the 220 MHz network, for radio experts.

- Range 1 hour, 24 hours, 7 days. Tiles: messages per minute, radio towers, channels, locomotives now, frequency error
  (shows if `FREDD_PPM` is right).
- Messages by type (stacked area), radio towers (a row opens: IDs, positions, timing, message types), channels, message
  types with their code and a link to Message log.
- IDs heard 10 times or less without a tower ID message are counted apart: they are probably reception errors. The
  traffic level is the `util` byte out of 255; its meaning is not proven.
- ITC off: last known values, without "Locomotives now"; the receiver columns show the last report.

### Receivers

`#/decoders` ([mockup](ui-mockups/decoders.html)). Receiver health, and why a page does or does not show something.

- One tile for each receiver: On, Late report, No report or Disabled, with the program and the last report; DPU by band.
- A card for each program: processor use, lost data, and per channel processing speed, signal level and messages. "Radio
  settings" has the input, frequency, gain and correction.
- What the pages show now: the field groups of the matrix, "Shown" or "Not shown". The number of stored messages. The
  test channels, if there are any.

### Message log

`#/raw/{kind}` ([mockup](ui-mockups/raw.html)). Every decoded message, for checks and debugging.

- Tabs: Rear devices (EOT, messages of one transmission together), Front devices (HOT), Remote locomotives (DPU, by
  message or by train), Train-control radio (ITC), Test channels.
- ITC: filter by type and channel, search by radio ID, site ID or address. A row opens to the parsed fields and the
  payload in hex, with the address bytes marked. A HOT row opens to its codes and parity.
- Paged by ID (`before`), newest first. "Show new messages" adds messages as they arrive, at most 10 rows a second.

## Live behaviour

**Transport**: keep the existing WebSocket `/api/live` (reconnect after 3 s, as now). SSE would need a second
endpoint and gives nothing here. On (re)connect the page reloads its data with the REST calls, then applies events.

**Events** (existing → new, see A3):

| Event | Today | Used by |
|---|---|---|
| frame (EOT/HOT) | yes | Live card (brake pipe, motion, "EOT heard" on an approaching train), Raw data |
| `dpu` | yes (no payload used) | Live card (throttle), Raw data |
| `itc` beacon ping | yes | map pings, ITC network |
| `decoder` | yes | shell source pills, mode, Decoders |
| `train` | **new** | Live cards and positions, Trains rows (insert / update in place), Train page |
| `wayside` | **new** | map and line diagram aspects, Waysides, the active train's next wayside |
| `loco` | **new** | Live card road numbers as soon as a handshake names them, Equipment "now" |
| `itc_packet` | **new, opt-in** (`/api/live?topics=itc_packet`) | Raw data live tail only |

**A train's life on the Live page** (state from the API, A2; the UI only draws it):

1. **Approaching**: a wayside track is moving toward the station (head not yet past it). The card slides in at
   the top with a short accent outline; the map band and the line diagram bar appear at the head position; the
   state says the distance and an ETA with its error (from the wayside speed). Fields not measured yet say why
   ("EOT: not heard yet", "Length: measured when the train clears the blocks at the station").
2. **Passing**: the head has passed the station. The state badge pulses; values fill in as parts join (EOT closest
   approach, DPU, HOT link): a value that changes flashes once (1 s background fade, as `tr.new` today).
3. **Leaving**: the EOT closest approach has passed, or the head is past the station by more than the train length;
   the card dims slightly; the map band keeps moving away.
4. **Gone**: no part has updated for 10 minutes, or the head is past the last wayside of the diagram. The card
   collapses (200 ms) into the first row of "Earlier today".

Records that only exist as a locomotive visit go to "Locomotives heard, not on a train" and move into a card if the
model later joins them. With `prefers-reduced-motion` the slide, pulse and collapse are off.

**Update cadence**: today the model rebuilds the last day every minute. For Live, a train should appear within
seconds of the first wayside drop: A4 asks for an incremental update of open records on each wayside change (or a
10 s cycle for the last 2 hours), and for the `train` event to carry only records that changed.

## Visual system

### Type

- System UI stack (`system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`), 14 px base, line height 1.45;
  tabular numbers everywhere (`font-variant-numeric: tabular-nums`). No web fonts (offline, no extra requests).
- **Road numbers**: weight 750, the railroad initials smaller and muted (`XR 4417`). Sizes: 30 px (Train hero),
  26 px (Live card), 17 px (lists), 14 px (inline).
- Page title 20 px / 650; section headers 14 px / 600; labels 11–12 px muted; group labels 11 px upper case with
  letter spacing. Monospace (`ui-monospace`) only for IDs, hex and times with ms.

### Colours

Tokens are CSS custom properties, set once for light and once for dark (`data-theme` = auto / light / dark, as
today; auto follows the system).

| Token | Light | Dark | Use |
|---|---|---|---|
| `--bg` / `--panel` / `--panel-2` | `#f4f5f7` / `#ffffff` / `#f0f2f5` | `#0e1114` / `#161a1f` / `#1d2228` | page, cards, table day rows |
| `--text` / `--muted` / `--faint` | `#15191e` / `#5b6674` / `#8a94a1` | `#e7eaee` / `#9aa5b1` / `#6c7682` | text levels |
| `--line` | `#dfe3e8` | `#2a3038` | borders |
| `--accent` | `#c2410c` | `#fb923c` | brand, active nav, the passing train |
| `--ok` / `--warn` / `--bad` / `--info` | `#15803d` / `#b45309` / `#b91c1c` / `#1d4ed8` | `#4ade80` / `#fbbf24` / `#f87171` / `#93c5fd` | health, disagree, errors, approaching |
| Source `eot` / `hot` / `dpu` / `itc` | `#1d4ed8` / `#0f766e` / `#a16207` / `#7c3aed` | `#7aa7ff` / `#2dd4bf` / `#f5c04a` / `#b79cff` | source chips and column groups |

The accent stays fredhub's orange. ITC keeps the violet that bases already use on the map.

### Signal aspects

Aspect colours follow the lineside convention, each with its own **shape** so they differ without colour:

| Class (code table) | Name on the pages | Light / dark | Shape |
|---|---|---|---|
| clear | Clear | `#16a34a` / `#4ade80` | filled circle |
| approach, middle aspect | Caution | `#ca8a04` / `#facc15` | filled circle |
| diverging | Other track | `#0891b2` / `#22d3ee` | filled circle |
| restricting | Very slow | `#ea580c` / `#fb923c` | diamond |
| stop | Stop | `#dc2626` / `#f87171` | square |
| dark | No light | `#9aa3ae` / `#5f6873` | hollow circle |
| code not in the table | Unknown | grey, dashed outline | hollow dashed circle |
| not heard | No data | faint | dashed outline, no fill |

Switches: "Main route" (normal) or "Other route" (reverse, diverging color). The names of the signals come from the code
table, which is an estimate; the pages say so in the key and in the text boxes.

### Map styling

- Base tiles: CARTO Positron (light) and Dark Matter (dark), Esri imagery as "Satellite" (as today; `map_tiles`
  config stays). OSM rail lines in `--map-rail` at 1.6 px; the monitored line (the line data's line) at 4 px in
  `--map-line`.
- Wayside: a 12 × 24 px symbol, upper half = signals facing the rising direction, lower half = the other way, each
  half the most restrictive aspect of that side; a popup lists every device.
- Base: the existing tower symbol in ITC violet, the coverage ring dashed at 6% fill, the beacon ping animation.
- Train: a 9 px band along the line from head to rear (accent for passing, `--info` for approaching, muted for
  leaving), an arrow at the head, a label card with direction arrow, lead road number and `+n`.
- Station: a ring with a dot, label "station" (the real name stays out of the repository; the instance can show a
  configured name).

### Mobile and narrow layout

- Breakpoints: **≥ 1100 px** two columns on Live and Equipment; **760–1100 px** one column, sidebar kept;
  **< 760 px** phone: top bar + bottom tab bar, 10 px page padding, tables become stacked rows (`table.cards`),
  cells with no value are left out, the line diagram is hidden, the map is 240 px high.
- Touch targets at least 40 px high in the tab bar and filters; popovers open on tap.
- The phone layout is designed first for Live and Trains (the owner checks those on the go).

### Accessibility

Text contrast ≥ 4.5:1 in both themes (muted text too); state never by colour alone (shapes for aspects and
confidence, text for states); keyboard focus visible; charts have `aria-label` and a table fallback ("Show as
table"); `prefers-reduced-motion` turns off pulses and slides.

## Tech

**Keep vanilla JS + Leaflet, no build step.** The hub serves static files from the binary; a toolchain (npm, a
bundler, a framework) would add a Docker build stage, a lock file and supply-chain updates, for pages that are lists,
cards and SVG charts. Estimated cost of a framework (Preact/Svelte + Vite): a Node stage in `docker/Dockerfile`
(+1–2 min per build, +~200 MB build cache), `package-lock.json` upkeep, and a rewrite of all pages at once instead of
one per release. Not worth it.

What changes in the code:

- Split `app.js` (1,076 lines) into **native ES modules** (`<script type="module">`, no bundler):
  `js/shell.js` (nav, sources, mode, theme, live socket), `js/router.js`, `js/api.js`, `js/fmt.js` (time in the
  browser's zone, units, `fmtValue` with confidence and source, reasons), `js/charts.js` (the SVG chart helpers that
  exist), `js/map.js` (Leaflet), and one module per page `js/pages/*.js`. The vendored Leaflet stays.
- One stylesheet `css/fredhub.css` from `docs/ui-mockups/shell.css` (tokens, shell, building blocks).
- A small store: `sources`, `config`, `active trains`, updated by events; pages subscribe and re-render their part.
- Time: everything shown in the station's zone (`FREDHUB_TIMEZONE`, else the browser's own zone; PST/PDT for the
  owner), with the zone name in the shell clock.
- Tests: `node --test` for `fmt.js`, `router.js` and the event reducer, run in a `node:20` container by a new
  `scripts/js-test.sh` (like `scripts/cargo.sh`; no Node needed on the host); a headless-Chromium screenshot smoke
  test of each route at 1366 and 390 px against the synthetic demo database (the README screenshots already come
  from one); Rust tests for every API change.
- `scripts/ui-dev.sh`: serves `crates/hub/static/` and proxies `/api` (REST and WebSocket) to a hub URL given on the
  command line, so a build session can try a page against real data without deploying.

## API changes for the build sessions

Each item is small and lands in the release of the page that needs it. Backward compatible unless marked.

- **A1. Time fields of `/api/trains`** (built in 0.15.0; fields in design.md, "Train model") (Session 5 flag). Today the top-level `start_ms`/`end_ms` are the **EOT
  presence** for a record with an EOT part and the **span** for others (seen in prod: an ITC record has
  `start_ms == span.start_ms`; a joined record has `start_ms` = EOT start, `end_ms` = EOT end, `span.end_ms` 5 h
  later). The list is also filtered on the stored `end_ms` and sorted by it, not by the head time.
  Change: the UI reads only `span` (extent), `anchor_ms` (when the train was at the station) and `eot.start_ms` /
  `eot.end_ms`; document the top-level pair as "EOT presence, legacy" in design.md and drop it at 1.0. Add
  `sort=anchor` (default for the new UI) and `since`/`until` (ms) next to `hours`, filtering on span overlap.
- **A2. Active trains**: `GET /api/trains/active` (or `?active=1`): records with any part updated in the last
  10 minutes, each with `state` (`approaching` / `passing` / `leaving`), `position` (`milepost`, `lat`, `lon`,
  `ms`, `method`, `error_mi`) for the head, `rear_position` when the length is known, and `eta_s` + `distance_mi`
  while approaching. The rules of the [life on the Live page](#live-behaviour) are computed in the hub.
- **A3. Live events** on `/api/live`: `{"kind":"train","record":{…summary…}}` when a record is created or changes
  (state, parts, a value), `{"kind":"wayside","wiu":…,"devices":[…],"ms":…}` on each wayside change,
  `{"kind":"loco","radio_id":…,"number":…,"base":…,"visit_id":…}` on a visit start, handover or first number.
  Optional topics: `/api/live?topics=itc_packet` adds every packet (Raw data only).
- **A4. Faster model for open records**: update the open records on each wayside change and each EOT burst (or a
  10 s cycle for the last 2 h instead of the 1 min cycle of the last day). Measure the cost on the prod copy first.
- **A5. Reasons for missing values** (the list's in 0.15.0, the Train page's in 0.16.0), like `speed.none` today: `speeds.wayside.none`, `length.none`,
  `at_station.none`, `eot.none` (for example `no_block_clearing_at_station`, `not_at_station`, `no_eot_presence_fits`,
  `ambiguous`).
- **A6. `/api/config`**: `mode` (`full` / `table`), `sources.*.since_ms` (when it last changed state, for the
  banner), `dpu_bands` (`457`, `452`: live or not), and `line` (railroad, line, rising / falling direction names,
  station milepost, station label from an env var) so no page hard-codes "north" or a milepost.
- **A7. Line geometry**: `GET /api/itc/line` (or a `facing` field per signal in `/api/itc/waysides`): the waysides of
  the station's line in milepost order, each signal's facing (from the line data's `first_signal` rule), milepost
  equations, the station milepost. Used by the line diagram, the map symbols and the Waysides lanes.
  Built in 0.14.0 as `GET /api/itc/line` (fields in design.md, "Line geometry").
- **A8. ITC network stats** (built in 0.19.0; fields in design.md, "ITC network stats"): `GET /api/itc/stats?hours=`: packets per link type per 10 min, per channel the packets a
  minute, CRC fails, floor and gate duty (from fredd's `itc_channels` stats, which the hub receives but does not
  keep), base distance from the station.
- **A9. Locomotives** (built in 0.17.0; fields in itc.md): `/api/itc/locos` adds `now` (an open visit) and `serving_base`; `/api/itc/locos/{radio}` adds
  the train records its visits joined (`id`, `anchor_ms`, direction), linked by radio and time: a visit within 60 min
  of a train the radio is joined to is a fragment of that train; a radio that "fits N trains" is shown as that.
- **A10. Equipment** (built in 0.17.0): `/api/units` adds trains and last polling; `/api/dpu/units` only if DPU addresses are stable.
  Not built (Session 12 decision): in the first 9 days of DPU data, few DPU trains a day were heard, most of the
  addresses only once, and an address heard again was a remote in two trains and the lead in a third, so an address
  cannot yet be shown to stay with one unit. The DPU tab says so; check again when weeks of data are kept.
- **A11. Wayside history in one call** (built in 0.18.0; fields in design.md, "Wayside history"):
  `GET /api/itc/waysides/history?line=&since=`: the changes of every wayside of a line (instead of 50 calls to
  `/api/itc/waysides/{wiu}`), with each wayside's aspect lanes and the trains that passed (late block clears flagged).
- **A12. Record class and search** (built in 0.15.0): a `class` field (`train`, `locos_only`, `polling`, `idle`, `dpu_only`) so the
  Trains filters need no client rules; `q=` search (road number, EOT unit, radio ID); counts per class in the
  response; `format=csv`.

## Build plan

One release per step, in order. Each: the page(s) behind a working route, old routes redirected, CHANGELOG line,
tests below, deploy by the coordinator, owner look on the real site before the next step.

Order changed by the owner on 2026-12-18: Live comes right after the shell. Until the Trains list lands (S10),
links to "all trains" open the old list inside the new shell.

| Session | Release | Scope | API | Tests |
|---|---|---|---|---|
| 7 | 0.12.0 | **Shell and foundations** (done): ES module split (old pages keep their content, in `js/legacy/`), `css/fredhub.css` tokens and shell, sidebar groups, phone tab bar + "More" sheet, source chips + mode + banner, theme, clock in the station's zone, router with all redirects, `fmt.js` (`fmtValue`, confidence, source chips, reasons), `sources.js` (the hide rule), `scripts/js-test.sh`, `scripts/ui-dev.sh`, headless smoke test of every route; Live = placeholder + the old map (full view only) | A6, `/api/trains/lookup` (old part links, record-id fallback), `FREDHUB_STATION_LABEL`, `FREDHUB_TIMEZONE` | `node --test` (fmt, router, redirects, hide rule); Rust tests for `/api/config` fields, lookup, embedded files; smoke of every old and new route; screenshots at 1366/390, light/dark |
| 8 | 0.13.0 | **Live, table view**: cards and tables, train life states (approaching → passing → leaving → gone), live events, "Locomotives heard, not on a train", Earlier today | A2, A3, A4 | Rust: state machine on the replay (expected times), event emission; JS: event reducer; CPU of A4 on the prod copy; manual: watch one real train on the phone |
| 9 | 0.14.0 | **Live, full view**: map restyle, train bands, line diagram (also in table view while ITC is live, open question 2) | A7 | Positions vs the replay's wayside times; full ↔ table switch when a source goes down (simulated stats gap); screenshots light/dark |
| 10 | 0.15.0 | **Trains** list (done) | A1, A5, A12 | Rust: sort/filters/since-until/class/CSV on a fixture DB and the replay DB; JS: row renderer for each source subset (16 combinations) and hidden columns; screenshots |
| 11 | 0.16.0 | **Train** page incl. time-and-position chart (done) | A5 (the rest) | Replay test record (`replay_train`) rendered: chart points match `waysides[]`; every section hidden / shown per source subset; prod-copy check through `ui-dev.sh` |
| 12 | 0.17.0 | **Equipment** (done: locomotives, EOT units; DPU units not listed, see A10) | A9, A10 | Rust: loco trains link; JS: binding history; screenshots |
| 13 | 0.18.0 | **Waysides** (done: lanes, table, detail) | A11 | Rust: history call vs the per-WIU call; lanes match the change list; screenshots |
| 14 | 0.19.0 | **ITC network** (done) | A8 | Rust: stats buckets from a fixture; channel stats kept across restarts; screenshots |
| 15 | 0.20.0 | **Decoders and Raw data**; remove the old pages (`js/legacy/`, `css/legacy.css`) and dead code | `itc_packet` topic | Rust: topic filter; JS: tail throttle; final pass of every route, both themes, both widths; README screenshots renewed from the demo DB |

### Notes for the join tuning session (from Session 11, prod records of 24 h, 0.15.0)

The join rules were not changed in 0.16.0. What the real records show:

- **Locomotives only** (135 of 170 records): every one is a single locomotive visit with no base handover
  (a visit heard at one base only), so it cannot join by the handover rule. All 135 overlap a wayside track
  in time. 115 of them are radios that are joined to some train record the same day, and 42 (53 within 30 min,
  59 within 60 min) are fragments of the same locomotive's presence on a train it is joined to: the radio's
  sightings are split into several visits (gaps of 12 to 60 min, median visit 13 min), and only the visit with
  the handover joins. Idea: join or hide a handover-less visit of a radio that is on a train whose span it
  overlaps (or within the visit gap of it), instead of a record of its own.
- **Ambiguous locomotives**: 11 records note a radio that "fits 4 / 5 / 11 trains". One radio is near all day
  (a local or yard unit); it should not be a candidate for every passing train (the shuttle rule did not catch it).
- **Late block clears**: 48 of 259 block clears in 22 tracks (12 tracks) came more than 3 × the median delay
  after the head, up to 6.3 h: the signal behind stayed at stop (a following train, a held route). They are not
  the rear. `length.block` already ignores delays over 20 min, but the record's span ends at the last
  wayside's block clear, so a late clear there stretches "In range" (and the list's span filter) by hours.
- 9 of 30 `train` records are tracks that never reach the station (`not_at_station`); one head at the station is
  extrapolated past the end waysides.

### Notes from Session 12 (Equipment, prod records of about 20 h, 0.16.0)

The Equipment page links visits to trains by radio and time; the records are as the model stores them.

- Of 150 locos_only records, 66 are fragments of a train the same radio is joined to (within 60 min of its span),
  10 belong to radios the model noted as "fits N trains" (one radio fits 12 trains in one long visit), and 74 are
  on no train of that radio: visits hours away from its trains, all overlapping two or more other train spans.
- The busiest radios have no road number (up to 45 visits a day each). They come in pairs whose IDs differ only in
  the first byte (`49…` and `83…`, same last two bytes): one device under two address forms, or not a locomotive.
  Worth a look before a radio without a number joins a train.
- 4 radios have more than one binding; the binding history shows them.

### Notes from Session 13 (Waysides, a copy of prod's wayside data of about 22 h, 0.17.0)

The Waysides page shows the records' passages as they are; the record spans and the join rules were not changed.

- **Block clears at control points**: 336 of 550 passages were at waysides with a switch (control points). Their
  signals rest at stop: they go back to a proceed code only when the next route is set, so 255 of the 258 passages
  without a block clear are at control points, and the clears heard there are the next route, not the rear. Idea:
  take block clears (length, rear, span end) from intermediate signals only, or from control points only when the
  clear comes within the expected delay.
- **Late block clears**: 50 of 292 clears (17 %) in 13 of 25 trains, 32 at control points (to stop) and 18 at
  intermediates (to restricting); 18 min to 10.2 h after the head, median 71 min. 47 were in the middle of the
  track, 3 at its first wayside, none at its last; 13 had another train's head pass the same wayside before the
  clear (a following train). Span end: 2 of the 13 records end more than 30 min after their last head or normal
  clear (up to 132 min). The page draws late clears apart (◌, "not the rear") in the lanes and in the detail.
- **Waysides without a milepost**: 3 waysides of the line have no milepost and 2 waysides are on another line
  (no line data): their lanes have no facing and are left out of the train paths.

### Notes from Session 14 (ITC network, a copy of prod's stored packets of 23 h, 0.18.0)

The join rules were not changed in 0.19.0. The open question from Sessions 12 and 13, the busiest radios without a
road number that come in pairs `49…` / `83…`:

- **They are not radios.** Every packet that names one of them names it at one place only: payload byte 3 of an
  18-byte CNTL (right after the base ID, bytes 0 to 2) or byte 6 of an 11-byte ACK (the sender at bytes 0 to 2 is a
  `4c21…` wayside radio in 97% of them). Real locomotive radios are at bytes 0, 12, 16 and 20 and in every
  link type (CNTL, QSTAT, unicast as source and destination, ACK, ACQ); the pair IDs are never in a unicast, a QSTAT or an
  ACQ, never with a road number, and are heard about once per "visit" (the busiest: 51 visits, 88 sightings).
- **The pair is one byte taking two of its 256 values.** In the 71,344 CNTL packets of 18 bytes from a base, byte 3
  takes all 256 values about equally often (about 280 each), and the two bytes after it repeat (a few small values, such as
  `00 2a` in a made-up example). Each of those repeats comes with every value of byte 3; the radio ID search reads `49 00 2a` and
  `83 00 2a` as locomotives because 0x49 and 0x83 are locomotive prefixes (`48 00 2a` comes up too and is read as a
  base, which is why base IDs heard a few times show up). The 11-byte ACKs are the same: byte 6 takes 210 values, the two
  bytes after it are one value in 92% of them. So they are a field of the sender (a random-looking byte and a small
  number), not a base or wayside function with its own address, and not two locomotives.
- **Effect now:** in the copy, 18 radios without a number, the busiest all of this kind; 4 of 219 records name one
  of them (the 3-sighting minimum hides most of their visits). They fill the Equipment page's "no number yet" list.
- **Proposed rule (for the tuning session, not built):** take radio IDs of CNTL and ACK only from the positions where
  real radios are (bytes 0, 12, 16, 20 of an 18-byte CNTL; for the 11-byte ACK, the bytes where bound radios are seen), or drop an ID that is
  only ever seen at byte 3 of a CNTL or byte 6 of an ACK. A second check that holds for every pair seen: a
  locomotive radio is heard in more than one link type or position within a day. The change belongs in the parser's
  radio ID search (crates/core `link.rs`), with a MODEL_VERSION bump so the visits are rebuilt.

### Notes from Session 15 (Decoders, Raw data, a copy of prod's stored packets of 72 h, 0.19.0)

The join rules were not changed in 0.20.0.

- **Raw data cost** (887,216 packets): the `itc_packet` topic filter costs 4-6 ns a packet (the whole copy in 5 ms),
  so a filtered live socket costs the hub nothing that matters. Raw pages: 1-5 ms each, also 20 pages back by type
  (24 ms). Unfiltered, channel and ID pages took 70 ms each because `id_at` read `MIN(id), MAX(id)` in one query
  (a table scan); fixed in 0.20.0 (3 ms; 20 pages back 1.5 s → 41 ms). A rare type (0x07, newest 220k packets
  back) takes 57 ms for its first page: the id-ordered scan reads back to it.
- **Live tail**: throttled to 10 rows a second (burst 10, queue 50, 300 rows kept). At 300 packets a second for
  10 s the page showed 10 rows a second, counted 2,105 as skipped, and its longest frame was 33 ms.
- **Mileposts of wayside groups 95 and 96** (between 94 at MP 140.00 and 97 at MP 152.00; mileposts in this note are made up), estimated from the
  records' passage times (`scripts/wayside-mileposts.py`): left out. 13 trains passed 94 and 97 in 8 days; no
  train passed at a steady speed (the 94→97 average was 57-96 mph while the legs either side were 22-41 mph: the
  head times at 94 and 97 are not precise enough). Without the speed check, 95 has 2 trains (MP 141.9 and 143.5)
  and 96 has 9 (MP 146.4 to 151.3, spread 4.9 mi). The signals' drop times are no better: a drop is a block change
  (the train entering the block ahead, or another route), not the head at the signal. Rerun the script after
  the tuning session sharpens the head times.

### Notes from Session 16 (join tuning, 0.21.0; the 12-10 replay and a copy of prod's data of 26 h of packets)

Counts on the copy, before → after all six rules: records 210 → 147; locos_only 151 → 88 (fragments of a
joined radio within 60 min 78 → 15: 7 hand over between bases themselves, 8 lie more than 60 min from the
radio's joined visit and the track); train records noting an ambiguous radio 15 → 4 (largest "fits N" 15 → 2);
spans stretched by a late clear 1 → 0; heads at the station 18 → 17 of 29 tracks (extrapolated 2 → 1). The
replay: records 9 → 6, locos_only 5 → 2.

- **Wayside packets.** A wayside repeats a new status every 4 s for 120 s (536 of about 680 bursts last 110 to
  129 s), then about every 15 min. 88 % of the changes are heard at the start of their burst; about 3 % are first
  heard in a single packet (the burst missed), 1 in 3 at the far wayside of group 96. Intermediate clears of
  19-22 min in trains of any speed are such keepalives (the last transmission + 15 min), not the rear. The
  status's sequence byte counts seconds and its 4-bit time field is the transmit time: neither says when the
  state changed, so a missed burst start is a window, not a correction.
- **Milepost estimates of groups 95 and 96.** `scripts/wayside-mileposts.py` used imported mileposts as
  distances, but the line has a milepost equation between groups 94 and 97: every 94 → 97 speed came out 2.4
  times too high (S15's "coarse head times") and its 96 estimates fell inside the equation's gap. With the
  equation (and heads first heard late left out), 96 has 8 trains, spread 1.8 mi (7 within 1.1 mi); 95 has
  none left (both of its heads were keepalives). Neither is trusted (spread under 1 mi, 5 trains), so both stay
  without a position.
- **FRA milepost points** (the Rail Mileposts layer): 115 points of the railroad snap to the line in milepost
  order; on the control points they agree with the crossing fit to a median of 24 m (along the line −21 m,
  one outlier of 206 m). Used for the approximate (`~`) intermediates only (moved 0-33 m).
- **Tracks that never reach the station**: mostly trains that start (or end) at a yard or control point beyond
  the station. Two look like one train split by a stop of more than 30 min, 20 groups apart; not joined.
- **Local units**: the radio that fit 15 trains had one visit of 26 h with 182 handovers between the same two
  bases. Spans of train records can still be wide when a long visit joins a track (largest 26 h on the copy).

## Open questions for the owner

All approved as recommended by the owner on 2026-12-18.

1. **Past records when a decoder is down now.** Hide HOT fields of yesterday's trains because HOT is down today?
   *Recommendation*: no. Live and the active rows follow the live decoders strictly; past rows and Train pages show
   what was recorded, with the source chip dashed. Otherwise unplugging one dongle would make history vanish.
2. **Line diagram with ITC alone.** The diagram shows only ITC facts (waysides, wayside-track trains).
   *Recommendation*: show it whenever ITC is live, also in table view; keep the geographic map for the full view.
3. **Direction display.** *Recommendation*: the line data's names (North / South) with an arrow pointing the way the
   train moves on the line diagram (◀ falling mileposts, ▶ rising), and a setting to flip the diagram so it matches
   the view from the station.
4. **Lead locomotive.** ITC does not say which unit leads. *Recommendation*: list locomotives in handover order and
   show the first one large, without the word "lead".
5. **Locomotive visits on no train** (half of today's records). *Recommendation*: their own list on Live and a
   "Locomotives only" filter on Trains, never mixed with trains.
6. **Alerts** (sound or browser notification when a train approaches). *Recommendation*: not in this redesign; the
   planned MQTT / Home Assistant sensor covers it later.
7. **Speed units.** *Recommendation*: keep `FREDHUB_SPEED_UNITS`; the first unit large, the second small.
8. **Station name on the map.** *Recommendation*: an env var (`FREDHUB_STATION_LABEL`, default "station"), so the
   repository and screenshots stay free of site names.
9. **Old Dashboard page.** *Recommendation*: drop it; its tiles move to Decoders and ITC network, the map to Live.
10. **Record links.** A record id can change when the model version changes. *Recommendation*: accept it; an unknown
    id falls back to the record nearest the time in the link (`#/train/{id}?t=anchor_ms`).
11. **DPU units tab.** *Recommendation*: only if DPU addresses prove stable per unit (check across a week of data);
    else DPU stays inside each train.

## Mockups

All with made-up data (railroad "XR", "Example Sub", invented unit numbers, IDs and geography). Open the HTML from
the repository, or see the PNGs (desktop 1366 px, phone 390 px; Live also in dark).

| Page | HTML | Desktop | Phone |
|---|---|---|---|
| Live, full view | [live.html](ui-mockups/live.html) | [png](ui-mockups/png/live-desktop.png) · [dark](ui-mockups/png/live-desktop-dark.png) | [png](ui-mockups/png/live-phone.png) · [dark](ui-mockups/png/live-phone-dark.png) |
| Live, table view | [live-table.html](ui-mockups/live-table.html) | [png](ui-mockups/png/live-table-desktop.png) | [png](ui-mockups/png/live-table-phone.png) |
| Trains | [trains.html](ui-mockups/trains.html) | [png](ui-mockups/png/trains-desktop.png) | [png](ui-mockups/png/trains-phone.png) |
| Train | [train.html](ui-mockups/train.html) | [png](ui-mockups/png/train-desktop.png) | [png](ui-mockups/png/train-phone.png) |
| Equipment | [equipment.html](ui-mockups/equipment.html) | [png](ui-mockups/png/equipment-desktop.png) | [png](ui-mockups/png/equipment-phone.png) |
| Waysides | [waysides.html](ui-mockups/waysides.html) | [png](ui-mockups/png/waysides-desktop.png) | [png](ui-mockups/png/waysides-phone.png) |
| ITC network | [itc.html](ui-mockups/itc.html) | [png](ui-mockups/png/itc-desktop.png) | [png](ui-mockups/png/itc-phone.png) |
| Decoders (HOT down) | [decoders.html](ui-mockups/decoders.html) | [png](ui-mockups/png/decoders-desktop.png) | [png](ui-mockups/png/decoders-phone.png) |
| Raw data | [raw.html](ui-mockups/raw.html) | [png](ui-mockups/png/raw-desktop.png) | [png](ui-mockups/png/raw-phone.png) |

`shell.css` and `shell.js` are the shared mockup shell; `?theme=dark` on any mockup shows the dark theme.
