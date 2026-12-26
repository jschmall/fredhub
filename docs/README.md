# fredhub documents

## Use it

| Document | Content |
|---|---|
| [install.md](install.md) | Choose a setup, set dongle serial numbers, wideband SDRs, update, back up |
| [configuration.md](configuration.md) | The file `.env`, and every setting of fredd and fredhub |
| [pages.md](pages.md) | What each web page shows and what it needs |
| [railroads.md](railroads.md) | Which railroads fredhub can read today |
| [use-the-data.md](use-the-data.md) | Send the data to your own programs, Prometheus or alerts, with examples. fredd without the hub |
| [troubleshooting.md](troubleshooting.md) | No dongle, no messages, empty pages, no speed, slow computer |
| [glossary.html](glossary.html) | The words of the web pages and the technical terms (open it in a browser) |
| [roadmap.md](roadmap.md) | What does not work yet, and the plan |
| [line-data.md](line-data.md) | **Optional and experimental**, for advanced users: make your own signal sites and lines |

## Technical

| Document | Content |
|---|---|
| [technical/architecture.md](technical/architecture.md) | How fredd and fredhub work, and how trains are put together |
| [technical/protocols.md](technical/protocols.md) | EOT, HOT and DPU on the air |
| [technical/itc.md](technical/itc.md) | ITC (220 MHz) on the air, in fredd and in the hub |
| [technical/itc-railroads.md](technical/itc-railroads.md) | Signal codes: what is known for each railroad |
| [technical/data-packs.md](technical/data-packs.md) | Rail data that people can share: the file format, which value wins, and the plan for the rest |
| [technical/messages.md](technical/messages.md) | The JSON messages of fredd |
| [technical/http-api.md](technical/http-api.md) | The HTTP API and the live WebSocket |
| [technical/metrics.md](technical/metrics.md) | Prometheus metrics |
| [technical/web-ui.md](technical/web-ui.md) | Rules for the web pages |
| [development.md](development.md) | Build, test and release |

## Old plans and mockups

These describe ideas and decisions at one point in time. They are **not** a description of the current program.

| Document | State |
|---|---|
| [archive/ui-design.md](archive/ui-design.md), [mockups](archive/ui-mockups/) | Plan of the current web pages; built in 0.12.0-0.20.0 |
| [archive/positioning.md](archive/positioning.md) | Plan for train positions; the ITC part is built, the rest is not |
| [archive/native-sdr.md](archive/native-sdr.md) | Plan for Airspy and HydraSDR without SoapySDR; not built |
