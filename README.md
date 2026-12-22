<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <img src="docs/images/logo-light.svg" alt="fredhub" height="96">
  </picture>
</h1>

fredhub receives the radio messages that freight trains send, and shows the trains in a web page.
It needs a computer with Docker and one to three low-cost USB radio receivers (RTL-SDR dongles).

![Live page: one train just passed, one is on the way (demo data)](docs/screenshots/live.png)

*Demo data: the trains, the line and the place are made up. Positions like these work on one real line today:
[see below](#will-it-work-where-i-live). Map © OpenStreetMap contributors.*

If you know ADS-B: **fredd** is the decoder (as dump1090 or acarsdec), and **fredhub** is the web page and the
history (as tar1090 or acarshub). fredhub only receives.

## The signals

| Name | What it is | Frequency |
|---|---|---|
| **EOT** (end of train) | A device on the last car. It sends brake air pressure, motion and battery state. | 457.9375 MHz |
| **HOT** (head of train) | The locomotive calls the EOT device, or tells it to apply the brakes. | 452.9375 MHz |
| **DPU** (distributed power) | The first locomotive controls other locomotives in the same train. | 452.925, 452.950, 457.925, 457.950 MHz |
| **ITC** (train-control radio) | The network behind Positive Train Control (PTC): locomotives, radio towers and signals. | 220 MHz band |

## Features

**Live trains**
- Trains near you now, updated as messages arrive *(any receiver)*
- Where each train is, when it arrives, and a track diagram *(ITC; work in progress outside the first line)*
- The same on a map *(EOT + HOT + ITC, all three; work in progress outside the first line)*

**History**
- A list of trains, with search, filters and a CSV file *(any receiver)*
- Speed from the Doppler shift of the EOT signal, when the train passes clearly *(EOT)*
- Direction, speed and length from the signals that the train passed *(ITC; work in progress outside the first line)*
- Brake air pressure and motion at the rear of the train *(EOT)*

**Equipment**
- Each EOT device, with its trains *(EOT)*
- Locomotive numbers *(ITC; tested with Union Pacific and Amtrak only)*
- Throttle and brake data of remote locomotives *(DPU, with the EOT or the HOT receiver)*

**Signals**
- What each signal and switch shows now, and its history *(ITC; signal names for Union Pacific only)*
- Radio towers, channels and message rates *(ITC)*

**Receiver health**
- Lost data, processor use and signal level of each receiver; a log of all messages *(any receiver)*

**API**
- [JSON over HTTP](docs/technical/http-api.md), a live WebSocket, and [Prometheus metrics](docs/technical/metrics.md) *(any receiver)*

## Will it work where I live?

All development and tests used **one receiver site**, near one Union Pacific line in the United States.

| Part | What to expect |
|---|---|
| EOT, HOT, DPU | **Should work in most freight areas** of North America: the frequencies and formats are common. Not yet confirmed at a second site. |
| ITC: towers and messages | Should work where railroads use ITC. The nine default channels can be different in your area. |
| ITC: positions, arrival times, signal names | **Work on one Union Pacific line today, and not yet in your area.** Other lines and railroads are a work in progress. |
| Other railroads (BNSF, CSX, NS, CN, CPKC) | Signals show code numbers, not names. Train positions do not work yet, and locomotive numbers can be missing or wrong. |
| Subways, and lines with ACSES (Amtrak Northeast Corridor) | **Not supported.** |
| Other continents | Not tested, and probably different systems. |

**Positions and arrival times need rail information:** where each signal is, and what its codes mean. We are gathering it for
other lines and railroads. Until it is ready, expect delays, gaps and mistakes. Without it, you still get the trains that
fredhub hears, their EOT data and the signal messages, but not where a train is or when it arrives. The plan is in the
[roadmap](docs/roadmap.md). Reports from other areas help most.

A passenger train without an EOT device sends nothing on the EOT channel.

**Start with one dongle for EOT.** It is the cheapest test.

## Hardware

| Dongles | You receive | Antennas |
|---|---|---|
| 1 | EOT, and DPU on 457 MHz | One for 450-460 MHz |
| 2 | + HOT, and DPU on 452 MHz | The same antenna with a splitter, or two antennas |
| 3 | + ITC | + one for 220 MHz |

- **Dongle:** an RTL-SDR with a TCXO (an accurate clock), for example an RTL-SDR Blog V3 or V4, or a Nooelec NESDR SMArt.
  ITC needs the accurate clock; EOT also works with a simpler dongle.
- **Antenna:** vertical, outdoors or at a window, with a view to the tracks. A dipole with two arms of 16 cm (6.5 in) is good
  for 455 MHz, and with arms of 33 cm (13 in) for 220 MHz. Height helps more than gain.
- **Computer:** Linux, amd64 or arm64, with Docker. Docker Desktop on Windows or macOS cannot pass a USB dongle through.
- An Airspy can replace the EOT and HOT dongles, and an existing rtl_airband channel can supply EOT:
  see [install.md](docs/install.md).

## Quick start

This installs the hub and one EOT receiver. It needs Docker with the Compose plugin. There are no ready images yet, so
your computer builds them.

```sh
git clone https://github.com/jschmall/fredhub.git && cd fredhub
cp docker-compose.example.yml docker-compose.yml
```

The example file starts three receivers. In `docker-compose.yml`:

1. At `fredd-eot`, set `FREDD_INPUT: "rtlsdr:index=0"` (the first dongle).
2. At `fredd-hot` and `fredd-itc`, set `FREDD_ENABLED: "false"`.

```sh
docker compose build fredd-eot fredhub   # makes the two images
docker compose up -d
```

**Check that it works:**

1. `docker compose ps`: after two minutes, all containers are "healthy".
2. Open `http://<computer>:8080` and select **Receivers**. The EOT receiver is "On", and its processing speed is about 1.0.
3. Open **Setup** to save your position, time zone and speed units. The page asks for a code from the log of fredhub.
4. Wait for a train. Its first message appears on **Message log**, and the train on **Live**.

No message after some trains passed? See [troubleshooting](docs/troubleshooting.md). To add dongles, read
[install.md](docs/install.md). The web page has no password: do not put it on the open internet.

## Documents

- [Install](docs/install.md) · [Configuration](docs/configuration.md) · [The pages](docs/pages.md) · [Troubleshooting](docs/troubleshooting.md)
- [Development](docs/development.md) · [Roadmap](docs/roadmap.md) · [Changelog](CHANGELOG.md) · [All documents](docs/README.md)

## How to help

- Tell us what you hear in your area, also when it is nothing: write a comment in
  [issue #1](https://github.com/jschmall/fredhub/issues/1), or
  [send a report](https://github.com/jschmall/fredhub/issues/new/choose). The second link also has a form for bugs and corrections.
- Record for one day with one RTL-SDR: the [ITC capture kit](https://github.com/jschmall/itc-capture) shows how. Recordings from
  BNSF, CSX, NS, CN and CPKC lines help most.
- Help to find the meaning of the signal codes of your railroad: [what to send](docs/technical/itc-railroads.md#how-to-help).
- Reports are public. Do not post live train positions, or your exact location.

## How this project is built

Most of the code and documentation is written with an AI coding tool, Claude Code. The maintainer directs the work and runs
fredhub daily on real receivers. Bug reports and corrections are welcome, especially from people who know railroad radio.

## Legal

Receiving these transmissions is legal in many places, but laws differ: check yours. fredhub never transmits. It is not a
safety system. Never use it to decide if a track is clear, and stay off railroad property.

## License and credits

[MIT](LICENSE). The protocol work of others, the map data and the included software are in [NOTICE.md](NOTICE.md).
Special thanks to Kevin Elliott, taclane and the other contributors of [xng](https://github.com/airframesio/xng), the Airframes
decoder: their work on ITC, HOT and EOT made fredhub's decoding much better.
