# fredhub

Decode railroad **end-of-train (EOT)** and **head-of-train (HOT)** telemetry with a software-defined
radio, and follow passing trains in a web UI.

The device on the last car of a train (the "FRED") reports brake-pipe pressure, motion, marker light and
battery state to the locomotive on **457.9375 MHz**. The locomotive answers on **452.9375 MHz** with status
requests and emergency brake commands. fredhub decodes both, groups them into trains, estimates their speed and keeps a history of every unit it hears.

![Trains page (demo data)](docs/screenshots/trains.png)

## What's inside

- **fredd**: the decoder. Reads an SDR (RTL-SDR, Airspy and others through SoapySDR, rtl_tcp) or audio
  (an rtlsdr-airband UDP stream, WAV), decodes EOT and HOT frames and sends them out as JSON.
- **fredhub**: the web hub. Collects frames from one or more decoders, groups them into train passes and
  joins them with the ITC and DPU data into one record per train, and shows in plain words which trains are near, the
  trains that passed, locomotives, signals, receiver health and every message. Also serves a JSON API and Prometheus metrics.

Both run as Docker containers (amd64 and arm64).

![Train details page (demo data)](docs/screenshots/train.png)

## Hardware

| Goal | SDR |
|---|---|
| EOT only | any RTL-SDR dongle, or an existing rtlsdr-airband channel on 457.9375 MHz |
| HOT, or ITC (220 MHz PTC radio) | one RTL-SDR dongle for each |
| EOT + HOT together | an SDR that covers 5 MHz at once (Airspy Mini at 6 MS/s, Airspy R2 at 10 MS/s), or one RTL-SDR per channel; see [SDR setups](#sdr-setups) |

A 450–470 MHz antenna near the tracks is enough; a train is usually heard for a few minutes before and after it passes.

## Quick start

```sh
git clone <this repository> fredhub && cd fredhub
cp docker-compose.example.yml docker-compose.yml   # set your station name, the decoders to run and their dongles' serials
docker compose up -d --build
```

Open `http://<host>:8080`. The Receivers page shows if fredd receives; messages appear on Message log and trains on Live as they pass.

## Configuration

fredd is configured with environment variables (or the matching command-line options, see `fredd --help`).

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_INPUT` | `rtlsdr:index=0` | where the signal comes from (examples below) |
| `FREDD_OUTPUT` | `json:stdout` | where frames go: `json:udp:HOST:PORT`, `json:tcp:HOST:PORT`, `json:stdout` (comma-separated). In Docker, `json:stdout` writes every frame to the container log, which is a lot with ITC |
| `FREDD_STATION` | | your station name, shown in the hub |
| `FREDD_PROTOCOLS` | `eot` | `eot`, `hot` or `eot,hot`; empty for a dongle that only listens to `FREDD_DPU` or `FREDD_PROBE` channels; `itc` (alone) for the 220 MHz PTC radio |
| `FREDD_ITC_CHANNELS` | nine channels 220.1125–221.7625 MHz | ITC channels to decode, Hz (comma-separated) |
| `FREDD_ITC_GATE` | `true` | ITC: decode a channel only while it carries a signal (saves CPU); `false` decodes every sample |
| `FREDD_NAME` | | name of this fredd (its dongle's role, e.g. `eot`, `hot-dpu`), shown in the hub |
| `FREDD_ENABLED` | `true` | `false`: don't open the SDR; the container keeps running and shows as disabled in the hub |
| `FREDD_SAMPLE_RATE` | `960000` (`2400000` for `itc`) | SDR sample rate; the default suits an RTL-SDR. Use `6000000` for `eot,hot` on an Airspy Mini; for `itc` a multiple of 48000 |
| `FREDD_GAIN` | `auto` | tuner gain in dB |
| `FREDD_GAIN_ELEMENTS` | | per-stage gains for SoapySDR devices, e.g. `LNA=10,MIX=8,VGA=10` |
| `FREDD_PPM` | `0` | frequency correction |
| `FREDD_FREQ` / `FREDD_HOT_FREQ` | `457937500` / `452937500` | channel frequencies, Hz |
| `FREDD_CENTER` | automatic | SDR center frequency, Hz. fredd picks one that receives every enabled channel; set it only if you know what you are doing ([values](#sdr-setups)) |
| `FREDD_WATCHDOG_S` | `30` | exit (so the container restarts fredd) when the SDR stops answering for this long; `0` = off. A lost SoapyRemote stream is first reopened in-process (5, 10 … 60 s back-off, 10 tries) |
| `FREDD_RECORD_DIR` | | save the audio of every transmission heard as WAV files |
| `FREDD_RECORD_CHANNELS` | all | record only these channels, e.g. `dpu` or `eot,probe` |
| `FREDD_RECORD_MAX` | `200` | recordings kept per channel; the oldest are deleted |
| `FREDD_DPU` | | distributed power (DPU) channels to decode, Hz: any of `452925000,452950000,457925000,457950000` within the dongle's range; see below |
| `FREDD_PROBE` | | extra channels to survey for unknown traffic, Hz; see below |

Input examples:

```sh
FREDD_INPUT=rtlsdr:00000101                # RTL-SDR dongle by serial number (exact match, never an index)
FREDD_INPUT=rtlsdr:index=0                 # RTL-SDR dongle by position in the USB device list
FREDD_INPUT=rtltcp:192.0.2.10:1234         # rtl_tcp server
FREDD_INPUT=soapy:driver=airspy            # local Airspy via SoapySDR
FREDD_INPUT="soapy:driver=remote,remote=tcp://192.0.2.20:55132,remote:driver=airspy,remote:prot=tcp"   # SoapyRemote
FREDD_INPUT=udp:0.0.0.0:5555               # audio from an rtlsdr-airband udp_stream output (16 kHz)
FREDD_INPUT=wav:recording.wav              # a recording
```

### SDR setups

fredd can use one wideband SDR for everything, or one RTL-SDR dongle per channel. Both report to the
same hub, and they can be mixed (for example an Airspy for EOT and HOT plus an RTL-SDR for another band).

| | One wideband SDR | One RTL-SDR per channel |
|---|---|---|
| Hardware | Airspy Mini (6 MS/s) or Airspy R2 (10 MS/s) via SoapySDR | one dongle per role, about 1 MS/s each |
| fredd services | one, `FREDD_PROTOCOLS=eot,hot` | one per dongle (`fredd-eot`, `fredd-hot`, ...) |
| CPU | higher (6–10 MS/s in one process) | lower |
| Distributed power (`FREDD_DPU`) | all four channels in one fredd | split by band: 457 MHz on the EOT dongle, 452 MHz on the HOT dongle |
| Switching a role off | change `FREDD_PROTOCOLS` | `FREDD_ENABLED: "false"` on that service |

**One wideband SDR.** HOT (452.9375 MHz) and EOT (457.9375 MHz) are 5 MHz apart, so the SDR must receive
about 6 MHz at once; fredd tunes midway between them by itself. This is the commented `fredd` service in
`docker-compose.example.yml`:

```yaml
FREDD_INPUT: "soapy:driver=airspy"         # add ,serial=<hex serial> with several Airspys
FREDD_PROTOCOLS: "eot,hot"
FREDD_SAMPLE_RATE: "6000000"               # Airspy Mini; an Airspy R2 needs 10000000 (its other rate, 2.5 MS/s, is too narrow)
FREDD_GAIN_ELEMENTS: "LNA=10,MIX=8,VGA=10" # or FREDD_GAIN for one overall figure
FREDD_DPU: "457925000,452925000,457950000,452950000"
```

- If the Airspy shares a USB controller with other busy SDRs, add `bitpack=true` to the input
  (`soapy:driver=airspy,bitpack=true`): it sends 12-bit packed samples, a quarter less USB traffic.
- An SDR on another machine works through SoapyRemote
  (`soapy:driver=remote,remote=tcp://192.0.2.20:55132,remote:driver=airspy,remote:prot=tcp`). Plan for the
  network load: about 190 Mbit/s at 6 MS/s and 320 Mbit/s at 10 MS/s with 16-bit samples, half that with
  `remote:format=CS8`. A local SDR is simpler.

**One RTL-SDR per channel.** `docker-compose.example.yml` runs `fredd-eot` (EOT plus the 457 MHz
distributed-power channels), `fredd-hot` (HOT plus the 452 MHz ones) and `fredd-itc` (the 220 MHz PTC radio).
Enable as many as you have dongles for: put each dongle's serial number in `FREDD_INPUT`, and set
`FREDD_ENABLED: "false"` on the services you have no dongle for. fredd picks the center frequency and the
sample rate itself:

| Service | Receives (MHz) | Automatic center (Hz) | Automatic sample rate |
|---|---|---|---|
| `fredd-eot` | EOT 457.9375; DPU 457.925, 457.950 | `457737500` | `960000` |
| `fredd-hot` | HOT 452.9375; DPU 452.925, 452.950 | `452737500` | `960000` |
| `fredd-itc` | ITC 220.1125, 220.1375, 220.4125, 220.4375, 220.7125, 220.7375, 220.7625, 221.1125, 221.7625 | `221056250` | `2400000` |

With other channels the center can differ; fredd logs the one it uses at start. If the enabled channels do not
fit one SDR, fredd stops and the log says what to change. `FREDD_CENTER` overrides the automatic value.

- **Select dongles by serial number**: `FREDD_INPUT=rtlsdr:SERIAL` (or `rtlsdr:serial=SERIAL`) matches the
  serial exactly, also a purely numeric one such as `01`; it is never taken as a position. fredd logs every
  dongle it finds with its index and serial at start, and refuses to start if no dongle or more than one has
  that serial (many dongles ship as `00000001`: give each a unique one with `rtl_eeprom -d INDEX -s NEW` and
  replug). `rtlsdr:index=N` picks by position in the USB device list, which can change when dongles are
  added or replugged.
- `FREDD_PPM` takes whole numbers; TCXO dongles usually need `0`.

fredhub:

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_PASS_GAP` | `120` | seconds of silence that end a train pass |
| `FREDHUB_RETENTION_DAYS` | `365` | how long history is kept (`0` = forever) |
| `FREDHUB_TRAIN_GAP` | `15` | minutes between passes of one unit that still count as the same train |
| `FREDHUB_LAT` / `FREDHUB_LON` | | your antenna's position, decimal degrees: turns on the map and the nearest-track lookup |
| `FREDHUB_MAP` | `on` | `off` keeps the position on your host: no map tiles, no OpenStreetMap query |
| `FREDHUB_MAP_TILES` | `carto` with a key, else `osm` | default map background: `carto`, `osm` or `esri` (users can switch on the map) |
| `FREDHUB_CARTO_KEY` | | CARTO basemaps key (free at carto.com/basemaps/apikey); without it the CARTO background is not offered |
| `FREDHUB_TRACK_DISTANCE_M` | | distance to the track in metres for the speed estimate; by default the nearest main line from OpenStreetMap |
| `FREDHUB_SPEED_UNITS` | `mph,kmh` | units shown: any of `mph`, `kmh`, `ms` |
| `FREDHUB_STATION_LABEL` | `station` | name of the receiver's place on all pages, for example `Hilltop` ("12 miles from Hilltop"); with the default, the pages say "the receiver" |
| `FREDHUB_TIMEZONE` | | IANA zone the pages show times in (e.g. `America/Los_Angeles`); empty = each browser's own zone |
| `FREDHUB_TRACKS_RADIUS_M` | `25000` | search radius for railway lines around the station (the station's line is also fetched along its whole length, 2 km each side) |
| `FREDHUB_ITC_RETENTION_DAYS` | `90` | delete ITC packets, sightings, visits and wayside history older than this (locomotives and waysides are kept); `0` = keep forever |
| `FREDHUB_ITC_RAW_DAYS` | `7` | delete raw ITC CNTL, QSTAT and ACK packets, and wayside packets that changed no state (most of the traffic), older than this; `0` = as `FREDHUB_ITC_RETENTION_DAYS` |
| `FREDHUB_ITC_VISIT_GAP` | `10` | minutes: ITC sightings of a locomotive closer together than this are one visit |
| `FREDHUB_INGEST_TOKEN` | | turns on `POST /api/ingest` for [ITC beacons](#itc-base-station-beacons) from receivers that can't reach UDP 5550 (send `Authorization: Bearer TOKEN`); off when empty |
| `FREDHUB_OVERPASS_URL` | `https://overpass-api.de/api/interpreter` | Overpass API server for railway lines |

The hub receives frames on UDP port 5550 and serves the web UI, `/api/*`, `/metrics` and `/healthz` on port 8080.

### Pages

The pages use plain words, for readers who know nothing about radio or railroads. The technical names (EOT, HOT, DPU,
ITC) are in text boxes, in "Technical details" and on the technical pages. The menu (on a phone: a tab bar with Live,
Trains, Equipment, Signals and More):

- **Live**: the trains near now, with a sentence that tells where each train is and when it arrives, a map, a track
  diagram, and the trains that passed today. The map needs the EOT, HOT and ITC receivers; without one of them the page
  shows a table.
- **Trains**: one row for each train: time, direction, locomotives, speed and length, with filters, search and a CSV
  file. More columns (rear device, brake air pressure, front device, remote locomotives) are one click away.
  **Train details** shows one train with a chart of its movement and the evidence for each value.
- **Equipment**: the locomotives and rear devices heard, each with its trains.
- **Signals**: what each signal and switch of the line shows now, its history, and the trains that passed it.
- **Train-control radio**: the 220 MHz radio towers, channels and message rates.
- **Receivers**: each fredd instance (on or not, processing speed, lost data, processor use, radio settings), what is
  stored, the test channels, and which data the other pages show now.
- **Message log**: every stored EOT, HOT, DPU, ITC and test channel message, newest first, with filters; it can add new
  messages as they arrive (at most 10 rows a second).
- **What do these words mean?**: every word of the pages, with its technical name.

Data that needs a receiver that sends no report is left out rather than shown empty; past records keep what
was recorded. Times are shown in `FREDHUB_TIMEZONE` (else the browser's zone), and the receiver's place is named
by `FREDHUB_STATION_LABEL`. The theme follows the system or can be set to light or dark; the map follows it.

### Speed and the map

**Speed** comes from the waysides a train passes (ITC) and from the Doppler shift of the rear unit's carrier
(EOT): about 3 Hz per mph, flipping sign as the train passes closest to the antenna. The hub fits that step
using the distance to the track and shows a speed only when the fit is clear. Slow or stopped trains, or
trains whose closest approach was not heard, show no speed rather than a guess. A single frame that needed
error correction from a unit not heard otherwise is held back until a second frame confirms the unit; most
such frames are noise.

With `FREDHUB_LAT` / `FREDHUB_LON` set, the hub fetches the railway lines around you from OpenStreetMap
(Overpass API) once a month and caches them next to the database (`railways.json`). With line data imported
it also fetches the rail within 2 km of the station's line along its whole length (again when the line's
waysides change), so the map draws the line on the rail. The Live page's map shows them, and its header gives the
distance to the nearest main line (else the nearest track) and its name; the speed estimate uses that distance unless
`FREDHUB_TRACK_DISTANCE_M` is set. Backgrounds, each in a
light and a dark style: OpenStreetMap (dark is a colour-inverted version), Esri light/dark gray, and CARTO
Positron/Dark Matter. CARTO needs a free key (`FREDHUB_CARTO_KEY`); the key is visible in the browser's tile
requests, so restrict it to your hub's address in the CARTO dashboard. This sends your position (and your line's
wayside positions) to the Overpass server, and your browser loads map tiles for the area from the chosen tile service;
`FREDHUB_MAP=off` avoids both. The hub's own pages and `/api/config` show the position, so put the hub
behind access control if that matters.

