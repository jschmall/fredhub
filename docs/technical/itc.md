# ITC (220 MHz PTC radio): protocol notes for the receiver

Clean-room description of what `crates/core/src/itc/` implements. Sources: the public FRA report *PTC
Communications: Cybersecurity Technology Review and Concept of Operations* (DOT/FRA/ORD-23/39), the FRA-hosted
ITC radio specifications, patent US10160466B1 (wayside message body), our own analysis of receive-only test
recordings, and protocol facts others reverse-engineered. OpenITC (GPL-2.0) was used as an analysis tool only. No code from
it, or from any analysis script derived from it, is in this repository. Receive only (see
[development.md](../development.md#ground-rules)).

Confidence labels follow the analysis: **confirmed** (every message agrees, or a document states it),
**probable** (strong evidence, not proved), **inferred** (our reading), **unknown**. The parser in `link.rs`
tags every field with one of these.

## Physical layer (confirmed)

- 25 kHz channels, centre = 217.5875 MHz + n × 25 kHz. Channel 102 (220.1375 MHz) is the common channel.
- π/4-DQPSK. Half rate (HR) 8 ksym/s = 16 kbps; full rate (FR) 16 ksym/s = 32 kbps. The whole packet (sync,
  header, body) is at its own rate, and nothing in the packet says which: the receiver demodulates both rates.
- Phase advance from one symbol to the next → dibit, first bit first: +π/4 `00`, +3π/4 `01`, −π/4 `10`,
  −3π/4 `11`. No scrambling. Bits pack MSB first into bytes.
- Pulse shape: **unknown**. The receiver uses a plain low-pass channel filter (5 kHz HR, 9 kHz FR at
  48 kS/s, chosen on the test recordings) and picks the best of 12 sample phases per symbol.
- Sync: 64 bits `f337eeb637660672`, MSB first, up to 10 bit errors accepted. No preamble needed.
- Detection: the 32 sync symbols and the 24 header symbols (encoded again after the header is decoded) are known, so they give
  the carrier phase and a finer frequency error. The body is then detected coherently: a second-order loop follows the carrier, and
  each symbol is compared with the decided symbol before it. If the CRC fails, the differential bits are tried. On the 657 test
  recordings this, with the filters and sync limit below, gives 5,350 good packets where the differential detector gave 4,743; two
  hours of noise give none.

## Header (confirmed)

48 coded bits right after the sync: a K=7 rate-1/2 convolutional code, **tail-biting**. Register bit 0 = current
input, bit k = input k steps earlier. Outputs: parity(register & 0x6d) first, then parity(register & 0x4f)
(octal 133 and 171). The encoder starts in the state of the last 6 info bits, so a decoder that assumes start
state 0 loses most headers. The receiver runs a soft-decision Viterbi from each of the 64 start states, keeps the
paths that end in the same state, and takes the best.

24 info bits, first decoded bit = bit 23 of V: length (9) | mode (4) | type (8) | check (3). The check is a CRC-3,
polynomial x³+x+1, init 0, over the whole word (remainder 0 = valid). The receiver also requires length ≤ 192,
mode = 1 (the only value seen in valid packets), type ≠ 0 and a type high nibble of 0, 3, 5 or 7.

## Body (confirmed)

- L = header length = payload bytes + CRC. B = ⌊L/12⌋ + 1 RS codewords (when L is a multiple of 12, the last
  codeword holds no data). On air: E = L + 4B bytes.
- RS(16,12) over GF(2⁸), polynomial 0x11d, α = 2, generator roots α⁰..α³ (fcr 0). Systematic: 12 data bytes then
  4 parity; byte 0 is the highest-degree coefficient. The last codeword is shortened: zeros fill the data
  bytes it does not carry.
- Interleaving is on bytes: write the codeword stream row by row into rows of 16, read column by column (skipping
  positions past E).
- CRC-16/ARC (0x8005 reflected, init 0, no final XOR) over the L bytes, CRC last, low byte first.
- The receiver retries a block that fails errors-only decoding with its 2 least reliable bytes as erasures.
  It does not go further: 4 erasures would accept any block and leave only the CRC.

Payload: L − 2 bytes for types 0x01–0x05, 0x70 and 0x07 of length 10 (fredd before 0.11.0 split 0x07 too; the hub
joins the stored payload and tail again when it reads them). For the other types, the 4 bytes before the CRC are kept
apart as `tail` (the HMAC for the wayside types; unknown for the others), leaving L − 6 bytes.

## Link types

| Type | Name | What is parsed | Confidence |
|---|---|---|---|
| 0x01 | QSTAT | remote ID at byte 0, base ID at byte 3 | confirmed |
| 0x02 | beacon | `88` tag, base ID 3, lat and lon (int32 BE / 600000), local channel, rate, util, list byte, channel list, rest | position, channels confirmed; util, list byte probable; rest unknown. Type 0x02 without the `88` tag: raw |
| 0x03 | ACK | remote ID at byte 0, base ID at byte 3; byte 6 is not an ID | probable |
| 0x04 | ACQ | remote ID at byte 1, base ID at byte 4 | probable |
| 0x05 | CNTL | base ID 3, sequence 1, unknown 1, total 1, unknown 2, `11` + number of entries (6 bits), unknown 3, then per entry: remote ID 3, amount 1 (slots, probably). The total is the sum of the amounts | layout confirmed (12,000 of 12,000 stored packets); meaning of the amount probable |
| 0x06 | TIME | radio ID 3, then yy mm dd hh mm ss (UTC) | probable (matches receive time) |
| 0x07 | base timing (name probable) | only length 10; payload L-2 = 8 bytes, no tail: base ID (3, confirmed), sequence (+1 per packet, wraps, confirmed), byte 4 (raw, unknown), offset to the base's slot cycle in ~4 ms units (`offset_dsu`, probable; `offset_ms` = x4), local channel (probable, matches the beacon), byte 7 (raw, unknown). Other lengths are misread headers: raw. Seen from one base, at the start of a 4 s superframe | partly |
| 0x33, 0x34 | wayside status (0x33 always half rate, 0x34 always full rate, same body) | WIU address (40 bits = 12 decimal digits `7 RRR LLL GGG SS`), TTL 1, vital message type 6, version 5, time mod 16 (4), sequence 8, device status | layout confirmed; signal code names inferred |
| 0x70 | unicast | radio header `src 3 dst 3`, message serial 1 (`seq`), position of the first segment 1 (`segment`), priority 4 bits + number of segments 4 bits (`priority`, `segments`), then the segments of 12 bytes; on first packets (segment 0) the network header `src 3 dst 3 seq 2 ?? 2 len 2`, then `$HS,` handshake (`03 id 03 len address`) or `18 00 00 ?? ?? ?? ??`, destination address NUL, source address NUL, EMP header (`04 | type 2 | version 1 | flags 1 | length 3 | number 4 | Unix time 4`) | headers probable (the length fits the segment count in 4,000 of 4,000 packets); addresses and EMP layout confirmed. `frag` and `len` are older names of the same two bytes |
| others | | raw bytes only | unknown |

If a QSTAT, ACK, ACQ or CNTL does not fit its layout, the parser looks for IDs with a known prefix (48 base, 49 UP locomotive, 83
Amtrak locomotive, 4c21 UP wayside radio) instead. Until 0.25.0 it always did, and missed one in five of the radios that CNTL packets name.

Only 0x33 and 0x34 carry wayside status. A survey of our own decoder's output (1.5 h of live traffic, 30,413
wayside packets; and the 1,109 wayside packets of the test recordings) found no other wayside type: the types
0x30–0x32 and 0x35–0x38 in older notes were headers that the reference decoder misread, and the same packets decode
as 0x33/0x34 here. Status lengths seen: 2, 3 and 4 bytes (link lengths 16, 17, 18).

Wayside device status: an MSB-first bit stream, each field read lowest bit first. Switches come first (2 bits,
received `01` normal, `10` reverse, `00` in transit, `11` error), then signals (5 bits). How many of each is set per
wayside (`link::Layout`):

- On the line where it was confirmed, 2 status bytes = 2 signals and 3 bytes = 1 switch + 3 signals; one site there
  sends 2 switches + 4 signals in 3 bytes, and one wayside on another line sends 4 bytes.
- A layout **fits** a status when the status is the layout's bits rounded up to bytes, the bits after the last
  device are zero and no switch reads `11`. `link::detect_layout` tries up to 4 switches and 8 signals against every
  status of a wayside; of those that fit, the one whose codes are most often named in the railroad's table wins (then
  the default for the length, then fewer devices). Detected layouts are **inferred**.
