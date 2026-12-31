<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <img src="docs/images/logo-light.svg" alt="fredhub" height="96">
  </picture>
</h1>

fredhub receives the radio messages that freight trains send, and shows the trains in a web page.
It needs a Linux computer with Docker, and one to three low-cost USB radio receivers (RTL-SDR dongles).

![Live page on a computer: one train is on the way, one just passed (demo data)](docs/screenshots/live.png)

| Live on a phone | One train |
|---|---|
| <img src="docs/screenshots/live-phone.png" alt="Live page on a phone (demo data)" width="240"> | <img src="docs/screenshots/train-phone.png" alt="Train details page on a phone (demo data)" width="240"> |

*Demo data: the trains, the line, the place and the map are made up. Positions like these work on one real line today:
[see below](#what-works-where).*

[What works where](#what-works-where) · [Hardware](#hardware) · [Get started](#get-started) · [App on your phone](#app-on-your-phone) ·
[Update](#update) · [Settings](#settings) · [MQTT](#mqtt) · [Documents](#documents) · [How to help](#how-to-help)

If you know ADS-B: **fredd** is the decoder (as dump1090 or acarsdec), and **fredhub** is the web page and the
history (as tar1090 or acarshub). fredhub only receives.

## The signals

| Name | What it is | Frequency |
|---|---|---|
| **EOT** (end of train) | A device on the last car. It sends brake air pressure, motion and battery state. | 457.9375 MHz |
| **HOT** (head of train) | The locomotive calls the EOT device, or tells it to apply the brakes. | 452.9375 MHz |
| **DPU** (distributed power) | The first locomotive controls other locomotives in the same train. | 452.925, 452.950, 457.925, 457.950 MHz |
| **ITC** (train-control radio) | The network behind Positive Train Control (PTC): locomotives, radio towers and signals. | 220 MHz band |

## What works where

All development and tests used **one receiver site**, near one Union Pacific line.

| What you get | Dongle | Anywhere in the United States | On that one line |
|---|---|---|---|
| **What can I hear?**: the railroads near a place, and what you can probably receive | None | Yes | Yes |
| Trains near you, from the rear device: brake air pressure, motion, history | EOT | Should work where freight trains run. Not yet confirmed at a second site | Yes |
| Commands to the rear device | HOT | The same | Yes |
| Throttle and brake data of remote locomotives | EOT or HOT | The same | Yes |
| Radio towers and messages of the train-control radio | ITC | Should work where railroads use ITC. Your area can use other channels | Yes |
| Locomotive numbers | ITC | Tested with Union Pacific and Amtrak only. Others can be missing or wrong | Yes |
| What each signal shows | ITC | Union Pacific only. Others show code numbers | Yes |
| Train positions, arrival times, direction, speed, length, map and track diagram | ITC. The map needs all three | **Not yet** | Yes, with rail information |

**Rail information** tells where each signal of a line is. fredhub does not contain it, for any line. The maintainer made it for the one line.
We want to collect it for more lines in [fredhub-packs](https://github.com/jschmall/fredhub-packs), which has no line yet. You can also
[make it for your line](docs/line-data.md). This is work for advanced users, and today it gives positions on Union Pacific lines only.

- [Railroads](docs/railroads.md) shows what fredhub can read of each railroad.
- Subways, and lines with ACSES (for example Amtrak's Northeast Corridor), are not supported.
- A passenger train without an EOT device sends nothing on the EOT channel.

[The pages](docs/pages.md) tells what each page shows. The [roadmap](docs/roadmap.md) has the plan for other lines and railroads.

## Hardware

**Start with one dongle for EOT.** It is the cheapest test.

| Dongles | You receive | Antennas |
|---|---|---|
| 1 | EOT, and DPU on 457 MHz | One for 450-460 MHz |
| 2 | + HOT, and DPU on 452 MHz | The same antenna with a splitter, or two antennas |
| 3 | + ITC | + one for 220 MHz |

- **Dongle:** an RTL-SDR with a TCXO (an accurate clock), for example an RTL-SDR Blog V3 or V4, or a Nooelec NESDR SMArt.
  ITC needs the accurate clock; EOT also works with a simpler dongle.
- **Antenna:** vertical, outdoors or at a window, with a view to the tracks. A dipole with two arms of 16 cm (6.5 in) is good
  for 455 MHz, and with arms of 33 cm (13 in) for 220 MHz. Height helps more than gain.
- **Computer:** Linux, amd64 or arm64, with Docker and the Compose plugin. Docker Desktop on Windows or macOS cannot pass a USB dongle through.
- An Airspy can replace the EOT and HOT dongles, and an existing rtl_airband channel can supply EOT:
  see [install.md](docs/install.md).

## Get started

This installs the hub and one EOT receiver, with ready images.

**1. Get the two example files:**

```sh
mkdir fredhub && cd fredhub
curl -fLo docker-compose.yml https://raw.githubusercontent.com/jschmall/fredhub/main/docker-compose.example.yml
curl -fLo .env https://raw.githubusercontent.com/jschmall/fredhub/main/.env.example
```

**2. Look at what you can hear.** This step needs no dongle:

```sh
docker compose up -d fredhub
```

Open `http://<computer>:8080` and select **What can I hear?** Write a ZIP code or an address.

**3. Connect the dongle and start the receiver.** The file `.env` is ready for one dongle that receives EOT:

```sh
docker compose up -d
```

After two minutes, `docker compose ps` shows all containers as "healthy". On the page **Receivers**, the EOT receiver is "On", and its
processing speed is about 1.0.

**4. Open the page Setup.** Save your position, the name of the place, your time zone and the speed units. The page asks for a code:

```sh
docker compose logs fredhub | grep "setup code"
```

**5. Wait for a train.** Its first message appears on **Message log**, and the train on **Live**.

No message after some trains passed? See [troubleshooting](docs/troubleshooting.md). To add dongles, read
[install.md](docs/install.md#rtl-sdr-dongles). The web page has no password: do not put it on the open internet.

## App on your phone

Open fredhub in the browser of your phone and add it to the Home Screen. It then opens in full screen, as an app. On an iPhone, use Safari:
**Share**, then **Add to Home Screen**. The app needs a connection to your fredhub.
[More, and the steps for Android](docs/pages.md#app-on-a-phone).

## Update

1. Read the [changelog](CHANGELOG.md). The mark **Database** or **Update** shows that a version needs more care.
2. Make a backup:

   ```sh
   docker compose stop fredhub
   docker compose cp fredhub:/data "./backup-$(date +%F-%H%M)"
   ```

3. In `.env`, set `FREDHUB_VERSION=X.Y.Z`. The versions are on the [releases page](https://github.com/jschmall/fredhub/releases).
4. Get the images and start them:

   ```sh
   docker compose pull
   docker compose up -d
   ```

[Install](docs/install.md#update) tells how to go back to the old version, and what to do with an older compose file.

## Settings

| Setting | Where | Meaning |
|---|---|---|
| Position, name, time zone, speed units, map | Page **Setup** | Applies after a restart, which fredhub does by itself |
| `FREDD_EOT_ENABLED`, `FREDD_HOT_ENABLED`, `FREDD_ITC_ENABLED` | `.env` | `true` for each receiver that has a dongle |
| `FREDD_EOT_INPUT`, `FREDD_HOT_INPUT`, `FREDD_ITC_INPUT` | `.env` | The dongle of the receiver. With two or more, use [serial numbers](docs/install.md#dongle-serial-numbers) |
| `FREDD_GAIN` | `.env` | `auto`, or a value in dB |
| `FREDD_ITC_PPM` | `.env` | [Frequency error](docs/install.md#frequency-error-itc) of the ITC dongle |
| `FREDHUB_PORT` | `.env` | Port of the web page, usually `8080` |
| `FREDHUB_VERSION` | `.env` | Version of the images |

After a change in `.env`, run `docker compose up -d`. [Configuration](docs/configuration.md) has all settings, how long fredhub keeps data, and
what it sends to other servers.

## MQTT

fredhub can send its data to an MQTT broker, for Home Assistant, Node-RED or your own programs. MQTT is off by default. It has two parts, and you can
use one or both:

| What you get | Topics | How to start it |
|---|---|---|
| **Raw messages:** each EOT, HOT, DPU and ITC message as JSON, from fredd | `fredd/#` | In `docker-compose.yml`, add your broker to `FREDD_OUTPUT`: `"json:udp:fredhub:5550,mqtt:192.0.2.40:1883"` |
| **Trains:** a train is heard, comes, passes or is gone, and the trains near you now, from the hub | `fredhub/#` | In `.env`, write your broker: `FREDHUB_MQTT=192.0.2.40` |

If your broker needs a user name and a password, write them in `.env`. The two parts use the same ones:

```sh
FREDHUB_MQTT_USER=fredhub
FREDHUB_MQTT_PASSWORD='the-password-of-your-broker'
```

Then run `docker compose up -d`. To see the messages, subscribe to the topics:

```sh
mosquitto_sub -h 192.0.2.40 -u fredhub -P 'the-password-of-your-broker' -v -t 'fredd/#' -t 'fredhub/#'
```

- There is no TLS. The password and the messages go over the network without encryption. Use a broker in your own network.
- If Home Assistant uses the same broker, it makes sensors for the trains by itself.
- ITC can send 15 messages in one second. In your program, subscribe only to the topics that you need, for example `fredd/eot`.
- MQTT needs version 0.40.0 or later. If your compose file is older, add the lines that [The file .env](docs/configuration.md#the-file-env) names.

[Use the data elsewhere](docs/use-the-data.md#mqtt) shows the topics and the messages. Configuration has all MQTT settings:
[fredd](docs/configuration.md#input-and-output) and [the hub](docs/configuration.md#mqtt-and-home-assistant).

## Documents

- [Install](docs/install.md) · [Configuration](docs/configuration.md) · [The pages](docs/pages.md) · [Railroads](docs/railroads.md) · [Troubleshooting](docs/troubleshooting.md)
- [Development](docs/development.md) · [Roadmap](docs/roadmap.md) · [Changelog](CHANGELOG.md) · [All documents](docs/README.md)

## How to help

- Tell us what you hear in your area, also when it is nothing: write a comment in
  [issue #1](https://github.com/jschmall/fredhub/issues/1), or
  [send a report](https://github.com/jschmall/fredhub/issues/new/choose). The second link also has a form for bugs and corrections.
- Record for one day with one RTL-SDR: the [ITC capture kit](https://github.com/jschmall/itc-capture) shows how to
  record, and how to send the recording in private with a Dropbox link. Recordings from BNSF, CSX, NS, CN and CPKC lines help most.
- Make the rail information of your line, and send it to [fredhub-packs](https://github.com/jschmall/fredhub-packs).
- Help to find the meaning of the signal codes of your railroad: [what to send](docs/technical/itc-railroads.md#how-to-help).
- Reports are public. Do not post live train positions, your exact location, or a recording or its link.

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
