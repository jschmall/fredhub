# fredhub design

## Goal

An open-source, Docker-based suite for decoding railroad telemetry with SDRs, in the spirit of the
acarsdec + acarshub stacks for aviation: a decoder container that turns radio into JSON, and a web hub
that stores and shows it. Before this project the only open decoders were small hobby scripts.

## Signals

| System | Direction | Frequency | Status |
|---|---|---|---|
| EOT (end-of-train, "FRED") | rear -> head | 457.9375 MHz | **v1** |
| HOT (head-of-train) | head -> rear | 452.9375 MHz | v2 |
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

## Components

### fredd (decoder)

- **Inputs:** `wav:`, `stdin:` raw audio, `udp:` float32 audio as rtlsdr-airband's `udp_stream` sends it
  (mono, 16 kHz, so an existing airband channel can feed fredd), `rtltcp:` and `rtlsdr:` IQ (the latter runs
  `rtl_sdr` as a child process), `soapy:` (SoapySDR loaded at run time, so SoapyRemote and Airspy work),
  `iqfile:` for tests.
- **IQ path:** frequency shift -> order-3 CIC decimation to ~200 kHz (multi-MS/s inputs such as an Airspy
  at 3 or 6 MS/s) -> FIR low-pass/decimate to ~48 kHz -> FM discriminator. The channel also measures
  its power (mean and 10 ms peak per stats interval), which fredd reports with its stats. Built as a per-channel
  `Channel` so one capture can feed several channels later (EOT 457.9375 and DPU 457.925 fit one RTL-SDR
  window; HOT needs a second dongle, or one wideband SDR such as an Airspy Mini at 6 MS/s).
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
- v2: HOT decoding (452.9375 MHz).
