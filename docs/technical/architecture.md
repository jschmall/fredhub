# Architecture

## Goal

An open-source, Docker-based suite for decoding railroad telemetry with SDRs, in the spirit of the
acarsdec + acarshub stacks for aviation: a decoder container that turns radio into JSON, and a web hub
that stores and shows it. Before this project the only open decoders were small hobby scripts.

Other documents: [protocols](protocols.md), [messages](messages.md), [HTTP API](http-api.md), [ITC radio and model](itc.md).

## Components

### fredd (decoder)

- **Inputs:** `wav:`, `stdin:` raw audio, `udp:` float32 audio as rtlsdr-airband's `udp_stream` sends it
  (mono, 16 kHz, so an existing airband channel can feed fredd), `rtltcp:` and `rtlsdr:` IQ (the latter runs
  `rtl_sdr` as a child process), `soapy:` (SoapySDR loaded at run time, so SoapyRemote and Airspy work),
  `iqfile:` for tests.
- **IQ path:** a `Front` (frequency shift -> order-3 CIC decimation to ~200 kHz for multi-MS/s inputs such
  as an Airspy at 3 or 6 MS/s) feeds one or more `Back`s (fine shift -> channel FIR low-pass/decimate to
  ~48 kHz -> FM discriminator). The channel filter is -6 dB at ±7.5 kHz with a 3 kHz transition, so a
  neighbour 12.5 kHz away (DPU at 457.9250 next to EOT at 457.9375) is stopped even when it is 10 dB
  stronger. Each `Back` also measures its power (mean and 10 ms peak per stats interval), which fredd
  reports with its stats. One capture feeds several channels: with `--protocols eot,hot` fredd runs one
  channel and decoder per protocol, centered automatically midway between 457.9375 and 452.9375 MHz
  (`crates/fredd/src/center.rs` picks the center for every combination of channels). The 5 MHz span
  needs a wideband SDR (an Airspy Mini at 6 MS/s puts each channel 2.5 MHz off centre); otherwise run one
  fredd per dongle. Audio inputs run both framers on the same audio.
- **Carrier offset:** the discriminator output is scaled so 1.0 = 5 kHz deviation. The mean of the audio over a frame is the carrier
  offset only to within several Hz: a space bit holds 1.5 cycles of its tone, so the mean changes with the message. For an EOT frame
  the bits are known, so `crates/core/src/carrier.rs` takes their tones out of the phase and looks for the strongest line of the
  carrier that is left. fredd reports it as `freq_offset_hz` (IQ inputs): SDR and transmitter frequency error, plus Doppler
  shift (±1.53 Hz per m/s at 458 MHz), which the hub can use to estimate train speed. HOT and DPU still use the mean.
  In 1,247 pairs of equal direct frames of stopped trains, 0.13 s apart, the median difference is 0.7 Hz (3.3 Hz with the mean:
  0.7 for messages with an even number of ones, 8.3 with an odd number).
- **Reflections:** `freq_quality` is the share of the carrier in that one line. In the same recordings it is under 0.85 for 14% of the
  direct frames of moving trains and 0.3% of those of stopped trains.
