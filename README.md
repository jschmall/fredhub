# fredhub

Decode railroad **end-of-train (EOT)** telemetry with a software-defined radio.

The EOT device on the last car of a train (the "FRED") reports brake-pipe pressure, motion, marker
light and battery state to the locomotive on 457.9375 MHz. fredhub turns that into JSON and shows it in a
web hub.

- **fredd**: decoder. Inputs: RTL-SDR, SoapySDR (incl. SoapyRemote, Airspy), rtl_tcp, UDP audio from rtlsdr-airband, WAV/raw audio.
  Outputs: JSON lines to stdout / UDP / TCP.
- **fredhub**: web hub. Live feed, per-unit history, train passes, Prometheus metrics.

Status: early development. Decodes EOT (end-of-train, 457.9375 MHz) and HOT (head-of-train, 452.9375 MHz) frames. See [docs/design.md](docs/design.md).

## Quick start (decoder)

```sh
fredd -i rtlsdr:0                                  # RTL-SDR, JSON to stdout
fredd -i rtltcp:192.0.2.10:1234 -o json:udp:hub:5550
fredd -i udp:0.0.0.0:5555                          # fed by an rtlsdr-airband udp_stream output
fredd -i wav:recording.wav
fredd -i "soapy:driver=airspy" --sample-rate 3000000 --gain-elements LNA=10,MIX=8,VGA=8
fredd -i "soapy:driver=remote,remote=tcp://192.0.2.20:55132,remote:driver=airspy,remote:prot=tcp" --sample-rate 3000000
```

`soapy:` loads `libSoapySDR` at run time (the fredd image includes it with the remote, Airspy and RTL-SDR modules).
Every `--stats-interval` seconds fredd also sends a `"type":"stats"` message to its UDP/TCP outputs
(channel power mean/peak, realtime ratio, syncs, frames, BCH failures, SDR overflows); fredhub shows them in
the Decoders panel and as `fredhub_decoder_*` metrics.

Example message:

```json
{"schema":1,"type":"eot","time":"2026-12-05T22:07:13.842Z","stream_offset_s":1.084,"freq_hz":457937500,
 "level_dbfs":-12.3,"bch_corrected":0,"sync_errors":0,"raw":"23d10853843c94ce",
 "eot":{"unit_addr":10690,"pressure_psig":66,"battery_cond":"ok","battery_charge_raw":104,
 "battery_charge_pct":81,"message_type":0,"arm_status":"normal","motion":false,"marker_light":false,
 "marker_battery":true,"turbine":false,"valve_circuit":true,"confirmation":false,"chaining":3,"spare":true}}
```

All options also read environment variables (`FREDD_INPUT`, `FREDD_OUTPUT`, `FREDD_FREQ`, ...); see `fredd --help`.

## Docker

```sh
docker buildx build -f docker/Dockerfile --target fredd   -t fredd:latest   --load .
docker buildx build -f docker/Dockerfile --target fredhub -t fredhub:latest --load .
cp docker-compose.example.yml docker-compose.yml   # edit station name, gain, input
docker compose up -d                               # web UI on port 8080
```

Images are based on the sdr-enthusiasts `docker-baseimage` (s6-overlay) and build for amd64 and arm64
(`--platform linux/amd64,linux/arm64`; the Rust stage cross-compiles, no emulation needed).
fredd's container turns unhealthy when its input stops (e.g. no SDR plugged in).

| Variable | Default | Meaning |
|---|---|---|
| `FREDD_INPUT` | `rtlsdr:0` | input spec (see Quick start) |
| `FREDD_OUTPUT` | `json:stdout` | comma-separated outputs |
| `FREDD_PROTOCOLS` | `eot` | `eot`, `hot` or `eot,hot` |
| `FREDD_FREQ` / `FREDD_HOT_FREQ` | 457937500 / 452937500 | EOT and HOT channel frequencies, Hz |
| `FREDD_CENTER` | freq - 200 kHz, or the midpoint with `eot,hot` | SDR centre frequency, Hz (both channels need >= 6 MS/s) |
| `FREDD_SAMPLE_RATE` | 960000 | SDR sample rate |
| `FREDD_GAIN` / `FREDD_PPM` | auto / 0 | tuner gain (dB) and frequency correction |
| `FREDD_GAIN_ELEMENTS` | | SoapySDR per-stage gains, e.g. `LNA=10,MIX=8,VGA=8` |
| `FREDD_STATION` | | station name added to messages |
| `FREDD_MAX_BCH_ERRORS` | 1 | bit errors corrected per EOT frame (0-2) |
| `FREDD_HOT_MAX_BCH_ERRORS` | 3 | bit errors corrected per HOT frame (0-3) |
| `FREDHUB_PASS_GAP` | 120 | seconds of silence that end a train pass |
| `FREDHUB_RETENTION_DAYS` | 365 | history kept in SQLite (0 = forever) |

The hub listens for fredd JSON on UDP 5550 and serves the UI, `/api/*`, `/metrics` (Prometheus) and
`/healthz` on 8080.

## Building

```sh
cargo test --workspace          # or scripts/cargo.sh test --workspace (runs cargo in Docker)
fixtures/fetch.sh               # optional: downloads the sample recording used by the end-to-end tests
```

## Legal

Receiving these transmissions is legal in many places, but laws differ. fredhub is receive-only.

## License

MIT. See [NOTICE.md](NOTICE.md) for credits.
