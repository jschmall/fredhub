# fredhub design

## Goal

An open-source, Docker-based suite for decoding railroad telemetry with SDRs, in the spirit of the
acarsdec + acarshub stacks for aviation: a decoder container that turns radio into JSON, and a web hub
that stores and shows it. Before this project the only open decoders were small hobby scripts.

## Signals

| System | Direction | Frequency | Status |
|---|---|---|---|
| EOT (end-of-train, "FRED") | rear -> head | 457.9375 MHz | decoded |
| HOT (head-of-train) | head -> rear | 452.9375 MHz | decoded (layout to be confirmed on more captures) |
| DPU (distributed power, Locotrol) | lead <-> remote | 452.925, 452.950, 457.925, 457.950 MHz | decoded (one remote per train heard so far) |
| ATCS | | 896/935 MHz | possible later phase |

All are narrowband FM at 1200 baud. EOT and HOT: FFSK, mark 1200 Hz = 1, space 1800 Hz = 0. DPU: 1300 Hz = 1, 2100 Hz = 0.

## EOT frame

After an alternating bit-sync preamble, `...101010`, a frame is 74 bits:

| Bits | Content |
|---|---|
| 11 | frame sync `11100010010` |
| 45 | data, sent LSB first per field (table below) |
| 18 | BCH(63,45) check bits, MSB first, XORed with `101011011101110000` |

The decoder searches for the 17-bit word `10101011100010010` (last 6 preamble bits + frame sync).
Generator polynomial: `1111001101000001111` (degree 18). The BCH data polynomial has data bit k as
the coefficient of x^k. The code has minimum distance 7; fredd corrects at most 1 bit by default
(`--max-bch-errors 2` allowed), since correcting more admits too many false frames from noise.

| Data bit(s) | Field |
|---|---|
| 0-1 | chaining bits |
| 2-3 | battery condition (3 ok, 2 low, 1 very low, 0 not monitored) |
| 4-6 | message type (7 = arming; then bit 40 = 0 arming, 1 armed) |
| 7-23 | unit address (17 bits) |
| 24-30 | brake-pipe pressure, psig |
| 31-37 | battery charge (0-127) |
| 38 | spare |
| 39 | valve circuit status |
| 40 | confirmation indicator |
| 41 | turbine status |
| 42 | motion detected |
| 43 | marker light battery weak |
| 44 | marker light on |

## HOT frame

The head end sends HOT frames to its rear unit (a status request, or an emergency brake application).
After an alternating preamble (some units add a few other bits, e.g. `0110011`, just before the
frame sync), a frame is 88 bits:

| Bits | Content |
|---|---|
| 24 | frame sync `100011110001000100101001` |
| 30 | data, LSB first per field |
| 33 | BCH(63,30) check bits, MSB first, no key |
| 1 | odd parity over the 63 code bits |

fredd searches for the 24-bit frame sync alone (up to 2 bit errors), since the bits before it vary. Generator polynomial: `1110011011010111000010110011111011` (degree 33). The code's
minimum distance is at least 13, so fredd corrects up to 3 bit errors by default (`--hot-max-bch-errors`).
The parity bit is reported (`parity_ok`) but not required. All real frames seen so far (first live
test, 2026-12-05) were status requests (`0x55`) with header `3`.

| Data bit(s) | Field |
|---|---|
| 0-4 | header (meaning unknown, reported as `header`) |
| 5-21 | unit address of the EOT being commanded (17 bits) |
| 22-29 | command: `0x55` status request, `0xAA` emergency |

The hub files a HOT command under the pass of the unit it addresses (or opens one), so a status
request and the EOT reply show up in the same burst. Pass pressure figures come from EOT frames only.

## DPU message

Worked out from receive-only captures (six trains, about 1,600 messages with correct checksums). Sync, word format and tones match US
patents 4582280 and 6401015. Lead and remotes of a train take turns on one channel.

- Async words of 11 bits: start 0, 8 data bits LSB first, odd parity, stop 1; no gaps.
- Message: `3B 16 LEN ... CRC CRC LRC`. LEN counts all bytes (12, 20, 23, 24 or 28 so far). CRC-16: polynomial
  0x8005, initial value 0, MSB first, over all bytes before it, high byte first. LRC: XOR of all bytes = 0.
