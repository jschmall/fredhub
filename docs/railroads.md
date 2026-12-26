# Railroads

This page shows which railroads fredhub can read today. It is about ITC, the 220 MHz radio of the train-control system I-ETMS.
The radios on a train (EOT, HOT and DPU) use the same format on each railroad, so they do not depend on this list.

| State | Meaning |
|---|---|
| **Known** | On one line or more, fredhub knows the radios, names the usual signal codes, and can find the trains. Other lines can be different |
| **Partly** | fredhub knows some of the radios, but not the signal codes |
| **Not yet** | The railroad uses ITC, but we have no recordings of it. fredhub must be able to receive it (inferred). Signals show code numbers |
| **Other system** | fredhub cannot read it |

The place of a signal is not part of fredhub. Each line needs its own [line data](line-data.md).

**Mark** is the code of the railroad on the map that the page [What can I hear?](pages.md#what-can-i-hear) uses. A dash (—) means that the
page does not know the railroad by a mark.

## Freight railroads

| Railroad | Mark | State | Notes | Source |
|---|---|---|---|---|
| Union Pacific | `UP` | Known | Confirmed on one line. Some code names are inferred, and some codes have no known meaning | 1 |
| BNSF Railway | `BNSF` | Not yet | Also uses ITC in Canada | 1, 4 |
| Canadian National | `CN` | Not yet | Not in service in Canada | 1, 4 |
| Canadian Pacific Kansas City | `CPKC` | Not yet | Not in service in Canada. Mexico is unknown. The two old railroads (CP and KCS) can have different codes | 1, 4 |
| CSX | `CSXT` | Not yet | | 1 |
| Norfolk Southern | `NS` | Not yet | | 1 |
| Alaska Railroad | `ARR` | Not yet | | 1 |
| Belt Railway of Chicago | `BRC` | Not yet | | 1 |
| Conrail Shared Assets | `CSAO` | Not yet | | 1 |
| Florida East Coast | `FEC` | Not yet | | 3 |
| Kansas City Terminal | `KCTL` | Not yet | Not at each control point | 1, 7 |
| Terminal Railroad Association of St. Louis | `TRRA` | Not yet | | 1 |

Other short lines are not in the list. For them, the use of ITC is unknown.

## Passenger railroads

A passenger train on the line of a freight railroad uses the signals of that railroad.

| Railroad | Mark | State | Notes | Source |
|---|---|---|---|---|
| Amtrak | `AMTK` | Partly | fredhub knows its locomotives, but not the signals on its own lines. Some lines have [other systems](#other-systems) | 1 |
| Brightline | `BLF` | Not yet | Florida | 3 |
| ACE (Altamont Corridor Express) | `ACEX` | Not yet | California | 2 |
| Caltrain | `JPBX` | Not yet | California | 1, 2 |
| COASTER (North County Transit District) | `SDNR` | Not yet | California | 1, 2 |
| Denver RTD | `DRTD` | Not yet | Colorado | 2 |
| MARC | `MARC` | Not yet | Maryland. Also uses ACSES | 2 |
| Metra | `NIRC` | Not yet | Illinois | 1, 2 |
| Metrolink | `SCAX` | Not yet | California | 1, 2 |
| NJ Transit | `NJT` | Not yet | New Jersey, New York. Also uses ACSES | 2 |
| Rail Runner Express | `NMRX` | Not yet | New Mexico | 1, 2 |
| SEPTA | `SEPA` | Not yet | Pennsylvania. Also uses ACSES | 2 |
| Sounder | `SDRX` | Not yet | Washington | 2 |
| South Shore Line | `NICD` | Not yet | Indiana, Illinois | 1, 2 |
| SunRail | `CFCR` | Not yet | Florida | 1, 2 |
| TEXRail | `TEXR` | Not yet | Texas | 2 |
| Tri-Rail | `SFRC` | Not yet | Florida | 1, 2 |
| Trinity Railway Express | `TRE` | Not yet | Texas | 2 |
| Virginia Railway Express | `VREX` | Not yet | Virginia, District of Columbia | 2 |

## Other systems

fredhub cannot read these systems, and there is no plan for them.

| Railroad | Mark | System | Notes | Source |
|---|---|---|---|---|
| A-train | — | E-ATC | Texas | 2 |
| Amtrak, Northeast Corridor | — | ACSES | | 5, 6 |
| Amtrak, parts of Michigan | — | ITCS | | 5 |
| FrontRunner | `UTF` | E-ATC | Utah | 2 |
| Long Island Rail Road | `LI` | ACSES | New York | 2 |
| MBTA | `MBTA` | ACSES | Massachusetts | 2 |
| Metro-North | `MNCW` | ACSES | New York, Connecticut | 2 |
| MetroRail | — | E-ATC | Texas | 2 |
| PATH | `PATH` | CBTC | New York, New Jersey | 2 |
| Shore Line East | — | ACSES | Connecticut | 2 |
| SMART | `SMRT` | E-ATC | California | 2 |
| WES | — | E-ATC | Oregon | 2 |

## Help

If you live near a railroad with "Not yet", your recordings can change that. See [how to help](../README.md#how-to-help).
For the meaning of signal codes, see [what to send](technical/itc-railroads.md#how-to-help).

## Sources

The sources show which system a railroad uses. They do not show that fredhub can receive it.

1. [90 FR 36279](https://www.federalregister.gov/d/2025-14631), August 2025: 21 railroads with I-ETMS lines.
2. [GAO-24-106329](https://www.gao.gov/products/gao-24-106329), table 2, January 2024: commuter railroads.
3. [91 FR 4783](https://www.federalregister.gov/d/2026-02018), February 2026: Brightline and Florida East Coast.
4. [BNSF, December 2025](https://bnsfbc.com/news/2025/12/09/327845-2/): the only railroad with train control of this kind in Canada.
5. [86 FR 40154](https://www.govinfo.gov/content/pkg/FR-2021-07-27/html/2021-15544.htm), July 2021, footnote 8.
6. [Federal Register 2025-08901](https://www.federalregister.gov/d/2025-08901), May 2025: ACSES II of Amtrak.
7. [Timetable of the Kansas City Terminal](https://kctrailway.com/wp-content/uploads/2026/08/KCT_Timetable_SI_8.14.2026.pdf), August 2026.

## Keep this page correct

The work for each railroad is in issue 69 of the maintainer. When the state of a railroad changes, change that issue and this page.
The page **What can I hear?** has its own copy of the marks (`RAILROADS` in `crates/hub/static/js/coverage-model.js`). A test compares it with this page.