## Output

Each decoded frame is one JSON line, for example:

```json
{"schema":1,"type":"eot","time":"2026-12-05T22:07:13.842Z","station":"my-station","freq_hz":457937500,
 "level_dbfs":-12.3,"bch_corrected":0,"eot":{"unit_addr":10690,"pressure_psig":66,"battery_cond":"ok",
 "battery_charge_pct":81,"arm_status":"normal","motion":false,"marker_light":false, ...}}
```

```json
{"schema":1,"type":"hot","time":"2026-12-05T22:07:12.950Z","station":"my-station","freq_hz":452937500,
 "level_dbfs":-9.8,"bch_corrected":0,"hot":{"unit_addr":10690,"command":"status_request", ...}}
```

### What the messages look like

Typical decodes and what they mean (fields abbreviated; values as fredd reports them):

| Protocol | Situation | Key fields | Shown in the hub |
|---|---|---|---|
| EOT | Train running normally | `pressure_psig: 90`, `motion: true`, `marker_light: true`, `battery_cond: "ok"`, `arm_status: "normal"` | 90 psi · moving · marker on · ok |
| EOT | Service brake application | `pressure_psig` drops from ~90 to ~70, then recovers | pressure dip in the pass graph |
| EOT | Emergency brake application | `pressure_psig` falls to `0` within a few frames while `motion: true`, then `motion: false` | 0 psi; the train stops |
| EOT | Parked train or unit not on a train | `pressure_psig: 0`, `motion: false` | 0 psi · not moving |
| EOT | Unit being armed to a locomotive | `message_type: 7`, `arm_status: "arming"`, then `"armed"` once `confirmation: true` | Arm: arming → armed |
| EOT | Weak battery | `battery_cond: "low"` or `"very_low"`, `battery_charge_pct: 31` | low · 31% (orange / red) |
| EOT | Unit that does not report a charge level | `battery_cond: "ok"`, `battery_charge_raw: 0` | ok |
| HOT | Status request to the rear unit (regular) | `command: "status_request"`, `command_code: 85` (`0x55`) | status request |
| HOT | Emergency brake command | `command: "emergency"`, `command_code: 170` (`0xAA`) | **EMERGENCY brake** (red) |
| HOT | Any other command code | `command: "unknown"`, `command_code: N` | unknown command 0xNN |