- The carrier is up only ~12 ms before the first bit, with a steady 1300 Hz tone: there is no preamble.

| Byte | Content |
|---|---|
| 3 | `43` lead, `C4` remote |
| 4-5 | address of the transmitting unit (not a road number) |
| 6 | same on the lead and remote of a train (`train_key`), meaning unknown |
| 7 | bits 0-4: sequence number, echoed by the remote |
| 8 | flags, unknown |

| Message | Fields by byte |
|---|---|
| lead, 12 | poll, nothing else |
| lead, 20 | 9 throttle for the remotes, 12 lead mode, 13 lead dynamic brake, 15 automatic brake, 16 independent brake |
| lead, 23 | the same with three more bytes after byte 9 (perhaps throttles of further remote groups) |
| remote, 24 / 28 | 9 throttle, 11 mode, 12 equalizing reservoir (psi x 2), 13 brake pipe (psi x 2), 14 brake cylinder (psi x 2), 15 main reservoir (psi), 16 flow, 17 tractive effort |

Throttle: `8A` idle, `8B`-`92` notch 1-8, below `8A` dynamic brake, `0A` off; bit 5 is set for a moment on a change. Mode: `11`
idle, `13` power, `15` dynamic set-up, `1D` dynamic. Automatic brake: `80` released, else psi reduction x 2. Unverified: flow
and tractive effort units, lead dynamic brake, dynamic brake steps. Unknown: bytes 8 and 18 on.

fredd (`dpu_decoder.rs`) makes a soft bit stream (band-pass, discriminator around 1700 Hz), finds the two sync words in it
by correlation, which also gives the bit timing, and samples the rest from there. When the checksums fail it tries
the two weakest bits of at most three words with bad parity, and accepts the result only if both checksums then pass. A strong
signal is also decodable on the neighbouring channel, so identical messages on two channels within 0.5 s are
sent once, the strongest.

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
- **Carrier offset:** the discriminator output is scaled so 1.0 = 5 kHz deviation, and the FFSK tones average
  out over a frame, so the mean of the audio over the frame's sync word and payload is the carrier offset.
  fredd reports it as `freq_offset_hz` (IQ inputs): SDR and transmitter frequency error, plus Doppler
  shift (±1.53 Hz per m/s at 458 MHz), which the hub can use to estimate train speed.
- **DPU channels** (`--dpu`): decoded as described above.
- **Probe channels** (`--probe`): extra channels for surveying unknown traffic. A probe within reach of an existing `Front` shares
  it, so it costs only a `Back`. Each probe runs EOT and HOT framers twice, on the bits as demodulated and
  on the complemented bits (mark and space tones swapped). Matches are sent as `"type":"probe"` with
  `probe_as` and `inverted`, and stored by the hub apart from passes. `--record-channels probe` records
  only the probes' transmissions.
- **Demodulator:** band-pass prefilter, sliding mark/space correlators, normalised difference,
  zero-crossing clock-recovery loop. Several sync captures run at once, so a false sync never hides a real frame.
- **Outputs:** JSON lines to stdout, UDP and TCP, several at once (`-o json:udp:hub:5550,json:stdout`).

### fredhub (web hub)

UDP JSON in -> SQLite -> web UI with a live feed and per-unit history; train-pass detection (a burst of
frames from one unit = one pass); brake-pipe pressure graph per pass; Prometheus `/metrics`.

**Trains (0.5.0).** Built at query time from passes, so the rules can change without a migration:

- Passes of one unit less than `FREDHUB_TRAIN_GAP` (15 min) apart form one train. On a main line a unit
  is heard for 1-2 hours; the first site's data had 3-13 passes (120 s gap) per train.
- Kind: `polling` (HOT frames only: a locomotive asks an EOT that is out of range, sometimes all night),
  `idle` (EOT moving in under 10% of frames), else `train`.
- Corroboration: a pass counts once it has a frame without BCH correction, or two frames. Single
  corrected frames from unknown units (odd pressures, never heard again) were noise in the field data.
