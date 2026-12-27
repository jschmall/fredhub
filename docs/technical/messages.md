# JSON messages

fredd sends each decoded frame as one JSON line to its outputs (`FREDD_OUTPUT`). The number `schema` changes only when the
format breaks. The formats on the air are in [protocols.md](protocols.md). [Use the data elsewhere](../use-the-data.md) shows how to
receive the messages in your own program. For example:

```json
{"schema":1,"type":"eot","time":"2026-12-05T22:07:13.842Z","station":"my-station","freq_hz":457937500,
 "level_dbfs":-12.3,"bch_corrected":0,"eot":{"unit_addr":10690,"pressure_psig":66,"battery_cond":"ok",
 "battery_used_pct":19,"battery_charge_pct":81,"arm_status":"normal","motion":false,"marker_light":false, ...}}
```

```json
{"schema":1,"type":"hot","time":"2026-12-05T22:07:12.950Z","station":"my-station","freq_hz":452937500,
 "level_dbfs":-9.8,"bch_corrected":0,"hot":{"unit_addr":10690,"command":"status_request", ...}}
```

`raw` has the bits of the message as hex text. The hub refuses an EOT or HOT message with a different type there, and counts it as
rejected.

## What EOT and HOT messages mean

Typical decodes and what they mean (fields abbreviated, values as fredd reports them):

| Protocol | Situation | Key fields | On Message log |
|---|---|---|---|
| EOT | Train running normally | `pressure_psig: 90`, `motion: true`, `marker_light: true`, `battery_cond: "ok"`, `arm_status: "normal"` | 90 psi, light on, battery good |
| EOT | Service brake application | `pressure_psig` drops from ~90 to ~70, then recovers | the pressure falls and rises; also in the chart of Train details |
| EOT | Emergency brake application | `pressure_psig` falls to `0` within a few frames while `motion: true`, then `motion: false` | 0 psi, then the train stops |
| EOT | Parked train or unit not on a train | `pressure_psig: 0`, `motion: false` | 0 psi, no motion |
| EOT | Unit being armed to a locomotive | `message_type: 7`, `arm_status: "arming"`, then `"armed"` once `confirmation: true` | "Pairs now", then "Paired" |
| EOT | Weak battery | `battery_cond: "low"` or `"very_low"`, `battery_used_pct: 80`, `battery_charge_pct: 20` | "Low" or "Very low" |
| EOT | Full battery (usual on units with an air turbine) | `battery_cond: "ok"`, `battery_used_pct: 0`, `battery_charge_pct: 100` | "Good" |
| EOT | Unit that sends no valid charge level | `battery_charge_raw` above 100, both percentages `null` | the battery condition only |
| HOT | Status request to the rear unit (regular) | `command: "status_request"`, `command_code: 85` (`0x55`) | "Status request" |
| HOT | Emergency brake command | `command: "emergency"`, `command_code: 170` (`0xAA`) | "Emergency brake command" (red) |
| HOT | Any other command code | `command: "unknown"`, `command_code: N` | "Unknown command" with the code |

The EOT frame has no separate emergency flag. In an emergency, the brake pipe pressure that the unit reports falls to 0 psi. This often comes
immediately after a HOT emergency command to the same unit. The `unit_addr` of a HOT command is the address of the EOT unit that it is
sent to. Thus both appear under the same unit.

Every frame also has:

- `level_dbfs`: the level of the demodulated audio
- `bch_corrected`: the number of bit errors that the error correction fixed

Frames from an SDR also have:

- `freq_offset_hz`: how far the carrier was from the channel frequency. This is the frequency error of the SDR and the transmitter, plus the Doppler
  shift (about 1.5 Hz per m/s)
- `rf_dbfs`: the RF level of the channel during the frame. Unlike `level_dbfs`, it falls with distance

EOT frames have `repeater`: `false` when the train itself sent the frame, `true` when a repeater on the ground sent a copy. For a copy, `rf_dbfs` and
`freq_offset_hz` are those of the repeater, not of the train. The field is absent when the input ended before that bit, and in messages from
fredd 0.26.0 or older.

EOT frames from an SDR also have `freq_quality` (0 to 1): how steady the carrier was. Reflections disturb the signal of a moving train. Then
`freq_offset_hz` can be tens of Hz wrong. The hub does not use frames under 0.85 for the speed. The field is absent in messages from fredd
0.28.0 or older.

## Distributed power (DPU)

Trains with remote-controlled locomotives in the middle or at the rear use 452.925, 452.950, 457.925 or 457.950 MHz. The lead and remote locomotives of
one train share one channel. `FREDD_DPU` lists the channels to decode.

