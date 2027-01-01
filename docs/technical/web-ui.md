# Web pages: rules for developers

These rules are for changes to the web pages. What a user sees is in [pages.md](../pages.md). The history of the design, the API change
numbers (A1-A12) and the mockups are in the [archive](../archive/ui-design.md). In the tables, "Decoders", "Raw data", "Waysides" and "ITC
network" are the old names of Receivers, Message log, Signals and Train-control radio.

[architecture.md](architecture.md#browser-code) describes the browser code.

## Words

The reader is a person who lives near a rail line and knows nothing about radio or railroads. The language is ASD-STE100: active voice, simple
tenses, no contractions, sentences of 25 words or fewer (20 for instructions), one word for one thing, American spelling.

- **One place.** Shared words are in `js/words.js`: `WORDS` (terms with the plain name, the technical name, the old name and the explanation),
  `RECEIVERS`, `SIGNALS`, `STATES`, `CONFIDENCE`, `CLASS_LABEL`, `PAGE_WORDS`. The hub sends codes only. The reasons for missing values are
  `REASONS` in `js/fmt.js`. A page does not make its own word for a term.
- **Three levels.**
  1. Live, Trains, Signals and Equipment use plain words.
  2. Values for experts are one click or tap away: a text box, a "Technical details" section, "Show technical columns".
  3. Train-control radio, Receivers and Message log keep technical data, with a short introduction. The technical name is after the plain name.
- **Text boxes.** `tip(text, {word})` and `term(key, html)` make a label with an explanation (`js/tips.js`: hover, focus or tap). The box has a
  link to the term on the page `#/words`.
- **No more than the data supports.** A value is measured, estimated ("about", "±", "Estimated") or unknown ("No data" with the reason).
  "Likely" and "Possible" are for matches.
- **The receiver's place** has the name `FREDHUB_STATION_LABEL`. Without it, or with its default `station`, texts say "the receiver"
  (`withStation()`). Line, place and direction names come from the data, never from the code.
- **Checks.** `js-tests/words.test.mjs` reads all text in the static files. It fails on a retired term, a contraction or a long sentence.
  `docs/glossary.html` comes from the same words: `node scripts/js/build-glossary.mjs` writes it. `js-tests/glossary.test.mjs` fails when it is
  not up to date.

## Pages and navigation

### Routes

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
| 9 | **What can I hear?** | `#/coverage` | The railroads near a position, and what each receiver can probably hear there | (new) |
| 10 | **Setup** | `#/setup` | Settings to save, and a check of the receivers after the installation | (new) |
| 11 | **What do these words mean?** | `#/words`, `#/words/{term}` | The terms, the receivers and the signal colors | (new) |
| 12 | **Playback** | `#/playback?line=&t=` | The trains of one line in the last 24 hours again | (new) |

Navigation, in four groups:

- **Trains**: Live, Trains, Playback, Equipment
- **Railroad**: Signals
- **Technical**: Train-control radio, Receivers, Message log
- **Help**: Setup, What can I hear?, What do these words mean?

**Desktop** (≥ 760 px): a left sidebar (212 px) with the groups. At the bottom, it has:

- the **receiver status**: one text, "All receivers are on", or how many do not report. Its box names them.
  Without a connection to the hub, it is "No connection"
- "Map off" while the map is off
- the connection state with the time
- the theme switch, and the list of [railroad colors](#railroad-colors)

**Phone** (< 760 px): a top bar with the brand and the receiver status, and a **bottom tab bar** with Live, Trains, Equipment, Signals and More.
More has the other pages, the theme switch and the list of railroad colors.

**Old routes** still work:

| Old route | Goes to |
|---|---|
| `#/dashboard`, `#/live` | `#/` |
| `#/eot`, `#/hot` | `#/raw/eot\|hot` |
| `#/passes`, `#/pass/{id}` | `#/raw/eot` (filtered) |
| `#/units`, `#/unit/{a}` | `#/equipment/eot`, `#/eot/{a}` |
| `#/locos` | `#/equipment/locos` |
| `#/dpu`, `#/dpu/{id}` | `#/trains?kind=dpu`, the joined record that holds the DPU train |
| `#/record/{id}` | `#/train/{id}` |
| `#/train/{unit}/{start}` | the record whose EOT part it is |

### Hidden tabs

`js/hidden.js` keeps a page in a hidden tab from work that only the screen needs. Rules for a page:

- A function that draws starts with `if (whenShown(draw)) return;`. Then it runs once when the tab is back.
- A poll or a clock uses `every(f, ms)`, not `setInterval`. A load after live messages uses `reloader(f)`.
- A page that uses live messages registers its load with `onReconnect` (`js/api.js`). The polls of the same data get `reloads: true`.

The live socket stays open in a hidden tab. Its messages keep the data of the page current and cost little: with demo data, 64 ms of CPU time in
150 s. If the socket closes, it opens again when the tab is back. After more than 30 s, a new socket always replaces it, and the page loads
again. The reason: a phone that was asleep can have a dead socket that looks open. The log's own socket for ITC packets does close, because it has
much more data.

### A dead connection

A connection can end without a sign. The hub sends `alive` on the live socket each 10 s. When a page gets no message for 30 s, `js/api.js` tells
the shell, opens a new socket, and tries again each 20 s. When the socket opens, it stops the requests that still wait, and the pages load again.
A hub before 0.39.0 sends no `alive`. The page then does not check.

### The source rule

The shell reads `/api/config` `sources` at start and every 30 s. It also updates it at once from each `decoder` event on the live socket. A decoder
counts as live while it has sent stats in the last 5 minutes, as in the hub.

The text on the pages is "On", "Late report", "No report" and "Disabled" for a receiver, and "Map off" for table view.
"Map off" does not show on Playback, because that page has its own map.

- **Mode**: *full view* while ITC, EOT and HOT are all live, else *table view*. Full view adds the map, the line diagram and train positions on Live.
  All other pages look the same in both modes; only their fields change.
- **Field visibility**: each field names the sources that it needs ([matrix](#field--source-matrix)).
  - A field whose sources are not all live is **hidden**. The column, the tile or the row is left out, not shown empty.
  - A field whose sources are live, but which has no value for this train, shows **"—"** with the reason. An example is "no clear pass: slow,
    stopped or closest approach not heard".
- **Records from the past** keep what was recorded. The Live page and the "now" rows follow the live sources strictly. The Trains list and a Train
  page show recorded values even if their decoder is down now. Then the source chip is dashed ("HOT not live now").
- **Change of mode** while a page is open: a banner says what changed and when ("The map of Live is off. The front device receiver (HOT) sent no report
  after 1:05 PM PST. The map comes back automatically."). The layout changes once, after the source has been down for the 5-minute window.
  Thus a short gap does not make the page jump.
- **A receiver that was never set up** (`seen` is false in `/api/config`) gives no banner and does not count in the receiver status. If no
  receiver was ever set up, the status is "No receiver yet", and Live shows the first steps in place of its lists.
- **DPU** is on two receivers (457 band on fredd-eot, 452 band on fredd-hot). The DPU source counts as live when either band is live. The Receivers
  page says which band. DPU fields of a train are not hidden when one band is down. The Receivers page and the DPU section of the train
  then say "452 band not live".

### Empty pages

A page or a list with nothing to show gives the reason. The texts are in `js/empty.js` (pure). The facts come from `js/empty-data.js`. It loads them
only while a page is empty, and at most once a minute, because they need a number of requests.

| Cause | Known from | Confidence |
|---|---|---|
| A receiver sends no report | `/api/config` `sources` | confirmed |
| The receiver is on, but no message of it is stored | `/api/stats` | confirmed |
| Only damaged messages (ITC only) | `/api/itc/stats` `rx.crc_fail` | possible: noise gives damaged messages too |
| ITC messages, but none from a signal site | `/api/stats`, `/api/itc/waysides` | confirmed |
| No heard signal code has a known meaning | `devices[].aspect` is missing for every code | confirmed |
| No rail information, or no receiver position | `/api/itc/line` `reason` | confirmed |
| The filters or the time range hide everything | the page itself | confirmed |

The reasons about rail information and signal codes link to **Signals**, "Rail information". A fact that did not load gives no reason. EOT, HOT and
DPU have no "heard but damaged" reason, because their counters also rise on noise. What can be heard at a place is not a subject of these
texts.

## Field → source matrix

This extends the table in [http-api.md](http-api.md#fields-and-the-receiver-each-needs) to every field that the pages show. "Hidden" means that the
field, column or section is left out while that source is not live.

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
| Bases, channels, packet rates | `/api/itc`, new A8 | ITC | beacon fields per [itc.md](itc.md) | ITC network, map | page shows the last known values, greyed, with the time |
| EOT unit address | `unit_addr`, `eot` | EOT | `eot.confidence` (`probable` when corroborated) | Live, Trains, Train, Equipment | hidden |
| Brake pipe (min, max, last), motion, marker, battery | `min_pressure`, `max_pressure`, `last_pressure`, `moving_frames`, bursts | EOT | confirmed (decoded) | Live, Trains, Train | hidden |
| EOT closest approach (rear at the station) | `eot.closest` | EOT | `possible` (RF peak), `probable` (Doppler fit) | Train | hidden |
| Doppler speed | `speed`, `speeds.doppler` | EOT | `estimated`, or `speed.none` reason | Trains, Train | hidden |
| Senders, bursts, carrier offset chart | `transmitters`, `/api/trains/{id}` bursts | EOT | `via`: direct, repeater, unknown | Train (EOT section) | hidden |
| Length, EOT after head | `length.eot` | ITC + EOT | `estimated` ± mi | Train, Trains (second value) | hidden |
| Doppler vs wayside speed | `speeds.compare` | ITC + EOT | `disagree` flag | Live, Trains, Train | hidden |
| Head-end link (HOT polls this EOT) | `hot_frames`, HOT frames in `/api/trains/{id}` | HOT (+ EOT for the link) | confirmed | Live, Trains, Train | hidden |
| Polling records (HOT to an EOT not heard) | `kind: polling` | HOT | confirmed | Trains (filter) | the filter chip is hidden |
| DPU train: lead throttle, mode, brakes; remote BP, MR, BC | `dpu` | DPU | join `probable`; values confirmed | Live, Trains, Train | hidden (per band, see the source rule) |
| Joined record: parts, sources, notes | `parts`, `sources`, `notes` | each part's decoder | ambiguous joins listed in `notes` | Train (Notes), Trains (footer count) | the parts of a down decoder are kept for past records |
| Map with train positions | — | ITC + EOT + HOT | — | Live | table view |
| Receiver health | `/api/decoders` | any | — | Decoders, shell | always shown |

## Confidence display

The API uses six words. The pages show them as words, never as a mark or a color alone (`CONFIDENCE` in `js/words.js`, one set of helpers in
`js/fmt.js`).

| API value | On the pages | Example |
|---|---|---|
| `confirmed` | the value only | `13579` |
| `probable` | "likely" after the value | `XR 4402 likely` |
| `possible` | "possible" after the value | `XR 4402 possible` |
| `inferred` | "Estimated" in the text box or in the note at the foot of the page | `Very slow` |
| `estimated` | "about", or the size of the error in a small font | `47 mph (±4)` |
| `unknown` | "Unknown", with the code on the technical pages | `Unknown (code 22)` |
| *(no value, receiver on)* | "No data" in the faint color, dotted underline | the reason is in the text box |

- **Source chips** (`EOT` blue, `HOT` teal, `DPU` amber, `ITC` violet) are on Train details, with the technical columns of Trains, and on the
  technical pages. A chip is dashed when that receiver sends no report.
- A length over 4 miles shows "Not reliable". A signal that stays red for a different reason makes it too long.
- Hover, focus or tap on a label with a dotted underline opens its box. The next tap closes it.
- A note at the foot of the main pages explains "Likely", "Possible", "±" and "No data".

**Disagreement** (`direction.disagree`, `speeds.compare.disagree`, a locomotive whose visit goes the other way): the page says that two methods
disagree, and gives both results. Train details has a table of the evidence for the direction. The main value stays the choice of the model.
The UI never selects a side itself.

## Pages

Each part gives the purpose, the layout, and what changes while a receiver is off. The labels are in [Words](#words). The sources of the fields are in
the [matrix](#field--source-matrix). Links to a mockup show the layout, with the old words.

### Live

`#/` ([map on](../archive/ui-mockups/live.html), [map off](../archive/ui-mockups/live-table.html)). It shows what is near now, at a glance.

- **Header**: "Live - Nearest Line 850m (0.53 mi) - Example Subdivision", then the number of trains in each state. The line is the nearest main line
  in the OSM rail, else the nearest track. Without that data, the header is only "Live".
- **Map** (left): muted base tiles, with these things on them:
  - the monitored line, thicker than other rail
  - signal sites (two halves, one for each direction)
  - the receiver
  - each train as a band from front to rear, with an arrow and the name of the train (`trainName`)
  - with **Rail crossings** on: a dot for each crossing (`js/crossings.js`, one canvas). It is off at first; the browser keeps the choice.
    The dots are above the rail lines, but their canvas takes no events. The map finds the crossing at the pointer, so a click on the line there
    opens the box of the crossing. The box shows the kind of road in words, from the FRA Crossing Inventory Guide. It shows no placeholder (`NA`, `TBD`)
  - with **Mile markers** on: a sign with the number of each milepost (`js/mileposts.js`). It is off at first; the browser keeps the choice.
    A sign that would cover another one is left out. Multiples of 10 come first, then multiples of 5. The signs take no clicks.
    If a signal icon would cover a sign, the sign goes beside the icon (`placeSigns`). If there is no free place, the sign is left out

  A signal marker can cover a dot. Then the box of the signal has a button for each crossing under it.
  The control on the map is Map / Satellite. The buttons Radio towers, Mile markers and Rail crossings are below the map. A key has the signal names and the
  crossing dots. On a phone, the key is under these buttons. The crossing dots are larger at a high zoom (`crossingRadius`).
  "Go to receiver" (the house below the zoom buttons, `js/map-home.js`) shows the first view of the map again: the receiver in the center, at the first zoom.
  A double tap zooms in (`js/double-tap.js`): Leaflet alone needs two taps within 200 ms when the browser sends no `dblclick`. On a narrow map, the controls hide while a box is open.
- **Name of a train** (map, track diagram, short list): the first locomotive with a number ("XR 4417 +2"). A likely locomotive comes before a
  possible one. Without a number, it is the rear device ("Rear device 13579"), else the direction and the record number ("Southbound #5271").
  The card and the table show the rear device or the record number too, so that you can find the train on the map.
- **Trains now** (right): one card for each train, or a short list.
  - The list is short when fredhub hears three or more trains (`heardCount`, `shortList`). Parked trains, trains that are not shown, and trains
    without a message for 10 minutes do not count.
  - The list stays short until fewer than three trains are heard for 2 minutes. Thus it does not change back and forth.
  - Each line has the name, the direction, the state, and the distance and the arrival time or the last known place. A tap opens the full card.
    The page keeps the open trains open when it draws the list again. The short list is the same with the map off.
  - "Go to train" centers the map on the front of the train and keeps the zoom (`goToTrain`). On a phone, the page also scrolls to the map.
    Only trains that the map shows have this button (`M.heads`). There is no button when the state is "Position unknown", or when the map is off.
  - First the direction and the state. Then one or two sentences that tell where the train is and when it arrives.
    With `near`, one more sentence names the street: "The front is near …", or "The front was near … at" the time of the last signal.
  - Then locomotives, speed and length. Then what the rear of the train does.
  - "Technical details" has the rest: mile markers, brake air pressure, front device, remote locomotives, signal sites passed.
- **Rear device**: "The rear of the train moves" comes from the newest EOT message, and only when it is less than 10 minutes old. When it is older, the
  card says "Rear device last heard" with the time. The brake air pressure has the time of its message. A time that is not from today has its date (`fmtWhen`).
- **Parked trains** come last. A button in the header of "Trains now" hides them on the list, the map and the track diagram (`parkedButton`; the
  browser keeps the choice as `fredhub-live-parked`). The number in the page header stays. An EOT message with motion makes the train a usual one at once. A parked train has no speed.
  A train that moves again (`was_parked`) stays while fredhub hears its rear device. If it passed the receiver before, it shows as
  "Moves away", or as "Position unknown" when there is no `position`. It is not "Still nearby": a repeater can carry its rear device for many miles.
- **States**: On the way, Here now, Just passed and Position unknown come from the API `state`, and Parked from `parked`. The page makes "Moves away" itself. It does so when the
  API says `passing`, but the first signal site of the train is already past the receiver. It also does so for a train that was parked (above).
- **Track diagram** (full width): the line as a straight line in mile-marker order. The receiver is a dashed line, the signals for each direction are
  above and below, and the trains are bars. "Reverse" exchanges its ends. With more than one line near the receiver (`more` of
  `/api/itc/line`), there is one diagram for each, with the name of the line. The map draws them all.
- **Locomotives, train unknown**: heard, but on no train. **Earlier today**: the last trains.
- **Map off** (ITC, EOT or HOT sends no report): the banner, and "Trains now" as a table. Columns of a receiver that sends no report are left out, and
  a line under the table names them. The track diagram stays while ITC is on.
- **Phone**: cards first, then a 240 px map with its key below. The track diagram is hidden (too wide).

### Trains

`#/trains` ([mockup](../archive/ui-mockups/trains.html)). Find a train and compare trains.

- **Controls**: time range (Today, 24 hours, 3 days, 7 days, Select dates), search (locomotive, rear device, radio ID), direction, and spreadsheet
  download (CSV of every record that passes the filters). Pages of 100, grouped by day.
- **Columns**: time at the receiver (or "First heard"), direction, locomotives, speed, length. "Show technical columns" adds the columns of the EOT,
  HOT and DPU receivers with their chips. The browser keeps the choice.
- **"Other records"** opens the class filter: locomotives only, front devices only, rear devices that do not move, remote locomotives only.
- **Receiver off**: its columns are left out, unless a past row on the page has a value from it. Then the chip is dashed. The class of an off receiver
  shows only while it counts records.
- Every record is listed, also the trains that Live does not show (`hidden` of `/api/trains/active` is not used here).
- **Phone**: each row is a block. Cells without a value are left out.

### Train

`#/train/{id}` ([mockup](../archive/ui-mockups/train.html)), title "Train details". It has everything known about one train, with the evidence.

- **Top card**: direction, locomotives, state, source chips, record number and date.
- **Tiles**: front passed, speed, length, rear passed, heard for. Each has its error and one sentence about the method.
- **Movement of the train** (ITC): x = time, y = mile marker.
  - The front line goes through the front points, and the rear line through the rear points. The shaded area between them is the train.
  - The receiver is a dashed line. The time when the rear device was nearest is a diamond.
  - A signal clears when the rear leaves the block ahead of it. Thus its clear is a rear point at the **next** site that the front passed.
  - There is no rear point in these cases:
    - That site is not known. It is the last site, or a site is missing from the record (group numbers that are not neighbors).
    - The rear was at a site further on before that time.
    - The hub says that the clear is not the rear (`clear_rear`).
  - The shaded area covers only the time when the rear is known.
  - A clear more than 3 × the median delay (at least 10 min) after the front is drawn apart at its own signal, as a "late signal change". It is not
    used.
  - Each other clear that is not the rear (`clear_rear` is false) has a cross at its own signal and time. The key gives their number and says that they
    are not used. An old record without `clear_rear` has no crosses.
  - Extrapolated parts are dashed, with their error.
- **Sections after the chart**: **Locomotives**, **Direction** (the evidence), **Rear of the train** (brake air pressure chart, rear device, speed from
  the rear device), front device and remote locomotives, **Signal sites passed**, how fredhub matched the parts, and why values are missing.
  In **Signal sites passed**, a signal change that is not the rear (`clear_rear` is false) keeps its time and has the note "Not the rear of this train".
  Values for experts are in sections that open. They stay open when the page updates.
- For a past record, the sections of an off receiver stay when the record has a value from it (chip dashed).
- An ID that went away goes to the record that has the train now (`/api/trains/lookup?id=&t=`).

### Playback

`#/playback`. It shows the trains and signals of one line in the last 24 hours again, from one answer of [`/api/playback`](http-api.md#playback).
Files: `js/playback-model.js` (rules, no DOM), `js/playback-map.js`, `js/pages/playback.js`, `css/playback.css`.

- **Place of the front**: linear between two points of the train. It is "Measured" only at a point with `sure`, for a maximum of 4 s after or before its time.
  All other places are "Estimated". There is no place before the first point or after the last one.
- **Place of the rear**: linear between two rear points, and always an estimate. It does not show if it is not behind the front.
- **Marks**: a measured place is a full shape. An estimated place has a dashed outline and the word "Estimated". Thus the difference does not depend on color.
- **Signals**: the last state at that time. There is no state before the first one, in a gap of the ITC reception, or 30 min after the last message of the site.
- **List**: the trains with a place, then the trains that a receiver heard at that time without a place. A visit of a locomotive radio does not count as
  "heard", because a radio can stay near the receiver for hours.
- **Notes**: records without a moving train, trains of other lines, gaps, and limits of the answer. The page does not hide them silently.
- The page has its own map. It does not use the source rule: it shows stored data, also while a receiver is off. It has no map if the map is off in the
  settings, or if the receiver or the signal sites have no position. Then the track diagram and the list stay.
- The address keeps the line and the time. The browser keeps the speed.

### Equipment

`#/equipment` ([mockup](../archive/ui-mockups/equipment.html)). It has every locomotive and rear device heard, and its history.

- **Tabs**: Locomotives, Rear devices, Remote locomotives. The last one has only a text, because their addresses do not stay with one unit (A10).
- **Lists**: number, last heard, number of trains. Filters: Last 24 hours, All, Never heard (only imported), railroad.
- **Details** (right panel, or a page on a phone): last heard, trains, visits by day with the radio towers. "Technical details" has the radio IDs over
  time, where the number came from, and the message counts.
- A tab of an off receiver stays, because it is history.

### Signals

`#/waysides` ([mockup](../archive/ui-mockups/waysides.html)). The signals and switches, now and over time.

- Line choice (from the line data), then **Signals now**: mile marker, name, signals, switches, last change, with a key.
  Filters: Last 24 hours, All, Changed in the last 10 minutes; "More filters" has the ones for experts.
- **History** after the list: one lane for each signal in mile-marker order, colored by state over time, with the trains.
  - The rear line of a train has only the clears that are the rear (`clear_rear`). For an old record without this value, the page uses `late`.
  - Each other clear has a dashed marker apart from the line. The text gives the reason only for a late clear. The record does not have other reasons.
  - The table of the trains that passed has the same rule.
- Site details: each signal with its direction, switches, the trains that passed; sections with all changes and with the
  technical data (site ID, equipment, position source).
- **Rail information** (closed at first; `#/waysides?info=1` opens it): for each line with a heard signal site, how many sites have a
  mile marker and a position, if the directions are imported, and if the signal codes have a known meaning. The title names what is
  missing. For the gaps it has the first lines of the import files to copy. File: `js/rail-info.js`; no API of its own.
  **Learned from the trains** is below it: per line the signal sites in order, the direction of each signal with its number of trains, the
  newest trains, the sites without a place, and signals that do not agree with the import. File: `js/learned-line.js`, from
  `/api/itc/lines/learned` (`inferred`), loaded only while the card is open.
  Trains on such a line have the direction "Towards CP Hilltop", or "Towards site 799900204003" when the site has no name (`towards` in `js/words.js`).
  **Export a line** downloads the imported data of a line (`js/line-export.js`, `/api/itc/waysides/export`, `/api/itc/lines/export`).
  **Data packs** lists the installed packs and imports or removes one (`js/packs.js`, `/api/itc/packs`). It asks for the import token, does not store it, and
  shows the answer of a check before **Install**. The text of a pack comes from outside: the module escapes all of it.
- ITC off: the last known states, faint, with the time.

### Train-control radio

`#/itc` ([mockup](../archive/ui-mockups/itc.html)). It shows the health and shape of the 220 MHz network, for radio experts.

- **Range**: 1 hour, 24 hours, 7 days.
- **Tiles**: messages per minute, radio towers, channels, locomotives now, frequency error (it shows if `FREDD_PPM` is right).
- **Lists**: messages by type (stacked area), radio towers (a row opens: IDs, positions, timing, message types), channels, and message types with their
  code and a link to Message log.
- IDs heard 10 times or less without a tower ID message are counted apart, because they are probably reception errors.
- The traffic level is the `util` byte out of 255. Its meaning is not proven.
- **ITC off**: last known values, without "Locomotives now". The receiver columns show the last report.

### Receivers

`#/decoders` ([mockup](../archive/ui-mockups/decoders.html)). It shows receiver health, and why a page does or does not show something.

- One tile for each receiver: On, Late report, No report or Disabled, with the program and the last report. DPU is by band.
- A card for each program: processor use, lost data, and per channel the processing speed, signal level and messages. "Radio settings" has the input,
  frequency, gain and correction.
- What the pages show now: the field groups of the matrix, "Shown" or "Not shown".
- The number of stored messages, and the test channels, if there are any.

### Message log

`#/raw/{kind}` ([mockup](../archive/ui-mockups/raw.html)). It has every decoded message, for checks and debugging.

- **Tabs**: Rear devices (EOT, messages of one transmission together), Front devices (HOT), Remote locomotives (DPU, by message or by train),
  Train-control radio (ITC), Test channels.
- **ITC**: filter by type and channel, search by radio ID, site ID or address. A row opens to the parsed fields and the payload in hex, with the address
  bytes marked.
- A HOT row opens to its codes and parity. A status request that is probably a second copy has the mark "probably a repeat".
- The pages go by ID (`before`), newest first. "Show new messages" adds messages as they arrive, at most 10 rows a second.

### Setup

`#/setup`. It has the settings that the hub can save, and a check after the installation. Files: `js/setup-model.js`, `js/pages/setup.js`.

- **Settings**: a value of the compose file is shown and disabled. The map has no selection until the user decides, and a position is not saved before
  that. The request has only the changed settings. Thus an old open page cannot turn the map on again.
- After a save, the page waits until `/api/setup` answers with a new `started_ms`. Then it loads again.
- **Receivers**: "Sends reports" and "Decoded messages" are two columns, from the last report only. The page makes no guess about a cause.
- **USB radios and channels**: lines to copy. The hub cannot change fredd.
- "Use the location of this browser" shows only on a secure page (HTTPS or localhost). Browsers have no location without it.
- Links to this page: the menu, the first steps on Live, the reasons of an empty page for a receiver that is not set up, and Receivers.

## Visual system

### Type

- **Font**: system UI stack (`system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`), 14 px base, line height 1.45. Tabular numbers everywhere
  (`font-variant-numeric: tabular-nums`). No web fonts in the standard look.
  With railroad colors, the headings use a font that the hub itself sends. No page loads a font from another server.
- **Road numbers**: weight 750, the railroad initials smaller and muted (`XR 4417`). Sizes: 30 px (Train hero), 26 px (Live card), 17 px (lists), 14 px
  (inline).
- **Titles and labels**: page title 20 px / 650, section headers 14 px / 600, labels 11–12 px muted, group labels 11 px upper case with letter spacing.
- **Monospace** (`ui-monospace`): only for IDs, hex and times with ms.

### Colors

Tokens are CSS custom properties, set once for light and once for dark (`data-theme` = auto / light / dark). Auto follows the system.

| Token | Light | Dark | Use |
|---|---|---|---|
| `--bg` / `--panel` / `--panel-2` | `#f4f5f7` / `#ffffff` / `#f0f2f5` | `#0e1114` / `#161a1f` / `#1d2228` | page, cards, table day rows |
| `--text` / `--muted` / `--faint` | `#15191e` / `#5b6674` / `#8a94a1` | `#e7eaee` / `#9aa5b1` / `#6c7682` | text levels |
| `--line` | `#dfe3e8` | `#2a3038` | borders |
| `--accent` | `#c2410c` | `#fb923c` | brand, active nav, links. Railroad colors change it |
| `--passing` | `#c2410c` | `#fb923c` | the passing train and other states that are orange. Railroad colors do not change it |
| `--ok` / `--warn` / `--bad` / `--info` | `#15803d` / `#b45309` / `#b91c1c` / `#1d4ed8` | `#4ade80` / `#fbbf24` / `#f87171` / `#93c5fd` | health, disagree, errors, approaching |
| Source `eot` / `hot` / `dpu` / `itc` | `#1d4ed8` / `#0f766e` / `#a16207` / `#7c3aed` | `#7aa7ff` / `#2dd4bf` / `#f5c04a` / `#b79cff` | source chips and column groups |

In the standard look, the accent is the orange of fredhub. ITC keeps the violet that bases already use on the map.

### Railroad colors

The user can select the colors of a railroad. This choice is separate from light and dark. `data-railroad` on `<html>` has the code, and
`localStorage` keeps it as `fredhub-railroad`. If the value is missing or not in the list, the page has the standard look.
`?railroad=up` in the address shows a railroad and does not save it.

- `css/railroads.css` has the tokens. `js/first.js` sets the attribute before the first paint, and `js/railroads.js` makes the list.
- A railroad changes only the sidebar (on a phone: the top bar, the tab bar and More), the accent, the headings, and the page background
  and text. The sidebar is the same in light and dark. The page follows the light and dark switch.
  Use `--accent` only for links and controls. For a color that has a meaning, use a different token, for example `--passing`.
- The sidebar has the main color, then a double stripe, then a second color at the foot. The receiver status and the connection state keep
  their own colors, on their own background.
- Names only, no logos. The text "Not affiliated with any railroad" stays below the list.
- `js-tests/railroads.test.mjs` does a check of the contrast, the tokens, the lists of codes and the font licenses.

A maximum of four colors comes from each railroad. "Official" means a document or the website of the railroad, read in December 2026.
"Approximate" means that there is no official source.

| Railroad | Color | Value | Source |
|---|---|---|---|
| Amtrak | Amtrak Blue | `#00537e` | Official: *Paint Scheme and Logo Branding Guide*, December 2017, PMS 302 |
| Amtrak | Amtrak Red | `#ef3824` | Official: the same guide, PMS 485 |
| Amtrak | Midnight Blue | `#14243b` | Approximate |
| BNSF | Orange, black | `#f85d13`, `#2b2926` | Official: [Brand Quick Reference Guide](https://www.bnsf.com/brand2k5/pdf/bnsf-brand-quick-reference-guide.pdf), December 2020 |
| BNSF | Yellow | `#f7b512` | Official: the same guide, PMS 1235 |
| CN | Red | `#ed1c24` | [Summary of the CN guide](https://brand-genome.github.io/brands/canadien-national-railway/) by another author, PMS 485 |
| CN | Black, white | `#000000`, `#ffffff` | The same summary |
| CPKC | Red, gold | `#c8102e`, `#c9a227` | Approximate |
| CPKC | Black | `#000000` | Approximate |
| CSX | Blue | `#003462` | Official: the primary color in the style sheet of [csx.com](https://www.csx.com/) |
| CSX | Yellow | `#f9a01b` | Official: the secondary color in the same style sheet |
| Norfolk Southern | Black, white | `#000000`, `#ffffff` | The logos on [norfolksouthern.com](https://www.norfolksouthern.com/). No public guide found |
| Union Pacific | Yellow, blue, red | `#ffcc00`, `#003399`, `#c61010` | Official: the brand colors in the style sheet of [up.com](https://www.up.com/) |
| Union Pacific | Harbormist Gray | `#a3a8aa` | Approximate |

These colors are our choice, and do not come from a railroad: the grays of Norfolk Southern (`#8a8d8f`, `#b4b7b9`), the accents of the
dark versions that are not in the table, the light and the darker CN red for small text (`#ff6b70`, `#c4141b`), and all `--accent-bg`
colors.

The fonts are free fonts that look similar, or that a railroad names. All have the SIL Open Font License 1.1.

| Railroad | Font | Reason |
|---|---|---|
| Amtrak | Open Sans | Similar to Frutiger, which its guide names |
| BNSF | Archivo | Our choice. Its guide names Univers and Helvetica, which are not free |
| CN | Raleway | The summary of its guide names it |
| CPKC | Montserrat | Our choice. No source names the font of CPKC |
| CSX | Michroma | Our choice, similar to its logo |
| Norfolk Southern | Roboto Condensed | Our choice |
| Union Pacific | Oswald | Our choice, similar to its lettering |

`scripts/build-fonts.py` makes the files in `vendor/fonts`. The license does not permit a changed file with the name "Raleway".
Thus that file is complete and larger than the other files.

### Signal aspects

The aspect colors follow the lineside convention. Each has its own **shape**, so that they differ without color:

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

Switches: "Main route" (normal) or "Other route" (reverse, diverging color). The names of the signals come from the code table, which is an estimate.
The pages say so in the key and in the text boxes.

### Map styling

- **Base tiles**: CARTO Positron (light) and Dark Matter (dark), Esri imagery as "Satellite". The config `map_tiles` stays.
- **Rail**: OSM rail lines in `--map-rail` at 1.6 px. The monitored line (the line of the line data) at 4 px in `--map-line`.
- **Wayside**: a 12 × 24 px symbol. The upper half = signals facing the rising direction, the lower half = the other way. Each half shows the most
  restrictive aspect of that side. A popup lists every device.
- **Base**: the existing tower symbol in ITC violet, the coverage ring dashed at 6% fill, the beacon ping animation.
- **Train**: a 9 px band along the line from head to rear (`--passing` for passing, `--info` for approaching, muted for leaving), an arrow at the head, and a
  label card with direction arrow, lead road number and `+n`.
- **Station**: a ring with a dot, label "station". The real name stays out of the repository. The instance can show a configured name.

### Mobile and narrow layout

| Width | Layout |
|---|---|
| **≥ 1100 px** | Two columns on Live and Equipment |
| **760–1100 px** | One column, sidebar kept |
| **< 760 px** | Phone: top bar + bottom tab bar, 10 px page padding. Tables become stacked rows (`table.cards`), and cells with no value are left out. The line diagram is hidden. The map is 240 px high |

- Touch targets are at least 40 px high: the tab bar, buttons, filters and fold titles (`@media (pointer: coarse)`). Popovers open on tap.
- **Diagrams and graphs** (`js/fit.js`): one unit of the SVG is one pixel, because `widthFor` gives the width of the box to the function that draws.
  Below a minimum width, the box scrolls sideways. `onWidth` draws again when the width of the window changes. `thin` leaves out labels that do not fit.
- The smallest letters are 11 px.
- The phone layout is designed first for Live and Trains.
- **Home Screen app**: `manifest.webmanifest` (`display: standalone`, relative paths, so that a proxy can serve fredhub below a path) and the PNG icons in `icons/`.
  iOS uses `apple-touch-icon.png`, which must not have transparent parts. The icons are `icon.svg` on a full square, with the drawing at 86 %.
  The link to the manifest has `crossorigin="use-credentials"`: without it, the browser sends no login of a proxy with the request.
- **Safe areas**: the page has `viewport-fit=cover`. `--in-t`, `--in-r`, `--in-b` and `--in-l` are the areas that the phone keeps for the notch and the home bar.
  Each bar at an edge of the screen adds them to its padding. `js/system-bar.js` gives the system bar (`theme-color`) the color of the top bar.
- Fields have letters of 16 px on a phone, because iOS zooms in on a field with smaller letters.

### Accessibility

- Text contrast is ≥ 4.5:1 in both themes, also for muted text. A test calculates it for each railroad.
- State is never by color alone: shapes for aspects and confidence, text for states.
- The keyboard focus is visible.
- Charts have `aria-label` and a table as an alternative ("Show as table").
- `prefers-reduced-motion` turns off pulses and slides.