- fredd's parser reads each packet alone (the length's default if it fits, else the detected one). The hub reads
  every wayside again with its own layout: an imported override (confirmed or inferred, as the import file says;
  `mismatch` when a status does not fit it), else one detected from all its stored statuses.

Signal codes are railroad-specific and no public document names them. Each railroad's table is a data file in
`crates/core/data/itc-codes/<number>-<name>.tsv` (`railroad`, `name`, then `code aspect status evidence` rows;
status confirmed, inferred or unknown; see [itc-railroads.md](itc-railroads.md)). A code that is not in the table,
is listed as unknown, or belongs to a railroad without a table has no name: it shows as its number. UP (802) is the
only table so far, all inferred from train passages: 15 stop, 14 restricting, 30 dark, 8 approach, 6 middle aspect,
3 clear, 9/11/12 diverging.

ITC addresses in 0x70 payloads are ASCII: `l.<rr>.<rr>+<number>[.<app>]` locomotive, `w.<rr>.<line+group>.<device>.<app>`
wayside, `b.<rr>.<app>` back office, `c.<...>.log.gz` a file name. A locomotive address is credited to the radio that a
handshake names for itself (it is the same radio as by prefix in 406 of 406 stored packets), else to the end whose own address it is,
else to the end that is not a base (48xxxx). If that is not clear, to none. The payload is never cut short: addresses start after about byte 28.