The EOT frame has no separate emergency flag: an emergency shows up as the brake-pipe pressure the unit
reports collapsing to 0 psi, often right after a HOT emergency command addressed to the same unit. A HOT
command's `unit_addr` is the address of the EOT unit it is sent to, so both appear under the same unit.
Every frame also carries `level_dbfs` (demodulated audio level) and `bch_corrected` (bit errors fixed by
the error correction). Frames from an SDR carry `freq_offset_hz`: how far the carrier was from the channel
frequency, i.e. SDR and transmitter frequency error plus Doppler shift (about 1.5 Hz per m/s), and
`rf_dbfs`: the RF level of the channel during the frame, which unlike `level_dbfs` falls with distance.

### Distributed power (DPU)

Trains with remote-controlled locomotives in the middle or at the rear use 452.925, 452.950, 457.925 or 457.950 MHz;
the lead and remote locomotives of one train share one channel. `FREDD_DPU` lists the channels to decode.

```json
{"schema":1,"type":"dpu","time":"2026-12-10T18:00:00.000Z","station":"my-station","freq_hz":457925000,
 "rf_dbfs":-31.2,"freq_offset_hz":140.0,"corrected":0,"raw":"3b1618c4...","dpu":{"role":"remote","kind":"status",
 "addr":"0304","train_key":"55","seq":5,"status":{"throttle":"N4","mode":"power","equalizing_psi":90.0,
 "brake_pipe_psi":89.5,"brake_cylinder_psi":0.0,"main_reservoir_psi":125, ...}}}
```

