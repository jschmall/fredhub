# Use the data elsewhere

You can send the data of fredd and fredhub to your own programs, to Prometheus, or to a system that sends alerts. The data is JSON,
and each format is documented. fredd also operates alone, without fredhub.

## Choose a source

| You want | Use |
|---|---|
| Each decoded message, without the hub | [fredd alone](#fredd-alone) |
| Trains, signals, locomotives and history | [The hub](#the-hub) |
| An alert when there is a train | [The hub](#an-alert-when-there-is-a-train) |
| Each message in Home Assistant, Node-RED or a different MQTT client | [MQTT](#mqtt) |
| Graphs and alerts about your receivers | [Prometheus](#prometheus), or the [web port of fredd](#the-web-port-of-fredd) without the hub |

fredd sees only single messages. It does not know which messages come from the same train. The hub puts them together. Thus an alert
about a train must use the hub.

## fredd alone

`FREDD_OUTPUT` tells fredd where to send each message. It can have more than one output, with commas between them. For example, fredd can
send to the hub and to your program at the same time:

```sh
FREDD_OUTPUT=json:udp:fredhub:5550,json:udp:192.0.2.30:5560
```

| Output | What fredd sends | If the receiver of the data is off |
|---|---|---|
| `json:stdout` | Each message as one line. No status reports | |
| `json:udp:HOST:PORT` | Each message and each status report as one datagram, without a line end | The messages are lost |
| `json:tcp:HOST:PORT` | Each message and each status report as one line | The messages are lost. fredd connects again for the next message |
| `mqtt:HOST:PORT` | Each message and each status report to an [MQTT broker](#mqtt) | fredd keeps the messages for 60 seconds and connects again |

For UDP and TCP, your program listens and fredd connects to it. [messages.md](technical/messages.md) describes each message. The field
`type` tells what it is: `eot`, `hot`, `dpu`, `probe`, `itc`, `itc_packet`, or `stats` for a status report. Ignore each type and each
field that you do not know. A later version can add more.

The UDP and TCP outputs have no password. No output has encryption. Use them only in your own network.

### Standard output

fredd writes the messages to standard output, and its log to standard error. This command shows the time, the device and the brake
pressure of each EOT message:

```sh
fredd -i rtlsdr:EOT1 -o json:stdout 2>/dev/null |
  jq -r --unbuffered 'select(.type == "eot") | [.time, .eot.unit_addr, .eot.pressure_psig] | @csv'
```

To keep the messages in a file, write `>> messages.jsonl` in place of the `jq` command.

With Docker, add `json:stdout` to `FREDD_OUTPUT`. Then read the log of the container:

```sh
docker logs -f fredd-eot 2>/dev/null | jq -c --unbuffered 'select(.type == "eot")'
```

### UDP

This Python program prints each message. It uses only the standard library:

```python
import json
import socket

sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
sock.bind(("0.0.0.0", 5560))
while True:
    msg = json.loads(sock.recv(65535))
    if msg["type"] == "stats":
        print(msg.get("name"), "status: realtime", msg.get("realtime"))
    else:
        print(msg["time"], msg["type"], msg.get("eot") or msg.get("hot") or msg.get("dpu") or "")
```

### TCP

Use TCP for a log collector that accepts JSON lines. To see the lines, listen with `socat` and set
`FREDD_OUTPUT=json:tcp:192.0.2.30:5561`:

```sh
socat -u TCP-LISTEN:5561,reuseaddr,fork STDOUT
```

### The web port of fredd

The outputs above send the data. If your program must ask for the data, open the web port of fredd. It is off by default. To open it,
set `FREDD_HTTP`:

```sh
FREDD_HTTP=0.0.0.0:8081
```

| Path | Content |
|---|---|
| `/metrics` | [Prometheus metrics](technical/metrics.md#fredd) |
| `/healthz` | Answer 200 with `ok`, or with `disabled` for `FREDD_ENABLED=false`. Answer 503 with `starting`, `reconnecting` or `stalled` |
| `/api/messages` | The latest messages, the oldest of them first |

`/healthz` tells if the SDR sends samples. It does not tell if there are trains. If the SDR is not there when fredd starts, fredd stops, and
the port does not answer.

With Docker, a program in the same compose project can use `http://fredd-eot:8081`. For other computers, also add the port to the service:

```yaml
ports:
  - "8081:8081"
```

Each fredd has its own web port. If you use more than one, give each a different port on the computer, for example `"8082:8081"`.

The web port has no password. Open it only in your own network. If only programs on the same computer use it, set `127.0.0.1:8081`, or
`"127.0.0.1:8081:8081"` for `ports` in Docker.

**The latest messages.** The answer has the messages as fredd sends them, and the number `next`:

```json
{"next":1798264482613,"messages":[{"schema":1,"type":"eot","time":"2026-12-05T22:07:13.842Z", ...}]}
```

| Parameter | Meaning |
|---|---|
| `type` | Only these types, with commas between them, for example `eot,hot` |
| `limit` | 100 by default, at most 500 |
| `after` | Only messages that are newer than this `next` of an earlier answer |

To get each message one time, send the `next` of the last answer as `after`:

```python
import json
import time
import urllib.request

FREDD = "http://192.0.2.20:8081"

after = 0
while True:
    try:
        with urllib.request.urlopen(f"{FREDD}/api/messages?after={after}", timeout=10) as answer:
            data = json.load(answer)
        for msg in data["messages"]:
            print(msg["time"], msg["type"])
        after = data["next"]
    except (OSError, ValueError) as error:
        print("no answer, trying again:", error)
    time.sleep(10)
```

fredd keeps the last 500 messages of each type in memory. A restart of fredd deletes them. ITC can have 15 messages in one second.
Thus ask for them each 10 seconds or more often, with `limit=500`.

If you want only the web port, set `FREDD_OUTPUT` to an empty value.

### MQTT

fredd can send each message to an MQTT broker. Put `mqtt:HOST:PORT` in `FREDD_OUTPUT`, alone or with other outputs:

```sh
FREDD_OUTPUT=json:udp:fredhub:5550,mqtt:192.0.2.40:1883
FREDD_MQTT_USER=fredd
FREDD_MQTT_PASSWORD=the-password-of-your-broker
```

Without a port, fredd uses 1883. If your broker needs no user name, leave out the last two lines.

Each type of message has its own topic: `fredd/eot`, `fredd/hot`, `fredd/dpu`, `fredd/probe`, `fredd/itc`, `fredd/itc_packet` and
`fredd/stats`. The content is the same JSON as in the other outputs. To see the EOT messages:

```sh
mosquitto_sub -h 192.0.2.40 -u fredd -P the-password-of-your-broker -v -t fredd/eot
```

- If you have more than one fredd, they use the same topics. The field `name` in each message is the `FREDD_NAME` of its fredd.
- To change the start of the topics, set `FREDD_MQTT_TOPIC`, for example to `home/fredd`.
- fredd uses MQTT 3.1.1 with QoS 0. The broker does not keep the messages (they are not retained).
- When the broker is off, fredd connects again by itself. It keeps up to 1024 messages for 60 seconds, and then sends them.
- There is no TLS. The password and the messages go over the network without encryption. Use a broker in your own network.
- ITC can have 15 messages in one second. Subscribe only to the topics that you need, not to `fredd/#`.

## The hub

[http-api.md](technical/http-api.md) describes all paths. The hub has no login, and its answers contain your position. Do not open
its port to the internet.

| Path | Content |
|---|---|
| `/api/trains/active` | The trains near you now |
| `/api/trains?hours=24` | The trains of the last 24 hours |
| `/api/trains?hours=24&format=csv` | The same as a CSV file, for a spreadsheet |
| `/api/raw/eot?limit=100` | The newest EOT messages. Also `hot`, `dpu`, `itc` and `probe` |
| `/api/decoders` | The last status report of each receiver |
| `/api/live` | A WebSocket with each event when it occurs |

```sh
curl -s http://192.0.2.10:8080/api/trains/active | jq '.trains[] | {id, state, eta_s, unit: .eot.unit_addr}'
```

### An alert when there is a train

This Python program asks the hub each 15 seconds. When there is a new train, it sends one line of text to a web address with
`POST`. Many alert services accept that. Write the addresses of your hub and your service in the first lines.

```python
import json
import time
import urllib.request

HUB = "http://192.0.2.10:8080"
ALERT = "https://alerts.example.com/trains"

seen = None
while True:
    try:
        with urllib.request.urlopen(HUB + "/api/trains/active", timeout=10) as answer:
            trains = [t for t in json.load(answer)["trains"] if t.get("id") is not None]
        new = [t for t in trains if seen is not None and t["id"] not in seen]
        for train in new:
            text = f"Train {train['state']}"
            if train.get("eta_s") is not None:
                text += f", about {round(train['eta_s'] / 60)} minutes away"
            urllib.request.urlopen(urllib.request.Request(ALERT, text.encode()), timeout=10).close()
            seen.add(train["id"])
        seen = {t["id"] for t in trains}
    except (OSError, ValueError) as error:
        print("no answer, trying again:", error)
    time.sleep(15)
```

- The first answer gives no alert, because its trains were there before the program started.
- `state` is `approaching`, `passing`, `leaving` or `heard`. `heard` means that the hub hears the train, but does not know where it is.
- `eta_s` is there only if the hub knows the signals of your line. See [railroads.md](railroads.md).
- A train that leaves the list and comes back gives a second alert.
- Some alert services are on the internet. They then know when there is a train near you.

### Prometheus

If you use fredd without the hub, use the [web port of fredd](#the-web-port-of-fredd).

The hub has metrics at `/metrics`, also for each fredd that sends to it. [metrics.md](technical/metrics.md) lists them. These rules
give an alert when a receiver does not report, or loses data:

```yaml
groups:
  - name: fredhub
    rules:
      - alert: ReceiverSilent
        expr: time() - fredhub_decoder_last_report_timestamp_seconds > 300
        annotations:
          summary: "{{ $labels.decoder }} sent no report for 5 minutes"
      - alert: ReceiverLosesData
        expr: fredhub_decoder_realtime_ratio < 0.98 and fredhub_decoder_enabled == 1
        for: 10m
        annotations:
          summary: "{{ $labels.decoder }} loses data"
```
