# fredhub

Decode railroad **end-of-train (EOT)** telemetry with a software-defined radio.

The EOT device on the last car of a train (the "FRED") reports brake-pipe pressure, motion, marker
light and battery state to the locomotive on 457.9375 MHz. fredhub turns that into JSON and shows it in a
web hub.

- **fredd**: decoder. Inputs: RTL-SDR, rtl_tcp, UDP audio from rtlsdr-airband, WAV/raw audio.
  Outputs: JSON lines to stdout / UDP / TCP.
- **fredhub**: web hub. Live feed, per-unit history, train passes, Prometheus metrics.

Status: early development (v1 = EOT). HOT (head-of-train) is planned for v2. See [docs/design.md](docs/design.md).

## Quick start (decoder)

```sh
fredd -i rtlsdr:0                                  # RTL-SDR, JSON to stdout
fredd -i rtltcp:192.0.2.10:1234 -o json:udp:hub:5550
fredd -i udp:0.0.0.0:5555                          # fed by an rtlsdr-airband udp_stream output
fredd -i wav:recording.wav
```

Example message:

```json
{"schema":1,"type":"eot","time":"2026-12-05T22:07:13.842Z","stream_offset_s":1.084,"freq_hz":457937500,
 "level_dbfs":-12.3,"bch_corrected":0,"sync_errors":0,"raw":"23d10853843c94ce",
 "eot":{"unit_addr":10690,"pressure_psig":66,"battery_cond":"ok","battery_charge_raw":104,
 "battery_charge_pct":81,"message_type":0,"arm_status":"normal","motion":false,"marker_light":false,
 "marker_battery":true,"turbine":false,"valve_circuit":true,"confirmation":false,"chaining":3,"spare":true}}
```

All options also read environment variables (`FREDD_INPUT`, `FREDD_OUTPUT`, `FREDD_FREQ`, ...); see `fredd --help`.

## Building

```sh
cargo test --workspace          # or scripts/cargo.sh test --workspace (runs cargo in Docker)
fixtures/fetch.sh               # optional: downloads the sample recording used by the end-to-end tests
```

## Legal

Receiving these transmissions is legal in many places, but laws differ. fredhub is receive-only.

## License

MIT. See [NOTICE.md](NOTICE.md) for credits.
