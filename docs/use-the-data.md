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
| Train sensors and alerts in Home Assistant | [The hub, with MQTT](#mqtt-and-home-assistant) |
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

With the example compose file, change only `FREDD_OUTPUT` in `docker-compose.yml`. The user name and the password come from
`FREDHUB_MQTT_USER` and `FREDHUB_MQTT_PASSWORD` in `.env`.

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
- Before you go back to a version older than 0.40.0, remove the `mqtt:` output from `FREDD_OUTPUT`. An older fredd does not start with it.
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

### MQTT and Home Assistant

The hub can send the trains to an MQTT broker. Set the address of your broker, and the user name and password if it needs them:

```sh
FREDHUB_MQTT=192.0.2.40
FREDHUB_MQTT_USER=fredhub
FREDHUB_MQTT_PASSWORD='the-password-of-your-broker'
```

With the example compose file, write these lines in `.env`. Then run `docker compose up -d`.
The log of the hub shows `mqtt 192.0.2.40:1883: connected`.

**Home Assistant.** If Home Assistant uses the same broker, it makes a device with the name "fredhub". You do not write a configuration.
This needs the MQTT integration of Home Assistant. The device has these entities:

| Entity | Value |
|---|---|
| Train near | On while the hub hears a train that is not parked |
| Train passing | On from the time when the front of a train reaches you until its rear passed |
| Trains near | How many trains |
| Next train | Minutes until the next train arrives. Its direction, distance and locomotives are attributes |
| Train | The last event: `heard`, `coming`, `passing` or `gone` |

An automation that sends a message to your phone:

```yaml
triggers:
  - trigger: state
    entity_id: event.fredhub_event
    not_from: unavailable
    not_to: unavailable
conditions: "{{ trigger.to_state.attributes.event_type == 'coming' }}"
actions:
  - action: notify.notify
    data:
      message: "{{ trigger.to_state.attributes.text }}"
```

For an alert 5 minutes before the train, use a `numeric_state` trigger on `sensor.fredhub_next`, with `below: 6`.

**Topics.** Other programs can use the same messages:

| Topic | Content | Retained |
|---|---|---|
| `fredhub/event` | One JSON message for each event | No |
| `fredhub/trains` | The trains near now, as JSON, when a value changes | Yes |
| `fredhub/status` | `online` or `offline` | Yes |
| `homeassistant/device/fredhub/config` | The description for Home Assistant | Yes |

```json
{"event_type":"coming","text":"Northbound train, about 10 minutes away","id":812,"direction":"northbound","minutes":10,"minutes_error":6,
 "distance_mi":8.5,"speed_mph":null,"street":null,"locomotives":["UP 4417"],"rear_device":null}
```

| `event_type` | When |
|---|---|
| `heard` | The hub hears a train, but does not know where it is |
| `coming` | The train comes nearer. This event comes when Live first shows the train as approaching |
| `passing` | The front of the train reached you |
| `gone` | The rear passed you, or the hub does not hear the train any more. `passed` tells which |

- Each event comes one time for each train. If a train parks and then comes nearer again, it is `coming` again.
- The hub sends `coming`, `passing` and the minutes only if it knows the signals of your line. This needs the ITC receiver. See
  [railroads.md](railroads.md). With EOT, HOT and DPU only, a train is `heard`, and later `gone`.
- `FREDHUB_LIVE_DISTANCE_MI` sets how far away a train can be for `coming`.
- A value that the hub does not know is `null`.
- `fredhub/trains` has the counts `near`, `coming`, `passing` and `parked`, the list `trains`, and `next`, the first train to arrive. A parked
  train is only in `parked`. A train in the list has the same fields as an event, with `state` in place of `event_type`.
- If Live hides a train, because it is too far away or does not come nearer, the train is not in `near`. There is no `gone` at that moment.
- A train that is near when the hub starts gives no `heard` or `coming`.
- While the broker is off, the hub keeps an event for 60 seconds. After that, the event is lost. The hub sends `fredhub/trains` again after each
  new connection.

**To remove the device from Home Assistant,** set `FREDHUB_MQTT` to an empty value, or `FREDHUB_MQTT_DISCOVERY` to `off`. Start the hub again.
Then delete the message in the broker:

```sh
mosquitto_pub -h 192.0.2.40 -u fredhub -P the-password-of-your-broker -r -n -t homeassistant/device/fredhub/config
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
