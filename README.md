# fredhub

Decode railroad **end-of-train (EOT)** and **head-of-train (HOT)** telemetry with a software-defined
radio, and follow passing trains in a web dashboard.

The device on the last car of a train (the "FRED") reports brake-pipe pressure, motion, marker light and
battery state to the locomotive on **457.9375 MHz**. The locomotive answers on **452.9375 MHz** with status
requests and emergency brake commands. fredhub decodes both, groups them into trains, estimates their speed and keeps a history of every unit it hears.

![Live page](docs/screenshots/live.png)

## What's inside

- **fredd**: the decoder. Reads an SDR (RTL-SDR, Airspy and others through SoapySDR, rtl_tcp) or audio
  (an rtlsdr-airband UDP stream, WAV), decodes EOT and HOT frames and sends them out as JSON.
- **fredhub**: the web hub. Collects frames from one or more decoders, groups them into train passes and
  shows a live feed, per-unit history and brake-pressure graphs. Also serves a JSON API and Prometheus metrics.

Both run as Docker containers (amd64 and arm64).

![Train pass](docs/screenshots/pass.png)

## Hardware

| Goal | SDR |
|---|---|
| EOT only | any RTL-SDR dongle, or an existing rtlsdr-airband channel on 457.9375 MHz |
| EOT + HOT together | an SDR that covers 5 MHz at once (Airspy Mini at 6 MS/s, Airspy R2 at 10 MS/s), or one RTL-SDR per channel; see [SDR setups](#sdr-setups) |

A 450–470 MHz antenna near the tracks is enough; a train is usually heard for a few minutes before and after it passes.

## Quick start

```sh
git clone <this repository> fredhub && cd fredhub
cp docker-compose.example.yml docker-compose.yml   # set your station name, SDR and gain
docker compose up -d --build
```

Open `http://<host>:8080`. The Decoders panel shows whether fredd is receiving; frames appear as trains pass.

## Configuration

fredd is configured with environment variables (or the matching command-line options, see `fredd --help`).

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_INPUT` | `rtlsdr:index=0` | where the signal comes from (examples below) |
| `FREDD_OUTPUT` | `json:stdout` | where frames go: `json:udp:HOST:PORT`, `json:tcp:HOST:PORT`, `json:stdout` (comma-separated) |
| `FREDD_STATION` | | your station name, shown in the hub |
| `FREDD_PROTOCOLS` | `eot` | `eot`, `hot` or `eot,hot`; empty for a dongle that only listens to `FREDD_DPU` or `FREDD_PROBE` channels; `itc` (alone) for the 220 MHz PTC radio |
| `FREDD_ITC_CHANNELS` | nine channels 220.1125–221.7625 MHz | ITC channels to decode, Hz (comma-separated) |
| `FREDD_ITC_GATE` | `true` | ITC: decode a channel only while it carries a signal (saves CPU); `false` decodes every sample |
| `FREDD_NAME` | | name of this fredd (its dongle's role, e.g. `eot`, `hot-dpu`), shown in the hub |
| `FREDD_ENABLED` | `true` | `false`: don't open the SDR; the container keeps running and shows as disabled in the hub |
| `FREDD_SAMPLE_RATE` | `960000` (`2400000` for `itc`) | SDR sample rate; use `6000000` for `eot,hot` on an Airspy; for `itc` a multiple of 48000 |
| `FREDD_GAIN` | `auto` | tuner gain in dB |
| `FREDD_GAIN_ELEMENTS` | | per-stage gains for SoapySDR devices, e.g. `LNA=10,MIX=8,VGA=10` |
| `FREDD_PPM` | `0` | frequency correction |
| `FREDD_FREQ` / `FREDD_HOT_FREQ` | `457937500` / `452937500` | channel frequencies, Hz |
| `FREDD_CENTER` | automatic (`221056250` for `itc`) | SDR centre frequency, Hz |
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
about 6 MHz at once; the centre defaults to midway between them. This is the commented `fredd` service in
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
distributed-power channels), `fredd-hot` (HOT plus the 452 MHz ones) and `fredd-itc` (the 220 MHz PTC radio,
one RTL-SDR at 2.4 MS/s for nine channels). Each service sets `FREDD_NAME` to its role and
`FREDD_INPUT` to its dongle. An RTL-SDR at 960 kS/s–1.536 MS/s covers about 1 MHz, enough for one channel
and its neighbours; the centre defaults to 200 kHz below the channel (or set `FREDD_CENTER`).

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
| `FREDHUB_STATION_LABEL` | `station` | name of the station on the map and the Live page |
| `FREDHUB_TIMEZONE` | | IANA zone the pages show times in (e.g. `America/Los_Angeles`); empty = each browser's own zone |
| `FREDHUB_TRACKS_RADIUS_M` | `25000` | search radius for railway lines |
| `FREDHUB_ITC_RETENTION_DAYS` | `90` | delete ITC packets, sightings, visits and wayside history older than this (locomotives and waysides are kept); `0` = keep forever |
| `FREDHUB_ITC_RAW_DAYS` | `7` | delete raw ITC CNTL, QSTAT and ACK packets, and wayside packets that changed no state (most of the traffic), older than this; `0` = as `FREDHUB_ITC_RETENTION_DAYS` |
| `FREDHUB_ITC_VISIT_GAP` | `10` | minutes: ITC sightings of a locomotive closer together than this are one visit |
| `FREDHUB_INGEST_TOKEN` | | turns on `POST /api/ingest` for [ITC beacons](#itc-base-station-beacons) from receivers that can't reach UDP 5550 (send `Authorization: Bearer TOKEN`); off when empty |
| `FREDHUB_OVERPASS_URL` | `https://overpass-api.de/api/interpreter` | Overpass API server for railway lines |

The hub receives frames on UDP port 5550 and serves the web UI, `/api/*`, `/metrics` and `/healthz` on port 8080.

### Pages

A sidebar leads to the **Dashboard** (summary tiles, the map, the last 24 hours of trains), **Trains**,
**EOT decodes** and **HOT decodes** (every unit pass with its bursts and frames, including RF level and
carrier offset), **Distributed power** (trains with remote-controlled locomotives), **Passes**, **Units** and **Decoders** (every figure each decoder reports, probe channels,
and a notice when a decoder goes silent). The theme follows the system or can be set to light or dark;
the map follows it.

### Trains, map and speed

The **Trains** page groups each unit's passes into one entry per stay in range (a train on a main line
can be heard for an hour or more) and sorts them into:

- **Trains**: EOT units heard moving, with the transmitters heard under that address. Besides the
  rear unit (8-frame bursts about once a minute), a second transmitter with short bursts and a carrier a
  few hundred Hz away is often heard; it is shown separately.
- **Locomotives polling**: HOT commands to an EOT that was never heard (the rear of the train is out of range).
- **Idle units**: EOT units that (almost) never report motion: parked trains, units not on a train.

A single frame that needed error correction from a unit not heard otherwise is held back until a second
frame confirms the unit; most such frames are noise.

**Speed** comes from the Doppler shift of the rear unit's carrier: about 3 Hz per mph, flipping sign as
the train passes closest to the antenna. The hub fits that step using the distance to the track and
shows a speed only when the fit is clear. Slow or stopped trains, or trains whose closest approach was
not heard, show no speed rather than a guess.

With `FREDHUB_LAT` / `FREDHUB_LON` set, the hub fetches the railway lines around you from OpenStreetMap
(Overpass API) once a month and caches them next to the database (`railways.json`). The dashboard map
shows them with the OpenRailwayMap overlay, the nearest track and its distance, which the speed estimate
then uses. Backgrounds, each in a light and a dark style: OpenStreetMap (dark is a colour-inverted
version), Esri light/dark gray, and CARTO Positron/Dark Matter. CARTO needs a free key
(`FREDHUB_CARTO_KEY`); the key is visible in the browser's tile requests, so restrict it to your hub's
address in the CARTO dashboard. This sends your position to the Overpass server, and your browser loads
map tiles for the area from the chosen tile service and openrailwaymap.org; `FREDHUB_MAP=off` avoids both. The
hub's own pages and `/api/config` show the position, so put the hub behind access control if that matters.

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

### Probe channels

`FREDD_PROBE` adds channels that fredd listens to for anything with EOT or HOT framing, to find out what
is sent there. Matches are sent as `"type":"probe"` with `probe_as` (`eot` or `hot`, the framing that
matched) and `inverted` (mark and space tones swapped). Their fields are decoded as if the frame were
EOT or HOT and may mean something else. The hub lists them under "Probe channels" and at `/api/probe`.
With `FREDD_RECORD_DIR` and `FREDD_RECORD_CHANNELS=probe`, fredd also saves each transmission heard on
the probe channels as a WAV file.

The frame formats are described in [docs/design.md](docs/design.md); the train-position plan is in
[docs/positioning.md](docs/positioning.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## Legal

Receiving these transmissions is legal in many places, but laws differ. fredhub only receives.

## License

MIT. See [NOTICE.md](NOTICE.md) for credits.