### Channels that beacons name

- The **local channel** (payload byte 12) is the base's own channel: confirmed, each base sends on the channel that it names. The
  ITCR system specification (2012) says that a base controls one local channel, and that the common channel is the same everywhere.
- The **channel list** (from byte 16) has 6 channels: 127, 126, 125, 114, 113, 101, the same in all stored beacons of every base.
  Some bases have a local channel that is not in it (141 and 167). Its meaning is inferred: the "primary local channels", which
  the specification puts in the lower half of the band (220-221 MHz). So the list can be the same in the whole country, and the local
  channel is the field that shows what a different area uses.
- The specification lists 14 channels for the whole country: 102, 113, 114, 125, 126, 127, 136, 142, 153, 154, 165, 166, 167 and 176. Seven
  of them are not in fredd's default list: 220.9875, 221.1375, 221.4125, 221.4375, 221.7125, 221.7375 and 221.9875 MHz. Not tested
  on the air. All channels from 220 to 222 MHz are inside the default capture.
- Some beacons have the tag `8a` in place of `88` (about 1 in 700) and the same layout. The meaning is unknown, and
  the parser leaves them raw.

## fredd

`FREDD_PROTOCOLS=itc` runs `itc::wideband::ItcBank` on one IQ input. Defaults: 2.4 MS/s, center 221.05625 MHz (automatic,
no need to set `FREDD_CENTER`; another center is chosen if a channel of your own list would be missed or sit on it), and the
nine channels 220.1125, 220.1375, 220.4125, 220.4375, 220.7125, 220.7375, 220.7625, 221.1125 and 221.7625 MHz
(`FREDD_ITC_CHANNELS`). The sample rate must be a multiple of 48 kS/s.

