# Install

[Get started](../README.md#get-started) in the README installs the hub and one EOT receiver. This page covers the other setups.
Settings are in [configuration.md](configuration.md).

## What you need

- Linux on amd64 or arm64, with Docker and the Compose plugin. USB dongles need Linux.
- Internet access to get the images. You can also [build them yourself](#build-the-images-yourself).
- One dongle for each receiver, or one wideband SDR.

## How the parts connect

Each `fredd` container is one decoder with one SDR of its own. All of them send JSON messages to the `fredhub` container on
UDP port 5550. fredhub keeps the history in one SQLite file, in the Docker volume `fredhub-data`, and serves the web page
on port 8080.

## Choose a setup

| | One RTL-SDR for each receiver | One wideband SDR |
|---|---|---|
| Hardware | One dongle for each role, about 1 MS/s (ITC: 2.4 MS/s) | Airspy Mini (6 MS/s) or Airspy R2 (10 MS/s), through SoapySDR |
| fredd services | `fredd-eot`, `fredd-hot`, `fredd-itc` | One, with `FREDD_PROTOCOLS=eot,hot` |
| Processor use | Lower | Higher |
| DPU | 457 MHz channels on the EOT dongle, 452 MHz on the HOT dongle | All four channels |
| Stop one role | `FREDD_EOT_ENABLED=false` (or `HOT`, `ITC`) in `.env` | Change `FREDD_PROTOCOLS` |

You can mix them. ITC always needs a dongle and a fredd of its own.

## RTL-SDR dongles

`docker-compose.example.yml` has one service for each role. It reads the usual settings from the file `.env` in the same folder:
[.env.example](../.env.example) is an example. Without `.env`, all three receivers are on, with made-up serial numbers.

| Service | Receives (MHz) | Automatic center (Hz) | Automatic sample rate |
|---|---|---|---|
| `fredd-eot` | EOT 457.9375; DPU 457.925, 457.950 | `457737500` | `960000` |
| `fredd-hot` | HOT 452.9375; DPU 452.925, 452.950 | `452737500` | `960000` |
| `fredd-itc` | ITC 220.1125, 220.1375, 220.4125, 220.4375, 220.7125, 220.7375, 220.7625, 221.1125, 221.7625 | `221056250` | `2400000` |

1. In `.env`, set `FREDD_EOT_ENABLED`, `FREDD_HOT_ENABLED` and `FREDD_ITC_ENABLED` to `true` for each dongle that you have, and to `false` for the
   others. A disabled container keeps running and shows as "Disabled" on the Receivers page.
2. Set `FREDD_EOT_INPUT`, `FREDD_HOT_INPUT` and `FREDD_ITC_INPUT` to the serial number of the dongle, for example `rtlsdr:EOT1`.
3. Run `docker compose up -d`.

If your compose file is from version 0.38.1 or older, it does not read these names. Then set `FREDD_ENABLED` and `FREDD_INPUT` of each service in the
compose file.

fredd selects the center frequency and the sample rate. With other channels, the center can be different. The log shows
it at the start. If the channels do not fit in one SDR, fredd stops, and the log tells you what to change.

The example sets `FREDD_ITC_ADD_CHANNELS: "true"` on `fredd-itc`. Thus fredd also decodes other ITC channels that the
radio towers name, if the dongle can receive them. The center frequency does not change.

### Dongle serial numbers

With two or more dongles, select each one by its serial number. Positions (`rtlsdr:index=N`) can change when you add or
move a dongle. Many dongles have the same serial number `00000001` when they are new. fredd does not start if two
dongles have the serial number that you selected.

Give each dongle a unique serial number:

```sh
docker compose down                       # no other program may use the dongle
# connect only one dongle, then:
docker compose run --rm --entrypoint rtl_eeprom fredd-eot -d 0 -s EOT1
```

Answer `y`, disconnect the dongle and connect it again. Do the same with the next dongle and another name. Put the names in
`.env`: `FREDD_EOT_INPUT=rtlsdr:EOT1`.

- fredd compares the full serial number. `rtlsdr:01` means serial number `01`, never position 1.
- At the start, the log lists all dongles with position and serial number: `docker compose logs fredd-eot | grep rtlsdr`.

### Frequency error (ITC)

EOT, HOT and DPU accept the error of a dongle with a TCXO. ITC does not: it needs an error below a few hundred Hz, and 1 ppm
is 221 Hz there.

1. In `.env`, set `FREDD_ITC_PPM=0`, and run `docker compose up -d`.
2. Find `itc_offset_hz` in `docker compose logs fredd-itc`. It is the error that is left, from the last 64 tower beacons.
3. Change `FREDD_ITC_PPM` by about one for each 221 Hz (whole numbers only). If the error gets larger, use the other sign.

If the dongle is far off, fredd hears no beacon and gives no value. Then try values between -10 and 10.

## One wideband SDR

HOT and EOT are 5 MHz apart, so the SDR must receive about 6 MHz at once. An RTL-SDR cannot do this. Use the commented
`fredd` service of the example file in place of `fredd-eot` and `fredd-hot`:

```yaml
FREDD_INPUT: "soapy:driver=airspy"         # add ,serial=<hex serial> with several Airspys
FREDD_PROTOCOLS: "eot,hot"
FREDD_SAMPLE_RATE: "6000000"               # Airspy Mini; an Airspy R2 needs 10000000 (2.5 MS/s is too narrow)
FREDD_GAIN_ELEMENTS: "LNA=10,MIX=8,VGA=10" # or FREDD_GAIN for one value
FREDD_DPU: "457925000,452925000,457950000,452950000"
```

- The image has the SoapySDR modules for Airspy and for SoapyRemote only.
- If the Airspy shares a USB controller with other busy SDRs, add `bitpack=true` to the input
  (`soapy:driver=airspy,bitpack=true`). It sends 12-bit packed samples: a quarter less USB traffic.
- An SDR on a different computer works through SoapyRemote:
  `soapy:driver=remote,remote=tcp://192.0.2.20:55132,remote:driver=airspy,remote:prot=tcp`. It needs about 190 Mbit/s at
  6 MS/s and 320 Mbit/s at 10 MS/s with 16-bit samples, and half of that with `remote:format=CS8`. A local SDR is simpler.

## rtl_airband as the source

If rtl_airband (RTLSDR-Airband) already receives 457.9375 MHz, it can send the audio to fredd, and you need no more hardware.
Add this output to the channel:

```
outputs: ({ type = "udp_stream"; dest_address = "<fredd host>"; dest_port = 5555; continuous = false; });
```

Then use the commented `fredd-airband` service of the example file. Audio has no radio level and no carrier frequency, so
there is no Doppler speed with this source.

## Receivers on other computers

A fredd on a different computer can send to the same hub. Remove the comment sign at the port `5550:5550/udp` of `fredhub`,
and set `FREDD_OUTPUT: "json:udp:<hub address>:5550"` there. UDP port 5550 has no password: open it only in your own network.

## Your position

Open the page **Setup** and save your position in decimal degrees. West is negative. You can also set
`FREDHUB_LAT` and `FREDHUB_LON` in the compose file. The position is for the map, the distance to the track and the Doppler speed. The page asks for a
[setup code](configuration.md#the-page-setup) from the log. It can also save the name of the place, the time zone and the speed units. This sends your position to other servers: see [privacy](configuration.md#map-and-privacy).

## Update

1. Read [CHANGELOG.md](../CHANGELOG.md) for each version after yours.
2. [Make a backup](#back-up-and-restore).
3. In `.env`, set `FREDHUB_VERSION=X.Y.Z` to the new version. If you have no `.env`, make one with this line. The versions are on the
   [releases page](https://github.com/jschmall/fredhub/releases). fredd and fredhub use the same version.
4. Get the images and start them:

   ```sh
   docker compose pull
   docker compose up -d
   ```

5. Make sure that the page shows the new version, next to the name in the menu.

**Go back:** set the old version in `.env` and run `docker compose up -d`. If the changelog says that the old version cannot open the new
database, also [restore the backup](#back-up-and-restore).

The hub converts its database at the start when that is necessary. An older version
cannot always open a converted database, so keep the backup until the new version works. The example compose file can
have new settings: compare [the new one](../docker-compose.example.yml) with yours. The names of the receivers in `.env.example` work only with
a compose file that has them.

If your compose file is from version 0.30.0 or older, it builds the images. It still works in the folder of the repository: run
`git pull` and `docker compose build fredd-eot fredhub` in place of `docker compose pull`. To use the ready images, take the `image:`
lines of the new example file and delete the `build:` lines.

## Build the images yourself

The build compiles Rust code: on a small computer it is slow, and it needs some gigabytes of disk space. You can also
[build on a different computer](development.md#images).

```sh
git clone https://github.com/jschmall/fredhub.git && cd fredhub      # for an update: git pull
cp docker-compose.example.yml docker-compose.yml                     # only the first time
cp .env.example .env                                                 # only the first time
docker build -f docker/Dockerfile --target fredd -t fredd:local .
docker build -f docker/Dockerfile --target fredhub -t fredhub:local .
```

In `docker-compose.yml`, set `image: fredd:local` and `image: fredhub:local`. Then run `docker compose up -d`.

## Back up and restore

The history, the imported line data and the cached rail lines are in the volume `fredhub-data`. Stop the hub, so that the copy is
complete:

```sh
docker compose stop fredhub
docker compose cp fredhub:/data "./backup-$(date +%F-%H%M)"
docker compose start fredhub
```

Use a new folder for each backup. If the folder exists, Docker puts the copy in a folder `data` inside it, and the old backup stays in its place.

Restore, with the name of your folder:

```sh
docker compose stop fredhub
docker compose run --rm --entrypoint sh fredhub -c 'rm -f /data/fredhub.sqlite*'
docker compose cp ./backup-YYYY-MM-DD-HHMM/. fredhub:/data
docker compose start fredhub
```

Back up `docker-compose.yml` and `.env` too. `docker compose down` keeps the volume. `docker compose down -v` **deletes the history**.