```json
{"schema":1,"type":"dpu","time":"2026-12-10T18:00:00.000Z","station":"my-station","freq_hz":457925000,
 "rf_dbfs":-31.2,"freq_offset_hz":140.0,"corrected":0,"raw":"3b1618c4...","dpu":{"role":"remote","kind":"status",
 "addr":"0304","train_key":"55","seq":5,"repeated":false,"status":{"throttle":"N4","mode":"power","equalizing_psi":90.0,
 "brake_pipe_psi":89.5,"brake_cylinder_psi":0.0,"main_reservoir_psi":125, ...}}}
```

| `kind` | From | Content |
|---|---|---|
| `poll` | lead | asks for a status, every ~20 s when nothing changes |
| `command` | lead | throttle for the remotes (`throttle`), the lead's own mode (`lead_mode`), automatic brake reduction (`auto_brake_psi`) |
| `status` | remote | throttle in effect, mode, brake pipe, equalizing reservoir, brake cylinder and main reservoir pressures |

- `addr` is a radio address, **not a road number**.
- `train_key` is the same for the lead and remote of one train.
- Values named `*_raw` have an unverified meaning or unit.
- `repeated` is true for a second copy of a lead message, which comes about 0.3 s after the first. This meaning is inferred (see
  [protocols.md](protocols.md#dpu-message)). Messages from older versions of fredd do not have it.
- `corrected` is the number of words that fredd repaired to make both checksums pass. fredd never sends a message that fails them.

Only trains with one remote have been heard so far.

## ITC base station beacons

Base stations of the 220 MHz PTC radio network (ITC) send their own position. The hub shows each one that it gets on the map, with a ring for each
beacon. fredd with `FREDD_PROTOCOLS=itc` sends one message for each beacon. Another receiver can do the same:

```json
{"schema":1,"type":"itc","time":"2026-12-10T18:00:00.000Z","station":"my-station","freq_hz":220137500,
 "itc":{"kind":"beacon","base_id":"aa0001","lat":45.5,"lon":-100.25,"channel":102,"local_channel":113,
        "util_raw":5,"rate_raw":1,"channels":[127,126]}}
```

`time`, `base_id` (six hex digits), `lat` and `lon` are required. `channel` is where the beacon was heard. A beacon more than a minute old, or one sent
twice, makes no ring.

Send the messages to UDP port 5550, or one for each request to `POST /api/ingest`. That path needs `FREDHUB_INGEST_TOKEN`, and takes ITC messages
only.

`scripts/itc-feed.py` makes these messages from the text log of the `monitor` of [OpenITC](https://github.com/SarahRoseLives/OpenITC). Each line of the log
must start with a UTC timestamp. Use `--follow` for a live log, and `--post URL` for HTTP. Without `--follow`, the script replays a log (`--speed 10`
for ten times as fast).

## ITC packets

fredd sends every ITC packet with a good CRC as an `itc_packet`. It also sends a beacon as the `itc` message above, for hubs before 0.10.0. The hub
stores the packets in the table `itc_packets` for `FREDHUB_ITC_RETENTION_DAYS`, and counts them for each link type in `/api/stats`. Beacons update the
base stations.

From the stored packets, the hub makes locomotives (radio ID → road number), visits with the base handover, and waysides with their state history. The
tables are in [itc.md](itc.md#hub-locomotives-visits-and-waysides), and the endpoints in [http-api.md](http-api.md#train-control-radio-itc).
`fredhub --import-locos FILE` fills the locomotive table from a TSV (`radio`, `address`).

```json
{"schema":1,"type":"itc_packet","time":"2026-12-10T18:00:00.412Z","stream_offset_s":812.5021,"station":"my-station",
 "name":"itc","channel_hz":220137500,"mode":"HR","link_type":2,"link_type_name":"beacon","len":27,
 "payload":"88aa0001...","tail":"","rs":[0,1,0],"rs_corrected":1,"sync_errors":0,"header_errors":0,
 "level_dbfs":-41.3,"freq_offset_hz":-12.4,
 "fields":{"kind":"beacon","base_id":{"v":"aa0001","c":"confirmed"},"lat":{"v":45.5,"c":"confirmed"}, ...}}
```

- `time` is the start of the sync word.
- `mode` is `HR` (16 kbps) or `FR` (32 kbps).
- `payload` and `tail` are hex. The tail is the 4 bytes before the CRC for types other than 0x01-0x05, 0x70, and 0x07 with length 10.
- `fields` is the parsed payload. Every field has its confidence (`confirmed`, `probable`, `inferred`, `unknown`, see [itc.md](itc.md)).

A QSTAT, ACK, ACQ or CNTL packet has `radios`, the radios that it names, in the order of the payload:

```json
"radios":{"c":"confirmed","v":[{"id":"48aa01","kind":"base","offset":0},
  {"id":"49f0aa","kind":"locomotive","railroad":"up","offset":12},{"id":"21bb02","kind":"unknown","offset":16}]}
```

| Field | Meaning |
|---|---|
| `id` | Radio ID, 6 hex digits |
| `kind` | `base`, `locomotive`, `wayside` or `unknown`. A base is known by its place in the packet or its ID prefix, the others by the prefix only. `unknown` means that fredd does not know the prefix: the radio can be a locomotive or a wayside of any railroad. The hub learns more from other packets |
| `railroad` | `up` or `amtk`, as in the locomotive addresses. Only there when the ID prefix belongs to one railroad |
| `offset` | Its first byte in the payload |

Until 0.31.0, `kind` was `up_loco`, `amtrak_loco`, `up_wayside` or `other`, and there was no `railroad`. `base` is the same. The hub uses only `base`.
Thus an older hub works with a newer fredd, and a newer hub with an older fredd. The hub stores the payload and not these names. Its API gives
the new names for old packets too.

## Stats

Every `FREDD_STATS_INTERVAL` seconds, fredd sends one `"type":"stats"` message for each channel to its UDP, TCP and MQTT outputs, and
writes it to its log. The hub uses them for the Receivers page and to decide which receivers are on.

The hub removes a field of the wrong type, for example text in a number field. It takes no stats message longer than 32 KB. It keeps the last
message of 256 channels. When the table is full, a new channel gets a place only from one that sent nothing for 5 minutes. The one with the
fewest reports loses its place first. Without a free place, the message counts as rejected.

| Field | Meaning |
|---|---|
| `station`, `name`, `channel`, `input` | Which fredd and channel: `eot`, `hot`, `dpu-457925000`, `probe-...`, `itc`; `eot+hot` for audio |
| `enabled` | `false` with `FREDD_ENABLED=false`; then there is no `channel` |
| `freq_hz`, `center_hz` | Channel and SDR center |
| `uptime_s`, `interval_s`, `audio_s` | Time since the start, since the last report, and seconds of signal decoded |
| `realtime` | Seconds of signal for each second. About 1.0 is correct; lower means lost data or a slow computer |
| `bits`, `syncs`, `frames`, `hot_frames` | Counters since the start |
| `bch_corrected`, `bch_failed` | Frames with corrected errors, and frames that failed the check |
| `overflows`, `reconnects` | Times that samples were lost, and times that the SDR was opened again |
| `lost_s` | All the time of lost samples since the start, in seconds, also from losses shorter than 0.1 s, which `overflows` does not count. An estimate: it can go down a little when a loss was only a delay. RTL-SDR and `rtltcp:` inputs only, else null (since 0.32.0) |
| `power_mean_dbfs`, `power_peak_dbfs` | Channel power in the interval (SDR inputs) |
| `sample_rate`, `gain_db`, `ppm` | SDR settings (SDR inputs, since 0.20.0). `gain_db` null = automatic |
| `cpu_pct` | Processor time of this fredd, in % of one core (Linux, since 0.20.0) |

An ITC fredd adds:

| Field | Meaning |
|---|---|
| `itc_packets`, `itc_crc_fail` | Good packets, and packets that failed the check |
| `itc_offset_hz`, `itc_offset_beacons` | Mean carrier offset of the last beacons (at most 64), and their number. The base stations are GPS-locked, so this is the frequency error of the SDR that is left after `FREDD_PPM` |
| `itc_gate_duty` | Part of the time that the channels were decoded |
| `itc_channels` | For each channel: `freq_hz`, `packets`, `crc_fail`, `floor_dbfs`, `gate_opens`, `duty` |
| `itc_added_channels` | Channels (Hz) added because beacons name them (`FREDD_ITC_ADD_CHANNELS`). They are in `itc_channels` too |
| `itc_missing_channels` | Channels (Hz) that at least two beacons name and this fredd does not decode |

## Probe channels

`FREDD_PROBE` adds channels on which fredd looks for anything with EOT or HOT framing. Use it to find out what is sent there. fredd sends matches as
`"type":"probe"` with:

- `probe_as`: `eot` or `hot`, the framing that matched
- `inverted`: the mark and space tones are exchanged

Their fields are decoded as if the frame were EOT or HOT. They can mean something else. The hub lists them on Receivers, on Message log ("Test
channels") and at `/api/probe`. With `FREDD_RECORD_DIR` and `FREDD_RECORD_CHANNELS=probe`, fredd also saves each transmission heard on the probe
channels as a WAV file.