| `kind` | From | Content |
|---|---|---|
| `poll` | lead | asks for a status, every ~20 s when nothing changes |
| `command` | lead | throttle for the remotes (`throttle`), the lead's own mode (`lead_mode`), automatic brake reduction (`auto_brake_psi`) |
| `status` | remote | throttle in effect, mode, brake pipe, equalizing reservoir, brake cylinder and main reservoir pressures |

`addr` is a radio address, **not a road number**; `train_key` is the same for the lead and remote of one train. Values
named `*_raw` have an unverified meaning or unit. `corrected` counts words repaired to make both checksums
pass; a message that fails them is never sent. Only trains with one remote have been heard so far.

### ITC base station beacons

Base stations of the 220 MHz PTC radio network (ITC) broadcast their own position. The hub shows each one it is told
about on the map and sends out a ring from it per beacon. fredd with `FREDD_PROTOCOLS=itc` sends one per beacon, and so
can another receiver:

```json
{"schema":1,"type":"itc","time":"2026-12-10T18:00:00.000Z","station":"my-station","freq_hz":220137500,
 "itc":{"kind":"beacon","base_id":"aa0001","lat":45.5,"lon":-100.25,"channel":102,"local_channel":113,
        "util_raw":5,"rate_raw":1,"channels":[127,126]}}
```

