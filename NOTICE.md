# Credits

fredhub is an independent implementation. No code from the projects below is included.

- **Eric Reuter, PyEOT** (GPL-3.0), https://github.com/ereuter/PyEOT and the DEF CON 26 talk
  documented the EOT frame layout, the BCH generator polynomial and the check-bit key that fredhub
  implements, and (in code since removed from that repository) the HOT frame sync, address and command
  positions and the BCH(63,30) generator polynomial. Its sample recording `demo3eot.wav` is used as a test fixture: it is downloaded by
  `fixtures/fetch.sh` and is not redistributed in this repository.
- **russinnes/EOTDecode**, https://github.com/russinnes/EOTDecode was used as a reference decoder
  (minimodem + Python) to cross-check results on the sample recording.
- **trickv/traintap** (GPL-3.0), https://github.com/trickv/traintap: its notes on distributed power (DPU) at
  457.9250 MHz, train-pass correlation and Doppler speed estimation informed fredhub's DPU survey and
  speed estimate. Ideas only; no code is used.
- **Kevin Elliott, taclane and contributors, xng** (MIT or Apache-2.0), https://github.com/airframesio/xng, the decoder of the
  [Airframes](https://airframes.io) project. Its published protocol notes and decoders led to most of the decoding improvements in
  fredhub 0.26.0:
  - ITC: coherent detection of the bursts, which is the reason that weak packets decode better, and the field positions of the
    control, status and unicast packets.
  - HOT: the three copies of each command, and the chaining and message type bits.
  - EOT: the correct place and meaning of the battery charge bits.

  fredhub 0.27.0: the bit after an EOT frame that tells a repeater copy from a frame of the train itself, from the EOT work of
  taclane there.

  Each point was checked on fredhub's own recordings and then written new for fredhub; no code is used. Thank you to Kevin Elliott
  (https://github.com/kevinelliott), who wrote the ITC decoder and owns the project, and to taclane
  (https://github.com/taclane), whose EOT work there includes the battery field
  layout that corrected ours, and who told us about the rail decoders in xng.

## Included and used

- **rtl-sdr** 2.0.2 (GPL-2.0-or-later), https://gitea.osmocom.org/sdr/rtl-sdr: in the fredd image, compiled from the unchanged
  source. fredd starts its program `rtl_sdr` and loads its library to list the dongles. License and source version in the image:
  `/usr/share/doc/rtl-sdr/`.
- **SoapySDR** (BSL-1.0) with its Airspy and remote modules, **tini** (MIT) and the **Debian** system: in the fredd image, as Debian
  packages. Their licenses are in `/usr/share/doc/*/copyright` there.

- **Leaflet** 1.9.4 (BSD-2-Clause), https://leafletjs.com: the map page. Included unmodified in
  `crates/hub/static/vendor/leaflet/` with its license.
- **Fonts** (SIL Open Font License 1.1), from https://github.com/google/fonts: Archivo, Michroma, Montserrat, Open Sans, Oswald, Raleway and
  Roboto Condensed, for the headings with railroad colors. They are in `crates/hub/static/vendor/fonts/` with their licenses. Raleway is
  complete and unmodified; the other files have only the Latin characters and one weight. `scripts/build-fonts.py` makes them.
- **Highway-Rail Crossing Inventory** of the Federal Railroad Administration, U.S. Department of Transportation (public domain),
  https://data.transportation.gov/d/m2f8-22s6: rail crossings fetched at run time.
- **OpenStreetMap** data (ODbL), © OpenStreetMap contributors, https://www.openstreetmap.org/copyright:
  railway lines fetched at run time through the Overpass API; base map tiles.
- **OpenRailwayMap** tiles (CC-BY-SA 2.0), https://www.openrailwaymap.org: railway overlay on the map.
- **CARTO** basemaps (Positron, Dark Matter), © CARTO, https://carto.com/attributions: optional map
  background, used with the operator's own key.
- **Esri** World Light/Dark Gray Canvas tiles, © Esri and its data providers: optional map background.
