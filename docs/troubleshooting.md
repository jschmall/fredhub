# Troubleshooting

Start with these three:

```sh
docker compose ps                      # is each container "healthy"?
docker compose logs --tail 50 fredd-eot    # what does the receiver say?
docker compose logs --tail 50 -t fredhub    # -t: with the time of each line (UTC)
```

Then open the **Receivers** page. It shows which receivers are on, their processing speed and their lost data.

## No dongle

fredd writes the reason to its log, stops, and starts again after a few seconds. `docker compose ps` shows the container as
"starting" for some minutes, then as "unhealthy".

| Log | What to do |
|---|---|
| `no RTL-SDR dongle found` | Connect the dongle. `lsusb` on the computer must show it (often "Realtek ... RTL2838"). Use a USB port or a powered hub that gives enough current. In a virtual machine, pass the USB device through |
| `no RTL-SDR dongle has serial number '...'` | The log lists the dongles that fredd found. Correct the input in `.env`, for example `FREDD_EOT_INPUT`. The example files have made-up serial numbers |
| `... dongles have serial number '...'` | [Give each dongle its own serial number](install.md#dongle-serial-numbers) |
| `usb_claim_interface error` or "device busy" | A different program uses the dongle, or two services have the same input. The Linux TV driver can also hold it: write `blacklist dvb_usb_rtl28xxu` in `/etc/modprobe.d/rtlsdr.conf` and restart the computer |
| `serial ?` in the list of dongles | fredd cannot read the dongle: usually no permission for `/dev/bus/usb`. Compare the `volumes` and `device_cgroup_rules` with the example file |
| `the enabled channels ... do not fit one SDR` | Use one dongle for each band, as the message says |

Docker Desktop on Windows and macOS does not give USB devices to containers. Use Linux, or an `rtl_tcp` server
(`FREDD_INPUT=rtltcp:HOST:1234`).

## The receiver is on, but there are no messages

1. **Wait for a freight train.** An EOT device sends about once a minute, and only while it is on a train. At the test site,
   trains are heard from some minutes to more than an hour. A passenger train usually has no EOT device.
2. **Look at the log line `fredd stats`** (one each minute):
   - `realtime` must be about 1.0. If it is lower, see [slow computer](#slow-computer).
   - `power_peak_dbfs` must go up when a train is near. If it never changes, examine the antenna and its cable.
   - `syncs` goes up from noise too. Only `frames` counts good messages.
3. **Antenna:** put it higher, vertical, with a view to the tracks. The device at the rear is low and has little power.
4. **Gain:** `auto` is a start. In `.env`, try fixed values, for example `FREDD_GAIN=40.2`, then lower ones. Near a strong transmitter,
   less gain can be better.
5. **Frequency error:** a cheap dongle can be off by 50 ppm or more. That is about 23 kHz on 457 MHz: too much. Find its error (for
   example with `rtl_test -p`) and set `FREDD_PPM`.
6. **HOT only:** the locomotive sends only from time to time, and `fredd-hot` needs `FREDD_PROTOCOLS: "hot"`.

To hear what is there, record the transmissions: set `FREDD_RECORD_DIR: "/rec"` and mount a volume at `/rec`.

### fredd decodes, but the hub shows nothing

- `FREDD_OUTPUT` must point to the hub: `json:udp:fredhub:5550` in the same compose file.
- For a fredd on a different computer, open the port `5550:5550/udp` in the compose file.
- `received` in `http://<hub>:8080/api/stats` must go up. `rejected` counts messages that the hub did not understand: use the
  same version for fredd and fredhub.

### No ITC messages

- Use an antenna for 220 MHz, not one for 450 MHz only.
- Set the [frequency error](install.md#frequency-error-itc). ITC does not work if it is more than a few hundred Hz.
- Your area can use other channels. Test the common channel 220.1375 MHz first: towers send their position there.
  If the towers name channels that fredd does not decode, the page Receivers and the fredd log show them. Set
  `FREDD_ITC_ADD_CHANNELS: "true"` to decode them too, or add them to `FREDD_ITC_CHANNELS`.
- Not each railroad line has ITC.

## The Live page is empty, or has no map

| What you see | Reason |
|---|---|
| No trains | No train is near. **Trains** shows the older ones |
| "Position unknown" | fredhub hears the train, but has no signal data for it. Positions need ITC and rail information for your line. That works on one line today, and is a work in progress for others: see the [roadmap](roadmap.md) |
| "Map off", and a table | The map needs the EOT, HOT and ITC receivers, all on. Receivers shows which one is not |
| No map, with all receivers on | There is no position, or the map is off. See the page **Setup** |
| **Setup** does not take the code | The code is in the newest lines of `docker compose logs fredhub \| grep "setup code"` |
| **Setup** shows a setting that you cannot change | The compose file sets it. Delete the line there, then `docker compose up -d` |
| "The rail lines are not on the map yet" | The OpenStreetMap server did not answer. fredhub tries again after some minutes, then each hour |
| The page says that it is not connected, and the log says `live socket refused` | A proxy changes the name of your hub: see [Network](configuration.md#network) |
| No track diagram | fredhub has no rail information for your line yet (work in progress), or your station is not on the line that it knows. `/api/itc/line` gives the `reason` |
| Signals show code numbers | The meaning of the codes of this railroad is not known: [itc-railroads.md](technical/itc-railroads.md) |

## No speed

Select "No data" to see the reason.

- **From the Doppler shift (EOT):** not shown now, because [the method is under test](pages.md#speed-from-the-doppler-shift). It needs an SDR input (not rtl_airband), your position or `FREDHUB_TRACK_DISTANCE_M`, and a train
  that passes the antenna at more than about 5 mph. Many trains give no clear result. This is normal.
- **From signals (ITC):** needs rail information for your line, with signals on both sides of your station. This is a work in progress outside
  the first line.
- **A wrong Doppler speed:** the nearest main line on the map is possibly not the line of the train. If all trains use one line, set
  `FREDHUB_TRACK_DISTANCE_M`.

## Slow computer

Signs: `realtime` below about 0.98, and `overflows` that go up.

- Look at `cpu_pct` on Receivers or in the log (% of one core). ITC needs the most: 20-25% of one core of a 2013 server processor
  (Xeon E3-1275 v3). A Raspberry Pi is not measured.
- In `.env`, set `FREDD_ITC_ENABLED=false` first. Keep `FREDD_ITC_GATE` on.
- Use one RTL-SDR for each band, not a wideband SDR at 6-10 MS/s.
- Lost data with a low processor load is a USB problem: connect the dongles to different USB controllers, or use a better cable or
  hub. For an Airspy, add `bitpack=true`.
- Full disk: reduce `FREDHUB_ITC_RAW_DAYS` and `FREDHUB_ITC_RETENTION_DAYS`.
- The first start after an update can take a minute or more, because the hub builds its tables again.

## A program starts again and again

The log repeats the reason. `docker compose ps` shows `Restarting` for the hub. fredd starts again inside its container, so
`docker compose ps` does not show a restart of fredd.

| Container | Usual reason |
|---|---|
| `fredd` | See [no dongle](#no-dongle). `watchdog: no progress` in the log: the SDR stopped answering; connect it again |
| `fredhub` | A wrong setting. The log names it, for example `set both FREDHUB_LAT and FREDHUB_LON, or neither` |

## Ask for help

[Open an issue](https://github.com/jschmall/fredhub/issues/new/choose). Issues are public. Include these things:

- the version (bottom of `/api/stats`, or next to the name in the menu)
- your compose file, without the token and your position
- the last 50 lines of the log
- what the Receivers page shows

The log has the serial numbers of your dongles: remove them.
