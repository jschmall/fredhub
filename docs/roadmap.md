# Roadmap

The goal: a person anywhere in the United States can install fredhub and find out what they can hear. They get correct pages
without a change to the code. Where a signal or a railroad is not supported, the page says so.
This page is the plan for that work. To help, [send a report](https://github.com/jschmall/fredhub/issues/new/choose) of what you hear in your area.

Today EOT, HOT and DPU should work in most places. The ITC part (positions, arrival times, direction, length) depends on the
IDs and codes of one railroad. It also depends on rail information that is made by hand ([line-data.md](line-data.md)). Gathering it for
more lines and railroads is a work in progress: until it is ready, expect delays, gaps and mistakes. Nothing below is done, unless it has a mark.

An issue number, for example "issue 36", is a number in the issue list of the maintainer. GitHub issues have different numbers.

## Step 1: radio IDs (wrong data, first)

fredhub names the owner of a radio only for these ID prefixes: `48` = base (radio tower), `49` = Union Pacific locomotive, `83` = Amtrak locomotive,
`4c21` = Union Pacific wayside. Other prefixes probably exist: one example, `38282d`, is in the README of OpenITC (not confirmed on
the air). fredhub now finds bases and locomotives without the prefix. All points of this step are done.

Code: `by_prefix`, `radio_kind`, `packet_radios` and `loco_end` in `crates/core/src/itc/link.rs`, `known_base` and `is_loco_prefix` in
`crates/hub/src/itc.rs`.

- [x] Learn bases from beacons, and locomotives from the `l.<rr>.<rr>+<number>` addresses, not from prefixes
- [x] When it is not clear which end is the locomotive, bind nothing
- [x] Find IDs in QSTAT, ACK, ACQ and CNTL by their position in the packet
- [x] A locomotive with an unknown prefix gets its whole visit, from its first packet, when it gives a locomotive address. Until then it stays
  an unknown radio: nothing else in the packets shows that it is not a wayside
- [x] The JSON names the kind of a radio (`base`, `locomotive`, `wayside`, `unknown`) and its railroad in two fields, not `up_loco`,
  `amtrak_loco` and `up_wayside`
- [x] Tests with made-up IDs outside the known prefixes, in both unicast directions
- [x] Replay stored packets: locomotives, visits and handovers on the known line do not get worse

## Step 2: tell the user what to expect

- [x] Coverage check: for a position, list the railroads near it and what each SDR can hear, also when the answer is "nothing"
- [x] Empty pages give the reason, for example "signals heard, but the meaning of this railroad's codes is not known"
- [x] Show which rail information is missing
- [x] Documentation: [how to import signal sites and lines](line-data.md)
- [x] ITC channels: use the channels that beacons announce, not only the nine defaults (`FREDD_ITC_ADD_CHANNELS`: off by default, on in the example compose file)
- [ ] Test the added channels on the air in an area that uses other channels than the nine defaults

## Step 3: line and railroad data

The [plan for data packs](technical/data-packs.md) has the format, the order of the values, licenses and open choices.

- [x] Learn wayside order, direction and signal facing from train movements ([itc-railroads.md](technical/itc-railroads.md#learned-from-the-trains)).
  Signals shows them. Tested on one line only
- [x] Use a learned line on Live and Trains when no line data is imported. Tested on one line only, with its import removed
- [x] Import a [data pack](line-data.md#data-packs) of one line from a file: directions and wayside positions, each value with evidence and
  confidence. Local corrections always win
- [x] Better pages on lines without imported data: a short name for a signal site, and an estimated arrival time in minutes. Tested on one line only,
  without its import
- [x] A [script](line-data.md#make-a-data-pack) that makes a data pack and does a check of it
- [x] A public collection of data packs: [fredhub-packs](https://github.com/jschmall/fredhub-packs), with the ODbL 1.0 license
- [ ] The first pack in the collection. The line is not decided (issue 37)
- [ ] Code tables in a data pack
- [ ] Load a pack by location, from a public collection
- [x] [Export a line](line-data.md#export-a-line), so that users can contribute
- [x] A list of the railroads, with what fredhub can read of each one: [railroads.md](railroads.md) (issue 69)
- [ ] Code tables for BNSF, CSX, NS, CN and CPKC, from evidence only ([itc-railroads.md](technical/itc-railroads.md))

## Step 4: busy and fast places

- [x] More than one line near the receiver: each line up to 3 miles away that passes it (tested with made-up lines only)
- [ ] Prove two lines near one receiver with real recordings
- [ ] Doppler speed: show it again when 10 trains or more agree with the wayside speed within 10 mph (`doppler_trial`, issue 40)
- [x] Doppler speed: the nearest main line can be the wrong one where lines run close together. It uses the line of the train, or gives no speed
- [x] Speed limits in the model: trains up to 125 mph between waysides, when more than one leg is fast (tested with made-up trains only). The
  Doppler limit stays at about 100 mph: trains with a rear device are slower ([architecture](technical/architecture.md))
- [ ] Prove trains faster than 90 mph with real recordings
- [x] Test the OpenStreetMap query in a large city. New York (8.2 MB, 7,535 tracks) and Chicago (8.6 MB, 9,379 tracks) work. The
  public server was full (HTTP 502) for 5 of 9 requests. fredhub tries again by itself

## Step 5: other people can run it

- [x] Published images for amd64 and arm64 (0.31.0)
- [x] First-run setup page
- [ ] One tester each in BNSF, CSX and NS territory
- [ ] An upload server, so that volunteers can send recordings with a private link (issue 38). The work is paused: the owner must decide if it continues
- [ ] A test on a real Raspberry Pi: hub, decoder and capture kit (issue 39)

One receiver site cannot prove steps 1 and 3 for other railroads. Recordings from another region are necessary:
the [ITC capture kit](https://github.com/jschmall/itc-capture) makes them.

## New features, in this order

The maintainer agreed to this order. No date is set. The other open items on this page have no place in this order.

1. [x] Parked trains: show a train that does not move for a long time as parked, with an option to hide it (issue 35)
2. [x] Rail crossings on the map: a layer of the Live map with public road and rail crossings, with an option to hide it (issue 44).
   The data comes from the US Department of Transportation. Crossing names (issue 33) use the same data
3. [x] Crossing names: show the name of the road crossing or street for a train with a known location, on Live (issue 33)
4. [ ] Train playback: a page with a map that shows the trains of the last 24 hours again (issue 31). The first version is the page Playback,
   with one rail line at a time. Not done: all lines on one map, and a filter for one railroad
5. [x] Railroad themes: the colors of large railroads, in addition to light and dark (issue 34). Seven railroads, listed in the
   issue. Colors only, no logos. The colors of signals and warnings stay the same in each theme

## Other open work

- [ ] Small leftovers of finished work (issue 41)

## Later, not decided

- Train alerts: a message on your phone when a train that you select comes near (issue 80)
- Sharing between hubs. This needs a policy first: opt-in, delay, and hidden receiver positions
- Work with ITCMon / ITC Watch servers (check the license first)
- Transit feeds (BART, MTA) as an internet layer, marked as not received by radio
- Does Norfolk Southern still use 161.115 MHz for EOT?
- A "train passing" sensor for MQTT and Home Assistant
- Doppler fit along the real shape of the track ([old plan](archive/positioning.md))
- Airspy and HydraSDR without SoapySDR ([old plan](archive/native-sdr.md))
- HOT fields other than address and command: the meaning is not confirmed

## Out of scope

- Decoding ACSES, E-ATC or subway train control
- Any code meaning that is a guess: an unknown code stays a number
