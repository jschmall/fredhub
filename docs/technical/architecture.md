# Architecture

## Goal

fredhub is an open-source set of Docker containers that decodes railroad telemetry with SDRs. The model is the pair acarsdec and
acarshub for aviation. A decoder container changes radio into JSON. A web hub stores the JSON and shows it. Before this project, the
only open decoders were small hobby scripts.

Other documents: [protocols](protocols.md), [messages](messages.md), [HTTP API](http-api.md), [ITC radio and model](itc.md).

## Components

### fredd (decoder)

- **Inputs:**
  - `wav:` and `stdin:`: raw audio.
  - `udp:`: float32 audio as the `udp_stream` of rtlsdr-airband sends it (mono, 16 kHz). Thus an existing airband channel can feed fredd.
  - `rtltcp:` and `rtlsdr:`: IQ. `rtlsdr:` runs `rtl_sdr` as a child process.
  - `soapy:`: SoapySDR, loaded at run time. Thus SoapyRemote and Airspy work.
  - `iqfile:`: for tests.
- **IQ path:** one `Front` feeds one or more `Back`s.
  - The `Front` shifts the frequency. For inputs of many MS/s, such as an Airspy at 3 or 6 MS/s, an order-3 CIC filter then decimates
    to ~200 kHz.
  - Each `Back` makes a fine shift. A channel FIR low-pass filter then decimates to ~48 kHz, and an FM discriminator follows.
  - The channel filter is -6 dB at ±7.5 kHz, with a 3 kHz transition. Thus it stops a neighbor 12.5 kHz away, even when the neighbor
    is 10 dB stronger. An example is DPU at 457.9250 next to EOT at 457.9375.
  - Each `Back` also measures its power: the mean and the 10 ms peak of each stats interval. fredd reports them with its stats.
  - One capture feeds several channels. With `--protocols eot,hot`, fredd runs one channel and one decoder for each protocol. The
    automatic center is midway between 457.9375 and 452.9375 MHz. `crates/fredd/src/center.rs` selects the center for every
    combination of channels.
  - The 5 MHz span needs a wideband SDR. An Airspy Mini at 6 MS/s puts each channel 2.5 MHz off center. Without a wideband SDR, run one
    fredd for each dongle.
  - Audio inputs run both framers on the same audio.
- **Carrier offset:** the scale of the discriminator output is 1.0 = 5 kHz deviation.
  - The mean of the audio over a frame gives the carrier offset only to within several Hz. A space bit holds 1.5 cycles of its tone,
    so the mean changes with the message.
  - For an EOT frame, the bits are known. `crates/core/src/carrier.rs` takes their tones out of the phase. Then it looks for the
    strongest line of the carrier that is left.
  - fredd reports the result as `freq_offset_hz` (IQ inputs). It is the frequency error of the SDR and the transmitter, plus the Doppler
    shift (±1.53 Hz per m/s at 458 MHz). The hub can use it to estimate the train speed.
  - HOT and DPU still use the mean.
  - The test used 1,247 pairs of equal direct frames of stopped trains, 0.13 s apart. The median difference is 0.7 Hz. With the mean,
    it is 3.3 Hz: 0.7 for messages with an even number of ones, 8.3 with an odd number.
- **Reflections:** `freq_quality` is the share of the carrier in that one line. In the same recordings, it is under 0.85 for 14% of the
  direct frames of moving trains and 0.3% of those of stopped trains.
