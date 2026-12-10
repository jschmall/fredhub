# Train positions: plan and signal survey

Status: research and plan (2026-12). Nothing here is implemented yet beyond the Doppler speed fit in the hub
(see [design.md](design.md#fredhub-web-hub), Speed and Tracks). This document is also the brief for a separate
survey/decoding effort on other receivers, so it is written to stand on its own.

## Goal

Show where each train is on the hub map, live, with an honest uncertainty. Today the hub knows when a unit
is heard, its carrier offset (`freq_offset_hz`) and RF level (`rf_dbfs`) per frame, and the railway lines
around the station from OpenStreetMap. It has no bearing and no GPS.

## Part 1: single-station Doppler (EOT/HOT only)

Inputs per burst: time, median carrier offset, RF level. The OSM line geometry is cached in `railways.json`.

| Stage | Work | Map shows |
|---|---|---|
| **A. Fit along the real track** | Replace the straight-track model with a fit along the OSM polyline: time of closest approach, speed, direction, which line. Remove the slow drift that all EOT units share (seen as ±25 Hz common-mode, absent on HOT) using other units heard at the same time. | Nothing new; better speeds, also on curves |
| **B. Estimated positions** | Position(t) = closest point + v·(t − t0) along the line; uncertainty grows since the last burst. If the front transmitter (HOT, or the second transmitter on the EOT address) is also fitted, the difference of the two closest-approach times × v is the train length: draw head to rear. | Moving marker per train with an uncertainty band; fades when unheard |
| **C. Range from RF level** | Calibrate `rf_dbfs` against distance with trains fitted in A. | Slow or stopped trains as a highlighted stretch of line |

Expected quality: speed about ±2–4 mph (per-burst scatter 3–6 Hz, 1.53 Hz per m/s at 458 MHz); position from
a few hundred metres to over a kilometre, worse between bursts (about one per minute). Slow or stopped trains
get no Doppler fix; parallel tracks cannot be told apart. No fast clear pass has been recorded yet, so the
fit has no real-world validation.

Two receivers on one antenna (for example one RTL-SDR for EOT and one for HOT) do not improve positions: they
see the same geometry. A second **site** hearing the same units would (two independent Doppler curves plus
two RF levels); the hub already accepts several decoders.

## Part 2: other railroad signals

| System | Band | Location content | Precision | Status |
|---|---|---|---|---|
| **PTC radio (ITC / ITCnet)** | 220–222 MHz | Wayside status (signals, switches) every ≤ 4 s; base beacons with their own GPS position; locomotive ↔ back-office traffic | Signal block (1–3 mi) from wayside status; GPS grade if locomotive position reports are readable (unconfirmed) | Radio layer publicly reverse-engineered; most promising |
| **Defect detectors** | AAR VHF voice channels (160–162 MHz) | Synthesized voice: milepost, axle count, often speed, defect / no defect | Exact point at one moment, plus speed and length | Proven railfan method; needs speech-to-text; detectors are 20–30 mi apart |
| **ATCS** | 896–902 / 935–941 MHz | Code line: track occupancy, signal states | Signal block | Largely retired: traffic moving to ITC, 900 MHz channels being cleared. Check locally before investing |
| Crew voice | AAR VHF | "clear signal at milepost …", track warrants | Irregular | Possible add-on to the detector work; unstructured |
| DPU / RLC | 452/457 MHz | Locomotive control only | none | No position content (DPU can tie locomotives of one train together) |
| AEI car tags | 915 MHz passive RFID | Car IDs at reader sites | Reader site only | Not receivable at range |
| Cellular / satellite locomotive telemetry | carrier networks | GPS | exact | Not receivable |

### ITC (220 MHz PTC radio): known protocol facts

Sources: the public FRA report *PTC Communications: Cybersecurity Technology Review and Concept of Operations*
(DOT/FRA/ORD-23/39, 2023), the FRA-hosted ITC radio specifications, the Shift5 talk at GNU Radio Conference 2022,
and the reverse-engineering notes of the OpenITC project. **OpenITC is GPL-2.0: fredhub (MIT) may use it as a
tool for analysis and may reimplement the documented facts, but must not copy its code**, the same rule as for
PyEOT.

- Channels: 25 kHz raster, centre = 217.5875 MHz + n × 25 kHz. Base transmit around 220.1–221.0 MHz, mobile
  (locomotive, wayside) around 221.1–222.0 MHz (1 MHz pairing). Channel 102 (220.1375 MHz) is the common
  channel where bases beacon and announce their local channel.
- Modulation: π/4-DQPSK, 8 ksym/s (half rate) or 16 ksym/s (full rate) in 25 kHz.
- Sync: 64-bit unique word `f337eeb637660672` (hex, MSB first).
- Header: 48 coded bits, K=7 rate-1/2 convolutional code → 24 bits (length 9, mode 4, type 8, 3-bit check).
- Data: block de-interleave → RS(16,12) over GF(2^8) (poly 0x11d, fcr 0) → CRC-16/ARC → payload.
- Link types: 0x01 QSTAT, 0x02 base beacon (24-bit radio ID, lat/lon = raw / 600000, local channel, channel
  list), 0x03 ACK, 0x04 ACQ (a locomotive acquiring a base), 0x05 CNTL (slot allocation), 0x06 TIME (UTC),
  0x07 unknown, 0x33/0x34 wayside status (periodic / on request), 0x70 unicast (EMP application traffic).
- Application layer: EMP (AAR S-9354) messages, header with message type (16 bit), an encryption flag and a
  data-integrity flag (none / CRC-32 / HMAC). Wayside status = EMP 5100/5101: WIU ID in the clear, device status
  array, CRC, HMAC. Per-WIU bit layouts are configured per site, not standardized.
- Security: integrity (HMAC), not secrecy, per the FRA report; only crew login was flagged as needing
  confidentiality. Whether locomotive position messages travel in the clear is **not confirmed** by anyone
  publicly.

How ITC could place trains:

1. **Wayside status → block occupancy.** A signal dropping to stop behind a train means the train entered the
   next block. Learn each WIU's bit layout by correlating changes with EOT/HOT passes heard by fredhub. Base
   beacons give base positions; WIU positions come from correlating with OSM signals (`railway=signal`) and
   timing.
2. **ACQ (0x04).** A locomotive radio ID with a timestamp as the train enters a base's territory: coarse
   position, and a key to link a locomotive to the EOT unit heard at the same time.
3. **Locomotive traffic (0x70).** If position reports are unencrypted: GPS positions and locomotive IDs.
   Needs EMP message identification from captures; first check the encryption flag.

### Defect detectors: pipeline

Road channel audio (VHF receiver on the shared antenna) → voice activity → local speech-to-text (for example a
small Whisper model) → parse "milepost / axles / speed / defect" → map the milepost with OSM
`railway=milestone` nodes (`railway:position`) or a configured detector position → anchor event for the
train heard at that time (time and point exact, speed and axle count as cross-checks for the Doppler fit).

## Part 3: survey (first step, no fredhub code needed)

Answers which of the above exist at a site. Run on spare receivers sharing the site antenna. A multiband
scanner antenna (VHF 150–175 MHz, 220 MHz and UHF up to 900+ MHz) covers every band in this survey; if a
band sits at the edge of the antenna's rated range (220 MHz and 935 MHz often do), expect some loss there and
read a quiet band as "weak or absent" rather than "absent". About 24 h, ideally covering several trains that
fredhub also logs, so events can be correlated by UTC time.

1. **ITC, live decode:** an RTL-SDR at 2.4 MS/s centred near 221.05 MHz covers the whole 220.1–222.0 MHz
   band. Run OpenITC `monitor` (whole band) and keep its text output with UTC timestamps. Count per link type
   and channel; list base beacons (radio ID, channel) and WIU IDs heard.
2. **ITC, IQ for offline work:** a second receiver records squelched narrowband IQ (SigMF, ≥ 48 kS/s per
   25 kHz channel, UTC ms timestamps in file names) on the busiest channels found in step 1: at least the
   common channel 220.1375, the local base channel, and its paired mobile channel (+1 MHz). A 1 Hz power log
   over 219.5–222.5 MHz shows where traffic is.
3. **0x70 traffic:** from the captures, extract unicast payloads; record EMP header fields (message type,
   encryption flag, integrity flag) and payload lengths per source radio ID. The key question: are
   locomotive-originated messages flagged as encrypted, and do payloads look random (entropy) or structured?
4. **ATCS:** a 10-minute power scan of 896–902 and 935–941 MHz at a busy time. Any 12.5 kHz FSK bursts → note
   frequencies.
5. **Detectors:** find the road channel (AAR VHF 160.2–161.6 MHz) with detector announcements; record a few
   clips with times.

Report back: per-system yes/no, channel list, sample decodes (no keys exist to leak; still keep raw captures off
public repos), and the times of trains seen, for correlation against the hub's `/api/trains`.

## Order of work after the survey

1. Doppler stages A + B (independent of the survey; experimental label until a real fast pass validates them).
2. ITC wayside status and ACQ in fredd (clean-room, new protocol module beside EOT/HOT; JSON frame type `itc`),
   block occupancy on the hub map.
3. Locomotive messages, only if the survey shows them readable.
4. Detector anchors, if the survey hears detectors in range.
5. Hub fusion per train: GPS > detector > block occupancy > Doppler > RF level, each with its own uncertainty.

Done so far: the hub shows ITC base stations on the map from beacons another receiver sends it (README, "ITC base
station beacons"; JSON type `itc`).

### ITC beacons: from an outside receiver to fredd

**Now (0.9.x): the hub does not decode ITC.** Another receiver does (OpenITC's `monitor`), and `scripts/itc-feed.py`
follows its log and posts one `itc` message per beacon to the hub's `POST /api/ingest`. The hub checks each message,
keeps one row per base station (`itc_bases`), and pushes it to open pages. It stores no beacon history.

- `/api/ingest` is off until `FREDHUB_INGEST_TOKEN` is set. It answers 204 (accepted, or a repeat that is ignored),
  400 (not a valid ITC message), 401 (wrong token) or 404 (off). It takes only `itc` messages, so whoever holds the token cannot feed in trains.
- The feeder drops what it can't send; an old beacon has no use. If it stops, the symbols stay and dim after 5 minutes.

**Planned (0.10.0): fredd decodes ITC itself**, and the outside receiver and the token are no longer needed:

1. A clean-room ITC decoder in `crates/core` from the facts above (sync, header, Viterbi, RS, CRC-16, link type 0x02);
   no OpenITC code (GPL).
2. fredd accepts `FREDD_PROTOCOLS=itc` (today it refuses) and channelises the 25 kHz channels it needs: the common
   channel and the local channels the bases announce.
3. It sends the same `itc` message as now, through `FREDD_OUTPUT` to the hub's UDP input. **The hub already accepts it
   there**: no hub, database or map change.
4. Check against the feeder: run both for a day and compare beacons per base and channel. The hub treats the two as
   repeats only when packet times match exactly, so expect double rings and counts during that day.
5. Switch over: enable fredd-itc, stop the feeder, clear `FREDHUB_INGEST_TOKEN` (which turns `/api/ingest` off).
   The stored base stations carry over.

Until then, when the outside receiver stops, nothing new is heard, but the known base stations stay on the map.

## Ground rules

- Receive only. Never transmit on railroad channels, never attempt to forge or replay messages.
- Show positions and occupancy, not raw safety messages, in the public UI; raw captures stay private.
- No site details (station position, channel lists for a site, host names) in this repository.