- Transmitters: EOT frames are grouped into bursts (gaps < 5 s). An EOT transmitter's carrier settles during
  each transmission (frames with the same message, gaps < 1.5 s): frames in the first 0.3 s read 200-300 Hz
  above the settled offset, frames at 0.5 s are still about 100 Hz above, and only frames from 0.9 s on are
  settled. Long transmissions (8-14 frames) settle; the short 2- and 4-frame transmissions that alternate with
  them on the same address never do. A burst's offset is the median of its settled frames (or of all frames,
  marked unsettled). Settled bursts are grouped into transmitters by offset (single-link, 60 Hz); every other
  burst joins the transmitter whose settling range (settled offset up to settled + its measured key-up step,
  widened by 60 Hz) holds it, else it forms a key-up-only transmitter. Before 0.11.0 the unsettled bursts were
  taken for "a second transmitter 150-300 Hz higher" on most trains, and a strong pass near closest approach
  (where more key-up frames decode) moved the main unit's bursts into it (issue #1). The speed fit uses only
  settled bursts of the main transmitter.

**Speed.** Doppler at 457.9375 MHz is 1.53 Hz per m/s (about 3.4 Hz per mph peak to peak across the pass:
+v before, -v after closest approach). The fit models the rear unit's burst offsets on a straight track
at distance d: `offset(t) = c0 + c1 (t - t0) - (f v / c) x / sqrt(d^2 + x^2)`, `x = v (t - t0)`, with a
grid search over v (2-45 m/s) and t0 (around the RF level peak when frames carry `rf_dbfs`) and least
squares for c0, c1 over +-15 min. c1 absorbs the slow drift seen in the data (all EOT units drifting
together by about +-25 Hz over hours, also while stopped; the HOT transmitter on the same SDR did not,
so it is not the SDR). A speed is reported only when both plateaus have bursts, the step explains most of
the variance (residual < 35% of a drift-only line), the RMS residual is under 8 Hz and the step is over
5 Hz. Per-burst offsets scatter by 3-6 Hz, so slow trains (under ~5 mph) are not measurable. d comes
from `FREDHUB_TRACK_DISTANCE_M` or the nearest main line in OpenStreetMap.

**Train model (0.11.0).** One record per train passage at the station, joining what each decoder adds
(`crates/hub/src/train_model.rs`). Stored in `train_records`, built from the stored data at start-up a day at a
time (again in full when the model version changes or line data is imported), then the last day again every
minute. A record keeps its id while one of its parts (EOT presence, wayside track, locomotive visit, DPU train)
is the same.

- *Wayside track* (ITC): a signal that changes from a proceed code to an occupied code (`class` column of the
  railroad's code table: UP 14 restricting and 15 stop, inferred) is a head passing it, in the direction the
  signal faces. Unknown codes are neither. A change that drops signals facing both ways is not a passage.
  Passages are chained in group order (next wayside 1-6 groups on, 10 s-30 min later, at most 90 mph between
  mileposts); tracks of fewer than 3 passages are dropped (signals also drop when a route is set).
  *Head times* (0.21.0): a wayside repeats a new state every 4 s for 120 s, then about every 15 min. A change
  heard in fewer than 3 transmissions with no other change soon after was first heard in a later keepalive: it
  may have happened any time since the wayside's previous packet; a burst heard over less than 120 s may have
  started up to the difference earlier (`head_window_s`). Chaining allows for that window; a head whose window
  is wider than 8 s is placed at constant speed between the nearest well-timed passages on either side, inside
  its window (`head_heard_ms` keeps the time first heard). Changes stored before 0.21.0, after a silence of more
  than 1,000 s or less than 130 s old are taken as heard.
- *Line data* (`itc_lines`, site data from `fredhub --import-lines FILE` or `POST /api/itc/lines/import`):
  per railroad and line, the name of the direction of rising and falling group numbers, which way signal 1
  faces (the others face the other way), milepost equations (`back=ahead`; distances subtract the jump) and a
  status. Nothing of this is in code.
- *Station*: projected onto the segments between waysides with a position and milepost (from
  `FREDHUB_LAT`/`LON`). Head at the station = interpolated between the passages on either side, or extrapolated
  up to 3 miles past the end of a track when no wayside of the line lies between that end and the station (it
  would have dropped: the train started or stopped in between, `none.at_station` = `not_at_station`).
- *Wayside speed*: between the passages around the station, widened to at least 3 miles; error from the
  milepost errors (`position_error_m`, default 0.2 mi) and 4 s per passage.
- *Length*: block clearing, (signal behind back to proceed at wayside k - head at k+1) x speed, for the pairs
  at the station; and (EOT closest approach - head at the station) x speed. Both "estimated" with an error.
  *Rear clears* (0.21.0): only a clear that is the rear passing gives the length, the rear and the end of the
  track's part of the span (`waysides[].clear_rear`): at an intermediate signal unless later than 3 times the
  track's median intermediate delay (at least 10 min); at a control point (`control_point`: a wayside with a
  switch, whose signals rest at stop and clear for the next route) only within 1.5 times that median (at least
  2 min more), never without an intermediate clear to compare with; never a clear first heard in a keepalive.
