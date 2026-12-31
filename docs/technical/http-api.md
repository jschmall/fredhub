# HTTP API

All answers are JSON and all requests are GET, unless the table says otherwise. Times that end in `_ms` are Unix time in
milliseconds. There is no login; only the requests that change something need a token or a code. The API can change in a minor version: see [CHANGELOG.md](../../CHANGELOG.md).

| Path | Content |
|---|---|
| `/api/config` | Settings for the pages, and which receivers are on: [below](#config-for-the-browser) |
| `/api/setup` | GET and POST: the [settings that can be saved](#saved-settings) |
| `/api/stats` | Totals of the database, message counters, version, cost of the train model |
| `/api/decoders` | Last [stats message](messages.md#stats) of each decoder channel |
| `/api/trains` | [Trains](#trains), as a list or CSV |
| `/api/trains/active` | [Trains near now](#active-trains) |
| `/api/trains/lookup` | The record that holds a part or an old ID |
| `/api/trains/{id}` | [One train](#one-train) |
| `/api/passes?limit=`, `/api/passes/{id}` | Passes of EOT devices; one pass with its frames |
| `/api/units?limit=`, `/api/units/{addr}?limit=` | EOT devices; one device with its passes and trains |
| `/api/dpu?hours=&limit=`, `/api/dpu/{id}` | DPU trains, newest first (1,000 at most; `truncated`: there are more); one of them with its messages |
| `/api/probe?limit=` | Newest frames of the test channels |
| `/api/itc` | Base stations (radio towers) with positions |
| `/api/itc/locos`, `/api/itc/locos/{radio}` | [Locomotives](#locomotives-and-their-trains) |
| `/api/itc/visits` | Locomotive visits |
| `/api/itc/waysides`, `/api/itc/waysides/{wiu}` | Waysides now; one with its changes |
| `/api/itc/waysides/history` | [All waysides of a line over time](#wayside-history) |
| `/api/playback?line=&since=&until=` | [Trains and signals of one line for a day](#playback) |
| `/api/itc/line` | [The station's line](#line-geometry) |
| `/api/itc/lines/learned` | [What the trains show about each line](#learned-lines) |
| `/api/itc/packets` | Stored ITC packets |
| `/api/itc/stats` | [Network stats](#itc-network-stats) |
| `/api/raw/{kind}` | [Message log](#message-log) |
| `/api/tracks` | Rail lines around the station (OpenStreetMap) and the nearest ones. With an ETag, as `/api/crossings` |
| `/api/crossings` | [Rail crossings](#rail-crossings) around the station and along its line |
| `/api/mileposts` | [Mileposts](#mileposts) around the station and along its line |
| `POST /api/place` | [Position of an address](#position-of-an-address) |
| `/api/live` | WebSocket with [live messages](#live-websocket) |
| `POST /api/ingest` | Take one ITC beacon: [messages.md](messages.md#itc-base-station-beacons). Needs the token |
| `/api/itc/waysides/export?line=`, `/api/itc/lines/export?line=` | [One line](../line-data.md#export-a-line) (`railroad:line`) as the import files (TSV); `notes=1` adds the `evidence` note. 404: nothing imported |
| `POST /api/itc/waysides/import`, `/api/itc/lines/import`, `/api/itc/locos/import` | [Imports](../line-data.md#import). Need the token |
| `/api/itc/packs` | [Installed data packs](#data-packs) |
| `POST /api/itc/packs/import`, `POST /api/itc/packs/remove?line=` | [Install and remove a data pack](#data-packs). Need the token |
| `/metrics` | [Prometheus metrics](metrics.md) |
| `/healthz` | `ok` |
| `/map` | Redirect to the Live page (old address) |

The token is `FREDHUB_INGEST_TOKEN`, sent as `Authorization: Bearer TOKEN`. Without a token in the settings, these paths answer 404;
with a wrong one, 401. `POST /api/ingest` answers 204 for a good message (also for a repeat, which is ignored), 400 for a bad one
and 503 when the queue of messages to store is full.

`limit` is at most 1000 (`/api/raw`: 500). Removed in 0.20.0, answer 410: `/api/frames`, `/api/bursts`, `/api/trains/{unit}/{start_ms}`.

## Live WebSocket

A web page can open this socket only when it comes from the hub itself: the name in the header `Origin` must be the name in `Host` or
`X-Forwarded-Host`, or be in [`FREDHUB_ALLOWED_HOSTS`](../configuration.md#network). Else the answer is 403. A program that sends no `Origin` can
always connect. The hub sends a WebSocket ping each 30 seconds and closes a socket that does not answer for 100 seconds.

The hub also sends `{"kind":"alive"}` at the start and each 10 seconds, because a browser does not show pings to its page. A client that gets
no message for 30 seconds can connect again, as the web pages do. Ignore this message, and each `kind` that you do not know, if you do not use it.

`/api/live` sends one JSON object for each event, with its `kind`: `frame` (EOT and HOT), `dpu`, `probe`, `itc` (a beacon),
`decoder` (a stats message), `train`, `wayside` and `loco` (a change), and `itc_packet` only on request, as in
[Message log](#message-log). `train` follows changes of `/api/trains/active`.

## Trains

`/api/trains` returns the records of the [train model](architecture.md#train-model).

- A record with an EOT part keeps the fields of the EOT presence at the top level: `unit_addr`, `kind`, `start_ms`, `end_ms`, `transmitters`,
  `speed`, ... Thus clients older than 0.11.0 work.
- The other fields are `id`, `span`, `anchor_ms`, `sources`, `parts`, `notes`, `eot`, `at_station`, `direction`, `waysides`, `legs`, `line`, `locos`,
  `speeds`, `length`, `dpu`.
- `locos` is in handover order. A visit without a handover is last.
- `kind` is `itc` or `dpu` for records without EOT.
- While the hub builds the model for the first time, `model_ready` is false. The list then has the EOT presences, as before the model.

### Time fields

| Field | Meaning |
|---|---|
| `span` (`start_ms`, `end_ms`) | The extent of the record over all its parts |
| `anchor_ms` | When the train was at the station: the head at the station, else the closest approach of the EOT, else the first evidence. Never the closest approach of an EOT that joined early |
| `eot.start_ms`, `eot.end_ms` | The EOT presence, also for an EOT that joined early (`eot.join` = `presence_overlap`) |
| `start_ms`, `end_ms` at the top level | **The EOT presence, legacy** (the span for records without EOT). The pair goes at 1.0. New clients read `span`, `anchor_ms` and `eot` |

### The list

With one or more of these parameters, the answer is one page of the list:

| Parameter | Meaning |
|---|---|
| `since`, `until` | In ms: records whose span overlaps [since, until]. Without them, `hours` applies |
| `sort` | `anchor` (the default), or `end`: the end of the span, the order before 0.15.0 |
| `class` | One or more classes, with commas between them |
| `q` | Search, case ignored: a road number such as `4417` or `XR 4417`, an EOT unit, or a locomotive radio ID. Three digits or more match part of a number |
| `dir` | The `direction.value` |
| `offset`, `limit` | The part of the list. `limit` is 100 by default, and at most 1000 |
| `format=csv` | Every record that passes the filters, as `text/csv`. The columns are in `train_list::CSV_HEADER`. Times are in ms, and the anchor also in UTC |

The page has these fields:

- `trains`: the rows
- `total`: the number of records that pass every filter
- `counts`: the number for each class, for the chips. It is after the search and the direction, but before the class filter
- `ambiguous`: the number of records whose `notes` list a part that fit more than one train
- `since_ms`, `until_ms`, `sort`, `offset`, `limit`

Each row also has its `class`:

| `class` | Meaning |
|---|---|
| `train` | A wayside track, or the EOT of a moving train |
| `locos_only` | Locomotive visits on no train |
| `polling` | HOT commands to an EOT that was not heard |
| `idle` | An EOT that never moved |
| `dpu_only` | A DPU train only |

The `none` of a row also has the reasons for other empty cells of the list (A5):

| Key in `none` | Reasons |
|---|---|
| `locos` | `no_handover_near_head`, `ambiguous` |
| `direction` | `not_measured` |
| `doppler` | From `speed.none`: `not_proven` while the method is under test, `no_direct_frames`, `too_few_bursts`, `no_clear_pass`, `line_not_known`, `no_track_distance`. Others: `eot_joined_early`, `not_moving`, `no_eot_frames` |
| `brake_pipe` | `no_eot_frames` |
| `hot` | `no_hot_command` |
| `dpu` | `no_dpu` |

The hub finds the class and the reasons when the list is read. Thus older records have them too.

**Without these parameters**, the answer has the form from before the list. `/api/trains` with `hours` alone, or without parameters, returns the
newest 1,000 records of the time. It has `total` (all records of the time), `limit` and `truncated` (`true`: older records are left out). The
default `limit` of 100 belongs to the list only. To get all records, use the list with `offset`, or `format=csv`.

### Rear device

`transmitters[]` has one entry for each sender. `main` marks the first.

- `via` is `direct` (the train), `repeater` or `unknown` (frames from fredd 0.26.0 or older).
- The other fields are `frames`, `bursts`, `offset_hz`, `rf_dbfs` and pressures.

Each of the `bursts` of one train has the same `via`, and `disturbed`. `disturbed` means that reflections disturbed all its frames, so `offset_hz` is
not reliable.

`doppler_trial` is a measured Doppler speed that is not shown yet (`speed_mph`, `closest_ms`, `rms_hz`, `ratio`). Compare it with `speeds.wayside`.

### One train

`/api/trains/{id}` is for the Train details page (code: `train_page::detail`). It returns the record as a row of the list (`class`, and the reasons of
the list). It adds the bursts, the HOT frames (`hot`), the visits of the locomotives (`visits`), and the fields below. The hub calculates them when
the record is read. Thus older records get them too, and the model version does not change.

**`none`** has a reason for every value that the page shows and the record does not have (A5; `train_page::SHOWN` lists them):

| Key in `none` | Reasons |
|---|---|
| `at_station`, `speed_wayside`, `length`, `waysides`, `legs` | `no_wayside_track`, `too_few_waysides`, and the reasons of the model |
| `eot` | `no_eot_presence_fits`, `ambiguous` |
| `rear` (the closest approach of the EOT) | `eot_joined_early`, `no_eot_frames`, `not_moving`, `no_closest_approach` |
| `length_eot` | `eot_joined_early`, `eot_closest_before_head`, or the reason of the head or the rear |
| `locos` | `not_heard`, and the reasons of the list |
| `transmitters`, `motion` | `no_eot_frames` |
| `doppler`, `brake_pipe`, `hot`, `dpu`, `direction` | The reasons of the list |

A record without an EOT gives the reason of the EOT for each EOT value.

**`waysides[]`** is in time order. Each has:

- `mp_cont`: the continuous milepost, through the equations of the line
- `from_aspect`, `to_aspect` and `aspect_status`: from the code table of the railroad. They are absent for a code without a name
- `leg`: the leg speed into this wayside, or `none.leg` (`first_wayside`, `no_milepost`, `not_measured`)
- `none.clear`: when the block clear was not heard. It is `not_yet` while the train is active, else `no_block_clear_heard`

`at_station.station_mp_cont` is the continuous milepost of the station. `line.rising` and `line.falling` are the names of the directions.

**`join_notes`** has the `notes` of the model as objects, each with its `kind`:

- `loco_ambiguous` (`radio_id`, `fits`)
- `eot_ambiguous` (`unit`, `fits`)
- `eot_also_fits` (`unit`)
- `eot_approach_ambiguous` (`unit`, `fits`)
- `direction_disagree`, `speed_disagree`
- `note` (`text`)
- `eot_possible` (`unit`, `start_ms`, `end_ms`, `confidence`): an EOT that joined while the train approached

**`active`** is there while the train is in the active set: `state`, `position`, `rear_position`, `eta_s`, `eta_error_s`, `eta_ms`, `distance_mi`,
`hidden`, `last_ms`, `nearby`, `parked`, `was_parked` (as in [`/api/trains/active`](#active-trains)).

`/api/trains/{unit}/{start_ms}` (an EOT presence) was removed in 0.20.0. It answers 410 and names the lookup below.

### Find a record

`/api/trains/lookup?part=&id=&t=` gives `{id, anchor_ms}` of one record. It uses the first of these that finds one:

1. The record that holds the part `part` (`eot:{unit}:{start_ms}`, `dpu:{id}`, `visit:{id}`, ...).
2. The record with the `id`, if it still exists.
3. For a record `id` that went away: the record that has its train now.
4. The record whose anchor is nearest to `t` (ms).

A record keeps its id while one of its parts stays. But the key of a wayside track is its first passage. The hub can later hear the track from an
earlier wayside, or build the model again. The new record can then have no part in common with the old one, and it gets a new id.

- `train_records_retired` keeps the ids that go away (id, parts, span). The hub deletes them together with old records.
- For such an id, the lookup finds a record that shares one of the old parts. If there is none, it finds a track on the same line in the same
  direction whose span overlaps the old one. Of these, it takes the one nearest to the old anchor.
- An `eot:` or `dpu:` part can start in the middle of a presence (0.30.0 and older made these). Then the lookup finds the record of that presence.
- A new id is never an id that was given before. (SQLite would give the id of a deleted last row again.)

### Cost and queue

`/api/stats` `train_model` shows the cost of the model:

- `full_runs`, `fast_runs`: the number of updates
- `full_ms`, `fast_ms`: the running totals since the start
- `full_avg_ms`, `fast_avg_ms`: the averages for each run
- `full_last_ms`, `fast_last_ms`: the last run
- `full_first_ms`: the first full update after a start. It is slower, because the page cache is cold
- `refreshes`

`/api/stats` `queue` shows the messages that wait to be stored: `messages` now, and `dropped` since the start (the queue was full).

### Active trains

`/api/trains/active` has the open records, each with its `state`: `approaching`, `passing`, `leaving` or `heard`.

**Last heard.** `last_ms` is the newest evidence of the train: a signal, a message of the rear device, a DPU message or a locomotive that changed to a
different base. The train leaves the list when `last_ms` is 10 minutes old. HOT commands to the rear device do not count, because they can go on when that
device is silent.

- `eot.first_ms` and `eot.heard_ms` are the first and the newest message of the rear device itself. `eot.motion` is the motion bit of the newest one.
- `eot.start_ms` and `eot.end_ms` also count the HOT commands. They tell how long the record is.
- Only this list has these three fields. They are not stored.
- If fredhub does not hear the rear device for 10 minutes and has no other evidence, the train leaves the list. It comes back with the next message.

**Position.** A wayside track has `position`: the head of the train. It starts at the last wayside that the head passed. The hub moves it on at the
speed of the last 3 waysides (`method` `extrapolated`). This is at most 3 mi, and never past the next wayside. `error_mi` is the milepost error plus the
error from the speed. The error from the speed is at least half the distance moved on. `rear_position` is there when the length is known.

**Street.** `near` is the street of the nearest [rail crossing](#rail-crossings): `street`, `city`, `crossing` (its number) and `ms`.

- `ms` is null while `error_mi` of the position is at most 0.3 mi: the head is there now.
- Else `ms` is the time of the last wayside that the head passed, and the street is the one there.
- The crossing is at most 0.3 mi from that place. It can be on another track. A crossing for people on foot gives no name, and a row of the inventory
  with a note in place of a street gives none.
- Without a wayside track, without a position of that wayside, or without a crossing in reach, there is no `near`.

**Passing.** A train is `passing` when that head reaches the station, or when the head time interpolated between two waysides has passed.
`head_method` `extrapolated` says that the head time came from the moved head.

**Arrival.** An approaching train has `distance_mi`, `eta_s` and `eta_error_s` (at least half the time left plus 30 s).

**Hidden.** `hidden` and `none.position` have the reason why Live leaves an approaching train off the map, the line diagram and "Passing now". The
page says why.

| Reason | The train is |
|---|---|
| `too_far` | farther out than `FREDHUB_LIVE_DISTANCE_MI` (15 mi) |
| `not_closing` | more than 3 mi out, and less than 1 mi closer than 20 min ago |

A train leaves the list 5 minutes after `clear_ms`, unless it stopped near the station after it passed. Then it
stays with `state` `heard` and `nearby` (`stopped_ms`: the first burst without motion, `last_ms`: the newest strong burst) until
`last_ms` is 10 minutes old. Strong is at most 20 dB under its strongest burst. Repeater copies and HOT commands do not count.

- If the train has a wayside track, `position` stays where the front was when the rear stopped.
- When such a train moves again, it has no `position`, and `none.position` is `moved_after_stop`. When its front then passes a signal, the train leaves the list.
- After 30 minutes without motion, the train is parked.

**Parked.** `parked` is there when the rear device reported no motion for 30 minutes or more: `since_ms` is its first message without motion,
`last_ms` its newest message. The train stays with `state` `heard` until `last_ms` is 10 minutes old, also when the device never moved
(`eot.kind` `idle`). One message with motion ends `parked`. Repeater copies count, because they have the same data. HOT commands do not count.

- A silence of more than 10 minutes starts the 30 minutes again, because the train can move in that time.
- `position` is where the front was when the rear stopped. There is no `eta_s`, `leave_ms` or `hidden`.
- A train without a rear device is never parked. Also, a train is not parked if its front passed a signal more than 5 minutes after `since_ms`.

**Moves again.** After such a stop the train has `was_parked`: `since_ms` and `last_ms` of the stop, and `heard_ms`, the newest message of the rear
device. The train stays until `heard_ms` is 10 minutes old, also if its front passed the station before the stop. It has no `leave_ms` and no `hidden`.

- A train that had passed goes to `state` `heard` 5 minutes after `clear_ms`. A train that had not passed can be `approaching` again.
- The time of the stop does not move `position` on. If the train does not pass the next signal site in the time that it needs plus 10 minutes, there
  is no `position`, and `none.position` is `moved_after_stop`.
- `none.position` is `front_without_rear` when the last signal of the train changed while its rear stood still, more than 5 minutes after the rear
  stopped. That signal can be from a different train. The next signal after the stop gives a `position` again.
- `heard_ms` does not mean that the train is near. A repeater can send the messages of a rear device on from many miles away.
- A stop of less than 30 minutes does not change when a train leaves the list.

`eot.kind` is `idle` if less than 10% of the messages have motion. But if two messages 30 seconds or more apart have motion, with no message
without motion between them, it is `train`. So a long stop does not take away the place and the direction of a train.

### Fields and the receiver each needs

The table shows which decoder each field needs. The UI hides a field whose decoders are not live, as in `sources` of `/api/config`.

| Field | Decoder |
|---|---|
| `unit_addr`, `kind`, `eot_frames`, `moving_frames`, pressures, `transmitters`, `eot.closest`, Doppler `speed` / `speeds.doppler` | EOT |
| `hot_frames`, polling records | HOT |
| `waysides`, `legs`, `line`, `direction`, `at_station`, `speeds.wayside`, `length.block`, `locos` (road number, handover) | ITC |
| `length.eot`, `speeds.compare` | ITC + EOT |
| `dpu` | DPU (EOT or HOT receiver) |
| joined record (`parts`, `sources`, `notes`) | whichever decoders it names |

## Line and signals

### Line geometry

`/api/itc/line` is the line that the station projects onto, from the imported line data only. It has:

- `line`: `railroad`, `line`, `rising`, `falling`, `first_signal`, `equations` as `{back, ahead}`, `status`. `line.name` is the most common subdivision
  of its waysides, or null
- `station`: `milepost`, `mp_cont` (continuous), `off_m`
- `station_label`, `approach_max_mi` (the value of `FREDHUB_LIVE_DISTANCE_MI`, also in `/api/config`)
- `waysides`: those with a milepost, in continuous milepost order
- `more`: the same objects (`line`, `station`, `approach_max_mi`, `waysides`) for each other line that the station is on, the nearest first
  ([which ones](architecture.md#train-model))

Without a line, `line` is null and `reason` is `no_line_data`, `no_station` or `no_wayside_positions`.

Each wayside has `wiu`, `name`, `group`, `milepost`, `mp_cont`, `lat`, `lon`, `position_error_m`, `switches`, `status`, `since_ms`, `last_ms`, and:

- `signal_directions`: the exceptions from the import or a data pack (`n`, `facing`). It is null without them
- `signals`: `n`, `facing`, `code`, `aspect`, `c`. `facing` is `rising` or `falling`, by the `first_signal` rule of the line and the exceptions. While the
  wayside is not heard, the signals come from the imported layout, without codes

### Rail crossings

`/api/crossings` has `fetched_ms`, `radius_m` and `crossings`: the open, public crossings at grade of the FRA inventory that have a position. It is 404
until the hub has the list, without a position, and with `FREDHUB_MAP=off`. Each crossing has:

- `id`: the DOT crossing number
- `lat`, `lon`, `estimated` (the inventory says that the position is an estimate, or does not say that it is measured)
- `street`, `highway`, `city`, `railroad`: as in the inventory, with usual capital letters. Each can be null. `highway` can be a code or a
  placeholder of the inventory (`LS`, `NA`, `TBD`)
- `road`: false for a path or a station crossing for people on foot

### Mileposts

`/api/mileposts` has `fetched_ms`, `radius_m` and `mileposts`: the mileposts of the FRA file. It is 404 in the same cases as `/api/crossings`. Each
milepost has `mp` (whole miles), `lat` and `lon`. The positions are approximate. The file does not give the railroad.

### Learned lines

A train on a line without line data ([how](itc-railroads.md#trains-on-a-learned-line)) has these values:

| Field | Value |
|---|---|
| `line.learned` | true |
| `direction.value` | null |
| `direction.towards` | `wiu`, `name`: the last signal site of the learned part in the direction of the train |
| `line.minutes_left` | The usual minutes of travel from the last site that it passed to the receiver. Negative after the receiver, null while the place of the receiver is not known |
| `line.minutes_to_next` | The usual minutes from the last site to the next one with a signal for this direction |
| `line.pace` | The time that the train took between its last sites, as a multiple of the usual time (0.67 to 2) |
| `eta_s`, `eta_error_s`, `eta_ms` | An estimate from the usual minutes and the pace. Null when the train is late at the next site |
| `at_station.method` | `learned_place` |
| `none` | `no_mileposts` (speed, length, legs), `no_compass` (direction), `place_not_known` (`at_station`) |
| `hidden` | `too_far_time` |

`/api/itc/lines/learned` is what the trains show about each line heard, without line data ([how](itc-railroads.md#learned-from-the-trains)). All of
it is inferred. The hub calculates it on request from the changes of the last `days`, at most every 10 minutes (`now_ms`: when). It stores
nothing. `lines[]` has the line with the most waysides first: `railroad`, `line`, `heard`, `line_data` (an import exists: the hub uses it, not
this), `state` (`learned`, `too_few_trains`, `no_codes`: the railroad has no code table), and:

- `parts[]`: pieces of the line in order.
  - `waysides[]`: `wiu`, `name`, `group`, `minutes` (travel time from the first), `signals[]` (`n`, `facing`, `trains` = the trains of its best link).
  - `rising` means towards the last wayside of the part, `falling` towards the first. `facing` null = not known.
  - `group_order`: the group numbers rise along the part, so `rising` is the same as in line data. Then `first_signal` is the value for the import. It is
    null when more than 10% of the signals do not fit it. `first_signal_exceptions` is the number that do not fit.
- `trains_rising`, `trains_falling`, and `trains[]`, the newest 20: `direction`, `start_ms`, `end_ms`, `from_wiu`, `to_wiu`, `waysides`.
- `differs[]`: signals whose learned facing is not the imported one: `wiu`, `name`, `n`, `learned`, `imported`, `trains`.
- `unplaced[]` (of the line): `wiu`, `name`, `group`, `reason` (`few_trains`, `not_linked`, `other_track`).

### Data packs

Code: `pack.rs`. User guide: [line-data.md](../line-data.md#data-packs). Format: [data-packs.md](data-packs.md#the-pack).

- `GET /api/itc/packs`: `import` (the hub has a token, so it takes packs over HTTP) and `packs[]`: `railroad`, `line`, `name`, `revision`,
  `sites` (their number), `directions` (`confirmed`, `inferred`, or null: none that can be used), `imported_ms`, `license`, `attribution`,
  `sources`, and `differences[]`, the local values that are not the same: `wiu` and `name` (null: a value of the line), `value`, `local`, `pack`.
- `POST /api/itc/packs/import`: the file is the body, at most 2 MB. Answer: `railroad`, `line`, `name`, `revision`, `replaces` (the revision that was
  installed, or null), `license`, `sites`, `values`, `not_used` (values marked `unknown`), `changes` (`new`, `changed`, `removed`: values that
  the hub uses), `differences`, `installed`. With `check=1` the hub changes nothing. 400 with a text: the file is refused as a whole.
- `POST /api/itc/packs/remove?line=railroad:line`: `changes`, as above. 404: no such pack.

`/api/itc/waysides` has the values that the hub uses, from the import or from a pack. `from_pack` names those of a pack with their confidence: `name`,
`subdivision`, `milepost`, `position` (with its source and error), `layout`, `signal_directions` (null: none). `milepost_c` is `inferred` for an approximate milepost.
In the `lines` of the wayside history, `line_pack` is true when the directions are from a pack.

### Wayside history

`/api/itc/waysides/history` gives the Signals page in one call (code: `waysides_page.rs`).

| Parameter | Meaning |
|---|---|
| `line` | `railroad:line` or `line`. Default: the station's line, else the line with the most waysides |
| `since`, `until` | In ms. Default: the 2 h before now. At most 8 days |
| `wiu` | That wayside alone |
| `changes=0` | Leave out the change lists |

No such line or wayside: 404. `since` after `until`: 400.

The answer has:

- `line`: `key`, `label` (the most common subdivision of the waysides), `line_data`, `station`, `rising`, `falling`, `first_signal`, `station_mp_cont`
- `lines`: every line with waysides, the station's line first
- `since_ms`, `until_ms`
- `late_clear`: `factor` and `min_s` of the rule for late clears, below
- `waysides`, `passages` and `trains`

**`waysides`** is in continuous milepost order. Those without a milepost are last. Each has `wiu`, `name`, `milepost`, `mp_cont`, `group`, `last_ms`,
`since_ms`, and:

- `changes`: the number in the range. `changes_24h`: the number in the 24 h before `until`
- `signals`: `n`, `facing` (by the `first_signal` rule of the line and the exceptions; null without line data)
- `segments`: the lane, as stretches with the same signal codes. A change of switches only does not start a new one. Each has:
  - `start_ms`, `end_ms`, `heard`, `all`, `codes`
  - `rising`, `falling`: the most restrictive aspect class of the signals that face that way
- `before` and `history`, unless `changes=0`. `before` is the last change before the range. `history` has the changes in the range, newest first: the same
  objects in the same order as `/api/itc/waysides/{wiu}`

**`passages`** is in head order. It has the wayside track passages of the stored records at these waysides, with the head or the block clear in the
range: `record_id`, `wiu`, `signal`, `head_ms`, `clear_ms`, `clear_after_s`, `late`, `clear_rear`, `from`, `to`, `from_aspect`, `to_aspect`.

A block clear before the head is always `late`. A block clear after the head is `late` when its delay is long. The delay must be more than 3 times
the median delay of the block clears of the train, and at least 10 min. The signal behind stayed at stop for something else.
This does not change the records and the join rules.

`clear_rear` tells if the block clear is the rear of the train. It is the value of the train model, the same as `waysides[].clear_rear` of the
record. The model has more rules than `late` ([architecture](architecture.md), "Rear clears"). Thus a clear can be not `late` and also not the rear.
`clear_rear` is null when there is no clear, and in an old record without the value. The web pages use `clear_rear`. If it is null, they use `late`.

**`trains`** has one entry for each record in `passages`: `id`, `anchor_ms`, `direction`, `lead` (`radio_id`, `number`, `railroad`), `locos`, `unit_addr`,
`sources`, `late_after_s`.

Cost on a copy of live wayside data (in memory):

| Range | With the change lists | Without |
|---|---|---|
| A day (51 waysides, 2,153 changes, 550 passages) | 17 ms | 13 ms |
| 7 days (15,071 changes, the day repeated) | 94 ms | 82 ms |

The 51 calls for each WIU of that day take 22 ms.

### Playback

`/api/playback` has what the page Playback shows: the stored trains and signal changes of one line. It has only times that fredhub stored, and no
calculated positions between them.

| Parameter | Value |
|---|---|
| `line` | `railroad:line` as in `lines[].key`. Default: the line of the station, or else the line with the most signal sites. Unknown line: 404 |
| `until` | End, Unix time in ms. Default: now |
| `since` | Start. Default and minimum: 24 hours before `until`. After `until`: 400 |

| Field | Content |
|---|---|
| `since_ms`, `until_ms`, `data_from_ms` | The range, and the time of the first data of the hub (null: no data) |
| `line` | The line of this answer, with its directions and mile equations. Null: the hub heard no signal site |
| `lines` | All lines that you can request |
| `waysides` | Signal sites: name, milepost, position, `last_ms`, and `states`: a list of `[ms, rising, falling, all]`. The first state is the one at the start |
| `trains` | `id`, `class` (`train` or `dpu_only`), `direction`, `lead`, `locos`, `unit_addr` |
| `trains[].heard` | The times when a receiver heard the train: `source`, `start_ms`, `end_ms` |
| `trains[].points` | The front passed the site `wiu` at `ms`. `sure`: the hub knows this time within 8 s and did not correct it |
| `trains[].rear` | The rear was at the site `wiu` at `ms` |
| `other_lines`, `others` | Counts of the trains on other lines, and of the records that are not in `trains`, by class |
| `itc_gaps` | Times without ITC reception, as `[from, to]` |
| `truncated` | `trains`: more than 500 trains, the oldest are not there. `signals`: a site had more than 2,000 changes, the oldest are not there |

The meanings of the signal states are inferred, as on the other pages. A code without a known meaning is `unknown`.

Cost on a copy of a real database (506 MB, 59 signal sites, 40 trains, 1,665 states in 24 hours): 13 to 89 ms, 131 kB, or 27 kB with gzip. The request uses a
read-only connection, so it does not stop the storage of new messages.

## Train-control radio (ITC)

| Path | Content |
|---|---|
| `/api/itc/locos`, `/api/itc/locos/{radio}` | [Locomotives](#locomotives-and-their-trains) |
| `/api/itc/visits?since=&until=&radio=&min_sightings=` | Locomotive visits |
| `/api/itc/waysides`, `/api/itc/waysides/{wiu}?since=` | Waysides now; one with its changes |
| `/api/itc/waysides/history?line=&since=&until=&wiu=&changes=` | Every wayside of a line with its changes, aspect lanes and the trains that passed: [above](#wayside-history) |
| `/api/itc/line` | The station's line: waysides in milepost order, with the facing of each signal: [above](#line-geometry) |
| `/api/itc/stats?hours=` | Packets for each link type per 10 min, for each channel and each base. The channel counters of fredd-itc. The newest beacon and base timing of each base: [below](#itc-network-stats) |
| `/api/itc/packets?type=&since=&id=&before=&limit=` | Stored packets, newest first |

For `/api/itc/packets`, `type` is a number or a name such as `cntl`. `wayside` = 0x33 and 0x34. For the next page, set `before` to `next_before`. A search
by `id` without `since` looks at one day for each page: see [Message log](#message-log).

### Locomotives and their trains

**`inferred`.** A locomotive without a decoded number can have `inferred: {railroad, number}`. The hub calculates it from the radio ID on each
read and does not store it. `number` and `railroad` stay `null`. When a message gives the number, `inferred` is gone. It is in the locomotives of
`/api/trains`, `/api/trains/active` and `/api/trains/{id}`, in `without_number`, and in `/api/itc/locos/{radio}`. The rules are in
[itc.md](itc.md). A locomotive on no train that has only an inferred number has no `visit_id` and no `record_id`.

`/api/itc/locos` gives one row for each binding (radio -> road number). A radio that gives two numbers at the same time has two rows, and their times
overlap. Radios heard with no number are in `without_number`. A row has:

- `now`: the open visit (heard within the visit gap), with its base and the train that it is on
- `serving_base`: the last base of the latest visit
- `trains`: the train records that the radio is joined to
- `fits_notes`: the records that note that the radio "fits N trains: not joined"

`/api/itc/locos/{radio}` adds:

- `trains`: each record with `id`, `anchor_ms`, `direction`, `visits_joined`, `fragments`
- `number_history`: the same road number on other radios
- `fits`, `now`, `serving_base`, `first_ms`, `packets`
- for each visit, `record_id` (its own `locos_only` record) and `link`, its link to a train:

| `link` | Meaning |
|---|---|
| `joined` | The model joined this visit |
| `fragment` | The radio is joined to a train whose span is no more than 60 min from this visit. One presence was split into several visits, and only the visit with the base handover joins |
| `fits` | With `n` and the noted records: a unit that is near all day |
| `null` | On no train |

The hub reads these from the stored records. They do not change the join rules or the records.

`/api/units` adds for each EOT unit: `trains` (records of class `train`), `records`, `last_train`, `hot_frames`, `last_polling_ms`, `min_pressure` and
`max_pressure`. `/api/units/{addr}` adds `trains` (its records), `last_polling_ms` and `hot_frames`.

There is no list of DPU units. A DPU address is a radio address, not a road number, and few repeat.

### ITC network stats

`/api/itc/stats?hours=` gives the Train-control radio page in one call (code: `itc_stats.rs`). `hours` is 1 to 192 (default 24). The range starts at the
10-minute bucket that holds `now - hours`.

The numbers come from stored tables, so they stay when the hub restarts:

- `itc_stat_buckets`: packets per 10 min by channel, link type and the base that the packet names. That base is:
  - for a beacon or a base timing, its base
  - for QSTAT, ACK, ACQ and CNTL, the first base among the radio IDs
  - for a unicast, the base end
  - for a TIME packet, its radio when that is a base
  - for wayside packets, none
- `itc_rx_buckets`: the `itc_channels` counters of fredd-itc per 10 min. The value is the increase since its previous stats message. A counter that went
  down counts as a restart. The floor and the gate duty are sums over the reports.
- `itc_rx_last`: the last ITC stats of each fredd-itc.

The hub counts a packet when it stores it. For a database from an older release, it counts the stored packets of the last 8 days at start-up (cursor
`stats_cursor` in `itc_model`). It does this in batches of 5,000, so it stores new messages in between. It keeps the buckets for 8 days, and
deletes them together with the ITC packets.

The answer has:

- `now_ms`, `hours`, `since_ms`, `bucket_ms`, `packets`
- `per_min` (over the range), `recent_per_min` (the current and the previous bucket)
- `last_ms` (the newest packet)
- `locos_now` (radios with a visit within the visit gap)
- `series`: one row for each bucket of the range, also the empty ones: `ms`, `packets`, `by_type` (`"0x05": n`, ...)
- `link_types`: `type`, `hex`, `name`, `packets`, `share`, `last_ms`
- `channels`: every channel with stored packets or receiver counters
  - `freq_hz`, `packets`, `per_min`, `last_ms`
  - `bases`: the base IDs heard there
  - `series`: packets for each bucket
  - `rx`: fredd-itc over the range: `packets`, `crc_fail`, `crc_fail_share`, `gate_opens`, `floor_dbfs` and `duty`. The last two are averages over the
    `reports`. `rx` is null without reports
- `bases`: every base in the buckets or the beacon table
  - `base_id`, `packets`, `last_ms`
  - `types` and `channels`: packets for each
  - `beacons`: the number in the range
  - `distance_mi`: from the station, by the beacon position
  - `beacon`: `lat`, `lon`, `local_channel`, `util_raw`, `channel`, `first_ms`, `last_ms`, `beacons` from the beacon table. `last` is the newest beacon
    packet: `ms`, `channel_hz` and the parsed `fields` with their confidence. `beacon` is null when the base sent no beacon
  - `base_timing`: the newest 0x07 packet of the base, in the same form ([itc.md](itc.md#link-types)). It is null without one
- `receiver`: the last stats of each fredd-itc: `station`, `ms`, `packets`, `crc_fail`, `offset_hz`, `offset_beacons`, `gate_duty`, `channels`

Cost on a copy of live stored packets (805,992 packets, 23 h, 13 base IDs, 9 channels; a development machine): 1.6 ms for 1 h, 8.9 ms for 24 h (38 kB),
9.5 ms for 7 days (94 kB). The count of the packets of the copy at start-up took 3.9 s.

## Config for the browser

`/api/config` has the hub settings, and:

| Field | Content |
|---|---|
| `sources` | `eot`, `hot`, `itc`, `dpu`, each with `live`, `last_ms`, `since_ms` (when it last became live or not live) and `seen`. A source is live while its stats are younger than `source_live_ms`, 5 min. `seen` is false when it sent no stats since the start of the hub and no message of it is stored: nobody set it up yet |
| `mode` | `full` while ITC, EOT and HOT are all live, else `table` |
| `dpu_bands` | `457`, `452`: the DPU receivers, each with `live`, `last_ms`, `since_ms` |
| `line` | The line that the station projects onto: `railroad`, `line`, `rising` and `falling` (direction names), `station_milepost`, `station_off_m`, `status`. Null without line data |
| `lines` | Every imported line. Those that the station is on also have `station_milepost` and `station_off_m` |
| `station_label` | `FREDHUB_STATION_LABEL` |
| `timezone` | `FREDHUB_TIMEZONE`, empty = the zone of the browser |
| `map` | The map is on, and a position is set |
| `map_off` | `FREDHUB_MAP=off` |
| `version` | |
| `files` | The hash of the files of the web pages. It changes when an update changes one of them |
| `now_ms` | The clock of the hub |

## Saved settings

`GET /api/setup`: `started_ms` (start of the hub) and `settings`, with `position` (`lat`, `lon`, or null), `station_label`, `timezone`,
`map` (`on`, `off`) and `speed_units` (a list). Each has `value`, `source` (`env`: environment or command line, `saved`, `default`) and
`fixed` (true for `env`: it cannot be saved).

`POST /api/setup` takes a JSON object (4 KiB or less) with the settings to change, in the form of `value`. `null` gives the default again.
It needs the [setup code](../configuration.md#the-page-setup) in the header `X-Fredhub-Setup-Code`. A code works until one save changes a value. All changes are saved, or none.

```json
{"position": {"lat": 40.0, "lon": -100.0}, "map": "off"}
```

| Answer | Meaning |
|---|---|
| 200 | `restart`: true when a value changed. The hub then restarts: `started_ms` of `GET /api/setup` changes when it is ready |
| 400 | A value is not valid, or a position without a choice for `map` |
| 401 | No setup code, or a wrong one (after one second) |
| 429 | More than 10 requests with a code at the same time |
| 409 | The environment or the command line sets one of the settings |

There are no CORS headers, so a page of a different site cannot use this path.

## Position of an address

`POST /api/place` takes `{"address": "1 Main St, Example City, IL"}` (1 to 200 characters). The hub asks the address service of the U.S. Census Bureau,
which has addresses in the United States only. The hub does not store the address or write it to the log.

| Answer | Meaning |
|---|---|
| 200 | `lat`, `lon`, and `matched`: the address as the service knows it |
| 400 | The address is empty or too long |
| 403 | The request comes from a page of a different site |
| 404 | The service does not know the address, or `FREDHUB_MAP=off` |
| 429 | The hub asks for another address, or did so in the last second |
| 502 | The service did not answer |

## Message log

`GET /api/raw/{eot,hot,dpu,itc,probe}` gives the stored frames, messages and packets, newest first.

| Parameter | For | Meaning |
|---|---|---|
| `limit` | all | 100 by default, at most 500 |
| `before` | all | The `next_before` of the previous page |
| `since`, `until` | all | In ms |
| `unit` | EOT, HOT, test channels (`probe`) | The EOT unit address. For `probe`: the address as decoded |
| `pass` | EOT, HOT | The ID of a pass: the frames of one unit |
| `train` | DPU | The id of the first message of a DPU train |
| `addr` | DPU | |
| `type` | ITC | Link types, as numbers or names such as `cntl`, `wayside` |
| `channel` | ITC, DPU, probe | MHz such as `220.1375`, Hz, or an ITC channel number |
| `id` | ITC | A radio ID, WIU or address in a packet |

A search of ITC packets by `id` or `channel` without `since` looks at one day for each page. Thus a page can have few or no items and still have a
`next_before`: go on until it is `null`. For a type with few stored packets, one page looks at all of them.

A HOT message has `probable_repeat_of` when it is probably a second copy from a repeater. The value is the `id` of the message before it. This is
inferred, and the field is absent for all other messages ([rule](protocols.md#hot-frame)). `/api/live` and `/api/passes/{id}` send the same field.

The live socket sends stored ITC packets only when a client asks: `/api/live?topics=itc_packet`, optionally with `type=` and `channel=` (as above). Thus a
client gets only the packets that it shows.