- **Channelizer**: one overlap-save FFT channelizer for all channels (`wideband::FftBank`). Each block of input
  (19,200 samples at 2.4 MS/s, 14,000 of them new) gets one forward FFT. For each channel, the 384 bins around its
  offset are multiplied by the low-pass response, folded to 48 kS/s and inverse-transformed (384 points). The result
  is the same as mixing the channel to 0 Hz, filtering it with a Kaiser FIR (flat to 11.5 kHz, 70 dB down from
  13.5 kHz, about -6 dB at 12.5 kHz, like the filter of the test recordings) and keeping every 50th sample. Offsets
  that are not on the 125 Hz bin grid are finished with a rotator at 48 kS/s.
- **Gate** (`FREDD_ITC_GATE`, on by default): each 10 ms the channel power is compared with a noise floor that falls
  quickly and rises slowly while the gate is closed. The gate opens 10 dB over the floor, decodes from 0.3 s before
  that, and closes after 0.5 s below 6 dB over the floor. Each opening gets a fresh receiver. A gate open for 60 s
  raises a floor that lies below every frame of that time.
- **Named channels** (`crates/fredd/src/announced.rs`): fredd counts the local channel and the list of each beacon with a good
  CRC. A channel that two beacons named counts. With `FREDD_ITC_ADD_CHANNELS=true`, fredd adds it to the channelizer if it is inside the
  capture (at most 16; the center does not change). If not, it is in `itc_missing_channels` of the stats and once in the log. Nothing is
  stored: after a start, fredd learns the channels again. A quiet channel costs about 0.1% of a core, a busy one about 1%.
- **Times**: the sample index of the sync start, converted to wall-clock time from the arrival time of the samples
  (RTL-SDR inputs are read in their own thread, which stamps each block).
- **Frequency error**: each packet carries the carrier offset measured over its sync word. Base stations are
  GPS-locked, so the mean over the last 64 beacons (`itc_offset_hz` in the stats) is the SDR's error left after
  `FREDD_PPM` (1 ppm = 221 Hz). fredd does not correct it.
