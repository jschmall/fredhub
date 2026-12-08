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
| EOT + HOT together | an SDR that covers 5 MHz at once, e.g. an Airspy Mini at 6 MS/s, or one RTL-SDR per channel |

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
| `FREDD_INPUT` | `rtlsdr:0` | where the signal comes from (examples below) |
| `FREDD_OUTPUT` | `json:stdout` | where frames go: `json:udp:HOST:PORT`, `json:tcp:HOST:PORT`, `json:stdout` (comma-separated) |
| `FREDD_STATION` | | your station name, shown in the hub |
| `FREDD_PROTOCOLS` | `eot` | `eot`, `hot` or `eot,hot`; empty for a dongle that only listens to `FREDD_PROBE` channels |
| `FREDD_NAME` | | name of this fredd (its dongle's role, e.g. `eot`, `hot-dpu`), shown in the hub |
| `FREDD_ENABLED` | `true` | `false`: don't open the SDR; the container keeps running and shows as disabled in the hub |
| `FREDD_SAMPLE_RATE` | `960000` | SDR sample rate; use `6000000` for `eot,hot` on an Airspy |
| `FREDD_GAIN` | `auto` | tuner gain in dB |
| `FREDD_GAIN_ELEMENTS` | | per-stage gains for SoapySDR devices, e.g. `LNA=10,MIX=8,VGA=10` |
| `FREDD_PPM` | `0` | frequency correction |
| `FREDD_FREQ` / `FREDD_HOT_FREQ` | `457937500` / `452937500` | channel frequencies, Hz |
| `FREDD_CENTER` | automatic | SDR centre frequency, Hz |
| `FREDD_RECORD_DIR` | | save the audio of every transmission heard as WAV files |
| `FREDD_RECORD_CHANNELS` | all | record only these channels, e.g. `probe` or `eot,probe` |
| `FREDD_RECORD_MAX` | `200` | recordings kept per channel; the oldest are deleted |
| `FREDD_PROBE` | | extra channels to survey, Hz, e.g. `457925000,452925000` (distributed power); see below |

Input examples:

```sh
FREDD_INPUT=rtlsdr:0                       # first RTL-SDR dongle (index or serial number)
FREDD_INPUT=rtltcp:192.0.2.10:1234         # rtl_tcp server
FREDD_INPUT=soapy:driver=airspy            # local Airspy via SoapySDR
FREDD_INPUT="soapy:driver=remote,remote=tcp://192.0.2.20:55132,remote:driver=airspy,remote:prot=tcp"   # SoapyRemote
FREDD_INPUT=udp:0.0.0.0:5555               # audio from an rtlsdr-airband udp_stream output (16 kHz)
FREDD_INPUT=wav:recording.wav              # a recording
```

### One dongle per role

`docker-compose.example.yml` runs one fredd per RTL-SDR dongle: `fredd-eot` (EOT plus the 457 MHz
distributed-power channels), `fredd-hot` (HOT plus the 452 MHz ones) and `fredd-itc`, a placeholder for the
220 MHz PTC radio that stays off until fredd can decode it. Each sets `FREDD_INPUT` to its dongle's serial
number and `FREDD_NAME` to its role. Set `FREDD_ENABLED: "false"` to switch a dongle off without removing its
service. With one wideband SDR (an Airspy at 6 MS/s) a single fredd with `FREDD_PROTOCOLS=eot,hot` does the
same; the example file has that variant commented out.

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
| `FREDHUB_TRACKS_RADIUS_M` | `25000` | search radius for railway lines |
| `FREDHUB_OVERPASS_URL` | `https://overpass-api.de/api/interpreter` | Overpass API server for railway lines |

The hub receives frames on UDP port 5550 and serves the web UI, `/api/*`, `/metrics` and `/healthz` on port 8080.

### Pages

A sidebar leads to the **Dashboard** (summary tiles, the map, the last 24 hours of trains), **Trains**,
**EOT decodes** and **HOT decodes** (every unit pass with its bursts and frames, including RF level and
carrier offset), **Passes**, **Units** and **Decoders** (every figure each decoder reports, probe channels,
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

### Probe channels

`FREDD_PROBE` adds channels that fredd listens to for anything with EOT or HOT framing, to find out what
is sent there. The first use is distributed power (DPU, mid-train locomotives), on 452.9250/457.9250 and
452.9500/457.9500 MHz next to HOT and EOT. Matches are sent as `"type":"probe"` with `probe_as` (`eot` or `hot`, the framing that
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
