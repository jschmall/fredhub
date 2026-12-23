# ITC wayside signals: what we know per railroad

ITC (the 220 MHz PTC radio) is the same on every railroad that uses it, but the meaning of a wayside's signal codes is not.
fredhub reads wayside status with a code table per railroad. This page lists what is needed to support each railroad and how to help.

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

**Rule for the code:** show an unknown code as its number. Never guess an aspect name, and never treat an unknown code as
clear or as stop.

## To do: railroads

ITCMon ships code tables for some railroads, but its author says they were guessed. "ITCMon table" below means "a lead to test".

- [ ] **UP**: layout confirmed on one line. Confirm the names of 3, 6, 8 (inferred: clear, middle aspect, approach), 14, 15
  (restricting, stop), 30 (dark), and 9, 11, 12 (diverging). Meaning of 1, 2, 4, 5, 7, 10, 13, 16, 31 unknown.
  ITCMon's UP table does not match 3, 6 and 8. Test a second line.
- [ ] **BNSF**: ITCMon table. Its names fit the codes seen on UP, so test both together. No data of our own.
- [ ] **CSX**: ITCMon table. No data of our own. Probably signals before switches.
- [ ] **NS**: ITCMon table. No data of our own. Probably signals before switches.
- [ ] **CPKC, former KCS**: ITCMon table, where stop is 9 instead of 15. No data of our own.
- [ ] **CPKC, former CP**: no table, no data.
- [ ] **CN**: no table, no data.
- [ ] **Passenger and short lines**: list which ones use ITC, with their railroad numbers. Tenants on another
  railroad's track use that railroad's waysides.
- [ ] **ACSES and E-ATC** (Northeast Corridor, some commuter lines): different systems, out of scope. Note which lines use
  them so nobody expects data there.

To add a railroad: copy `802-up.tsv`, set its number and name, list only codes with evidence (confirmed or
inferred) or seen with no known meaning (unknown), and add the file to `codes::BUILTIN`. Never fill a table from
ITCMon files (licence unknown) or from guesses.

A railroad is **done** when every common code has a name backed by the evidence below, on two different lines.

## To do: software

- [x] Code names in one data file per railroad (`crates/core/data/itc-codes/<number>-<name>.tsv`), not in code.
  Layouts are per wayside (detected, or set in the hub's wayside import).
- [x] Each code carries a status: confirmed, inferred or unknown. The hub shows it.
- [x] Detect a wayside's layout from its messages (the unused bits are always zero), and flag it when it does not fit
  the imported layout.
- [x] Stop codes per railroad (for train detection), in the same file: column `class` (occupied, proceed, `-`),
  with the status of the row. UP: 14 and 15 occupied, inferred.
- [ ] Read ITCMon's wayside files (`wius/rrr/rrrddd.json`), so people can use what they already have. Check its licence first.
- [x] Learn wayside order, signal facing and train direction from train movements (next section).
- [ ] Use what is learned in the train model. For now the trains on Live and Trains need line data (`fredhub --import-lines`):
  the direction of rising group numbers and which way signal 1 faces.
- [ ] Facing per signal in the line data. The import has one rule for a line (signal 1 one way, the others the other way). On the
  confirmed line one signal of a site with four signals does not follow it.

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

## How to help

[Open an issue](https://github.com/jschmall/fredhub/issues/new/choose) with, for one wayside:

1. Railroad, and the line or nearest town.
2. The wayside ID (12 digits, starts with 7) and the status bytes, for example `BDEF00`.
3. The UTC time of the message, to the second.
4. What the signal showed at that time: aspect (colours, flashing or steady) and the direction it faces. Say whether you saw
   it yourself, or took it from a dispatcher display or a rulebook.
5. Switch position, if known.

Ten minutes around one passing train is worth more than one reading: the order of codes behind a train shows most of the meaning.

Also useful: signal sections of rulebooks, timetables and track charts that are public, and ITCMon wayside files you made.

**Evidence needed for "confirmed":** an aspect seen at the same time as the code, from two people or on two days, or a public
document. A sequence alone counts as "inferred".

**Please:** receive only. Stay off railroad property. Don't send anything confidential, and don't post live train
positions or other people's locations.