- **DPU channels** (`--dpu`): [protocols.md](protocols.md#dpu-message) describes the decoding.
- **Probe channels** (`--probe`): extra channels to examine unknown traffic.
  - A probe within reach of an existing `Front` shares it. Thus it costs only a `Back`.
  - Each probe runs the EOT and HOT framers two times: on the demodulated bits, and on the complemented bits (mark and space tones
    exchanged).
  - fredd sends matches as `"type":"probe"` with `probe_as` and `inverted`. The hub stores them apart from passes.
  - `--record-channels probe` records only the transmissions of the probes.
- **Demodulator:** a band-pass prefilter, sliding mark/space correlators, a normalized difference, and a clock-recovery loop on the zero
  crossings. Several sync captures run at the same time. Thus a false sync never hides a real frame.
- **Outputs:** JSON lines to stdout, UDP, TCP and MQTT, several at the same time (`-o json:udp:hub:5550,json:stdout`).
  - UDP and TCP send from threads of their own, with a queue of 1024 messages. Thus a slow network does not stop the decoder.
  - The web port (`FREDD_HTTP`) is one more output. It keeps the last 500 messages of each type in memory, and the last stats message of each
    channel. It has threads of its own, at most 16 connections, and 10 s for each. The decoder waits for no client.
  - MQTT (`-o mqtt:HOST`) uses the client in `crates/mqtt`: MQTT 3.1.1, QoS 0, publish only, no TLS. It has a thread and a queue of its own too.
  - UDP looks up the name of the hub for each message. When a lookup takes 1 s or more, fredd uses the last known address for 30 s.

### fredhub (web hub)

The hub receives JSON on UDP and stores it in SQLite. Its web UI has a live feed and the history of each unit. It also:

- finds train passes: a burst of frames from one unit is one pass
- draws a graph of the brake pipe pressure for each pass
- gives Prometheus metrics on `/metrics`
- sends the trains to an MQTT broker with `FREDHUB_MQTT` (`crates/hub/src/mqtt.rs`). The loop that makes the live messages of the Live page also makes these

#### Trains

The hub makes the trains from passes at query time. Thus the rules can change without a migration.

- **One train:** passes of one unit less than `FREDHUB_TRAIN_GAP` (15 min) apart. On a main line, a unit is heard for 1-2 hours. The data
  of the first site had 3-13 passes (120 s gap) per train.
- **Kind:**
  - `polling`: HOT frames only. A locomotive asks an EOT that is out of range, sometimes all night.
  - `idle`: the EOT moves in under 10% of the frames.
  - `train`: all others.
- **Corroboration:** a pass counts when it has a frame without BCH correction, or two frames. In the field data, single corrected frames
  from unknown units were noise: they had odd pressures, and the units were never heard again.
- **Senders** (`transmitters`): the bit after an EOT frame tells who sent it: the train (`direct`) or a repeater on the ground
  (`repeater`). Frames from fredd 0.26.0 or older are `unknown`.
  - The frames of one sender with gaps under 5 s are a burst. The offset of the burst is the median of their carrier offsets.
  - A repeater does not move. Its copies have no Doppler shift, and their level is even: 0-3 dB in one pass, against 10-42 dB for direct
    frames in most passes.
  - Thus the speed fit uses direct bursts only.
  - The closest approach uses direct bursts and unknown ones: near the antenna, the train is stronger than the repeater.
  - In 3,847 recordings of one site, 75% of the frames were repeater copies.
  - Versions 0.11.0 to 0.26.0 had an error here. The two carriers are 200-300 Hz apart. Those versions took this difference for a carrier
    that settles after key-up. They fitted the speed to "settled" frames, and 98.5% of these were copies.
- **Disturbed bursts** (`disturbed`): the offset of a burst is the median of its frames with `freq_quality` 0.85 or more. The speed does
  not use a burst without such a frame, but its level counts for the closest approach. Frames without `freq_quality` (fredd 0.28.0 or
  older) all count.

#### Speed

The Doppler shift at 457.9375 MHz is 1.53 Hz per m/s (0.68 Hz per mph). It is +v before the closest approach and -v after it. Thus the
step across the pass is about 1.4 Hz per mph.

**The fit.** It models the burst offsets of the rear unit on a straight track at distance d:
`offset(t) = c0 + c1 (t - t0) - (f v / c) x / sqrt(d^2 + x^2)`, `x = v (t - t0)`.

- A grid search finds v (2-45 m/s) and t0. When frames carry `rf_dbfs`, t0 is around the peak of the RF level.
- Least squares give c0 and c1 over +-15 min.
- c1 absorbs the slow drift in the data. All EOT units drift together by about +-25 Hz over hours, also while stopped. The HOT
  transmitter on the same SDR did not drift, so the cause is not the SDR.

**Conditions.** The hub reports a speed only when all of these are true:

- Both plateaus have bursts.
- The step explains most of the variance (residual < 35% of a drift-only line).
- The RMS residual is under 8 Hz.
- The step is over 5 Hz.

**Limit.** The search stops at 45 m/s (100 mph, `V_MAX`). This is sufficient:

- Freight trains have the EOT, and run at most at 80 mph
  ([49 CFR 213.9](https://www.ecfr.gov/current/title-49/section-213.9), class 5 track).
- Most passenger trains need no EOT ([49 CFR 232.407(e)](https://www.ecfr.gov/current/title-49/section-232.407)).
- On the recordings, limits from 45 to 70 m/s give the same speeds.
- In a simulation, a higher limit takes a carrier step of 150 Hz or more, which is no train, for a speed.

A faster train gets no speed, not a wrong one.

**The result is not shown yet.** Few direct frames were compared with wayside speeds (45 against 40, 31 against 42 and 27 against 44 mph).

- The API gives `speed.none` = `not_proven`, and the record keeps the result in `doppler_trial`.
- `SPEED_PROVEN` in `trains.rs` shows it again. The condition is 10 trains or more that agree with the wayside speed within 10 mph.
- Until then, the closest approach comes from the strongest direct burst only.

**Results on the recordings.** On 38 trains (27 with direct frames), the fit gives a speed for 5. It gave 1 with the mean of the audio and
with the disturbed frames. Those days have no wayside speeds to compare. Trains that stop or start near the receiver do not fit the
curve. Slow trains (under ~5 mph) are not measurable.

**The distance d** comes from `FREDHUB_TRACK_DISTANCE_M`, or from the main lines in OpenStreetMap (`Tracks::distances`). These are the
nearest main line, and each other one that comes nearest to the station within 3 miles. Ways that meet are one line. Tracks less than
30 m (or 10%) apart are one distance.

The speed depends on d. A simulation used tracks at 300/900, 500/1500, 700/3000 and 700/4500 m, 9-27 m/s and 2 Hz noise. The wrong
distance gave a median error of 6 to 45 mph, and often passed all the checks above. The right one gave 1 to 2.4 mph in most cases. Thus,
with more than one distance:

- Some trains passed the station on a known line, by the head times at the signals. For these, the hub uses the distance that is
  clearly the nearest to that line. "Clearly" means less than half as far off as the next one.
- Another train gets a speed only when every distance gives one and they are within 5 mph. Otherwise `speed.none` = `line_not_known`.

Lines that OpenStreetMap does not mark as main lines are not in this check.

#### Train model

The model makes one record for each passage of a train at the station. The record joins what each decoder adds
(`crates/hub/src/train_model.rs`). The records are in `train_records`.

- At start-up, the hub builds them from the stored data, a day at a time. It does this again when the model version changes, or when
  line data is imported.
- After that, it builds the last day again every 5 minutes.
- A record keeps its id while one of its parts is the same. The parts are: EOT presence, wayside track, locomotive visit, DPU train.

The hub keeps the records longer (`FREDHUB_RETENTION_DAYS`) than the ITC history they come from (`FREDHUB_ITC_RETENTION_DAYS`). When the
hub builds all records again, a record with ITC parts can be older than that history. Then every record from before the start of the
history (plus one day) stays as it is, made by the older model version. The hub builds the rest again.

A new version of the ITC model gives new ids to the visits of the last days (`FREDHUB_ITC_RAW_DAYS`). Then the hub builds again only the
records from about one day before those visits.

##### Wayside track (ITC)

A signal that changes from a proceed code to an occupied code is a head that passes it, in the direction that the signal faces. The
`class` column of the railroad's code table tells which codes these are (UP: 14 restricting and 15 stop, inferred). Unknown codes are
neither. A change that drops signals that face both ways is not a passage.

The model chains the passages in group order. The next wayside must be 1-6 groups on, and 10 s-30 min later. The speed must be one that a
train can have between the mileposts (see *Fast trains*). The model drops tracks of fewer than 3 passages, because signals also drop when
a route is set.

*Fast trains*:

- A leg up to 90 mph (`LEG_MAX_MPH`) counts by itself.
- A leg from 90 to 180 mph (`LEG_FAST_MPH`) counts only when the leg before or after it has at least 2/3 of its speed. A real train is
  fast on more than one leg. Signals that drop for a route are not.
- The test used 4 days of data of one line (119 tracks, no train over about 80 mph). Without this condition, a limit of 125 or 150 mph
  changed 7 and 17 tracks. The new fast legs had slow legs beside them, so they were wrong. With the condition, all tracks stayed the same.
- No recording has a train over 90 mph. That case is tested with made-up trains only.
- Milepost errors also break the tracks of slower trains. With errors of 0.1 mi, a made-up 79 mph train past 11 waysides was one track in
  48% of the runs before, and in 99% now.
- Why 180: the fastest passenger trains on lines with ITC radio run at 110 to 125 mph
  ([class 6 and 7 track](https://www.ecfr.gov/current/title-49/section-213.307)), and milepost errors make a leg look faster.

*Head times*:

- A wayside repeats a new state every 4 s for 120 s, then about every 15 min.
- A change can be heard in fewer than 3 transmissions, with no other change soon after. Then it was first heard in a later keepalive. It
  may have happened at any time since the previous packet of the wayside.
- A burst heard over less than 120 s may have started earlier, by up to the difference (`head_window_s`).
- The chaining allows for that window. A head can have a window wider than 8 s. The model then places it at constant speed between the
  nearest well-timed passages on either side, inside its window. `head_heard_ms` keeps the time when it was first heard.
- Changes stored before 0.21.0, after a silence of more than 1,000 s or less than 130 s old, are taken as heard.

##### Line and station

- *Line data* (`itc_lines`, site data from `fredhub --import-lines FILE` or `POST /api/itc/lines/import`):
  per railroad and line, the name of the direction of rising and falling group numbers, which way signal 1
  faces (the others face the other way, except those in `signal_directions` of a signal site), milepost equations (`back=ahead`; distances subtract the jump) and a
  status. Nothing of this is in code. A [data pack](data-packs.md) gives the same data; an import always comes first (view `lines_used`).
  A line without line data uses what its trains show, when that is known
  ([itc-railroads.md](itc-railroads.md#trains-on-a-learned-line)).
- *Station*: the model projects the station (from `FREDHUB_LAT`/`LON`) onto the segments between waysides with a position and milepost. It
  does this for each line (`station_on_lines`).
  - The nearest line always counts. Another line counts when it is at most 3 miles away (`NEAR_LINE_M`) and has waysides on both sides of
    the station. A line that ends before the station has no place where its trains pass. Also, a train that goes on under another line
    number would count two times.
  - The tracks of all these lines are candidates in the joins below. A train that changes from one of these lines to another near the
    station still gives two records.
  - The time of the head at the station is interpolated between the passages on either side. Past the end of a track, it is extrapolated up
    to 3 miles. It is not extrapolated when a wayside of the line lies between that end and the station. That wayside would have dropped. Thus the
    train started or stopped in between, and `none.at_station` = `not_at_station`.

##### Speed and length

- *Wayside speed*: measured between the passages around the station, widened to at least 3 miles. The error comes from the milepost errors
  (`position_error_m`, default 0.2 mi) and 4 s per passage.
- *Length*: there are two methods. Both are "estimated" with an error.
  - Block clearing: (signal behind back to proceed at wayside k - head at k+1) x speed, for the pairs at the station. It never goes across a
    missing wayside (group numbers that are not neighbors). A pair that gives more than 4 miles does not count: something held the signal
    after the train.
  - Rear device: (EOT closest approach - head at the station) x speed.
- *Rear clears*: only a clear that is the rear passing gives the length, the rear, and the end of the track's part of the span
  (`waysides[].clear_rear`).
  - At an intermediate signal, a clear counts unless it is later than 3 times the median intermediate delay of the track (at least 10 min).
  - A control point (`control_point`) is a wayside with a switch. Its signals rest at stop and clear for the next route. There, a clear
    counts only within 1.5 times that median (at least 2 min more), and never without an intermediate clear to compare with.
  - A clear first heard in a keepalive never counts.
  - The rear passes the waysides in order, and never before the head. Thus a clear before the head at the next wayside does not count. A
    clear after the clear of a wayside further on does not count either.

##### Joins

- *EOT*: an EOT presence joins the track whose head passed the station 1 min before to 15 min before its closest approach.
  - The closest approach is the strongest direct burst when it is 10 dB over the median while moving.
  - The best fit to the expected delay wins (block length / speed, else 90 s).
- *Locomotives*: a locomotive visit joins through a base handover 5 min before to 15 min after the head, in the direction of the track. The
  base positions are projected on the line.
- *DPU*: a DPU train joins the record that it overlaps most in time. It must overlap for at least half of its time, and clearly more than
  with the next record.
- *Ambiguous*: two candidates closer than 60 s (or 0.2 overlap) are ambiguous. Then the model joins nothing, and the record says so in
  `notes`.
- *Not joined*: these parts are records of their own (a visit only when the radio has a road number).
- *Fragments*: this is for a visit heard at one base only, of a radio that is joined to a train. The visit must overlap the waysides or the
  joined visit of that train, or come within 60 min of them. Then it joins that train as a part (`fragments`, `visit:ID`). It does not make
  the span of the train wider.
- *Local units*: a visit that shuttles between bases for 3 h or more, and whose handovers fit more than one train, joins none. The note goes
  on its own record.
- *Early EOT join*: the EOT presence of a moving train can join a track that is on its way to the station, before the closest approach. All
  of these must be true:
  - No track took the presence at its closest approach.
  - The EOT is first heard while that track approaches: from 5 min before its first wayside until 5 min after its head reaches the station.
  - The head is then at most 20 mi out, on the side that the track comes from.
  - There is no known closest approach before the head passed.
  - Exactly one track fits. With two trains that approach, the EOT waits for its closest approach (`notes`, `none.eot` = `ambiguous`).

  Such a join says `eot.join` = `presence_overlap` and `confidence` possible, without `eot.closest` or `length.eot`. At the closest approach,
  the normal join above confirms it (`closest_approach`, probable), in the same record.

##### Direction and comparison

- *Direction*: it comes from the wayside sequence, the joined handovers, and the first and last base of each joined visit. `disagree` is set
  when at least half of the locomotive sources say the other way.
- *Speeds compared*: Doppler speed against wayside speed. `disagree` is set beyond max(10 mph, 3 sigma).

##### Updates

- The full update runs every 5 minutes. It builds again the records anchored in the last day, from the data of 36 h.
- The fast update runs within seconds of new evidence. It builds the last 3 h again, from 6 h of data.
- Both read the last state of each wayside before their data, because a drop is a change from a proceed code. In 0.13.0 and 0.14.0 they did
  not. A wayside quiet for longer than the 6 h of the fast update had no state there. Thus its drop as the next train passed was not seen.
  The two updates then built different tracks for one train, with other record ids and locomotives.
- An EOT presence or a DPU train can be only partly in this data. Then the hub reads it whole, back to its first message
  (`Db::whole_presences`, `Db::whole_dpu_between`). That message is in the key of the part, so the record keeps its id. Up to 0.30.0 it was
  cut: a rear device heard for longer than 6 h got a new start, part and record id at almost each fast update.
- A record anchored more than a day ago, whose train is still heard, gets its new state from the full update.

#### Receiving and storing

Two threads do this work:

1. `ingest::receive` only takes messages from the UDP socket. It notes the receive time and puts them in a queue in memory.
2. `ingest::write` is the only thread that stores messages, in the order they came. Then it sends the live update.

`POST /api/ingest` uses the same queue. A slow write delays the storage, but the message keeps its receive time and is not lost. Examples of
a slow write are a train model update, a delete of old data, and a catch-up after an update.

- The hub stores EOT, HOT, DPU and the other messages at once.
- ITC packets wait up to 1 second, or until there are 200. The hub stores them in one commit. With 10 packets per second, the disk gets about
  8 KB per packet instead of 28 KB. Any other message first stores the ITC packets before it. Thus the order of the live updates stays
  the same.
- The queue holds 20,000 messages or 32 MB. When it is full, the hub drops new messages, counts them
  (`fredhub_messages_dropped_total`, `/api/stats` `queue`) and writes this to the log.
- A normal stop stores what is in the queue. After a crash or a loss of power, up to about 1 second of ITC packets is missing. What waited
  for a long job at that moment is missing too.
- The main connection is behind a lock that serves the requests in their order (`fair.rs`). The lock of the standard library does not do
  this: a catch-up that took it again after each batch kept all others waiting until it was done.

#### Read connections

The GET handlers read through a pool of 3 read-only connections to the database file (`Db::open_reader`, `AppState::read`). The main
connection does every write: the message queue, the models, imports, and the delete of old data. The train model loop reads its data
through one more read-only connection. It takes the main one only to store the records.

- With WAL, a read does not wait for a write transaction. Thus a page never waits for a train model update. It reads the last committed state.
- An in-memory database (tests) has no readers. It reads on the main connection.
- The test used a copy of a live database, with full train model updates that ran back to back (median 168 ms each). 50 reads of
  `/api/units` took median 112 ms and max 250 ms through the main connection. Through the pool, they took median 2.2 ms and max 3.8 ms.
- Everything that one page reads through a connection is of one state of the database (a read transaction).
- `/api/stats` and `/metrics` need the number of stored messages. `counts.rs` keeps the numbers in memory, and counts only the messages that
  are new since the last request. The hub counts all of them one time, on a thread at the start. When it deletes old data, it subtracts the
  deleted messages. A count runs on a thread for slow work, so it does not delay the other pages.

The hub deletes old ITC packets in steps of 5,000. The main connection is free between the steps, so the hub stores new messages in the
meantime.

#### Browser code

The browser code is native ES modules in `crates/hub/static/`, without a build step. `crates/hub/build.rs` puts them in the binary, and the
hub serves them with an ETag. `build.rs` also makes the gzip form of each file, which has its own ETag. The hub compresses the API answers
when it sends them (`compression` in `main.rs`, fastest level, from 1 KB).

A browser keeps these files, so that a second visit asks only for data:

- `build.rs` makes one hash of all files. In `index.html`, it puts `f/HASH/` in front of their addresses. Imports are relative, so all modules get it too.
- Files below `f/HASH/` have `Cache-Control: immutable` and one year. The browser asks each time whether `index.html` is new.
- Files with another hash give 404. Thus a page never mixes the files of two versions. Only `js/first.js` is there for each hash: it loads the page again when a file is missing.
- `files` of `/api/config` has the hash. When an open page sees another hash (an update, or an older version again), `js/update.js` loads the page again.
  If somebody has written something on the page, the reload waits until another page opens.
- The same reason starts a reload only once in 10 minutes, so that a proxy that keeps an old `index.html` makes no loop.
- The addresses without `f/HASH/` still work, for pages from before 0.39.0, the manifest and the icons of the Home Screen.

`js/pages.js` loads the code of a page when the page opens (`import()`).

| File | Work |
|---|---|
| `js/fmt.js` | Formats: time in the zone of the station, units, errors, confidence marks |
| `js/router.js` | Maps every route of older versions to its new place |
| `js/sources.js` | Holds the hide rule |
| `js/pages/` | One module for each page. Its pure part is beside it (`js/*-model.js`) |

The pages from before the redesign were removed in 0.20.0.

- `scripts/js-test.sh` runs the tests (node, no packages). `--smoke URL` opens every route in headless Chromium.
- `scripts/ui-dev.sh HUB_URL` serves the static files against the API of a hub (read-only).

#### Distributed power

The hub stores DPU messages one by one. A DPU train is the messages on one channel with one `train_key` and gaps under
`FREDHUB_TRAIN_GAP`. The hub groups them at query time.

#### Tracks

The station position comes from the environment, or from the page `#/setup`. With a position, the hub asks Overpass for two sets of
`railway=rail` ways in one query (a union):

- the ways within 25 km
- the ways within 2 km (`CORRIDOR_M`) of the station's line: `around`, with the wayside positions of the line in milepost order as a
  linestring (rounded to 1e-4 deg, at most 200 points)

The hub keeps them in `railways.json` next to the database, with the corridor of that query.

- It gets them again monthly, and when the corridor changes. It compares the corridor every 5 min, so it sees a line import.
- After a failure, it tries again after 1, 2, 5, 15 min, then hourly. An answer with an error in `remark` counts as failed: Overpass sends
  HTTP 200 when a query runs out of time or memory.

The map routes the station's line over these ways between neighboring waysides (main line preferred). The nearest line comes from a flat
projection around the station and the point-to-segment distance. Main = `usage=main` without `service`. A later step can fit the Doppler
curve along the real track shape instead of a straight line, and place trains on the map.

#### Rail crossings

`crossings.rs` gets the crossings of the FRA Highway-Rail Crossing Inventory (dataset `m2f8-22s6`, public domain) for the same two areas, and keeps
them in `crossings.json`. It asks with `within_box` only: a filter on `latitude` gave an answer that was cut off, with HTTP 200.

- One box holds the circle around the station, with its corners rounded outward to 0.1 deg. More boxes of about 0.25 deg follow the line.
- For each box, it asks for the number of rows first. An answer with a different number is an error.
- The server is often busy (HTTP 503) and needs up to 18 s. Each request gets 3 tries, one request at a time. After a failure, the hub tries again
  after 2, 5, 15, 60 min, then each 4 hours. The old list stays until a complete new one is there.
- It keeps open, public crossings at grade with a position. About 1 of 6 rows in the inventory has no position.

#### Mileposts

`mileposts.rs` gets the FRA Rail Mileposts (the BTS layer `NTAD_Rail_Mileposts`, a US government work) for the same areas, and keeps them in
`mileposts.json`. The areas, the tries and the times are those of the rail crossings (`keep_current`, `ask`).

- It asks for the number of rows of a box first, then for pages of at most 2,000 rows. A different number of rows is an error.
- ArcGIS sends its errors with HTTP 200 and an `error` object.
- It keeps only the number and the position. The file has no railroad, and its subdivision is often a filler value.

### Containers

Both images build on Debian trixie slim, fixed to one day: the image by its digest, the packages by a date of snapshot.debian.org.
`tini` is their first program.

**The fredhub image.** `start-fredhub.sh` makes the folder of the database and starts the hub. When the hub stops with an error, the
container stops, and the restart rule of Docker starts it again. A panic in any thread of the hub is such an error (exit code 101): the
hub does not continue without its database.

**The fredd image** has:

- rtl-sdr 2.0.2 from Osmocom, compiled in the Dockerfile. Debian's package reads USB with zero-copy on, and fredd is tested without it. The
  license and the exact source version are in `/usr/share/doc/rtl-sdr/`. The build stops in each of these cases:
  - The library has zero-copy.
  - The library cannot detach the kernel driver.
  - The library does not know the RTL-SDR Blog V4.
  - There is a second librtlsdr.
- SoapySDR with the Airspy and remote (SoapyRemote) modules. There is no rtlsdr module, because it would bring a second librtlsdr.
- `start-fredd.sh`. It starts fredd again when fredd ends by itself: after 5 seconds, or after 1 second when it ended without an error (a file
  input).
  - The container continues to run. The script stops a leftover `rtl_sdr` before the next start.
  - TERM and INT go to fredd as TERM, and the container ends with fredd's exit code.
  - With a command after the image name, that command runs and fredd does not.

`scripts/test-fredd-image.sh` checks this without a dongle.

A GitHub Actions workflow builds and publishes the images for amd64 and arm64: see
[development.md](../development.md#published-images).