- **Output**: every packet with a good CRC as `itc_packet` (see [messages.md](messages.md#itc-packets)), beacons also as `itc`.

## Hub: locomotives, visits and waysides

The hub stores every packet (`itc_packets`) and builds a model from them (`crates/hub/src/itc.rs`). Each packet is
applied once, in id order. Base stations are learned from the packets that only a base sends (beacon, base timing, CNTL with a
valid layout), heard at least twice, into `itc_known_bases`; the prefix 48 counts as a base too. A cursor in `itc_model` remembers the last one, so a database from 0.10.0 (or a new model
version) is built from the stored packets at start-up, and live packets are applied as they arrive after that.

- **Locomotives** (`itc_locos`): radio ID → railroad and road number, learned from the `l.<rr>.<rr>+<n>` addresses
  in unicast packets (`fields.loco`), with first and last seen, packet count and source (`live`, `import`). Road
  numbers are reused and radios move: a radio heard with a new number, or a number on a new radio, gets a new row and
  a log line. Old rows keep their time range. A radio's name at a time is the binding that started last before it.
  Seed: `fredhub --import-locos FILE` or `POST /api/itc/locos/import` (needs the ingest token), with a TSV that has the
  columns `radio` and `address` (optional `packets`, `first_utc`, `last_utc`; `#` lines are skipped).
- **Sightings** (`itc_sightings`): each radio that is not a base, named by a QSTAT, ACK, ACQ, CNTL or unicast packet,
  with the base the packet names (the base end of a unicast), channel and link type. Packets name one base. A run of
  sightings of one radio by one base, link type and channel, no more than 5 minutes apart, is one row with its count
  (`n`), first and last time and first packet.
- **Which radio is a locomotive**: one with prefix 49 or 83, one with a road number, or one that gives an address of its own that
  starts with `l.` when the rest is cut off or not readable (`itc_loco_radios`; confirmed by the address format, not by the number). The hub
  does not make up a number: the page shows the radio ID and "number unknown". These things are no proof, and the hub does not use them:
  that a radio moves between bases (in 4 days of data on one line, 26 of 31 radios with a wayside prefix registered at two bases or more), or that it has the same
  first byte as a known locomotive (one prefix can have several kinds of radio; not known for other railroads).
- **Visits of other radios** (`itc_radio_visits`, `itc_radio_visit_bases`): the hub keeps the visits of each radio that is not a base and not a
  known locomotive apart. No page and no route shows them: most are waysides. When the radio turns out to be a locomotive, they move to
  the locomotive visits, so its visit starts at its first packet, not at the one with the number. A number that comes later goes to the
  same visit. Train records of the last day get the locomotive at once, older ones at the next start of the hub.
- **Visits** (`itc_visits`, `itc_visit_bases`): the sightings of one locomotive radio, no more than `FREDHUB_ITC_VISIT_GAP` minutes apart (default 10). The base handover is the sequence of
  serving bases. An ACQ, ACK or unicast packet (registration traffic) moves the serving base at once. CNTL and QSTAT
  move it only after 3 in a row from the new base, because a base still names a locomotive for a while after it left.
  Radio IDs are found by prefix, so a few are false (seen once or twice): the API hides visits with fewer than 3
  sightings by default. The busiest false ones were pairs `49…` / `83…` with the same last two bytes: one
  varying byte of CNTL and ACK packets, after the sender's ID, read with the two bytes that follow it.
  Since 0.21.0 the parser (and the hub, for an older fredd's fields) reads no ID at payload byte 3 of a CNTL or byte 6 of
  an ACK: no bound radio is ever there.
- **Waysides** (`itc_waysides`, `itc_wayside_changes`): one row per WIU address (railroad, line, group, SS from the
  address; name, subdivision, milepost, position and a layout override from an import, below), with the latest
  device status and a history of changes (the first state too). A change is a status that differs from the last one,
  whatever the link type (0x33 and 0x34 carry the same status for one wayside). A wayside repeats a new status every 4 s
  for 120 s after a change, then about every 15 min; each change stores the wayside's packet before it (`prev_ms`) and the
  transmissions heard with the new status within 130 s (`burst_n`, `burst_ms`; 0x33 and 0x34 of one count once), so the
  train model can tell a change heard as it happened from one first heard in a keepalive ([architecture.md](architecture.md#train-model)). A message older than the current state
  (a late relay) does not change it. Devices keep the code (signals) or bits (switches). A signal also gets the
  name from the railroad's code table with its status, but never for an unknown code. The history is read again
  from its stored statuses when an import changes the layout, when a new status rules out the detected layout, and
  when the code tables change (a fingerprint of the tables is kept in `itc_model`).
- **Wayside import**: `fredhub --import-waysides FILE` or `POST /api/itc/waysides/import` (ingest token), a TSV keyed
  by `wiu` (or `wiu_address`) with any of `name`, `subdivision`, `milepost` (a leading `~` is allowed), `lat`, `lon`,
  `position_source`, `position_confidence`, `position_error_m`, `switches` + `signals` (both, or both empty to drop
  the override), `layout_status` (`confirmed` or `inferred`, default inferred) and `signal_directions` (signals that do not
  follow `first_signal`, for example `2=falling;4=rising`). A bad `signal_directions` cell refuses the file. A changed one
  builds all train records again. An empty cell clears the field, a
  missing column leaves it. A wayside not heard yet gets a row; one heard but not in the file keeps empty fields.
  Other columns (`notes`) and `#` lines are skipped. `scripts/wayside-positions.py` makes such a file from
  mileposts: it fits milepost → position along one subdivision from the FRA Highway-Rail Crossing Inventory and the
  OSM rail lines, and writes an error estimate per wayside. The file is site data: keep it out of the repository.
  User guide: [line-data.md](../line-data.md).
  `scripts/fetch-rail-data.py fetch` gets a line's public inputs on demand, on the development machine (the hub never
  fetches them): the FRA crossings (Socrata m2f8-22s6), the FRA milepost points (Socrata ugux-y9xm, the table behind the
  map view q97d-bh4x, whose CSV export and ArcGIS source are not reliable), and the NTAD rail network lines and nodes
  (BTS ArcGIS, paged), with a manifest (source, query, time, rows) and a cache. Each milepost point gets the subdivision
  of the nearest NTAD main line; `wayside-positions.py --fetched DIR --mileposts-subdiv REGEX` reads the folder.
  `fetch-rail-data.py sidings DIR --waysides FILE` lists NTAD siding ends with estimated mileposts against the control
  points of an import file (a check for missing or misplaced control points; NTAD nodes are topology, not waysides).
- **Lines** (`itc_lines`): per railroad and line, what rising group numbers mean (north, ...), which way signal 1
  faces (the other signals face the other way, except those in `signal_directions` of a wayside), milepost equations, from `fredhub --import-lines FILE` or `POST /api/itc/lines/import` (ingest token), a
  TSV with `railroad line rising falling first_signal [equations status evidence]`. Site data: keep it out of the
  repository. The train model reads it ([architecture.md](architecture.md#train-model)).
- **Data packs** (`packs`, `pack_sites`): the same data from another person, for one line, in tables of its own ([data-packs.md](data-packs.md)).
  The hub reads waysides and lines through the views `sites_used` and `lines_used`: for each value the import, then the pack.
- **Map**: each wayside with a position is a point on the map, coloured by its signals (proceed, restricting, stop,
  dark, unknown, not heard), with a popup (name, milepost, devices, last change). Points are hidden while no ITC
  decoder is live. The parser reads no holds, direction or
  speed, so none are stored.
- **Raw packets** (`itc_packets`, 0.10.2): typed columns and blobs (payload, tail, RS corrections), with station and
  name in `itc_sources`, about 52 bytes a packet plus 19 for the index on (link type, time); 0.10.0/0.10.1 stored the
  message JSON, about 1,090 bytes with its indexes. The `fields` are parsed again from the payload when a packet is
  read, with the parser fredd uses. A search by ID looks for the ID's bytes in the payload (a radio ID as 3 bytes, a
  WIU address as 5, an address as text), then checks the parsed fields. Packets are stored in arrival order, so a
  time maps to an id range without an index on the time.
- **Retention**: raw CNTL, QSTAT and ACK packets, and wayside packets that changed no state, follow
  `FREDHUB_ITC_RAW_DAYS` (default 7): they are most of the traffic, and what they say lives on in the sightings,
  visits and wayside history. Every other packet (beacons, TIME, ACQ, unicast, unknown types, the wayside packets that
  the history points to), the sightings, visits and wayside history follow `FREDHUB_ITC_RETENTION_DAYS` (default 90).
  The locomotive and wayside tables are kept.
- **New model version**: the hub reads the stored packets again, from the first raw CNTL, QSTAT or ACK packet that is left:
  from there on, every packet is still stored. Visits, handovers, sightings and wayside changes from before that time stay as
  the older version made them, with their ids; so do a visit and a run of sightings that cross it. The newer ones are made
  again, and new visits get new ids. Packets that were counted for a locomotive or a wayside are not counted again. Bases
  that are known stay known. If no such packet is left, everything stays. The hub keeps the time and the last packet of the
  older version in `itc_model` (`again_from`, `again_upto`) until it has read all packets, so a restart in between is safe.
  The train records are then built again from at least one day before that time (`train_model.rebuild_from`).
- **Storage**, measured with 2 hours of decoded traffic (73,516 packets): 74 bytes a packet in all, so about 90 MB a
  day at 1.2 million packets a day, kept for the raw days; 3.6% of the packets are kept longer, which with the derived
  tables is about 7 MB a day. With the defaults that is about 0.6 GB for the raw days and 0.6 GB for 90 days.
- **Upgrade from 0.10.0/0.10.1**: at start-up the hub converts the packet table in place (ids kept), drops the ID table,
  runs VACUUM once and rebuilds the derived tables from the packets (locomotives, imported ones included, are kept).
  Measured: 1.47 million packets (1.57 GB) converted in 30 s and compacted in 2.4 s (the hub does not answer in that
  time), the model rebuilt in 30 s more in the background; the file then has 104 MB.

The endpoints that serve this data are in [http-api.md](http-api.md#train-control-radio-itc).

## Tests

- Unit tests (no data needed): code tables, layout fit and detection, wayside import, layout override and the
  re-read of the history after a layout or code table change, CRC check values, RS with errors and erasures, tail-biting Viterbi, interleaver round
  trips for every length, link parsing from made-up payloads, and modulate → receive round trips at both rates.
- `crates/core/tests/itc_fixtures.rs` decodes private test recordings (not in this repository) and compares the
  results with a reference decoder. Set `FREDHUB_ITC_FIXTURES` (and optionally `FREDHUB_ITC_ADDRESSES`):
  `FREDHUB_ITC_FIXTURES=/path/to/fixtures cargo test --release -p fredhub-core --test itc_fixtures -- --nocapture`.
  For the container, see [development.md](../development.md#build-and-test).
- `crates/core/examples/itc_sigmf.rs`: decode SigMF files (ci16_le, 48 kS/s, one channel) to JSON lines.
- `crates/hub/src/itc.rs` `replay_decoded_rows`: set `FREDHUB_ITC_REPLAY` to a file of decoded rows (private). The test
  turns them into `itc_packet` messages, stores them, builds the model as at start-up and checks one locomotive's
  visit and base handover against `<file>.expect.json` beside it (real IDs stay out of the repository).
- `crates/fredd/tests/itc_wideband.rs` builds a 2.4 MS/s capture from the same recordings (each channel's bursts
  upsampled, mixed to their offset from 221.05625 MHz, 1 s of noise between them, the nine channels at the same time),
  streams it through a FIFO into the fredd binary (`iqfile:PATH:cs16`) and compares fredd's `itc_packet` messages
  with the receiver's packets on the 48 kS/s files: at least 99.5% must match, at most 0.5% may be extra.
  Same variables as above; `FREDHUB_ITC_GATES=true,false` runs both gate settings and prints fredd's CPU use.
  The default 16-bit samples test fredd alone: 8-bit IQ made from these recordings loses weak packets that a real
  capture keeps (their noise is inside their channel and below one 8-bit step, see the comments in the test);
  `FREDHUB_ITC_FORMAT=cu8` shows that case.
  A second test starts fredd with 220.1375 MHz alone and `FREDD_ITC_ADD_CHANNELS=true`. fredd must find every channel that
  the recorded beacons name (7 of the other 8), and decode each from then on like the first test.

Measured on the development machine (Xeon E3-1275 v3, one core = 100%), 2.4 MS/s, nine channels, fredd on the synthetic
capture: 0.10.0 (a mixer and two FIR stages per channel) used 32.7% of one core with the gate (open 67% of the
time; real channels are quieter) and 38.3% without; the FFT channelizer uses 19.7% and 25.3%. Of 4,743 packets, fredd
finds 4,738 with or without the gate, plus 8 the 48 kS/s decode missed; packet times agree within 0.1 ms.
Channel bank alone on noise (`cargo run --release -p fredhub-core --example itc_bank_bench`): 15.2% of one core in
0.10.0, 2.3% now. The filter is padded with zeros to the group delay of the old two stages, so packet times are as
before. (The test's capture is made with interpolators whose delay, added to that one, falls on the recordings' own
48 kS/s sample instants; a different delay moves the samples by a fraction and changes which packets near the
decoding threshold pass, both ways.)
