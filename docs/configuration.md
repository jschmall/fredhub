# Configuration

There are three places for settings:

| Place | Settings |
|---|---|
| The page [Setup](#the-page-setup) | Position, name, time zone, map, speed units |
| The file `.env` next to `docker-compose.yml` | The [usual settings](#the-file-env) of the example stack |
| `docker-compose.yml` | All settings on this page |

## The file .env

[docker-compose.example.yml](../docker-compose.example.yml) reads these names from `.env`. [.env.example](../.env.example) has all of them, for one EOT dongle.
They are not settings of fredd or fredhub: the compose file gives their values to the right container. After a change, run `docker compose up -d`.

| Name | Without it | Sets |
|---|---|---|
| `FREDHUB_VERSION` | The version of the compose file | The version of both images: see [update](install.md#update) |
| `FREDD_EOT_ENABLED`, `FREDD_HOT_ENABLED`, `FREDD_ITC_ENABLED` | `true` | `FREDD_ENABLED` of the service |
| `FREDD_EOT_INPUT`, `FREDD_HOT_INPUT`, `FREDD_ITC_INPUT` | `rtlsdr:00000101`, `rtlsdr:00000102`, `rtlsdr:00000103` | `FREDD_INPUT` of the service |
| `FREDD_GAIN` | `auto` | `FREDD_GAIN` of all receivers |
| `FREDD_ITC_PPM` | `0` | `FREDD_PPM` of `fredd-itc` |
| `FREDD_STATION` | `my-station` | `FREDD_STATION` of all receivers |
| `FREDHUB_PORT` | `8080` | The port of the web page on your computer |
| `FREDHUB_LIVE_DISTANCE_MI` | `15` | `FREDHUB_LIVE_DISTANCE_MI` |
| `FREDHUB_MQTT` | | [`FREDHUB_MQTT`](#mqtt-and-home-assistant) of the hub |
| `FREDHUB_MQTT_USER`, `FREDHUB_MQTT_PASSWORD` | | The same names of the hub, and `FREDD_MQTT_USER` and `FREDD_MQTT_PASSWORD` of all receivers |

A compose file from version 0.38.1 or older reads only `FREDHUB_VERSION` and `FREDHUB_LIVE_DISTANCE_MI`. One from version 0.39.0 does not read
the `FREDHUB_MQTT` names. Add them to `environment` of the service `fredhub`, as in the example file.
One from version 0.40.0 does not give the user name and the password to the receivers. Add the two `FREDD_MQTT` lines to `x-fredd-env`.

## The compose file

Set the variables below as environment variables in `docker-compose.yml`, then run `docker compose up -d`. Each one is also a
command-line option: `FREDD_GAIN` is `--gain`, `FREDHUB_DB` is `--db`. `fredd --help` and `fredhub --help` list them.
An empty default means "not set". For on/off settings of fredd, `true`, `1`, `on` and `yes` are the same, and so are
`false`, `0`, `off` and `no`.

## fredd (the decoder)

### Input and output

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_INPUT` | `rtlsdr:index=0` | Where the signal comes from: see [inputs](#inputs) |
| `FREDD_OUTPUT` | `json:stdout` | Where the messages go: `json:udp:HOST:PORT`, `json:tcp:HOST:PORT`, `json:stdout`, or [`mqtt:HOST:PORT`](use-the-data.md#mqtt). More than one: separate them with commas. The example file uses `json:udp:fredhub:5550`. In Docker, `json:stdout` writes each message to the container log, which is a lot with ITC |
| `FREDD_MQTT_USER`, `FREDD_MQTT_PASSWORD` | | User name and password for the broker of an `mqtt:` output. Empty: none |
| `FREDD_MQTT_TOPIC` | `fredd` | Start of the MQTT topics. fredd adds the type of the message, for example `fredd/eot` |
| `FREDD_HTTP` | | Address of a [web port](use-the-data.md#the-web-port-of-fredd) for metrics, health and the latest messages, for example `0.0.0.0:8081`. Empty: off. When it is on, `FREDD_OUTPUT` can be empty. It has no password |
| `FREDD_STATION` | | Your station name, in each message |
| `FREDD_NAME` | | Name of this fredd (the role of its dongle, for example `eot` or `hot-dpu`), in each message |
| `FREDD_ENABLED` | `true` | `false`: do not open the SDR. The container keeps running and shows as "Disabled" |

### Channels

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_PROTOCOLS` | `eot` | `eot`, `hot` or `eot,hot`; `itc` alone for the 220 MHz radio; empty for a dongle with only `FREDD_DPU` or `FREDD_PROBE` channels |
| `FREDD_DPU` | | DPU channels to decode, Hz: any of `452925000,452950000,457925000,457950000` that the SDR can reach. For an audio input, give the one channel that it carries |
| `FREDD_FREQ` | `457937500` | EOT channel, Hz |
| `FREDD_HOT_FREQ` | `452937500` | HOT channel, Hz |
| `FREDD_ITC_CHANNELS` | `220112500,220137500,220412500,220437500,220712500,220737500,220762500,221112500,221762500` | ITC channels to decode, Hz. All must fit in the sample rate |
| `FREDD_ITC_ADD_CHANNELS` | `false` (the example compose file sets `true`) | `true`: also decode the ITC channels that the radio towers name in their ID messages, if the SDR receives them without a new center. At most 16. fredd finds them again after each start, in about a minute |
| `FREDD_ITC_GATE` | `true` | Decode an ITC channel only while it carries a signal. This saves processor time. `false` decodes all samples |
| `FREDD_PROBE` | | Test channels, Hz: look for EOT or HOT frames on other frequencies. See [messages](technical/messages.md#probe-channels). SDR inputs only |

### Radio

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_GAIN` | `auto` | Tuner gain in dB, for example `40.2`, or `auto`. `0` is the lowest gain and not automatic. The tuner uses the nearest gain that it has |
| `FREDD_GAIN_ELEMENTS` | | Gain of each stage for SoapySDR devices, for example `LNA=10,MIX=8,VGA=10`. Applied after `FREDD_GAIN` |
| `FREDD_PPM` | `0` | Frequency correction, whole ppm. See [frequency error](install.md#frequency-error-itc) |
| `FREDD_SAMPLE_RATE` | `960000`; `2400000` for `itc` | SDR sample rate. The default is for an RTL-SDR. Airspy Mini: `6000000`, Airspy R2: `10000000`. For `itc`: a multiple of 48000 |
| `FREDD_CENTER` | automatic | SDR center frequency, Hz. fredd selects one that receives all enabled channels: see the [values](install.md#rtl-sdr-dongles). Usually leave it out |
| `FREDD_UDP_RATE` | `16000` | Sample rate of the audio of a `udp:` input. rtl_airband sends 16000 |

### Recordings

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_RECORD_DIR` | | Save the audio of each transmission as a WAV file in this folder. SDR inputs only; not for ITC. Mount a volume for it |
| `FREDD_RECORD_CHANNELS` | all | Record only these channels: names or the start of names, for example `dpu`, `eot,probe` or `probe-457925000` |
| `FREDD_RECORD_THRESHOLD` | `10` | Level above the background noise that starts a recording, dB |
| `FREDD_RECORD_MAX` | `200` | Recordings to keep for each channel. fredd deletes the oldest |

### Error correction and supervision

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_MAX_SYNC_ERRORS` | `1` | Bit errors to accept in the 17-bit start word of a frame |
| `FREDD_MAX_BCH_ERRORS` | `1` | Bit errors to correct in an EOT frame (0-2). A higher value finds weaker frames, but also more false ones |
| `FREDD_HOT_MAX_BCH_ERRORS` | `3` | Bit errors to correct in a HOT frame (0-3) |
| `FREDD_STATS_INTERVAL` | `60` | Seconds between two status reports to the log, the status file and the hub. Keep it below 300: the pages count a receiver without a report for 5 minutes as off. `0` stops the reports, and then the hub shows no receiver and the container is "unhealthy" |
| `FREDD_STATUS_FILE` | none; `/run/fredd/status.json` in the image | File with the last report, for the health check of the container |
| `FREDD_WATCHDOG_S` | `30` | Exit when the decoder makes no progress for this number of seconds; the container then starts fredd again. `0` = off. Not for `wav:` and `stdin:` |

If a SoapySDR stream stops, fredd first opens it again without an exit. It tries after 5, 10, 20, 40 and then 60 seconds, at most 10 times.

### Inputs

```sh
FREDD_INPUT=rtlsdr:EOT1                    # RTL-SDR dongle by serial number (full match); rtlsdr:serial=EOT1 is the same
FREDD_INPUT=rtlsdr:index=0                 # RTL-SDR dongle by position in the USB list
FREDD_INPUT=rtltcp:192.0.2.10:1234         # rtl_tcp server
FREDD_INPUT=soapy:driver=airspy            # Airspy through SoapySDR
FREDD_INPUT="soapy:driver=remote,remote=tcp://192.0.2.20:55132,remote:driver=airspy,remote:prot=tcp"   # SoapyRemote
FREDD_INPUT=udp:0.0.0.0:5555               # audio from an rtl_airband udp_stream output (32-bit float, mono)
FREDD_INPUT=wav:recording.wav              # audio recording
FREDD_INPUT=stdin:48000:s16                # raw audio from a pipe: rate, then s16 (default) or f32
FREDD_INPUT=iqfile:capture.iq:cs16         # raw IQ recording at FREDD_SAMPLE_RATE: cu8 (default) or cs16
```

ITC needs an IQ input: `rtlsdr`, `rtltcp`, `soapy` or `iqfile`.

## fredhub (the hub)

### Station and pages

You can also save these settings on the page **Setup** (`#/setup`), without a change to the compose file. See
[The page Setup](#the-page-setup).

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_LAT`, `FREDHUB_LON` | | Position of your antenna, decimal degrees. Set both. Necessary for the map, the nearest track, and arrival times. See [privacy](#map-and-privacy) |
| `FREDHUB_STATION_LABEL` | `station` | Name of the receiver's place on the pages, for example `Hilltop` ("12 miles from Hilltop"). With the default, the pages say "the receiver" |
| `FREDHUB_TIMEZONE` | | Time zone of the pages, for example `America/Los_Angeles`. Empty: the zone of each browser |
| `FREDHUB_SPEED_UNITS` | `mph,kmh` | Units of speed: any of `mph`, `kmh`, `ms` |

### Trains

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_PASS_GAP` | `120` | Seconds without a message that end a pass (a group of messages from one EOT device) |
| `FREDHUB_TRAIN_GAP` | `15` | Minutes: passes of one device that are closer together are the same train |
| `FREDHUB_TRACK_DISTANCE_M` | | Distance from the antenna to the track, meters, for the Doppler speed. Empty: the main lines of OpenStreetMap near you. Leave it empty when trains use more than one line near you: one distance is wrong for the others |
| `FREDHUB_LIVE_DISTANCE_MI` | `15` | Miles (1-100): Live shows a train that comes nearer from this distance on, for example `30`. The track diagram has the same range. It needs [rail information](pages.md) for your line. Without that, Live shows a train that is 20 minutes away or less |
| `FREDHUB_ITC_VISIT_GAP` | `10` | Minutes: ITC messages of one locomotive that are closer together are one visit |

### Map

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_MAP` | `on` | `off`: no map, and no request to other servers |
| `FREDHUB_MAP_TILES` | `carto` with a key, else `osm` | First map background: `carto`, `osm` or `esri`. Each user can change it on the map |
| `FREDHUB_CARTO_KEY` | | Key for CARTO maps (free at carto.com/basemaps/apikey). Without it, CARTO is not available. Browsers can see this key: restrict it to the address of your hub in the CARTO dashboard |
| `FREDHUB_TRACKS_RADIUS_M` | `25000` | Search radius for rail lines, rail crossings and mile markers around the station, meters (1000-100000). With line data, fredhub also gets the rail, the crossings and the mile markers within 2 km of your line, for its full length |
| `FREDHUB_OVERPASS_URL` | `https://overpass-api.de/api/interpreter` | Server for the rail lines (Overpass API) |
| `FREDHUB_CROSSINGS_URL` | `https://data.transportation.gov/resource/m2f8-22s6.json` | Server for the rail crossings: the crossing inventory of the Federal Railroad Administration |
| `FREDHUB_MILEPOSTS_URL` | `https://services.arcgis.com/xOi1kZaI0eWDREZv/arcgis/rest/services/NTAD_Rail_Mileposts/FeatureServer/0` | Server for the mile markers: the milepost file of the Federal Railroad Administration (an ArcGIS layer) |

### Network

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_ALLOWED_HOSTS` | | Names under which people open fredhub, separated with commas, for example `fredhub.example.com,fredhub`. fredhub then refuses all other names (answer 421). This stops a web site that points its own name at the address of your hub. IP addresses and `localhost` always work. Empty: all names. Include the names that other programs use, such as Prometheus |

Behind a proxy, let the proxy keep the header `Host` or send `X-Forwarded-Host`, or put the public name in `FREDHUB_ALLOWED_HOSTS`. Else the pages
do not get live messages. fredhub accepts 512 connections at a time, and closes a connection without data after 5 minutes.

### MQTT and Home Assistant

The hub sends the trains to an MQTT broker. [Use the data elsewhere](use-the-data.md#mqtt-and-home-assistant) shows the topics and the sensors.

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_MQTT` | | Your broker: `HOST` or `HOST:PORT`, for example `192.0.2.40`. Without a port: 1883. Empty: off |
| `FREDHUB_MQTT_USER`, `FREDHUB_MQTT_PASSWORD` | | User name and password for the broker. Empty: none |
| `FREDHUB_MQTT_TOPIC` | `fredhub` | Start of the topics. If two hubs use one broker, give each hub a different value |
| `FREDHUB_MQTT_DISCOVERY` | `homeassistant` | The discovery prefix of Home Assistant. `off`: no message for Home Assistant |

There is no TLS. The password and the messages go over the network without encryption. Use a broker in your own network.

### Storage

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_RETENTION_DAYS` | `365` | Days to keep trains and EOT, HOT, DPU and test channel messages. `0` = always |
| `FREDHUB_ITC_RETENTION_DAYS` | `90` | Days to keep ITC packets, locomotive visits and signal history. Locomotives and signal sites stay. `0` = always |
| `FREDHUB_ITC_RAW_DAYS` | `7` | Days to keep the ITC packets that are most of the traffic (CNTL, QSTAT, ACK, and signal messages without a change). `0` = the same as `FREDHUB_ITC_RETENTION_DAYS` |
| `FREDHUB_DB` | `fredhub.sqlite`; `/data/fredhub.sqlite` in the image | Database file |

With ITC at a busy site (1.2 million packets a day), the defaults need about 1.2 GB. EOT, HOT and DPU need much less.

### Network

| Variable | Default | Meaning |
|---|---|---|
| `FREDHUB_HTTP` | `0.0.0.0:8080` | Address of the web page, `/api/*`, `/metrics` and `/healthz`. To change the port on your computer, set `FREDHUB_PORT` in `.env` instead |
| `FREDHUB_UDP` | `0.0.0.0:5550` | Address that receives the messages of fredd |
| `FREDHUB_INGEST_TOKEN` | | Secret word that turns on `POST /api/ingest` ([ITC beacons](technical/messages.md#itc-base-station-beacons) over HTTP) and the [imports](line-data.md#import) over HTTP. Empty: they are off |

### Commands

These options do one task and exit. The import options are explained in [line-data.md](line-data.md#import).

| Option | Meaning |
|---|---|
| `--import-waysides FILE` | Import signal sites |
| `--import-lines FILE` | Import lines |
| `--import-pack FILE` | Import a [data pack](line-data.md#data-packs) |
| `--remove-pack RAILROAD:LINE` | Remove a data pack |
| `--import-locos FILE` | Import locomotive numbers |
| `--healthcheck` | Exit with 0 if the running hub answers |

On a command line, write a negative position with an equal sign: `--lon=-100.0`.

## The page Setup

The page `#/setup` saves the position, `FREDHUB_STATION_LABEL`, `FREDHUB_TIMEZONE`, `FREDHUB_MAP` and `FREDHUB_SPEED_UNITS` in the
database. It cannot change other settings.

- **Which value applies:** first the value of the compose file (or the command line), then the saved value, then the default. The page
  shows a value of the compose file, but cannot change it. An empty value in the compose file (`FREDHUB_LAT: ""`) counts as not set.
- **The setup code:** the page asks for it before it saves. fredhub makes the code at its first start and writes it to the log at each
  start: `docker compose logs fredhub | grep "setup code"`. Each person who can read this log can save settings. A code works for one
  save. Then fredhub makes a new one: use the newest line of the log.
- **After a save**, fredhub restarts itself. The container continues to run. Messages that arrive in these seconds are lost.
- **A new position** applies to new trains and to the trains of the last 24 hours. Older trains keep the values that they have.
  fredhub does not calculate them again: a part of their signal data can be deleted already, and the old position can be correct for them.
- fredhub ignores a saved value that is not valid, uses the default, and writes this to the log.
- The code and the settings go over the network without encryption, unless a proxy adds HTTPS.

## Map and privacy

- With a position and `FREDHUB_MAP=on`, the hub sends your position (and the positions of the signal sites of your line) to the
  Overpass server. It does this once a month, and again when your line data changes. The answer stays in
  `railways.json`, next to the database.
- In the same way, the hub gets the rail crossings from a server of the U.S. government (`data.transportation.gov`). It sends areas with rounded
  corners, not your position: a box with sides of about 60 km around you, and small boxes along your line. The answer stays in `crossings.json`.
- It sends the same areas to get the mile markers. That data is from the U.S. Department of Transportation, on a server of Esri
  (`services.arcgis.com`). The answer stays in `mileposts.json`.
- Each browser loads map images of your area from OpenStreetMap, OpenRailwayMap, Esri or CARTO.
- The page **What can I hear?** sends a position to the rail map of the U.S. Department of Transportation (on a server of Esri).
  The browser sends it, and only when you select a button. If you write a ZIP code, the browser sends that to the U.S. Census Bureau first.
  If you write an address, the browser sends it to your hub, and the hub sends it to the Census Bureau. The hub does not store the address or write it to the log.
- `FREDHUB_MAP=off` stops all of this. Then set `FREDHUB_TRACK_DISTANCE_M`, or there is no Doppler speed.
- The page **Setup** asks for your choice about the map before it saves a position. A saved position never turns the map on.
- The pages and `/api/config` show your position to each visitor, also with the map off. fredhub has no login: use a proxy with a
  password if other people can reach it.