`time`, `base_id` (six hex digits), `lat` and `lon` are required; `channel` is where it was heard. A beacon more than
a minute old, or one sent twice, makes no ring. Send messages to UDP port 5550, or one per request to
`POST /api/ingest` (needs `FREDHUB_INGEST_TOKEN`; takes ITC messages only). `scripts/itc-feed.py` makes these messages from the text log of
[OpenITC](https://github.com/SarahRoseLives/OpenITC)'s `monitor`, each line prefixed with a UTC timestamp:
`--follow` for a live log, `--post URL` for HTTP, else it replays one (`--speed 10` for ten times as fast).

### ITC packets

fredd sends every ITC packet with a good CRC as an `itc_packet` (and a beacon also as the `itc` message above, for
hubs before 0.10.0). The hub stores them in the table `itc_packets` for `FREDHUB_ITC_RETENTION_DAYS` and counts
them per link type in `/api/stats`; beacons update the base stations.

From the stored packets the hub builds locomotives (radio ID → road number), visits with the base handover and
waysides with their state history: see `docs/itc.md` ("Hub") for the tables and the `/api/itc/...` endpoints.
`fredhub --import-locos FILE` seeds the locomotive table from a TSV (`radio`, `address`).

```json
{"schema":1,"type":"itc_packet","time":"2026-12-10T18:00:00.412Z","stream_offset_s":812.5021,"station":"my-station",
 "name":"itc","channel_hz":220137500,"mode":"HR","link_type":2,"link_type_name":"beacon","len":27,
 "payload":"88aa0001...","tail":"","rs":[0,1,0],"rs_corrected":1,"sync_errors":0,"header_errors":0,
 "level_dbfs":-41.3,"freq_offset_hz":-12.4,
 "fields":{"kind":"beacon","base_id":{"v":"aa0001","c":"confirmed"},"lat":{"v":45.5,"c":"confirmed"}, ...}}
```

`time` is the start of the sync word. `mode` is `HR` (16 kbps) or `FR` (32 kbps). `payload` and `tail` are hex (the
tail is the 4 bytes before the CRC for types other than 0x01-0x05 and 0x70). `fields` is the parsed payload; every
field carries its confidence (`confirmed`, `probable`, `inferred`, `unknown`, see [docs/itc.md](docs/itc.md)). The
stats message of an ITC fredd adds `itc_packets`, `itc_crc_fail`, `itc_gate_duty`, `itc_channels` and
`itc_offset_hz`, the mean carrier offset of the last 64 beacons (the base stations are GPS-locked, so this is the
SDR's frequency error left after `FREDD_PPM`).

Every fredd stats message also carries, since 0.20.0, `cpu_pct` (CPU time of the fredd process per second, in %
of one core; Linux) and, for an SDR input, `sample_rate`, `gain_db` (null = auto) and `ppm`.

Stored frames, messages and packets: `GET /api/raw/{eot,hot,dpu,itc,probe}`, newest first, `limit` (100, at most
500) and `before` (the previous page's `next_before`); filters `since`/`until` (ms), `unit` and `pass` (EOT, HOT),
`train` (the id of a DPU train's first message) and `addr` (DPU), `type` (ITC link types, numbers or names such as
`cntl`, `wayside`), `channel` (MHz such as `220.1375`, Hz, or an ITC channel number) and `id` (a radio ID, WIU or
address in an ITC packet). The live socket sends stored ITC packets only when asked: `/api/live?topics=itc_packet`,
optionally with `type=` and `channel=` (as above), so a client gets only the packets it shows.

### Probe channels

`FREDD_PROBE` adds channels that fredd listens to for anything with EOT or HOT framing, to find out what
is sent there. Matches are sent as `"type":"probe"` with `probe_as` (`eot` or `hot`, the framing that
matched) and `inverted` (mark and space tones swapped). Their fields are decoded as if the frame were
EOT or HOT and may mean something else. The hub lists them on Receivers, on Message log ("Test channels") and at `/api/probe`.
With `FREDD_RECORD_DIR` and `FREDD_RECORD_CHANNELS=probe`, fredd also saves each transmission heard on
the probe channels as a WAV file.

The frame formats are described in [docs/design.md](docs/design.md); the train-position plan is in
[docs/positioning.md](docs/positioning.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).
The words of the web UI and the technical terms are explained in [docs/glossary.html](docs/glossary.html) (open it in a
browser). `node scripts/js/build-glossary.mjs` makes this file from the words of the pages.

## Legal

Receiving these transmissions is legal in many places, but laws differ. fredhub only receives.

## License

MIT. See [NOTICE.md](NOTICE.md) for credits.
