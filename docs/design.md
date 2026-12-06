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
| DPU (Locotrol) | | 457.925 MHz | out of scope (proprietary) |
| ATCS | | 896/935 MHz | possible later phase |

All three of EOT/HOT/DPU are narrowband FM carrying 1200 baud FFSK (mark 1200 Hz = 1, space 1800 Hz = 0).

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
  channel and decoder per protocol, centred by default midway between 457.9375 and 452.9375 MHz. The 5 MHz span
  needs a wideband SDR (an Airspy Mini at 6 MS/s puts each channel 2.5 MHz off centre); otherwise run one
  fredd per dongle. Audio inputs run both framers on the same audio.
- **Carrier offset:** the discriminator output is scaled so 1.0 = 5 kHz deviation, and the FFSK tones average
  out over a frame, so the mean of the audio over the frame's sync word and payload is the carrier offset.
  fredd reports it as `freq_offset_hz` (IQ inputs): SDR and transmitter frequency error, plus Doppler
  shift (±1.53 Hz per m/s at 458 MHz), which the hub can use to estimate train speed.
- **Probe channels** (`--probe`): extra channels for surveying unknown traffic (first use: distributed power,
  DPU, reported at 457.9250 and possibly 452.9250 MHz). A probe within reach of an existing `Front` shares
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
MQTT / Home Assistant "train passing" sensor is planned after v1.

### Containers

Both images build on the sdr-enthusiasts `docker-baseimage` (s6-overlay, env-var config, multi-arch),
with fredhub's own names and labels. Images are built for amd64 and arm64. A GitHub Actions workflow is
included but runs only by hand until the project is published.

## Roadmap

- v1: EOT decoder, JSON over UDP, minimal hub, amd64 + arm64 images.
- v1.x: MQTT, real-world fixtures, multi-channel config, SoapySDR input.
- v2: HOT decoding (452.9375 MHz): done; field meanings beyond address and command still to confirm.
- DPU: phase 0 (0.4.0) surveys 457.9250 / 452.9250 with probe channels and records transmissions; a
  decoder follows once real captures show the framing. Train view (EOT + HOT + DPU of one train),
  Doppler speed estimate and idle-unit detection are planned for the hub.
