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
| `/api/itc/line` | [The station's line](#line-geometry) |
| `/api/itc/lines/learned` | [What the trains show about each line](#learned-lines) |
| `/api/itc/packets` | Stored ITC packets |
| `/api/itc/stats` | [Network stats](#itc-network-stats) |
| `/api/raw/{kind}` | [Message log](#message-log) |
| `/api/tracks` | Rail lines around the station (OpenStreetMap) and the nearest ones |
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

`/api/live` sends one JSON object for each event, with its `kind`: `frame` (EOT and HOT), `dpu`, `probe`, `itc` (a beacon),
`decoder` (a stats message), `train`, `wayside` and `loco` (a change), and `itc_packet` only on request, as in
[Message log](#message-log). `train` follows changes of `/api/trains/active`.

## Trains

`/api/trains` returns the records; a record with an EOT part keeps the EOT presence's fields at the top level
(`unit_addr`, `kind`, `start_ms`, `end_ms`, `transmitters`, `speed`, ...), so clients older than 0.11.0 work. The other fields:
`id`, `span`, `anchor_ms`, `sources`, `parts`, `notes`, `eot`, `at_station`, `direction`, `waysides`, `legs`,
`line`, `locos` (in handover order; a visit without a handover last), `speeds`, `length`, `dpu`;
`kind` is `itc` or `dpu` for records without EOT. While the model is first built, `model_ready` is false and the
list is the EOT presences as before.

*Time fields*: `span` (`start_ms`, `end_ms`) is the record's extent over all its parts, `anchor_ms`
when the train was at the station (head at the station, else the EOT's closest approach, else the first evidence;
never the closest approach of an EOT joined early), and `eot.start_ms` / `eot.end_ms` the EOT presence (also for an
EOT joined early: `eot.join` = `presence_overlap`). The top-level `start_ms` / `end_ms` are the **EOT presence,
legacy** (the span for records without EOT): new clients read `span`, `anchor_ms` and `eot`; the pair goes at 1.0.

*The list*: with any of `since`, `until` (ms: records whose span overlaps [since, until]; `hours`
otherwise), `sort` (`anchor`, the default, or `end`: the span's end, the order before 0.15.0), `class`
(comma-separated), `q` (road number such as `4417` or `XR 4417`, three digits or more match part of a number;
EOT unit; locomotive radio ID; case ignored), `dir` (`direction.value`), `offset`, `limit` (default 100, at most
1000) or `format=csv`, the reply is one page: `trains`, `total` (records that pass every filter), `counts` (per
class, after the search and the direction but before the class filter: the chips), `ambiguous` (records whose
`notes` list a part that fit more than one train), `since_ms`, `until_ms`, `sort`, `offset`, `limit`. Each row
adds `class`: `train` (a wayside track, or a moving train's EOT), `locos_only` (locomotive visits on no train),
`polling` (HOT commands to an EOT not heard), `idle` (an EOT that never moved), `dpu_only`. Its `none` adds
reasons for the list's other empty cells (A5): `locos` (`no_handover_near_head`, `ambiguous`), `direction`,
`doppler` (`speed.none`: `not_proven` while the method is under test, `no_direct_frames`, `too_few_bursts`, `no_clear_pass`,
`line_not_known`, `no_track_distance`; `eot_joined_early`, `not_moving`, `no_eot_frames`), `brake_pipe`, `hot`
(`no_hot_command`), `dpu` (`no_dpu`). Class and reasons are worked out when the list is read, so older records
have them too. `format=csv` returns every record that passes the filters as `text/csv` (columns in
`train_list::CSV_HEADER`; times as ms and the anchor in UTC). Without these parameters the reply is as before.
The default `limit` of 100 belongs to the list only. `/api/trains` with `hours` alone, or without parameters, returns the newest 1,000 records
of the time, with `total` (all records of the time), `limit` and `truncated` (`true`: older records are left out). For all of them, use the
list with `offset`, or `format=csv`.

*Rear device*: `transmitters[]` has one entry for each sender, `via` = `direct` (the train), `repeater` or `unknown` (frames from
fredd 0.26.0 or older), with `frames`, `bursts`, `offset_hz`, `rf_dbfs` and pressures; `main` marks the first. Each of the
`bursts` of one train has the same `via`, and `disturbed`: reflections disturbed all its frames, so `offset_hz` is not reliable. `doppler_trial` is a measured Doppler speed that is not shown yet (`speed_mph`,
`closest_ms`, `rms_hz`, `ratio`): compare it with `speeds.wayside`.

### One train

`/api/trains/{id}` (the Train details page; code: `train_page::detail`) returns the record as a list row
(`class`, the list's reasons) with the bursts, HOT frames (`hot`) and the locomotives' visits (`visits`), and:
- `none`, a reason for every value the page shows that the record has not (A5; `train_page::SHOWN` lists them):
  `at_station`, `speed_wayside`, `length`, `waysides`, `legs` (`no_wayside_track`, `too_few_waysides`, the
  model's own), `eot` (`no_eot_presence_fits`, `ambiguous`), `rear` (the EOT's closest approach:
  `eot_joined_early`, `no_eot_frames`, `not_moving`, `no_closest_approach`), `length_eot` (`eot_joined_early`,
  `eot_closest_before_head`, or the head's or the rear's reason), `doppler`, `brake_pipe`, `transmitters`,
  `motion`, `hot`, `dpu`, `locos` (`not_heard` and the list's), `direction`. A record without an EOT gives the
  EOT's reason for each EOT value.
- `waysides[]` in time order, each with `mp_cont` (continuous milepost, through the line's equations),
  `from_aspect` / `to_aspect` and `aspect_status` (the railroad's code table; absent for a code without a name),
  `leg` (the leg speed into this wayside) or `none.leg` (`first_wayside`, `no_milepost`, `not_measured`), and
  `none.clear` when the block clear was not heard (`not_yet` while the train is active, else
  `no_block_clear_heard`). `at_station.station_mp_cont`; `line.rising` / `line.falling` (direction names).
- `join_notes`: the model's `notes` as objects: `loco_ambiguous` (`radio_id`, `fits`), `eot_ambiguous` (`unit`,
  `fits`), `eot_also_fits`, `eot_approach_ambiguous`, `direction_disagree`, `speed_disagree`, `note` (`text`), and
  `eot_possible` (`unit`, `start_ms`, `end_ms`) for an EOT joined while the train approached.
- `active` while the train is in the active set: `state`, `position`, `rear_position`, `eta_s`, `eta_error_s`,
  `eta_ms`, `distance_mi`, `hidden`, `last_ms` (as in `/api/trains/active`).

Computed when the record is read: older records get it too and the model version does not change.
`/api/trains/{unit}/{start_ms}` (an EOT presence) was removed in 0.20.0: it answers 410 and names the lookup below.

`/api/trains/lookup?part=&id=&t=` gives `{id, anchor_ms}` of the record holding a part (`eot:{unit}:{start_ms}`,
`dpu:{id}`, `visit:{id}`, ...); else, for a record `id` that went away, the record holding its train now; else
the record whose anchor is nearest `t` (ms). A record keeps its id while one of its parts stays, but a wayside
track's key is its first passage, so a track heard from an earlier wayside later (or a model rebuild) gives a
record with no part in common and a new id. The ids that go away are kept in `train_records_retired` (id, parts,
span; pruned with the records): the lookup finds a record that shares one of the old parts, else a track on the
same line in the same direction whose span overlaps the old one, nearest the old anchor. An `eot:` or `dpu:` part that starts
in the middle of a presence (0.30.0 and older made these) finds the record of that presence. New ids are never ids
handed out before (SQLite would give the id of a deleted last row again).

`/api/stats` `train_model` shows the cost: `full_runs`, `fast_runs`, the running totals `full_ms`, `fast_ms`
since the start, per-run averages `full_avg_ms`, `fast_avg_ms`, the last run's `full_last_ms`, `fast_last_ms`, and
`full_first_ms` (the first full update after a start, slower: the page cache is cold), and `refreshes`.

`/api/stats` `queue` shows the messages that wait to be stored: `messages` now, and `dropped` since the start (the queue was full).

### Active trains

`/api/trains/active`: the open records with `state` (`approaching`,
`passing`, `leaving`, `heard`), and for a wayside track `position`: the head at the last wayside it passed, moved
on at the speed of its last 3 waysides (`method` `extrapolated`) for at most 3 mi and never past the next wayside,
with `error_mi` (milepost error plus the speed's error, at least half the distance moved on); `rear_position`
when the length is known. A train is `passing` when that head reaches the station (or the head time interpolated
between two waysides has passed); `head_method` `extrapolated` says the head time came from it. `distance_mi`,
`eta_s` and `eta_error_s` (at least half the time left plus 30 s) while approaching. An approaching train more
than 15 mi out (`too_far`), or more than 3 mi out and less than 1 mi closer than 20 min ago (`not_closing`), has
`hidden` and `none.position` set to the reason: the Live page leaves it off the map, the line diagram and
"Passing now", and says why.

A train without a wayside track leaves the list 5 minutes after its closest approach, unless it stopped near the station. Then it
stays with `state` `heard` and `nearby` (`stopped_ms`: the first burst without motion, `last_ms`: the newest strong burst) until
`last_ms` is 10 minutes old. Strong is at most 20 dB under its strongest burst. Repeater copies and HOT commands do not count.

### Fields and the receiver each needs

Fields and the decoder each needs (the UI hides a field whose decoders are not live, per `/api/config`
`sources`):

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

`/api/itc/line`: the line the station projects onto, from the imported line data
only. `line` (`railroad`, `line`, `rising`, `falling`, `first_signal`, `equations` as `{back, ahead}`, `status`),
`station` (`milepost`, `mp_cont` continuous, `off_m`), `station_label`, `approach_max_mi`, and `waysides` with a
milepost in continuous milepost order: `wiu`, `name`, `group`, `milepost`, `mp_cont`, `lat`, `lon`,
`position_error_m`, `signal_directions` (the exceptions from the import or a data pack: `n`, `facing`; null without them), `signals` (`n`, `facing` `rising` /
`falling` by the line's `first_signal` rule and the exceptions, `code`,
`aspect`, `c`; from the imported layout without codes while not heard), `switches`, `status`, `since_ms`,
`last_ms`. `line.name` is the most common subdivision of its waysides, or null. `more`: the same objects (`line`, `station`,
`approach_max_mi`, `waysides`) for each other line that the station is on, the nearest first
([which ones](architecture.md#train-model)). Without a line: `line` null and `reason` (`no_line_data`, `no_station`, `no_wayside_positions`).

### Learned lines

A train on a line without line data ([how](itc-railroads.md#trains-on-a-learned-line)) has `line.learned` true, `direction.value` null and
`direction.towards` (`wiu`, `name`: the last signal site of the learned part in the direction of the train). `line.minutes_left`: the usual minutes of travel from the
last site it passed to the receiver, negative after it, null while the place of the receiver is not known. `at_station.method` is
`learned_place`. In `none`: `no_mileposts` (speed, length, legs), `no_compass` (direction), `place_not_known` (`at_station`); in `hidden`: `too_far_time`.

`/api/itc/lines/learned`: what the trains show about each line heard, without line data
([how](itc-railroads.md#learned-from-the-trains)). All of it is inferred. Worked out on request from the changes of the last `days`, at
most every 10 minutes (`now_ms`: when); nothing is stored. `lines[]`, most waysides first: `railroad`, `line`, `heard`, `line_data` (an import
exists: it is used, not this), `state` (`learned`, `too_few_trains`, `no_codes`: the railroad has no code table), and:

- `parts[]`: pieces of the line in order. `waysides[]`: `wiu`, `name`, `group`, `minutes` (travel time from the first), `signals[]`
  (`n`, `facing`, `trains` = the trains of its best link). `rising` means towards the last wayside of the part, `falling`
  towards the first; `facing` null = not known. `group_order`: the group numbers rise along the part, so `rising` is the
  same as in line data. Then `first_signal` is the value for the import (null when more than 10% of the signals do not fit it) and
  `first_signal_exceptions` the number that do not.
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

`/api/itc/waysides/history` (code: `waysides_page.rs`): the Signals page in one call.
`line` (`railroad:line` or `line`; default the station's line, else the line with the most waysides), `since` and
`until` (ms; default the 2 h before now; at most 8 days), `wiu` (that wayside alone), `changes=0` (leave out the
change lists). Answer: `line` (`key`, `label` = the waysides' most common subdivision, `line_data`, `station`,
`rising`, `falling`, `first_signal`, `station_mp_cont`), `lines` (every line with waysides, the station's first),
`since_ms`, `until_ms`, `late_clear` (the rule's `factor` and `min_s`), and:
- `waysides`, in continuous milepost order (no milepost last): `wiu`, `name`, `milepost`, `mp_cont`, `group`,
  `last_ms`, `since_ms`, `changes` (in the range), `changes_24h` (the 24 h before `until`), `signals` (`n`, `facing`
  by the line's `first_signal` rule and the exceptions; null without line data), `segments` (the lane: stretches with the same signal
  codes, `start_ms`, `end_ms`, `heard`, `rising` / `falling` = the most restrictive aspect class of the signals
  facing that way, `all`, `codes`; a change of switches only does not start one), and unless `changes=0` `before`
  (the last change before the range) and `history` (the changes in the range, newest first, the same objects in
  the same order as `/api/itc/waysides/{wiu}`);
- `passages`, in head order: each stored record's wayside track passage at these waysides with the head or the block
  clear in the range: `record_id`, `wiu`, `signal`, `head_ms`, `clear_ms`, `clear_after_s`, `late`, `from`, `to`,
  `from_aspect`, `to_aspect`. A block clear is `late` when it came more than 3 times the median delay of the train's
  block clears after the head, and at least 10 min (as on the Train page's chart): the signal behind stayed at stop
  for something else, so it is not the rear. The records and the join rules are unchanged by it;
- `trains`, one per record in `passages`: `id`, `anchor_ms`, `direction`, `lead` (`radio_id`, `number`,
  `railroad`), `locos`, `unit_addr`, `sources`, `late_after_s`.

No such line or wayside: 404; `since` after `until`: 400. Cost on a copy of live wayside data (in memory): a day (51 waysides, 2,153 changes, 550 passages) 17 ms with the change lists and 13 ms without, against
22 ms for the 51 per-WIU calls; 7 days (15,071 changes, the day repeated) 94 ms and 82 ms.

## Train-control radio (ITC)

Endpoints: `/api/itc/locos`, `/api/itc/locos/{radio}`, `/api/itc/visits?since=&until=&radio=&min_sightings=`,
`/api/itc/waysides`, `/api/itc/waysides/{wiu}?since=`, `/api/itc/waysides/history?line=&since=&until=&wiu=&changes=`
(every wayside of a line with its changes, aspect lanes and the trains that passed, see [below](#wayside-history)), `/api/itc/line` (the
station's line: waysides in milepost order with each signal's facing, see [above](#line-geometry)), `/api/itc/stats?hours=` (packets per link type per 10 min, per channel and per base, fredd-itc's channel
counters, the newest beacon and base timing of each base; see [below](#itc-network-stats)), `/api/itc/packets?type=&since=&id=&before=&limit=` (newest first;
`type` is a number or a name such as `cntl`; `wayside` = 0x33 and 0x34; next page: `before` = `next_before`; a search by `id` without `since`
looks at one day for each page, see [below](#message-log)).

### Locomotives and their trains

`/api/itc/locos` gives one row per binding (radio -> road number) with
`now` (the open visit: heard within the visit gap, with its base and the train it is on), `serving_base` (the last base
of the latest visit), `trains` (train records the radio is joined to) and `fits_notes` (records noting the radio "fits
N trains: not joined"); radios heard with no number are in `without_number`. `/api/itc/locos/{radio}` adds to each
visit its `link` to a train: `joined` (the model joined this visit), `fragment` (the radio is joined to a train whose
span is no more than 60 min from this visit: one presence split into several visits, of which only the visit with the
base handover joins), `fits` (with `n` and the noted records: a unit near all day) or `null` (on no train), and
`record_id` (its own locos_only record); `trains` (each record with `id`, `anchor_ms`, `direction`, `visits_joined`,
`fragments`), `fits`, `number_history` (the same road number on other radios), `now`, `serving_base`, `first_ms`,
`packets`. These are read from the stored records: the join rules and the records are not changed by them.
`/api/units` adds per EOT unit `trains` (records of class `train`), `records`, `last_train`, `hot_frames`,
`last_polling_ms` and `min_pressure` / `max_pressure`; `/api/units/{addr}` adds `trains` (its records),
`last_polling_ms` and `hot_frames`. There is no list of DPU units: a DPU address is a radio address, not a road number, and few repeat.

### ITC network stats

`/api/itc/stats?hours=` (code: `itc_stats.rs`): the Train-control radio page in one call.
`hours` 1 to 192 (default 24); the range starts at the 10-minute bucket that holds `now - hours`. Two stored tables
feed it, so the numbers stay across hub restarts: `itc_stat_buckets` (packets per 10 min by channel, link type and
the base the packet names: a beacon's or base timing's base, the first base among the radio IDs of QSTAT, ACK, ACQ and
CNTL, the base end of a unicast, a TIME packet's radio when it is a base; none for wayside packets) and
`itc_rx_buckets` (fredd-itc's `itc_channels` counters per 10 min: the increase since its previous stats message,
a counter that went down counts as a restart; floor and gate duty as sums over the reports), plus `itc_rx_last`
(each fredd-itc's last ITC stats). A packet is counted when it is stored; a database written by an older release is
counted at start-up from its stored packets of the last 8 days (cursor `stats_cursor` in `itc_model`, batches of
5,000 so new messages are stored in between). Buckets are kept 8 days (pruned with the ITC packets). Answer: `now_ms`,
`hours`, `since_ms`, `bucket_ms`, `packets`, `per_min` (over the range), `recent_per_min` (the current and the
previous bucket), `last_ms` (the newest packet), `locos_now` (radios with a visit within the visit gap), and:
- `series`: one row per bucket of the range, empty ones included: `ms`, `packets`, `by_type` (`"0x05": n`, ...);
- `link_types`: `type`, `hex`, `name`, `packets`, `share`, `last_ms`;
- `channels` (every channel with stored packets or receiver counters): `freq_hz`, `packets`, `per_min`, `bases`
  (the base IDs heard there), `last_ms`, `series` (packets per bucket), `rx` (fredd-itc over the range: `packets`,
  `crc_fail`, `crc_fail_share`, `gate_opens`, `floor_dbfs` and `duty` averaged over the `reports`; null without);
- `bases` (every base in the buckets or the beacon table): `base_id`, `packets`, `last_ms`, `types` and `channels`
  (packets each), `beacons` (in the range), `distance_mi` (from the station, by the beacon position), `beacon`
  (`lat`, `lon`, `local_channel`, `util_raw`, `channel`, `first_ms`, `last_ms`, `beacons` from the beacon table, and
  `last` = the newest beacon packet's `ms`, `channel_hz` and parsed `fields` with their confidence; null when the
  base sent no beacon), `base_timing` (the newest 0x07 packet of the base the same way, itc.md; null without);
- `receiver`: per fredd-itc, its last stats: `station`, `ms`, `packets`, `crc_fail`, `offset_hz`, `offset_beacons`,
  `gate_duty`, `channels`.

Cost on a copy of live stored packets (805,992 packets, 23 h, 13 base IDs, 9 channels; a development machine): 1.6 ms for 1 h,
8.9 ms for 24 h (38 kB), 9.5 ms for 7 days (94 kB); counting the copy's packets at start-up took 3.9 s.

## Config for the browser

`/api/config`. Besides the hub settings: `sources` (`eot`, `hot`, `itc`, `dpu`:
`live`, `last_ms`, `since_ms` = when it last became live or not live; a source is live while its stats are
younger than `source_live_ms`, 5 min), `mode` (`full` while ITC, EOT and HOT are all live, else `table`),
`dpu_bands` (`457`, `452`: the DPU receivers, each `live`, `last_ms`, `since_ms`), `line` (the line the station
projects onto: `railroad`, `line`, `rising` / `falling` direction names, `station_milepost`, `station_off_m`,
`status`; null without line data), `lines` (every imported line; those that the station is on also have `station_milepost` and `station_off_m`), `station_label` (`FREDHUB_STATION_LABEL`),
`timezone` (`FREDHUB_TIMEZONE`, empty = the browser's zone), `map` (map on, and a position is set), `map_off` (`FREDHUB_MAP=off`), `version`, `now_ms` (the hub's clock).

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

## Message log

Stored frames, messages and packets: `GET /api/raw/{eot,hot,dpu,itc,probe}`, newest first, `limit` (100, at most
500) and `before` (the previous page's `next_before`); filters `since`/`until` (ms), `unit` and `pass` (EOT, HOT),
`train` (the id of a DPU train's first message) and `addr` (DPU), `type` (ITC link types, numbers or names such as
`cntl`, `wayside`), `channel` (MHz such as `220.1375`, Hz, or an ITC channel number) and `id` (a radio ID, WIU or
address in an ITC packet). A search of ITC packets by `id` or `channel` without `since` looks at one day for each page. So a page can
have few or no items and still have a `next_before`: go on until it is `null`. For a type with few stored packets, one page looks at all
of them. A HOT message has `probable_repeat_of` when it is probably a second copy from a repeater. The value is the `id` of the message
before it. This is inferred, and the field is absent for all other messages ([rule](protocols.md#hot-frame)). `/api/live` and `/api/passes/{id}` send the
same field. The live socket sends stored ITC packets only when asked: `/api/live?topics=itc_packet`,
optionally with `type=` and `channel=` (as above), so a client gets only the packets it shows.