- **DPU channels** (`--dpu`): decoded as described in [protocols.md](protocols.md#dpu-message).
- **Probe channels** (`--probe`): extra channels for surveying unknown traffic. A probe within reach of an existing `Front` shares
  it, so it costs only a `Back`. Each probe runs EOT and HOT framers twice, on the bits as demodulated and
  on the complemented bits (mark and space tones swapped). Matches are sent as `"type":"probe"` with
  `probe_as` and `inverted`, and stored by the hub apart from passes. `--record-channels probe` records
  only the probes' transmissions.
- **Demodulator:** band-pass prefilter, sliding mark/space correlators, normalised difference,
  zero-crossing clock-recovery loop. Several sync captures run at once, so a false sync never hides a real frame.
- **Outputs:** JSON lines to stdout, UDP and TCP, several at once (`-o json:udp:hub:5550,json:stdout`).
  UDP and TCP send from threads of their own, with a queue of 1024 messages, so a slow network does not stop the decoder. UDP looks up
  the name of the hub for each message. When a lookup takes 1 s or more, fredd uses the last known address for 30 s.

### fredhub (web hub)

UDP JSON in -> SQLite -> web UI with a live feed and per-unit history; train-pass detection (a burst of
frames from one unit = one pass); brake-pipe pressure graph per pass; Prometheus `/metrics`.

#### Trains

Built at query time from passes, so the rules can change without a migration:

- Passes of one unit less than `FREDHUB_TRAIN_GAP` (15 min) apart form one train. On a main line a unit
  is heard for 1-2 hours; the first site's data had 3-13 passes (120 s gap) per train.
- Kind: `polling` (HOT frames only: a locomotive asks an EOT that is out of range, sometimes all night),
  `idle` (EOT moving in under 10% of frames), else `train`.
- Corroboration: a pass counts once it has a frame without BCH correction, or two frames. Single
  corrected frames from unknown units (odd pressures, never heard again) were noise in the field data.
- Senders (`transmitters`): the bit after an EOT frame tells whether the train sent it (`direct`) or a repeater on the ground
  (`repeater`); frames from fredd 0.26.0 or older are `unknown`. The frames of one sender with gaps under 5 s are a burst, with the
  median of their carrier offsets. A repeater does not move: its copies have no Doppler shift, and their level is even (0-3 dB in
  one pass, against 10-42 dB for direct frames in most passes). So the speed fit uses direct bursts only. The closest approach
  uses direct bursts, and unknown ones: near the antenna the train is stronger than the repeater. In 3,847 recordings of one site 75% of the frames were repeater copies.
  Versions 0.11.0 to 0.26.0 took the 200-300 Hz between the two carriers for a carrier that settles after key-up, and fitted
  the speed to "settled" frames, 98.5% of them copies.
- Disturbed bursts (`disturbed`): the offset of a burst is the median of its frames with `freq_quality` 0.85 or more. A burst without
  such a frame is not used for the speed, but its level counts for the closest approach. Frames without `freq_quality` (fredd 0.28.0
  or older) all count.

#### Speed

Doppler at 457.9375 MHz is 1.53 Hz per m/s (0.68 Hz per mph, so a step of about 1.4 Hz per mph across the pass:
+v before, -v after closest approach). The fit models the rear unit's burst offsets on a straight track
at distance d: `offset(t) = c0 + c1 (t - t0) - (f v / c) x / sqrt(d^2 + x^2)`, `x = v (t - t0)`, with a
grid search over v (2-45 m/s) and t0 (around the RF level peak when frames carry `rf_dbfs`) and least
squares for c0, c1 over +-15 min. c1 absorbs the slow drift seen in the data (all EOT units drifting
together by about +-25 Hz over hours, also while stopped; the HOT transmitter on the same SDR did not,
so it is not the SDR). A speed is reported only when both plateaus have bursts, the step explains most of
the variance (residual < 35% of a drift-only line), the RMS residual is under 8 Hz and the step is over
5 Hz. The search stops at 45 m/s (100 mph, `V_MAX`), and this is sufficient: freight trains, which have the EOT, run at most at
80 mph ([49 CFR 213.9](https://www.ecfr.gov/current/title-49/section-213.9), class 5 track), and most passenger trains need no EOT
([49 CFR 232.407(e)](https://www.ecfr.gov/current/title-49/section-232.407)). On the recordings, limits from 45 to 70 m/s give the same speeds. In a simulation, a
higher limit takes a carrier step of 150 Hz or more, which is no train, for a speed. A faster train gets no speed, not a wrong one. **The result is not shown yet**: few direct frames were compared with wayside speeds (45 against 40, 31 against 42 and
27 against 44 mph). The API gives `speed.none` = `not_proven`, and the record keeps the result in `doppler_trial`.
`SPEED_PROVEN` in `trains.rs` shows it again; the condition is 10 trains or more that agree with the wayside speed within
10 mph. Until then the closest approach comes from the strongest direct burst only. On 38 trains in the recordings (27 with direct frames) the fit gives a speed
for 5; it gave 1 with the mean of the audio and with the disturbed frames. Those days have no wayside speeds to compare. Trains that
stop or start near the receiver do not fit the curve. Slow trains (under ~5 mph) are not measurable. d comes
from `FREDHUB_TRACK_DISTANCE_M` or the main lines in OpenStreetMap (`Tracks::distances`): the nearest one, and each other one that comes nearest to the
station within 3 miles. Ways that meet are one line, and tracks less than 30 m (or 10%) apart are one distance.

The speed depends on d. In a simulation (tracks at 300/900, 500/1500, 700/3000 and 700/4500 m, 9-27 m/s, 2 Hz noise), the wrong distance gave a median
error of 6 to 45 mph and often passed all the checks above, while the right one gave 1 to 2.4 mph in most cases. So with more than one distance:
- a train whose head passed the station on a line, by its signals, uses the distance that is clearly the nearest to that line
  (less than half as far off as the next one);
- another train gets a speed only when every distance gives one and they are within 5 mph. Otherwise `speed.none` = `line_not_known`.

Lines that OpenStreetMap does not mark as main lines are not in this check.

#### Train model

One record per train passage at the station, joining what each decoder adds
(`crates/hub/src/train_model.rs`). Stored in `train_records`, built from the stored data at start-up a day at a
time (again when the model version changes or line data is imported), then the last day again every
5 minutes. A record keeps its id while one of its parts (EOT presence, wayside track, locomotive visit, DPU train)
is the same.

The records are kept longer (`FREDHUB_RETENTION_DAYS`) than the ITC history they come from (`FREDHUB_ITC_RETENTION_DAYS`).
So when all records are built again and one with ITC parts is older than that history, every record from before the history
starts (plus one day) stays as it is, made by the older model version. The rest is built again.

A new version of the ITC model gives the visits of the last days (`FREDHUB_ITC_RAW_DAYS`) new ids. Only the records from about
one day before those are built again then.

- *Wayside track* (ITC): a signal that changes from a proceed code to an occupied code (`class` column of the
  railroad's code table: UP 14 restricting and 15 stop, inferred) is a head passing it, in the direction the
  signal faces. Unknown codes are neither. A change that drops signals facing both ways is not a passage.
  Passages are chained in group order (next wayside 1-6 groups on, 10 s-30 min later, at a speed that a train can have between
  the mileposts, see *Fast trains*); tracks of fewer than 3 passages are dropped (signals also drop when a route is set).
  *Fast trains*: a leg up to 90 mph (`LEG_MAX_MPH`) counts by itself. A leg from 90 to 180 mph (`LEG_FAST_MPH`) counts only when the leg
  before or after it has at least 2/3 of its speed: a real train is fast on more than one leg, and signals that drop for a route are not.
  In 4 days of data of one line (119 tracks, no train over about 80 mph), a limit of 125 or 150 mph without this condition changed 7 and 17
  tracks, and the new fast legs had slow legs beside them, so they were wrong. With the condition all tracks stayed the same. No recording has a train
  over 90 mph: that case is tested with made-up trains only. Milepost errors also break the tracks of slower trains: with errors of 0.1 mi, a made-up 79 mph
  train past 11 waysides was one track in 48% of the runs before, and in 99% now. Why 180: the fastest
  passenger trains on lines with ITC radio run at 110 to 125 mph ([class 6 and 7 track](https://www.ecfr.gov/current/title-49/section-213.307)),
  and milepost errors make a leg look faster.
  *Head times*: a wayside repeats a new state every 4 s for 120 s, then about every 15 min. A change
  heard in fewer than 3 transmissions with no other change soon after was first heard in a later keepalive: it
  may have happened any time since the wayside's previous packet; a burst heard over less than 120 s may have
  started up to the difference earlier (`head_window_s`). Chaining allows for that window; a head whose window
  is wider than 8 s is placed at constant speed between the nearest well-timed passages on either side, inside
  its window (`head_heard_ms` keeps the time first heard). Changes stored before 0.21.0, after a silence of more
  than 1,000 s or less than 130 s old are taken as heard.
- *Line data* (`itc_lines`, site data from `fredhub --import-lines FILE` or `POST /api/itc/lines/import`):
  per railroad and line, the name of the direction of rising and falling group numbers, which way signal 1
  faces (the others face the other way), milepost equations (`back=ahead`; distances subtract the jump) and a
  status. Nothing of this is in code. A [data pack](data-packs.md) gives the same data; an import always comes first (view `lines_used`).
  A line without line data uses what its trains show, when that is known
  ([itc-railroads.md](itc-railroads.md#trains-on-a-learned-line)).
- *Station*: projected onto the segments between waysides with a position and milepost (from
  `FREDHUB_LAT`/`LON`), for each line (`station_on_lines`). The nearest line always counts. Another line counts when it is at most 3 miles
  away (`NEAR_LINE_M`) and has waysides on both sides of the station: a line that ends before it has no place where its trains
  pass, and a train that goes on under another line number would count two times. The tracks of all these lines are candidates in the joins below.
  A train that changes from one of these lines to another near the station still gives two records. Head at the station = interpolated between the passages on either side, or extrapolated
  up to 3 miles past the end of a track when no wayside of the line lies between that end and the station (it
  would have dropped: the train started or stopped in between, `none.at_station` = `not_at_station`).
- *Wayside speed*: between the passages around the station, widened to at least 3 miles; error from the
  milepost errors (`position_error_m`, default 0.2 mi) and 4 s per passage.
- *Length*: block clearing, (signal behind back to proceed at wayside k - head at k+1) x speed, for the pairs
  at the station, never across a missing wayside (group numbers that are not neighbours); and (EOT closest approach - head at the station) x speed. Both "estimated" with an error.
  *Rear clears*: only a clear that is the rear passing gives the length, the rear and the end of the
  track's part of the span (`waysides[].clear_rear`): at an intermediate signal unless later than 3 times the
  track's median intermediate delay (at least 10 min); at a control point (`control_point`: a wayside with a
  switch, whose signals rest at stop and clear for the next route) only within 1.5 times that median (at least
  2 min more), never without an intermediate clear to compare with; never a clear first heard in a keepalive. The rear passes the waysides in order and never before
  the head, so a clear before the head at the next wayside, or after the clear of a wayside further on, does not count.
- *Join*: an EOT presence joins the track whose head passed the station 1 min before to 15 min before its
  closest approach (the strongest direct burst when 10 dB over the median while moving), the best
  fit to the expected delay (block length / speed, else 90 s); a locomotive visit joins through a base
  handover 5 min before to 15 min after the head, in the track's direction (base positions projected on the
  line); a DPU train joins the record it overlaps most in time (half its time at least, clearly better than
  the next). Two candidates closer than 60 s (or 0.2 overlap) are ambiguous: nothing is joined and the record
  says so in `notes`. Unjoined parts are records of their own (a visit only when the radio has a road number).
  *Fragments*: a visit heard at one base only, of a radio joined to a train whose waysides or joined
  visit it overlaps or comes within 60 min of, joins that train as a part (`fragments`, `visit:ID`) without
  widening its span. *Local units*: a visit that shuttles between bases for 3 h or more and whose
  handovers fit more than one train joins none; the note goes on its own record.
  *Early EOT join*: a moving train's EOT presence that no track took at its closest approach joins a
  track on its way to the station when the EOT is first heard while that track approaches (from 5 min before its
  first wayside until 5 min after its head reaches the station), with the head then at most 20 mi out on the side
  the track comes from, and no known closest approach before the head passed. Only when exactly one track fits:
  with two trains approaching, the EOT waits for its closest approach (`notes`, `none.eot` = `ambiguous`). Such a
  join says `eot.join` = `presence_overlap` and `confidence` possible, without `eot.closest` or `length.eot`; at
  the closest approach the normal join above confirms it (`closest_approach`, probable), in the same record.
- *Direction*: from the wayside sequence, the joined handovers and each joined visit's first and last base;
  `disagree` when at least half of the locomotive sources say the other way.
- *Speeds compared*: Doppler against wayside speed, `disagree` beyond max(10 mph, 3 sigma).

*Updates*: The full update rebuilds the records anchored in the last day from the data
of 36 h, every 5 minutes; the fast update the last 3 h from 6 h of data, within seconds of new evidence. Both read
each wayside's last state before their data: a drop is a change from a proceed code, and a wayside quiet for
longer than the fast update's 6 h had no state there, so its drop as the next train passed went unseen. The two
updates then built different tracks for one train, with other record ids and locomotives (0.13.0 and 0.14.0).
An EOT presence or a DPU train that is only partly in this data is read whole, back to its first message
(`Db::whole_presences`, `Db::whole_dpu_between`): that message is in the key of the part, so the record keeps its id. (Up to
0.30.0 it was cut: a rear device heard for longer than 6 h got a new start, part and record id at almost each fast update.)
A record anchored more than a day ago whose train is still heard gets its new state from the full update.

#### Receiving and storing

One thread (`ingest::receive`) only takes messages from the UDP socket: it notes the receive time and puts them in a queue in memory.
A second thread (`ingest::write`) is the only one that stores messages, in the order they came, and then sends the live update.
`POST /api/ingest` uses the same queue. So a slow write (a train model update, a delete of old data, a catch-up after an update)
delays the storage, but the message keeps its receive time and is not lost.
- EOT, HOT, DPU and the other messages are stored at once. ITC packets wait up to 1 second, or until there are 200, and are stored in
  one commit: with 10 packets per second, the disk gets about 8 KB per packet instead of 28 KB. Any other message first stores the
  ITC packets before it, so the order of the live updates stays the same.
- The queue holds 20,000 messages or 32 MB. When it is full, new messages are dropped, counted
  (`fredhub_messages_dropped_total`, `/api/stats` `queue`) and written to the log.
- A normal stop stores what is in the queue. After a crash or a loss of power, up to about 1 second of ITC packets is missing,
  and also what waited for a long job at that moment.
- The main connection is behind a lock that serves the requests in their order (`fair.rs`). With the lock of the standard library, a
  catch-up that takes it again after each batch kept all others waiting until it was done.

#### Read connections

The GET handlers read through a pool of 3 read-only connections to the database file
(`Db::open_reader`, `AppState::read`); the main connection does every write (the message queue, the models, imports, pruning).
The train model loop reads its data through one more read-only connection, and takes the main one only to store the records.
With WAL, a read does not wait for a write transaction: a page never waits for a train model update, it reads the
last committed state. An in-memory database (tests) has no readers and reads on the main connection. On a copy of a live database,
with full train model updates running back to back (median 168 ms each), 50 `/api/units` reads took median 112 ms and
max 250 ms through the main connection, and median 2.2 ms and max 3.8 ms through the pool. Everything that one page reads through a
connection is of one state of the database (a read transaction). `/api/stats` and `/metrics` need the number of
stored messages: `counts.rs` keeps the numbers in the memory and counts only the messages that are new since the last request. The first
request, and the first one after old data is deleted, count all of them, on a thread for slow work that does not hold up the other pages.

Old ITC packets are deleted in steps of 5,000, and the main connection is free between them, so new messages are stored in the meantime.

#### Browser code

Native ES modules from `crates/hub/static/` (no build step), embedded in the binary by
`crates/hub/build.rs` and served with an ETag. `build.rs` also makes the gzip form of each file, which has its own ETag; the
API answers are compressed when they are sent (`compression` in `main.rs`, fastest level, from 1 KB). `js/fmt.js` formats (time in the station's zone, units, errors,
confidence marks), `js/router.js` maps every route of older versions to its new place, `js/sources.js` holds the
hide rule, and one module per page in `js/pages/` with its pure part beside it (`js/*-model.js`); the pages before
the redesign were removed in 0.20.0. Tests:
`scripts/js-test.sh` (node, no packages; `--smoke URL` opens every route in headless Chromium);
`scripts/ui-dev.sh HUB_URL` serves the static files against a hub's API (read-only).

#### Distributed power

DPU messages are stored one by one; a DPU train is the messages on one channel with one
`train_key` and gaps under `FREDHUB_TRAIN_GAP`, grouped at query time.

#### Tracks

With a station position (from the environment, or saved on the page `#/setup`) the hub asks Overpass for `railway=rail` ways within 25 km, and in the
same query (a union) for those within 2 km (`CORRIDOR_M`) of the station's line: `around` with the line's
wayside positions in milepost order as a linestring (rounded to 1e-4 deg, at most 200 points). Caches them in
`railways.json` next to the database with the corridor they were fetched for, refreshes monthly and when the
corridor changes (compared every 5 min, so a line import is picked up), and retries failed fetches after
1, 2, 5, 15 min then hourly. An answer with an error in `remark` (Overpass sends HTTP 200 when a query
runs out of time or memory) counts as failed. The map routes the station's line over these ways (main line preferred) between
neighbouring waysides. Nearest line: flat projection around the station, point-to-segment distance;
main = `usage=main` without `service`. A later step can fit the Doppler curve along the real track shape
instead of a straight line, and place trains on the map.

### Containers

Both images build on Debian trixie slim, fixed to one day: the image by its digest, the packages by a date of snapshot.debian.org.
`tini` is their first program.

The fredhub image: `start-fredhub.sh` makes the folder of the database and starts the hub. When the hub stops with an error, the
container stops, and the restart rule of Docker starts it again. A panic in any thread of the hub is such an error (exit code 101):
the hub does not go on without its database.

The fredd image has:

- rtl-sdr 2.0.2 from Osmocom, compiled in the Dockerfile: Debian's package reads USB with zero-copy on, and fredd is tested
  without it. The build stops if the library has zero-copy, cannot detach the kernel driver, does not know the RTL-SDR Blog V4,
  or if there is a second librtlsdr. The license and the exact source version are in `/usr/share/doc/rtl-sdr/`.
- SoapySDR with the Airspy and remote (SoapyRemote) modules. There is no rtlsdr module: it would bring a second librtlsdr.
- `start-fredd.sh`, which starts fredd again when it ends by itself: after 5 seconds, or after 1 second when it ended
  without an error (a file input). The container stays up. A leftover `rtl_sdr` is stopped before the next start. TERM and INT go to
  fredd as TERM, and the container ends with fredd's exit code. With a command after the image name, that command runs and fredd
  does not.

`scripts/test-fredd-image.sh` checks this without a dongle.

Images are built for amd64 and arm64. A GitHub Actions workflow is ready, but it publishes nothing yet: see
[development.md](../development.md#published-images).