- *Join*: an EOT presence joins the track whose head passed the station 1 min before to 15 min before its
  closest approach (Doppler fit, else the strongest burst when 10 dB over the median while moving), the best
  fit to the expected delay (block length / speed, else 90 s); a locomotive visit joins through a base
  handover 5 min before to 15 min after the head, in the track's direction (base positions projected on the
  line); a DPU train joins the record it overlaps most in time (half its time at least, clearly better than
  the next). Two candidates closer than 60 s (or 0.2 overlap) are ambiguous: nothing is joined and the record
  says so in `notes`. Unjoined parts are records of their own (a visit only when the radio has a road number).
  *Fragments* (0.21.0): a visit heard at one base only, of a radio joined to a train whose waysides or joined
  visit it overlaps or comes within 60 min of, joins that train as a part (`fragments`, `visit:ID`) without
  widening its span. *Local units* (0.21.0): a visit that shuttles between bases for 3 h or more and whose
  handovers fit more than one train joins none; the note goes on its own record.
  *Early EOT join* (0.14.0): a moving train's EOT presence that no track took at its closest approach joins a
  track on its way to the station when the EOT is first heard while that track approaches (from 5 min before its
  first wayside until 5 min after its head reaches the station), with the head then at most 20 mi out on the side
  the track comes from, and no known closest approach before the head passed. Only when exactly one track fits:
  with two trains approaching, the EOT waits for its closest approach (`notes`, `none.eot` = `ambiguous`). Such a
  join says `eot.join` = `presence_overlap` and `confidence` possible, without `eot.closest` or `length.eot`; at
  the closest approach the normal join above confirms it (`closest_approach`, probable), in the same record.
- *Direction*: from the wayside sequence, the joined handovers and each joined visit's first and last base;
  `disagree` when at least half of the locomotive sources say the other way.
- *Speeds compared*: Doppler against wayside speed, `disagree` beyond max(10 mph, 3 sigma).

`/api/trains` returns the records; a record with an EOT part keeps the EOT presence's fields at the top level
(`unit_addr`, `kind`, `start_ms`, `end_ms`, `transmitters`, `speed`, ...), so pre-0.11.0 clients work. New:
`id`, `span`, `anchor_ms`, `sources`, `parts`, `notes`, `eot`, `at_station`, `direction`, `waysides`, `legs`,
`line`, `locos` (in handover order since 0.15.0; a visit without a handover last), `speeds`, `length`, `dpu`;
`kind` is `itc` or `dpu` for records without EOT. While the model is first built, `model_ready` is false and the
list is the EOT presences as before.

*Time fields* (A1, 0.15.0): `span` (`start_ms`, `end_ms`) is the record's extent over all its parts, `anchor_ms`
when the train was at the station (head at the station, else the EOT's closest approach, else the first evidence;
never the closest approach of an EOT joined early), and `eot.start_ms` / `eot.end_ms` the EOT presence (also for an
EOT joined early: `eot.join` = `presence_overlap`). The top-level `start_ms` / `end_ms` are the **EOT presence,
legacy** (the span for records without EOT): new clients read `span`, `anchor_ms` and `eot`; the pair goes at 1.0.

