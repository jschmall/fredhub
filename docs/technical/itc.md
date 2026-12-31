# ITC (220 MHz PTC radio): protocol notes for the receiver

This is a clean-room description of what `crates/core/src/itc/` does. The sources are:

- the public FRA report *PTC Communications: Cybersecurity Technology Review and Concept of Operations* (DOT/FRA/ORD-23/39)
- the ITC radio specifications that the FRA hosts
- patent US10160466B1 (wayside message body)
- our own analysis of receive-only test recordings
- protocol facts that others reverse-engineered

OpenITC (GPL-2.0) was used as an analysis tool only. This repository has no code from it, or from any analysis script derived from it.
Receive only (see [development.md](../development.md#ground-rules)).

Confidence labels follow the analysis:

- **confirmed**: every message agrees, or a document states it
- **probable**: strong evidence, not proved
- **inferred**: our reading
- **unknown**

The parser in `link.rs` tags every field with one of these.

## Physical layer (confirmed)

- **Channels:** 25 kHz wide, center = 217.5875 MHz + n × 25 kHz. Channel 102 (220.1375 MHz) is the common channel.
- **Modulation:** π/4-DQPSK. Half rate (HR) is 8 ksym/s = 16 kbps. Full rate (FR) is 16 ksym/s = 32 kbps. The whole packet (sync, header,
  body) is at its own rate, and nothing in the packet says which. Thus the receiver demodulates both rates.
- **Dibits:** the phase advance from one symbol to the next gives the dibit, first bit first: +π/4 `00`, +3π/4 `01`, −π/4 `10`,
  −3π/4 `11`. There is no scrambling. Bits pack MSB first into bytes.
- **Pulse shape:** **unknown**. The receiver uses a plain low-pass channel filter (5 kHz HR, 9 kHz FR at 48 kS/s, chosen on the test
  recordings). It selects the best of 12 sample phases per symbol.
- **Sync:** 64 bits `f337eeb637660672`, MSB first. The receiver accepts up to 10 bit errors. It needs no preamble.
- **Detection:** the 32 sync symbols and the 24 header symbols are known (the receiver encodes the header again after it is decoded).
  - The known symbols give the carrier phase and a finer frequency error.
  - The receiver then detects the body coherently. A second-order loop follows the carrier, and each symbol is compared with the decided
    symbol before it. If the CRC fails, the receiver tries the differential bits.
  - On the 657 test recordings this, with the filters and sync limit above, gives 5,796 good packets. Two hours of noise give none.
  - Before the receiver knew the interleaving groups (see [Body](#body-confirmed)), it gave 5,350, and the differential detector gave 4,743.

## Header (confirmed)

The header is 48 coded bits immediately after the sync. The code is a K=7 rate-1/2 convolutional code, **tail-biting**.

- Register bit 0 = current input, bit k = input k steps earlier.
- Outputs: parity(register & 0x6d) first, then parity(register & 0x4f) (octal 133 and 171).
- The encoder starts in the state of the last 6 info bits. Thus a decoder that assumes start state 0 loses most headers.
- The receiver runs a soft-decision Viterbi from each of the 64 start states. It keeps the paths that end in the same state, and takes the
  best.

There are 24 info bits. The first decoded bit = bit 23 of V: length (9) | mode (4) | type (8) | check (3). The check is a CRC-3, polynomial
x³+x+1, init 0, over the whole word (remainder 0 = valid). The receiver also requires all of these:

- length ≤ 192
- mode = 1 (the only value seen in valid packets)
- type ≠ 0
- a type high nibble of 0, 3, 5 or 7

## Body (confirmed)

- **Size:** L = header length = payload bytes + CRC. B = ⌈L/12⌉ RS codewords. The encoded body has E = L + 4B bytes on air.
  For example, L = 60 fills 5 codewords, which are 80 bytes on air.
  - **Confirmed** for a multiple of 12 at L = 60 only, with one packet of type 0x07 from the recording of a contributor. With B = 5, the
    5 codewords have no errors and the CRC-16 is correct. With B = 6 (the rule ⌊L/12⌋ + 1 before this change), all codewords fail.
    The signal also stops after byte 80.
  - **Reported** by the same contributor, not examined here: 38 such packets, all with L = 60.
  - **Not seen:** other multiples of 12. The 657 test recordings have no header with such a length.
- **Code:** RS(16,12) over GF(2⁸), polynomial 0x11d, α = 2, generator roots α⁰..α³ (fcr 0). It is systematic: 12 data bytes, then 4 parity
  bytes. Byte 0 is the highest-degree coefficient. In a partial last codeword, zeros fill the unused data positions. The radio does not send these zeros.
- **Interleaving** is on bytes, in groups of at most 6 codewords (96 bytes on air). For each group, write the codeword stream row by row into
  rows of 16. Read it column by column, and skip the positions past E. The next group starts after the last byte of the group before it.
  A body with L up to 72 has only one group.
  - **Confirmed** on the 657 test recordings, with the CRC-16: lengths L from 95 to 191, thus 2 or 3 groups. Of 569 headers of type 0x70 with
    these lengths, 445 packets are good. With one group for the full body, none was good. One packet of a different type (L = 82) is also good.
  - **Unknown:** the reason for the other 124 failures. Many of these packets also have errors in the header, thus a weak signal is probable.
- **CRC:** CRC-16/ARC (0x8005 reflected, init 0, no final XOR) over the L bytes, CRC last, low byte first.
- **Second try:** when errors-only decoding of a block fails, the receiver tries again with the 2 least reliable bytes as erasures. It does not
  go further: 4 erasures would accept any block and leave only the CRC.

**Payload.** The payload is L − 2 bytes for types 0x01–0x05, 0x70 and 0x07 of length 10. (Before 0.11.0, fredd split 0x07 too. The hub joins
the stored payload and tail again when it reads them.) For the other types, the 4 bytes before the CRC are kept apart as `tail`. This leaves
L − 6 bytes. The tail is the HMAC for the wayside types. For the others it is unknown.

## Link types

| Type | Name | What is parsed | Confidence |
|---|---|---|---|
| 0x01 | QSTAT | remote ID at byte 0, base ID at byte 3 | confirmed |
| 0x02 | beacon | tag `88` or `8a`, base ID 3, lat and lon (int32 BE / 600000), local channel, rate, util, list byte, channel list, rest | position, channels confirmed; util, list byte probable; rest: first a [checksum](#the-first-byte-and-the-checksum-of-a-beacon) (confirmed), then unknown. Type 0x02 with another tag: raw |
| 0x03 | ACK | remote ID at byte 0, base ID at byte 3; byte 6 is not an ID | probable |
| 0x04 | ACQ | remote ID at byte 1, base ID at byte 4 | probable |
| 0x05 | CNTL | base ID 3, sequence 1, unknown 1, total 1, unknown 2, `11` + number of entries (6 bits), unknown 3, then per entry: remote ID 3, amount 1 (slots, probably). The total is the sum of the amounts | layout confirmed (12,000 of 12,000 stored packets); meaning of the amount probable |
| 0x06 | TIME | radio ID 3, then yy mm dd hh mm ss (UTC) | probable (matches receive time) |
| 0x07 | base timing (name probable) | L = 10: payload L-2 = 8 bytes, no tail: base ID (3, confirmed), sequence (+1 per packet, wraps, confirmed), byte 4 (raw, 0 in the test recordings), offset to the base's slot cycle in ~4 ms units (`offset_dsu`, probable; `offset_ms` = x4), local channel (probable, matches the beacon), byte 7 (raw, 0 in the test recordings). Seen from one base, at the start of a 4 s superframe. Longer packets: raw, see below | partly |
| 0x33, 0x34 | wayside status (same body, [rate](#wayside-rate) below) | WIU address (40 bits = 12 decimal digits `7 RRR LLL GGG SS`), TTL 1, vital message type 6, version 5, time mod 16 (4), sequence 8, device status | layout confirmed; signal code names inferred |
| 0x70 | unicast | radio header `src 3 dst 3`, message serial 1 (`seq`), position of the first segment 1 (`segment`), priority 4 bits + number of segments 4 bits (`priority`, `segments`), then the segments of 12 bytes; on first packets (segment 0) the network header `src 3 dst 3 seq 2 ?? 2 len 2`, then `$HS,` handshake (`03 id 03 len address`) or `18 00 00 ?? ?? ?? ??`, destination address NUL, source address NUL, EMP header (`04 | type 2 | version 1 | flags 1 | length 3 | number 4 | Unix time 4`) | headers probable (the length fits the segment count in 4,000 of 4,000 packets); addresses and EMP layout confirmed. `frag` and `len` are older names of the same two bytes |
| others | | raw bytes only | unknown |

**Long 0x07 packets.** A contributor reported 377 full-rate packets of type 0x07 that are longer than 10 bytes, all from one base. The
657 test recordings of this project have none. We examined a recording of 7 seconds from the contributor. It has one beacon and four long
packets of the same base, with L = 60, 40, 50 and 50. Only the short form is parsed as `base_timing`. The long form stays raw.

The packet has a prefix of 8 bytes and then N entries of 5 bytes. To read it, join `payload` and `tail`. Offsets start at 0.

| Field | Meaning | Evidence |
|---|---|---|
| bytes 0-2 | base ID, as in the short form | confirmed: it matches the beacon in all four examined packets |
| byte 3 | sequence number, as in the short form | confirmed: it increases by 1 from each examined packet to the next |
| byte 4 | sum of the second bytes of all entries, divided by 4, rounded up | reported for all 377 packets, correct in the four examined packets |
| byte 5 | not known in the long form | unknown |
| byte 6 | local channel | confirmed: it matches the beacon and the channel of the recording in all four examined packets |
| byte 7 | number of entries N, thus L = 10 + 5N with the CRC | reported for all 377 packets, correct in the four examined packets |
| second byte of an entry | reserved time in milliseconds | inferred by the contributor, see below |
| other bytes of an entry | not known | unknown |

The rules for bytes 4 and 7 also agree with the 5 short packets in the test recordings: N = 0, and the two bytes are 0.

For the reserved time, the contributor compared the entries with the half-rate wayside status messages that followed. The sum of the second
bytes from one entry to the next gave 111 of 112 intervals between messages within 1 ms. We did not repeat the full comparison. The examined recording has only four such
intervals. Each one agrees with a sum of consecutive entries within 0.2 ms. This supports the meaning, but four intervals do not prove it.

If a QSTAT, ACK, ACQ or CNTL does not fit its layout, the parser looks for IDs with a known prefix instead: 48 base, 49 UP locomotive, 83
Amtrak locomotive, 4c21 UP wayside radio. Until 0.25.0 it always did this, and missed one in five of the radios that CNTL packets name.

Only 0x33 and 0x34 carry wayside status. We examined the output of our own decoder (1.5 h of live traffic, 30,413 wayside packets) and the
1,109 wayside packets of the test recordings. There was no other wayside type. Older notes name the types 0x30–0x32 and 0x35–0x38. These were
headers that the reference decoder misread, and the same packets decode as 0x33/0x34 here. Status lengths seen: 2, 3 and 4 bytes (link lengths
16, 17, 18). The recording from the contributor in Atlanta also has 5 and 6 bytes (link lengths 19 and 20).

#### Wayside rate

The type does not give the rate. Read the rate from the packet (`mode`).

| Type | Our Union Pacific line | A report from Atlanta ([issue 7](https://github.com/jschmall/fredhub/issues/7)) |
|---|---|---|
| 0x33 | Half rate (all of the newest 25,000 packets) | Half rate (all 150,330 packets) |
| 0x34 | Full rate (all of the newest 25,000 packets) | Full rate, and half rate for 90,232 of 318,792 packets (28.3%) |

- **Confirmed by the report, not seen in our own recordings:** 0x34 also comes at half rate. 61,574 of these packets had no error in the header
  or the sync word, and no repaired byte.
- **Reported from Atlanta, not examined here:** the rate of 0x34 for each WIU address, in approximately 8.5 hours:

  | Railroad | Only half rate | Only full rate | Both rates | Total |
  |---|---|---|---|---|
  | CSX (125) | 68 | 9 | 0 | 77 |
  | Norfolk Southern (550) | 0 | 53 | 5 | 58 |

  The five addresses with both rates used different channels for the two rates. No address used both rates on one channel. One channel
  carried half rate from some addresses and full rate from others. Thus the railroad alone or the channel alone does not give the rate.
- **Unknown:** why a site uses half rate for 0x34, and what the difference between the two types is.

### Wayside device status

The status is an MSB-first bit stream. Each field is read lowest bit first. Switches come first (2 bits, received `01` normal, `10` reverse,
`00` in transit, `11` error), then signals (5 bits). How many of each is set per wayside (`link::Layout`):

- **Seen:** on the line where it was confirmed, 2 status bytes = 2 signals and 3 bytes = 1 switch + 3 signals. One site there sends 2 switches +
  4 signals in 3 bytes. One wayside on another line sends 4 bytes.
- **Fit:** a layout **fits** a status when all of these are true:
  - The status is the bits of the layout, rounded up to bytes.
  - The bits after the last device are zero.
  - No switch reads `11`.
- **Detection:** `link::detect_layout` tries up to 4 switches and 8 signals against every status of a wayside. Of those that fit, it takes the
  one whose codes are most often named in the railroad's table. If two are equal, the default for the length wins, then the one with fewer
  devices. Detected layouts are **inferred**.
- **fredd:** its parser reads each packet alone. It uses the default of the length if that fits, else the detected layout.
- **Hub:** it reads every wayside again with the layout of that wayside.
  - An imported override comes first. It is confirmed or inferred, as the import file says. When a status does not fit it, the result is
    `mismatch`.
  - Without an override, the hub detects the layout from all stored statuses of the wayside.

### Signal codes

Signal codes are railroad-specific, and no public document names them. The table of each railroad is a data file in
`crates/core/data/itc-codes/<number>-<name>.tsv`. It has `railroad`, `name`, then `code aspect status evidence` rows. The status is confirmed,
inferred or unknown (see [itc-railroads.md](itc-railroads.md)).

Some codes have no name: a code that is not in the table, a code that is listed as unknown, and a code of a railroad without a table. Such a
code shows as its number. UP (802) is the only table so far, all inferred from train passages: 15 stop, 14 restricting, 30 dark, 8 approach,
6 middle aspect, 3 clear, 9/11/12 diverging.

### Addresses

ITC addresses in 0x70 payloads are ASCII:

- `l.<rr>.<rr>+<number>[.<app>]`: locomotive
- `w.<rr>.<line+group>.<device>.<app>`: wayside
- `b.<rr>.<app>`: back office
- `c.<...>.log.gz`: a file name

The parser credits a locomotive address to one radio, in this order:

1. The radio that a handshake names for itself. It is the same radio as by prefix in 406 of 406 stored packets.
2. The end whose own address it is.
3. The end that is not a base (48xxxx).
4. If that is not clear: none.

The payload is never cut short: addresses start after about byte 28.

### Channels that beacons name

- The **local channel** (payload byte 12) is the base's own channel. This is confirmed: each base sends on the channel that it names. The ITCR
  system specification (2012) says that a base controls one local channel, and that the common channel is the same everywhere.
- The **channel list** (from byte 16) has 6 channels: 127, 126, 125, 114, 113, 101. It is the same in all stored beacons of every base. Some
  bases have a local channel that is not in it (141 and 167).
  - Its meaning is inferred: the "primary local channels", which the specification puts in the lower half of the band (220-221 MHz).
  - Thus the list can be the same in the whole country. The local channel is the field that shows what a different area uses.
- The specification lists 14 channels for the whole country: 102, 113, 114, 125, 126, 127, 136, 142, 153, 154, 165, 166, 167 and 176. Seven of
  them are not in fredd's default list: 220.9875, 221.1375, 221.4125, 221.4375, 221.7125, 221.7375 and 221.9875 MHz. Not tested on the
  air. All channels from 220 to 222 MHz are inside the default capture.

### The first byte and the checksum of a beacon

Most beacons start with the byte `88`. Some start with `8a`: 219 of 363,823 beacons in 13 days at one receiver, and 5 of 80,283 in one day at
a second receiver in another region.

| Fact | Evidence |
|---|---|
| The two bytes after the channel list are a CRC-16/ARC of all bytes before them, low byte first. The first byte is included | confirmed: correct for all 444,106 beacons |
| The base station sends `8a`. It is not a reception error | confirmed: the checksum above and the CRC of the packet are both correct for all 224 beacons |
| The layout is the same as with `88` | confirmed: in all 224 beacons, the position is the same as in the `88` beacons of the same base |
| Bases send `8a` at the same time, and then send `88` again | first receiver: `8a` came in 23 different minutes, and in 21 of them from more than one base |
| Meaning of `8a` | unknown |

The parser reads both forms in the same way. It does not give the first byte a name. The first byte is in `payload`, and the checksum is in
`rest`. The parser does not test this checksum, because it accepts only packets with a correct packet CRC.

## fredd

`FREDD_PROTOCOLS=itc` runs `itc::wideband::ItcBank` on one IQ input. The defaults are:

- **Sample rate:** 2.4 MS/s. It must be a multiple of 48 kS/s.
- **Center:** 221.05625 MHz. It is automatic, so there is no need to set `FREDD_CENTER`. fredd selects another center if a channel of your own
  list would be missed or sit on it.
- **Channels** (`FREDD_ITC_CHANNELS`): the nine channels 220.1125, 220.1375, 220.4125, 220.4375, 220.7125, 220.7375, 220.7625, 221.1125 and
  221.7625 MHz.

How it works:

- **Channelizer**: one overlap-save FFT channelizer for all channels (`wideband::FftBank`).
  - Each block of input (19,200 samples at 2.4 MS/s, 14,000 of them new) gets one forward FFT.
  - For each channel, the 384 bins around its offset are multiplied by the low-pass response, folded to 48 kS/s and inverse-transformed (384
    points).
  - The result is the same as these three steps: mix the channel to 0 Hz, filter it with a Kaiser FIR, and keep every 50th sample. The FIR is
    flat to 11.5 kHz, 70 dB down from 13.5 kHz, and about -6 dB at 12.5 kHz, like the filter of the test recordings.
  - A rotator at 48 kS/s finishes the offsets that are not on the 125 Hz bin grid.
- **Gate** (`FREDD_ITC_GATE`, on by default): each 10 ms, fredd compares the channel power with a noise floor. The floor falls quickly and rises
  slowly while the gate is closed.
  - The gate opens 10 dB over the floor, and decodes from 0.3 s before that. It closes after 0.5 s below 6 dB over the floor.
  - Each opening gets a fresh receiver.
  - A gate that is open for 60 s raises a floor that lies below every frame of that time.
- **Named channels** (`crates/fredd/src/announced.rs`): fredd counts the local channel and the list of each beacon with a good CRC. A channel
  that two beacons named counts.
  - With `FREDD_ITC_ADD_CHANNELS=true`, fredd adds it to the channelizer if it is inside the capture. The maximum is 16, and the center does not
    change.
  - If not, it is in `itc_missing_channels` of the stats and once in the log.
  - Nothing is stored: after a start, fredd learns the channels again.
  - A quiet channel costs about 0.1% of a core, a busy one about 1%.
- **Times**: the time of a packet is the sample index of the sync start, converted to wall-clock time from the arrival time of the samples.
  RTL-SDR inputs are read in their own thread, which stamps each block.
- **Frequency error**: each packet carries the carrier offset measured over its sync word. Base stations are GPS-locked. Thus the mean over the
  last 64 beacons (`itc_offset_hz` in the stats) is the error of the SDR that is left after `FREDD_PPM` (1 ppm = 221 Hz). fredd does not correct
  it.
- **Output**: every packet with a good CRC as `itc_packet` (see [messages.md](messages.md#itc-packets)), beacons also as `itc`.

## Hub: locomotives, visits and waysides

The hub stores every packet (`itc_packets`) and builds a model from them (`crates/hub/src/itc.rs`). It applies each packet once, in id order. A
cursor in `itc_model` remembers the last one. Thus the hub builds a database from 0.10.0 (or a new model version) from the stored packets at
start-up. After that, it applies live packets as they arrive.

The hub learns base stations from the packets that only a base sends: beacon, base timing, and CNTL with a valid layout. A base heard at least
twice goes into `itc_known_bases`. The prefix 48 counts as a base too.

### Locomotives and visits

- **Locomotives** (`itc_locos`): radio ID → railroad and road number, learned from the `l.<rr>.<rr>+<n>` addresses in unicast packets
  (`fields.loco`). Each row has first and last seen, packet count and source (`live`, `import`).
  - Road numbers are reused and radios move. A radio heard with a new number, or a number on a new radio, gets a new row and a log line. Old rows
    keep their time range.
  - Some radios give two numbers in turn. A number that comes back within 12 hours continues its row, so the time ranges of the two rows overlap.
    Older versions stored a row for each change. The hub reads such rows as one.
    - **Confirmed** on one radio, on two days: each message names one locomotive, the message serial (`seq`) counts separately for each number
      with the same base, and the frequency offset is different.
    - **Inferred**: two locomotives on one train send with the same radio ID.
    - **Unknown**: why they have the same ID.
  - The name of a radio in a visit is the last binding that was heard in the visit, else the last one from before it. If two bindings overlap, it
    is the one that started first. Thus the name does not change with each message.
  - Seed: `fredhub --import-locos FILE` or `POST /api/itc/locos/import` (needs the ingest token). The file is a TSV with the columns `radio` and
    `address` (optional `packets`, `first_utc`, `last_utc`). The hub skips `#` lines.
- **Sightings** (`itc_sightings`): each radio that is not a base, named by a QSTAT, ACK, ACQ, CNTL or unicast packet. A sighting has the base that
  the packet names (the base end of a unicast), the channel and the link type. Packets name one base. A run of sightings is one row.
  They have the same radio, base, link type and channel, and are no more than 5 minutes apart. The row has its count (`n`), first and last time
  and first packet.
- **Which radio is a locomotive**: one of these is sufficient:
  - It has prefix 49 or 83.
  - It has a road number.
  - It gives an address of its own that starts with `l.` when the rest is cut off or not readable (`itc_loco_radios`). The address format confirms
    this, not the number. The hub does not make up a number: the page shows the radio ID and "number unknown".

  These things are no proof, and the hub does not use them:
  - The radio moves between bases. In 4 days of data on one line, 26 of 31 radios with a wayside prefix registered at two bases or more.
  - The radio has the same first byte as a known locomotive. One prefix can have several kinds of radio. This is not known for other railroads.
- **Inferred road numbers**: on some railroads the radio ID holds the road number n. All are **inferred** from decoded addresses:

  | Railroad | Radio ID (decimal) | Agrees with the decoded number |
  |---|---|---|
  | NS | the digits 374, then n (3 or 4 digits) | 101 of 101 |
  | CSXT | 2700000 + n | 33 of 33 |
  | BNSF | 1638400 (0x190000) + n | 11 of 11 |
  | Amtrak | 8600000 + n | 4 of 4, and 14 of 16 radios in other data |

  Source: [issue 9](https://github.com/jschmall/fredhub/issues/9). UP has no such rule. A decoded address always wins, and the hub never stores an
  inferred number as a binding. A radio of this form shows as a locomotive from 3 sightings in one visit, also without an address, but it goes on no
  train until it gives one. It is **unknown** if these ranges also have radios that are not locomotives.
- **Visits of other radios** (`itc_radio_visits`, `itc_radio_visit_bases`): the hub keeps the visits of each radio that is not a base and not a
  known locomotive apart. Pages and routes show only those with an inferred road number,
  because most others are waysides.
  - When the radio turns out to be a locomotive, they move to the locomotive visits. Thus its visit starts at its first packet, not at the one
    with the number. A number that comes later goes to the same visit.
  - Train records of the last day get the locomotive at once, older ones at the next start of the hub.
- **Visits** (`itc_visits`, `itc_visit_bases`): the sightings of one locomotive radio, no more than `FREDHUB_ITC_VISIT_GAP` minutes apart (default
  10).
  - The base handover is the sequence of serving bases. An ACQ, ACK or unicast packet (registration traffic) moves the serving base at once. CNTL
    and QSTAT move it only after 3 in a row from the new base. The reason: a base still names a locomotive for a while after it left.
  - Radio IDs are found by prefix, so a few are false (seen once or twice). Thus the API hides visits with fewer than 3 sightings by default.
  - The busiest false ones were pairs `49…` / `83…` with the same last two bytes. The cause was one varying byte of CNTL and ACK packets, after the
    ID of the sender, read with the two bytes that follow it. Since 0.21.0 the parser reads no ID at payload byte 3 of a CNTL or byte 6 of
    an ACK: no bound radio is ever there. The hub does the same for the fields of an older fredd.

### Waysides

- **Waysides** (`itc_waysides`, `itc_wayside_changes`): one row per WIU address, with the latest device status and a history of changes (the first
  state too). The address gives the railroad, line, group and SS. An import (below) gives the name, subdivision, milepost, position and a layout
  override.
  - A change is a status that differs from the last one, whatever the link type. 0x33 and 0x34 carry the same status for one wayside.
  - A wayside repeats a new status every 4 s for 120 s after a change, then about every 15 min. Each change stores the packet of the wayside
    before it (`prev_ms`), and the transmissions heard with the new status within 130 s (`burst_n`, `burst_ms`; 0x33 and 0x34 of one count
    once). Thus the train model can tell a change heard as it happened from one first heard in a keepalive
    ([architecture.md](architecture.md#train-model)).
  - A message older than the current state (a late relay) does not change it.
  - Devices keep the code (signals) or bits (switches). A signal also gets the name from the code table of the railroad, with its status, but never
    for an unknown code.
  - The hub reads the history again from its stored statuses in three cases: an import changes the layout, a new status rules out the detected
    layout, or the code tables change. `itc_model` keeps a fingerprint of the tables.
- **Wayside import**: `fredhub --import-waysides FILE` or `POST /api/itc/waysides/import` (ingest token). User guide:
  [line-data.md](../line-data.md).
  - The file is a TSV keyed by `wiu` (or `wiu_address`), with any of these columns: `name`, `subdivision`, `milepost` (a leading `~` is allowed),
    `lat`, `lon`, `position_source`, `position_confidence`, `position_error_m`, `switches` + `signals` (both, or both empty to drop the
    override), `layout_status` (`confirmed` or `inferred`, default inferred) and `signal_directions`.
  - `signal_directions` has the signals that do not follow `first_signal`, for example `2=falling;4=rising`. If a cell is not correct, the hub
    refuses the file. If a value changes, the hub builds all train records again.
  - An empty cell clears the field, a missing column leaves it. The hub skips other columns (`notes`) and `#` lines.
  - A wayside not heard yet gets a row. One heard but not in the file keeps empty fields.
  - The file is site data: keep it out of the repository.
- **Tools for the import file**:
  - `scripts/wayside-positions.py` makes such a file from mileposts. It fits milepost → position along one subdivision, from the FRA Highway-Rail
    Crossing Inventory and the OSM rail lines. It writes an error estimate per wayside.
  - `scripts/fetch-rail-data.py fetch` gets the public inputs of a line on demand, on the development machine (the hub never fetches them). It keeps
    a manifest (source, query, time, rows) and a cache. The inputs are:
    - the FRA crossings (Socrata m2f8-22s6)
    - the FRA milepost points (Socrata ugux-y9xm, the table behind the map view q97d-bh4x, whose CSV export and ArcGIS source are not reliable)
    - the NTAD rail network lines and nodes (BTS ArcGIS, paged)
  - Each milepost point gets the subdivision of the nearest NTAD main line. `wayside-positions.py --fetched DIR --mileposts-subdiv REGEX` reads the
    folder.
  - `fetch-rail-data.py sidings DIR --waysides FILE` lists NTAD siding ends with estimated mileposts against the control points of an import file.
    This is a check for missing or misplaced control points. NTAD nodes are topology, not waysides.
- **Lines** (`itc_lines`): per railroad and line, what rising group numbers mean (north, ...), which way signal 1
  faces (the other signals face the other way, except those in `signal_directions` of a wayside), milepost equations, from
  `fredhub --import-lines FILE` or `POST /api/itc/lines/import` (ingest token), a
  TSV with `railroad line rising falling first_signal [equations status evidence]`. Site data: keep it out of the
  repository. The train model reads it ([architecture.md](architecture.md#train-model)).
- **Data packs** (`packs`, `pack_sites`): the same data from another person, for one line, in tables of its own ([data-packs.md](data-packs.md)).
  The hub reads waysides and lines through the views `sites_used` and `lines_used`. For each value, it uses the import first, then the pack.
- **Map**: each wayside with a position is a point on the map, with a popup (name, milepost, devices, last change). Its color comes from its signals
  (proceed, restricting, stop, dark, unknown, not heard). The points are hidden while no ITC decoder is live. The parser reads no holds,
  direction or speed, so none are stored.

### Storage

- **Raw packets** (`itc_packets`, 0.10.2): typed columns and blobs (payload, tail, RS corrections), with station and name in `itc_sources`.
  - A packet needs about 52 bytes, plus 19 for the index on (link type, time). 0.10.0/0.10.1 stored the message JSON, about 1,090 bytes with its
    indexes.
  - When a packet is read, the hub parses the `fields` again from the payload, with the parser that fredd uses.
  - A search by ID looks for the bytes of the ID in the payload (a radio ID as 3 bytes, a WIU address as 5, an address as text). Then it checks the
    parsed fields.
  - Packets are stored in arrival order. Thus a time maps to an id range without an index on the time.
- **Retention**: there are two times.
  - `FREDHUB_ITC_RAW_DAYS` (default 7) is for raw CNTL, QSTAT and ACK packets, and for wayside packets that changed no state. They are most of the
    traffic, and what they say lives on in the sightings, visits and wayside history.
  - `FREDHUB_ITC_RETENTION_DAYS` (default 90) is for every other packet, the sightings, visits and wayside history. The other packets are beacons,
    TIME, ACQ, unicast, unknown types, and the wayside packets that the history points to.
  - The locomotive and wayside tables are kept.
- **New model version**: the hub reads the stored packets again, from the first raw CNTL, QSTAT or ACK packet that is left. From there on, every
  packet is still stored.
  - Visits, handovers, sightings and wayside changes from before that time stay as the older version made them, with their ids. A visit and a run
    of sightings that cross that time stay too.
  - The hub makes the newer ones again, and new visits get new ids.
  - Packets that were counted for a locomotive or a wayside are not counted again. Bases that are known stay known.
  - If no such packet is left, everything stays.
  - The hub keeps the time and the last packet of the older version in `itc_model` (`again_from`, `again_upto`) until it has read all packets. Thus a
    restart in between is safe.
  - The hub then builds the train records again from at least one day before that time (`train_model.rebuild_from`).
- **Space**, measured with 2 hours of decoded traffic (73,516 packets): 74 bytes a packet in all. That is about 90 MB a day at 1.2 million packets a
  day, kept for the raw days. 3.6% of the packets are kept longer. With the derived tables, that is about 7 MB a day. With the defaults, that
  is about 0.6 GB for the raw days and 0.6 GB for 90 days.
- **Upgrade from 0.10.0/0.10.1**: at start-up, the hub converts the packet table in place (ids kept), drops the ID table and runs VACUUM once. It
  then builds the derived tables again from the packets. Locomotives are kept, also the imported ones.
  Measured: 1.47 million packets (1.57 GB) converted in 30 s and compacted in 2.4 s. The hub does not answer in that time. It built the model again
  in 30 s more, in the background. The file then has 104 MB.

The endpoints that serve this data are in [http-api.md](http-api.md#train-control-radio-itc).

## Tests

- **Unit tests** (no data needed): code tables, layout fit and detection, wayside import, layout override, CRC check values, RS with errors and
  erasures, tail-biting Viterbi, interleaver round trips for every length, the interleaver against
  a byte order written by hand (6, 7, 8, 12 and 13 codewords), link parsing from made-up payloads, and modulate → receive round
  trips at both rates. They also test that the history is read again after a layout or code table change.
- `crates/core/tests/itc_fixtures.rs` decodes private test recordings (not in this repository) and compares the results with a reference decoder.
  At least 75% of the type 0x70 headers with L of 72 or more must give a good packet.
  Set `FREDHUB_ITC_FIXTURES` (and optionally `FREDHUB_ITC_ADDRESSES`):
  `FREDHUB_ITC_FIXTURES=/path/to/fixtures cargo test --release -p fredhub-core --test itc_fixtures -- --nocapture`.
  For the container, see [development.md](../development.md#build-and-test).
- `crates/core/examples/itc_sigmf.rs` decodes SigMF files (ci16_le, 48 kS/s, one channel) to JSON lines.
- `replay_decoded_rows` in `crates/hub/src/itc.rs`: set `FREDHUB_ITC_REPLAY` to a file of decoded rows (private). The test turns them into
  `itc_packet` messages, stores them and builds the model as at start-up. Then it checks the visit and base handover of one locomotive against
  `<file>.expect.json` beside it (real IDs stay out of the repository).
- `crates/fredd/tests/itc_wideband.rs` uses the same recordings and the same variables as above.
  - It builds a 2.4 MS/s capture: the bursts of each channel upsampled and mixed to their offset from 221.05625 MHz, with 1 s of noise between
    them, and the nine channels at the same time.
  - It streams the capture through a FIFO into the fredd binary (`iqfile:PATH:cs16`). Then it compares the `itc_packet` messages of fredd with the
    packets of the receiver on the 48 kS/s files. At least 99.5% must match, at most 0.5% may be extra.
  - `FREDHUB_ITC_GATES=true,false` runs both gate settings and prints the CPU use of fredd.
  - The default 16-bit samples test fredd alone. 8-bit IQ made from these recordings loses weak packets that a real capture keeps: their noise is
    inside their channel and below one 8-bit step (see the comments in the test). `FREDHUB_ITC_FORMAT=cu8` shows that case.
  - A second test starts fredd with 220.1375 MHz alone and `FREDD_ITC_ADD_CHANNELS=true`. fredd must find every channel that the recorded beacons
    name (7 of the other 8). It must decode each from then on like the first test.

Measured on the development machine (Xeon E3-1275 v3, one core = 100%), 2.4 MS/s, nine channels, fredd on the synthetic capture:

| Version | With the gate | Without the gate |
|---|---|---|
| 0.10.0 (a mixer and two FIR stages per channel) | 32.7% | 38.3% |
| FFT channelizer | 19.7% | 25.3% |

- The gate was open 67% of the time. Real channels are quieter.
- Of 4,743 packets, fredd finds 4,738 with or without the gate, plus 8 that the 48 kS/s decode missed. Packet times agree within 0.1 ms.
- Channel bank alone on noise (`cargo run --release -p fredhub-core --example itc_bank_bench`): 15.2% of one core in 0.10.0, 2.3% now.
- The filter is padded with zeros to the group delay of the old two stages, so packet times are as before.
- The capture of the test is made with interpolators. Their delay, added to that one, falls on the 48 kS/s sample instants of the recordings. A
  different delay moves the samples by a fraction. This changes which packets near the decoding threshold pass, both ways.
