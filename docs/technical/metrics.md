# Prometheus metrics

`GET /metrics` on the port of the web page (8080), text format 0.0.4. The hub also reports for its decoders. fredd can have
[metrics of its own](#fredd), for use without the hub.

```yaml
scrape_configs:
  - job_name: fredhub
    static_configs:
      - targets: ["192.0.2.10:8080"]
```

## Hub

| Metric | Type | Meaning |
|---|---|---|
| `fredhub_messages_received_total` | counter | Messages accepted since the start |
| `fredhub_messages_rejected_total` | counter | Messages that were not valid, and [stats](messages.md#stats) of more than 256 channels |
| `fredhub_messages_dropped_total` | counter | Messages lost because the queue of messages to store was full |
| `fredhub_queue_messages` | gauge | Messages that wait to be stored |
| `fredhub_frames{type="eot"\|"hot"\|"probe"\|"dpu"}` | gauge | Messages in the database. ITC packets are not here: see `/api/stats` |
| `fredhub_passes` | gauge | Passes in the database |
| `fredhub_units` | gauge | Different EOT devices in the database |
| `fredhub_last_frame_timestamp_seconds` | gauge | Time of the newest frame (0 = none) |

## Decoders

Each has the label `decoder`: one series for each channel of each fredd. The values come from the last
[stats message](messages.md#stats). A value that a decoder does not send is left out. The counters are gauges, and start at 0 when
fredd starts.

| Metric | Meaning |
|---|---|
| `fredhub_decoder_enabled` | 1 = on, 0 = switched off (`FREDD_ENABLED=false`) |
| `fredhub_decoder_last_report_timestamp_seconds` | Time of the last stats message |
| `fredhub_decoder_realtime_ratio` | Seconds of signal for each second; 1.0 = no gaps |
| `fredhub_decoder_power_mean_dbfs` | Mean channel power in the last interval |
| `fredhub_decoder_power_peak_dbfs` | Highest channel power of 10 ms in the last interval |
| `fredhub_decoder_frames` | Decoded frames |
| `fredhub_decoder_syncs` | Start words seen (also from noise) |
| `fredhub_decoder_bch_failed` | Frames that failed the check |
| `fredhub_decoder_overflows` | Times that samples were lost, 0.1 s or more at a time |
| `fredhub_decoder_lost_seconds` | All the lost time, also from losses shorter than 0.1 s. An estimate. Not for SoapySDR inputs |
| `fredhub_decoder_reconnects` | Times that the SDR was closed and opened again |
| `fredhub_decoder_uptime_seconds` | Time since fredd started |

Useful alerts: no report for 5 minutes (`time() - fredhub_decoder_last_report_timestamp_seconds > 300`), and
`fredhub_decoder_realtime_ratio < 0.98`.

## fredd

`GET /metrics` on the [web port of fredd](../use-the-data.md#the-web-port-of-fredd) (`FREDD_HTTP`). These names start with `fredd_`. Thus
they do not mix with the metrics of the hub.

These values are always current:

| Metric | Type | Meaning |
|---|---|---|
| `fredd_info{version, station, name}` | gauge | Always 1. The labels have the version, `FREDD_STATION` and `FREDD_NAME` |
| `fredd_healthy` | gauge | 1 = `/healthz` answers 200 |
| `fredd_enabled` | gauge | 1 = on, 0 = switched off (`FREDD_ENABLED=false`) |
| `fredd_uptime_seconds` | gauge | Time since fredd started |
| `fredd_messages_total{type}` | counter | Messages sent, for each type: `eot`, `hot`, `dpu`, `probe`, `itc`, `itc_packet` |
| `fredd_last_message_timestamp_seconds{type}` | gauge | Time of the newest message. Not there before the first one |

These values come from the last [stats message](messages.md#stats), with the label `channel`. They change each `FREDD_STATS_INTERVAL` seconds,
and are not there if it is `0`. fredd leaves out a value that it does not know.

| Metric | Type | Meaning |
|---|---|---|
| `fredd_last_report_timestamp_seconds` | gauge | Time of the stats message |
| `fredd_realtime_ratio` | gauge | Seconds of signal for each second. 1.0 = no gaps |
| `fredd_power_mean_dbfs`, `fredd_power_peak_dbfs` | gauge | Channel power in the last interval |
| `fredd_frames_total` | counter | Decoded frames or packets |
| `fredd_syncs_total` | counter | Start words seen (also from noise) |
| `fredd_bch_failed_total` | counter | Frames that failed the check (EOT, HOT, DPU) |
| `fredd_itc_crc_failed_total` | counter | ITC packets that failed the check |
| `fredd_itc_offset_hz` | gauge | Mean carrier offset of the last ITC beacons |
| `fredd_overflows_total` | counter | Times that samples were lost, 0.1 s or more at a time |
| `fredd_lost_seconds` | gauge | All the lost time. An estimate, which can go down a little |
| `fredd_reconnects_total` | counter | Times that the SDR was closed and opened again |
| `fredd_cpu_percent` | gauge | Processor time of this fredd, in percent of one core |

The counters start at 0 when fredd starts.