*The list* (A12, 0.15.0): with any of `since`, `until` (ms: records whose span overlaps [since, until]; `hours`
otherwise), `sort` (`anchor`, the default, or `end`: the span's end, the order before 0.15.0), `class`
(comma-separated), `q` (road number such as `4417` or `XR 4417`, three digits or more match part of a number;
EOT unit; locomotive radio ID; case ignored), `dir` (`direction.value`), `offset`, `limit` (default 100, at most
1000) or `format=csv`, the reply is one page: `trains`, `total` (records that pass every filter), `counts` (per
class, after the search and the direction but before the class filter: the chips), `ambiguous` (records whose
`notes` list a part that fit more than one train), `since_ms`, `until_ms`, `sort`, `offset`, `limit`. Each row
adds `class`: `train` (a wayside track, or a moving train's EOT), `locos_only` (locomotive visits on no train),
`polling` (HOT commands to an EOT not heard), `idle` (an EOT that never moved), `dpu_only`. Its `none` adds
reasons for the list's other empty cells (A5): `locos` (`no_handover_near_head`, `ambiguous`), `direction`,
`doppler` (`speed.none`, `eot_joined_early`, `not_moving`, `no_eot_frames`), `brake_pipe`, `hot`
(`no_hot_command`), `dpu` (`no_dpu`). Class and reasons are worked out when the list is read, so older records
have them too. `format=csv` returns every record that passes the filters as `text/csv` (columns in
`train_list::CSV_HEADER`; times as ms and the anchor in UTC). Without these parameters the reply is as before.

*Updates* (0.13.0, fixed in 0.15.0): the full update rebuilds the records anchored in the last day from the data
of 36 h, every 5 minutes; the fast update the last 3 h from 6 h of data, within seconds of new evidence. Both read
each wayside's last state before their data: a drop is a change from a proceed code, and a wayside quiet for
longer than the fast update's 6 h had no state there, so its drop as the next train passed went unseen. The two
updates then built different tracks for one train, with other record ids and locomotives (0.13.0 and 0.14.0).

**One record** (`/api/trains/{id}`, the Train page; 0.16.0, `train_page::detail`): the record as a list row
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
same line in the same direction whose span overlaps the old one, nearest the old anchor. New ids are never ids
handed out before (SQLite would give the id of a deleted last row again).

`/api/stats` `train_model` shows the cost: `full_runs`, `fast_runs`, the running totals `full_ms`, `fast_ms`
since the start, per-run averages `full_avg_ms`, `fast_avg_ms`, the last run's `full_last_ms`, `fast_last_ms`, and
`full_first_ms` (the first full update after a start, slower: the page cache is cold), and `refreshes`.

**Live** (`/api/trains/active`, 0.13.0; positions 0.14.0). The open records with `state` (`approaching`,
`passing`, `leaving`, `heard`), and for a wayside track `position`: the head at the last wayside it passed, moved
on at the speed of its last 3 waysides (`method` `extrapolated`) for at most 3 mi and never past the next wayside,
with `error_mi` (milepost error plus the speed's error, at least half the distance moved on); `rear_position`
when the length is known. A train is `passing` when that head reaches the station (or the head time interpolated
between two waysides has passed); `head_method` `extrapolated` says the head time came from it. `distance_mi`,
`eta_s` and `eta_error_s` (at least half the time left plus 30 s) while approaching. An approaching train more
than 15 mi out (`too_far`), or more than 3 mi out and less than 1 mi closer than 20 min ago (`not_closing`), has
`hidden` and `none.position` set to the reason: the Live page leaves it off the map, the line diagram and
"Passing now", and says why.

**Line geometry** (`/api/itc/line`, 0.14.0): the line the station projects onto, from the imported line data
only. `line` (`railroad`, `line`, `rising`, `falling`, `first_signal`, `equations` as `{back, ahead}`, `status`),
`station` (`milepost`, `mp_cont` continuous, `off_m`), `station_label`, `approach_max_mi`, and `waysides` with a
milepost in continuous milepost order: `wiu`, `name`, `group`, `milepost`, `mp_cont`, `lat`, `lon`,
`position_error_m`, `signals` (`n`, `facing` `rising` / `falling` by the line's `first_signal` rule, `code`,
`aspect`, `c`; from the imported layout without codes while not heard), `switches`, `status`, `since_ms`,
`last_ms`. Without a line: `line` null and `reason` (`no_line_data`, `no_station`, `no_wayside_positions`).

**Wayside history** (`/api/itc/waysides/history`, A11, 0.18.0, `waysides_page.rs`): the Waysides page in one call.
`line` (`railroad:line` or `line`; default the station's line, else the line with the most waysides), `since` and
`until` (ms; default the 2 h before now; at most 8 days), `wiu` (that wayside alone), `changes=0` (leave out the
change lists). Answer: `line` (`key`, `label` = the waysides' most common subdivision, `line_data`, `station`,
`rising`, `falling`, `first_signal`, `station_mp_cont`), `lines` (every line with waysides, the station's first),
`since_ms`, `until_ms`, `late_clear` (the rule's `factor` and `min_s`), and:
- `waysides`, in continuous milepost order (no milepost last): `wiu`, `name`, `milepost`, `mp_cont`, `group`,
  `last_ms`, `since_ms`, `changes` (in the range), `changes_24h` (the 24 h before `until`), `signals` (`n`, `facing`
  by the line's `first_signal` rule; null without line data), `segments` (the lane: stretches with the same signal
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

No such line or wayside: 404; `since` after `until`: 400. Cost on a copy of prod's wayside data (in memory,
0.18.0): a day (51 waysides, 2,153 changes, 550 passages) 17 ms with the change lists and 13 ms without, against
22 ms for the 51 per-WIU calls; 7 days (15,071 changes, the day repeated) 94 ms and 82 ms.

**ITC network stats** (`/api/itc/stats?hours=`, A8, 0.19.0, `itc_stats.rs`): the ITC network page in one call.
`hours` 1 to 192 (default 24); the range starts at the 10-minute bucket that holds `now - hours`. Two stored tables
feed it, so the numbers stay across hub restarts: `itc_stat_buckets` (packets per 10 min by channel, link type and
the base the packet names: a beacon's or base timing's base, the first base among the radio IDs of QSTAT, ACK, ACQ and
CNTL, the base end of a unicast, a TIME packet's radio when it is a base; none for wayside packets) and
`itc_rx_buckets` (fredd-itc's `itc_channels` counters per 10 min: the increase since its previous stats message,
a counter that went down counts as a restart; floor and gate duty as sums over the reports), plus `itc_rx_last`
(each fredd-itc's last ITC stats). A packet is counted when it is stored; a database written by an older release is
counted at start-up from its stored packets of the last 8 days (cursor `stats_cursor` in `itc_model`, batches of
20,000 so ingest gets the lock in between). Buckets are kept 8 days (pruned with the ITC packets). Answer: `now_ms`,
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
  base sent no beacon), `base_timing` (the newest 0x07 packet of the base the same way, docs/itc.md; null without);
- `receiver`: per fredd-itc, its last stats: `station`, `ms`, `packets`, `crc_fail`, `offset_hz`, `offset_beacons`,
  `gate_duty`, `channels`.

Cost on a copy of prod's stored packets (805,992 packets, 23 h, 13 base IDs, 9 channels; a development machine): 1.6 ms for 1 h,
8.9 ms for 24 h (38 kB), 9.5 ms for 7 days (94 kB); counting the copy's packets at start-up took 3.9 s.

**Read connections** (0.19.0). The GET handlers read through a pool of 3 read-only connections to the database file
(`Db::open_reader`, `AppState::read`); the main connection does every write (ingest, the models, imports, pruning).
With WAL, a read does not wait for a write transaction: a page never waits for a train model update, it reads the
last committed state. An in-memory database (tests) has no readers and reads on the main connection. On the prod copy,
with full train model updates running back to back (median 168 ms each), 50 `/api/units` reads took median 112 ms and
max 250 ms through the main connection, and median 2.2 ms and max 3.8 ms through the pool.

**Config for the browser** (`/api/config`, 0.12.0). Besides the hub settings: `sources` (`eot`, `hot`, `itc`, `dpu`:
`live`, `last_ms`, `since_ms` = when it last became live or not live; a source is live while its stats are
younger than `source_live_ms`, 5 min), `mode` (`full` while ITC, EOT and HOT are all live, else `table`),
`dpu_bands` (`457`, `452`: the DPU receivers, each `live`, `last_ms`, `since_ms`), `line` (the line the station
projects onto: `railroad`, `line`, `rising` / `falling` direction names, `station_milepost`, `station_off_m`,
`status`; null without line data), `lines` (every imported line), `station_label` (`FREDHUB_STATION_LABEL`),
`timezone` (`FREDHUB_TIMEZONE`, empty = the browser's zone), `version`, `now_ms` (the hub's clock).

**Browser code** (0.12.0): native ES modules from `crates/hub/static/` (no build step), embedded in the binary by
`crates/hub/build.rs` and served with an ETag. `js/fmt.js` formats (time in the station's zone, units, errors,
confidence marks), `js/router.js` maps every route of older versions to its new place, `js/sources.js` holds the
hide rule, and one module per page in `js/pages/` with its pure part beside it (`js/*-model.js`); the pages before
the redesign were removed in 0.20.0. Tests:
`scripts/js-test.sh` (node, no packages; `--smoke URL` opens every route in headless Chromium);
`scripts/ui-dev.sh HUB_URL` serves the static files against a hub's API (read-only).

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

**Distributed power.** DPU messages are stored one by one; a DPU train is the messages on one channel with one
`train_key` and gaps under `FREDHUB_TRAIN_GAP`, grouped at query time.

**Tracks.** With a station position the hub asks Overpass for `railway=rail` ways within 25 km, and in the
same query (a union) for those within 2 km (`CORRIDOR_M`) of the station's line: `around` with the line's
wayside positions in milepost order as a linestring (rounded to 1e-4 deg, at most 200 points). Caches them in
`railways.json` next to the database with the corridor they were fetched for, refreshes monthly and when the
corridor changes (compared every 5 min, so a line import is picked up), and retries failed fetches after
1, 2, 5, 15 min then hourly. The map routes the station's line over these ways (main line preferred) between
neighbouring waysides. Nearest line: flat projection around the station, point-to-segment distance;
main = `usage=main` without `service`. A later step can fit the Doppler curve along the real track shape
instead of a straight line, and place trains on the map.
MQTT / Home Assistant "train passing" sensor is planned after v1.

### Containers

Both images build on the sdr-enthusiasts `docker-baseimage` (s6-overlay, env-var config, multi-arch),
with fredhub's own names and labels. Images are built for amd64 and arm64. A GitHub Actions workflow is
included but runs only by hand until the project is published.

## Roadmap

- v1: EOT decoder, JSON over UDP, minimal hub, amd64 + arm64 images.
- v1.x: MQTT, real-world fixtures, multi-channel config, SoapySDR input.
- v2: HOT decoding (452.9375 MHz): done; field meanings beyond address and command still to confirm.
- DPU: phase 0 (0.4.0) surveys 457.9250 / 452.9250 with probe channels and records transmissions.
  457.9250 carried only key-up splatter from EOT at the first site; 452.9250 carries a framed 1200-baud
  FFSK protocol (no EOT/HOT sync) while trains are present. Phase 2 (0.9.0): fredd decodes it
  (`--dpu`), the hub shows it; DPU trains are not matched to EOT trains yet.
- Phase 1 (0.5.0): train view, idle and polling units, corroboration, transmitters per address, Doppler
  speed, map with OpenStreetMap railway lines, per-frame RF level.
- One fredd per dongle (0.7.0): `FREDD_NAME`, `FREDD_ENABLED`, probe-only fredd; compose example with EOT,
  HOT/DPU and a reserved ITC (220 MHz PTC) role that stays disabled until an ITC decoder exists.
- Native Airspy and HydraSDR inputs (no SoapySDR layer): plan in [native-sdr.md](native-sdr.md).
- Train positions: plan (Doppler along the track, PTC/ITC radio, defect detectors) and a signal survey
  in [positioning.md](positioning.md).
- ITC wayside signals per railroad: what is known, to-dos and how to help in [itc-railroads.md](itc-railroads.md).
- ITC receiver in `crates/core` (PHY, FEC, link messages): [itc.md](itc.md).
- ITC in fredd and the hub (0.10.0): one RTL at 2.4 MS/s for nine channels, `itc_packet` messages, stored in
  `itc_packets` with their own retention. Storage design, API and pages for the packets come next.
- UI redesign (design for approval, then one page per release from 0.12.0): [ui-design.md](ui-design.md), mockups in `ui-mockups/`.
