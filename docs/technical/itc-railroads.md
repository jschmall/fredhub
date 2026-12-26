# ITC wayside signals: what we know per railroad

ITC (the 220 MHz PTC radio) is the same on every railroad that uses it. The meaning of the signal codes of a wayside is not. fredhub reads
wayside status with a code table per railroad. This page lists what is necessary to support each railroad, and how to help.

## What is common and what is not

| Part | Same everywhere? | Confidence |
|---|---|---|
| Radio, base beacons | Yes | Confirmed on one railroad |
| Message body: 40-bit wayside address, time, sequence, device status ([US10160466B1](https://patents.google.com/patent/US10160466B1/en), table 18) | Yes, by that document | Confirmed on one railroad |
| Switch = 2 bits, signal = 5 bits ([ITCMon docs](https://github.com/katsojuna/itcmon)) | Expected | Confirmed on one line |
| How many switches and signals, and their order | No: set per wayside | |
| Meaning of each signal code | No: set per railroad | |
| Which signal faces which way | No: set per wayside | |

Wayside address: `7RRRLLLGGGSS`. `RRR` is the railroad (802 = UP), `LLL` the line, `GGG` the wayside.

**Rule for the code:** show an unknown code as its number. Never guess an aspect name. Never treat an unknown code as clear or as stop.

## To do: railroads

ITCMon has code tables for some railroads, but its author says that they were guessed. "ITCMon table" below means "a lead to test".

- [ ] **UP**: layout confirmed on one line. Test a second line.
  - Confirm the names of 3, 6, 8 (inferred: clear, middle aspect, approach), 14, 15 (restricting, stop), 30 (dark), and 9, 11, 12 (diverging).
  - The meaning of 1, 2, 4, 5, 7, 10, 13, 16, 31 is unknown.
  - ITCMon's UP table does not match 3, 6 and 8.
- [ ] **BNSF**: ITCMon table. Its names fit the codes seen on UP, so test both together. No data of our own.
- [ ] **CSX**: ITCMon table. No data of our own. Probably signals before switches.
- [ ] **NS**: ITCMon table. No data of our own. Probably signals before switches.
- [ ] **CPKC, former KCS**: ITCMon table, where stop is 9 instead of 15. No data of our own.
- [ ] **CPKC, former CP**: no table, no data.
- [ ] **CN**: no table, no data.
- [ ] **Passenger and short lines**: find their railroad numbers. [Railroads](../railroads.md) lists which ones use ITC. Tenants on the track of another railroad use the
  waysides of that railroad.
- [ ] **ACSES and E-ATC** (Northeast Corridor, some commuter lines): different systems, out of scope. [Railroads](../railroads.md#other-systems) lists who uses them.

To add a railroad:

1. Copy `802-up.tsv`. Set its number and name.
2. List only codes with evidence (confirmed or inferred), or codes seen with no known meaning (unknown).
3. Add the file to `codes::BUILTIN`.

Never fill a table from ITCMon files (license unknown) or from guesses.

A railroad is **done** when every common code has a name that the evidence below supports, on two different lines.

## To do: software

- [x] Code names in one data file per railroad (`crates/core/data/itc-codes/<number>-<name>.tsv`), not in code.
  Layouts are per wayside (detected, or set in the hub's wayside import).
- [x] Each code carries a status: confirmed, inferred or unknown. The hub shows it.
- [x] Detect a wayside's layout from its messages (the unused bits are always zero), and flag it when it does not fit
  the imported layout.
- [x] Stop codes per railroad (for train detection), in the same file: column `class` (occupied, proceed, `-`),
  with the status of the row. UP: 14 and 15 occupied, inferred.
- [ ] Read ITCMon's wayside files (`wius/rrr/rrrddd.json`), so people can use what they already have. Check its license first.
- [x] Learn wayside order, signal facing and train direction from train movements (next section).
- [x] Use what is learned in the train model, for lines without line data ([below](#trains-on-a-learned-line)).
- [x] Direction of one signal in the line data: [`signal_directions`](../line-data.md#one-signal-with-a-different-direction). The import has one rule
  for a line (signal 1 one way, the others the other way). On the confirmed line, one signal of a site with four signals does not follow it.

## Learned from the trains

Code: `crates/hub/src/learn_line.rs`. API: [`/api/itc/lines/learned`](http-api.md#learned-lines). Everything it says is **inferred**.

It reads the wayside changes of the last 30 days and the class of each code (proceed or occupied). It does not read the group
numbers, mileposts or line data, except to choose which end of the finished order to write first.

1. **Drops.** A change from proceed to occupied. When a train comes from behind a signal, this signal drops first, because the block is
   taken, and the signal that faces the train drops after it. So a drop is not counted when another signal of the same wayside
   drops within 20 minutes while the first is still occupied. Two signals that drop in one message are not a train.
2. **Links.** Signal B drops again and again about the same time after signal A (20 s to 30 min, within a factor of 1.6 of the middle).
   A link needs 4 trains or more, half of the drops of the signal with fewer, and a chance of less than 1 in a million to be random.
3. **Chains.** Linked signals face the same way. Each gets a place in minutes of travel, from the strongest link to the weakest. A link
   that puts one wayside in two places is refused. The chains of the two directions are mirror images: they are laid over each other.
4. **Checks.** A signal whose links do not agree has no facing. Of two waysides near each other that share less than 20% of their trains,
   the one with fewer trains gets no place (a branch, or another track). A part of a line needs 4 waysides.
5. **Trains.** The chaining of the [train model](architecture.md#train-model), with the learned order and facing. A train must pass half of
   the waysides on its way, and need at least half of the usual time.

What it cannot do:

- **Railroads without a code table.** The same method on changes of any code, without their classes, gave a wrong order on the confirmed line.
- **Compass directions.** Handovers between base stations during the trains went 53% one way and 47% the other: no evidence.
  A direction is "towards wayside X".
- **Mileposts and positions.** The minutes between waysides are travel times, not distances.

Test on the one confirmed line (4 days, 59 waysides heard, 111 trains by the imported data). The learner did not see the import:

| Trains | Tests | Waysides with a place | In the wrong order | Signals: same as the import, different, unknown | Trains: right direction, wrong, not found |
|---|---|---|---|---|---|
| 5 | 4 | 0 of 44-54 | 0 | 0, 0, all | 0, 0, all |
| 10 | 4 | 0 to 30 of 50-55 | 0 | 0-30, 0, 107-145 | 0-14, 0, 2-12 |
| 20 | 4 | 15 to 43 of 50-56 | 0 | 17-81, 0, 56-115 | 8-30, 0, 1-12 |
| 50 | 3 | 44 to 49 of 56 | 0 | 86-94, 0-1, 52-62 | 43-50, 0, 4-6 |
| All (111) | 1 | 51 of 59 | 0 | 100, 1, 55 | 103, 0, 13 |

- With all trains it also found 6 that the import does not give. They are short and probably not real.
- The one different signal is the one of the four-signal site above. 21 of its 22 drops fit the learned direction.
- The limits were chosen on the same 4 days, and one line cannot show that this works on other lines or railroads.

### Trains on a learned line

A line with a code table and without imported line data gets its trains from the learned parts (`Route`, `Db::learned_routes`). The hub
learns them at the start and every hour, and keeps them in memory. When line data is imported, it is used and the learned part is not.

- **Direction.** `direction.towards` is the last site of the part on the way of the train. `direction.value` is null: no compass.
- **Place of the receiver.** The signals do not show it. A rear device (EOT) is nearest about 90 s after the head passed. For each such
  time, fredhub looks where each train was on the line, in minutes from the first site. The place is where most of these agree within 2.5 minutes. It
  needs 4 rear devices or more, half of those heard while a train was on the line, and a chance of less than 1 in a million to be random.
- **With a place**, a train gets the time of its head at the receiver (`learned_place`), and the usual joins with the rear device, the
  DPU train and the locomotives. All of these are at most "possible": the direction of a tower change cannot be compared.
- **Without a place**, the train from the signals and its rear device are two records.
- No mileposts, so no speed, length or distance. Live says "On the way" up to 20 usual minutes before the receiver.
- **Arrival time (estimated).** The usual minutes from the last site to the receiver, times the pace of this train between its last three sites. A
  train that is late at the next site (more than 1.5 times the usual time, plus 1 minute) gets no arrival time: it is slow or stands.

Test on the confirmed line, with its line data removed (4 days), against the records with the line data:

| What | Result |
|---|---|
| Place of the receiver | 0.03 minutes of travel from the imported one. 36 of 39 rear devices agree |
| Time at the receiver | 70 of 73 trains have one. Difference: 80% between -5 and +2 s |
| Trains | 109 of 120 found, 11 not found, 10 more that the import does not give |
| Rear device of the found trains | 42 the same, 2 different, 6 missing, 4 more |
| Locomotives | 124 the same, 21 missing, 17 more |
| Arrival time, up to 7 minutes before | In 88% of the checks, the real time was in the range that Live shows |
| Arrival time, 7 to 20 minutes before | In 73% of the checks. Most of the others stopped on the way, and came later |

The arrival times are from a different set of days: learned from the first 60% of the days, and checked each 30 seconds with the 67 trains after them.

With fewer rear devices (20 samples of 5 to 80 of the 144 times), 9 samples gave a place, all within 0.5 minutes, and 11 gave none.

## How to help

[Open an issue](https://github.com/jschmall/fredhub/issues/new/choose) with, for one wayside:

1. The railroad, and the line or nearest town.
2. The wayside ID (12 digits, starts with 7) and the status bytes, for example `BDEF00`.
3. The UTC time of the message, to the second.
4. What the signal showed at that time: the aspect (colors, flashing or steady) and the direction that it faces. Say whether you saw it
   yourself, or took it from a dispatcher display or a rulebook.
5. The switch position, if you know it.

Ten minutes around one passing train help more than one reading: the order of codes behind a train shows most of the meaning.

These are also useful: signal sections of rulebooks, timetables and track charts that are public, and ITCMon wayside files that you made.

**Evidence needed for "confirmed":** an aspect seen at the same time as the code, from two people or on two days, or a public document. A sequence
alone counts as "inferred".

**Please:** receive only. Stay off railroad property. Do not send anything confidential. Do not post live train positions or the locations of
other people.
