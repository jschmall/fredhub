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
- **Airframes xng** (MIT or Apache-2.0), https://github.com/airframesio/xng: its protocol notes gave the meaning of the EOT battery
  bits, the HOT chaining and message type bits, the three HOT blocks, the field positions of the ITC control, status and unicast
  packets, and the idea to detect ITC bursts coherently. Each was checked on our own recordings. No code is used.

## Included and used

- **Leaflet** 1.9.4 (BSD-2-Clause), https://leafletjs.com: the map page. Included unmodified in
  `crates/hub/static/vendor/leaflet/` with its license.
- **OpenStreetMap** data (ODbL), © OpenStreetMap contributors, https://www.openstreetmap.org/copyright:
  railway lines fetched at run time through the Overpass API; base map tiles.
- **OpenRailwayMap** tiles (CC-BY-SA 2.0), https://www.openrailwaymap.org: railway overlay on the map.
- **CARTO** basemaps (Positron, Dark Matter), © CARTO, https://carto.com/attributions: optional map
  background, used with the operator's own key.
- **Esri** World Light/Dark Gray Canvas tiles, © Esri and its data providers: optional map background.
