# EOT, HOT and DPU protocols

This page tells how the frames look on the air. The 220 MHz train-control radio (ITC) has its own page: [itc.md](itc.md). The JSON that fredd makes from
the frames is in [messages.md](messages.md).

## Signals

| System | Direction | Frequency | Status |
|---|---|---|---|
| EOT (end-of-train, "FRED") | rear -> head | 457.9375 MHz | decoded |
| HOT (head-of-train) | head -> rear | 452.9375 MHz | decoded (layout to be confirmed on more captures) |
| DPU (distributed power, Locotrol) | lead <-> remote | 452.925, 452.950, 457.925, 457.950 MHz | decoded (one remote per train heard so far) |
| ITC (220 MHz train-control radio) | base <-> locomotive, wayside | nine channels, 220.1125-221.7625 MHz | decoded, see [itc.md](itc.md) |
| ATCS | | 896/935 MHz | not decoded |

EOT, HOT and DPU are narrowband FM at 1200 baud. EOT and HOT are FFSK: mark 1200 Hz = 1, space 1800 Hz = 0. DPU has 1300 Hz = 1, 2100 Hz = 0.

## EOT frame

After an alternating bit-sync preamble, `...101010`, a frame is 74 bits:

| Bits | Content |
|---|---|
| 11 | frame sync `11100010010` |
| 45 | data, sent LSB first per field (table below) |
| 18 | BCH(63,45) check bits, MSB first, XORed with `101011011101110000` |
| 1 | after the frame, outside the check bits: 1 = the train sent it, 0 = a repeater sent it |

The decoder searches for the 17-bit word `10101011100010010` (last 6 preamble bits + frame sync). The generator polynomial is `1111001101000001111`
(degree 18). In the BCH data polynomial, data bit k is the coefficient of x^k. The code has minimum distance 7. fredd corrects at most 1 bit by
default (`--max-bch-errors 2` allowed), because more corrections let too many false frames from noise through.

| Data bit(s) | Field |
|---|---|
| 0-1 | chaining bits |
| 2-3 | battery condition (3 ok, 2 low, 1 very low, 0 not monitored) |
| 4-6 | message type (7 = arming; then bit 40 = 0 arming, 1 armed) |
| 7-23 | unit address (17 bits) |
| 24-30 | brake-pipe pressure, psig |
| 31 | spare |
| 32-38 | battery charge **used**, percent (0-100; 101-127 = no valid data) |
| 39 | valve circuit status |
| 40 | confirmation indicator |
| 41 | turbine status |
| 42 | motion detected |
| 43 | marker light battery weak (see the note below) |
| 44 | marker light on |

**Marker light battery (bit 43).** The 2005 AAR standard S-5701 defines it as 1 = marker light battery weak, 0 = OK or not monitored. It is reported to be a
spare now. This is not confirmed. In stored frames of one site, it is 0 in all 104,564 frames without a bit error, from 110 units. 5 of these units
reported a `very_low` main battery. So do not use it as a warning.

**Repeaters.** A repeater on the ground receives a frame and sends it again, so that it goes farther. fredd reports the bit after the frame as
`repeater`. The meaning of the bit comes from the notes of [xng](https://github.com/airframesio/xng). 3,847 recordings of one site confirm it:

- Of 17,604 frames without a bit error, 4,341 are direct and 13,263 are copies.
- Before the frame sync, direct frames have the plain alternating pattern (97%). Copies end in one fixed other pattern, `0100011001` + `101010` (99%).
- The two have different carriers (200-300 Hz apart).
- The level of the copies does not change while a train passes.

No check bit covers this bit, so noise can change it.

Before 0.26.0, fredd read the battery field one bit off, and as charge left. In 75,000 stored frames, bit 31 is set in 14. Units with battery condition
`low` send 67 to 100 in bits 32-38, and units with `very_low` send 100. So the number is the charge used.

## HOT frame

The head end sends HOT frames to its rear unit: a status request, or an emergency brake application. The frame comes after an alternating preamble. Some
units add a few other bits, e.g. `0110011`, just before the frame sync. A frame is the 24-bit frame sync and one block of 64 bits, sent **three
times** in a row:

| Bits | Content |
|---|---|
| 24 | frame sync `100011110001000100101001` |
| 30 | data, LSB first per field |
| 33 | BCH(63,30) check bits, MSB first, no key |
| 1 | odd parity over the 63 code bits |
| 2 x 64 | the same 64 bits again, twice |

fredd searches for the 24-bit frame sync alone (up to 2 bit errors), because the bits before it vary. The generator polynomial is
`1110011011010111000010110011111011` (degree 33). The minimum distance of the code is at least 13, so fredd corrects up to 3 bit errors by
default (`--hot-max-bch-errors`). fredd reports the parity bit (`parity_ok`) but does not require it.

When fredd cannot correct the first block, it tries the second, the third, and then the majority of the three. These need the right parity and at most
2 corrected bits, so that more tries do not let more noise through. On 4,186 recordings, this found 293 commands more than the first block
alone (4,294), and lost none.

All 29,772 stored real frames have header `3`. 97 are emergency commands, and the others are status requests (`0x55`).

| Data bit(s) | Field |
|---|---|
| 0-1 | chaining (`chaining`; 3 = a message of one block) |
| 2-4 | message type (`message_type`; 0 in all real frames so far) |
| 5-21 | unit address of the EOT being commanded (17 bits) |
| 22-29 | command: `0x55` status request, `0xAA` emergency |

The hub puts a HOT command in the pass of the unit that it addresses, or opens a pass. Thus a status request and the EOT reply show in the same burst.
The pressure values of a pass come from EOT frames only.

**Probable repeats (inferred).** The hub marks a status request that is probably a second copy from a radio repeater. The rule has three conditions:

- The hub received a status request to the same unit immediately before it.
- The two messages came from the same receiver.
- The time between them is 1.00 to 1.18 seconds.

A HOT frame has no known bit that identifies a copy. The rule comes from 32,358 stored messages of one site, during 17 days:

- The rule marks 7,629 messages (24%). The time between the copies is almost always 1.02 to 1.16 seconds.
- 96% of the second copies have a carrier offset near that of other recent second copies. For the first copies, this is 11%. For the
  messages without a second copy, it is 55%, possibly because the hub received only the copy of some of them. Thus, a small number of radios at fixed places probably send the second copies.
- Windows of the same width near this time have 65 to 329 messages. Thus, approximately 1% to 4% of the marks can be incorrect: the
  head end can send a request again itself.

The rule does not use the carrier offset, because the offset drifts and sometimes jumps. The hub does not mark emergency commands: the
data has only 28 such pairs, and they do not show a clear result. If the hub receives only the copy, it cannot mark it. It is
unknown if repeaters at other sites have the same delay.

## DPU message

These facts are derived from receive-only captures (six trains, about 1,600 messages with correct checksums). Sync, word format and tones match US patents
4582280 and 6401015. The lead and the remotes of a train take turns on one channel.

- **Words:** async words of 11 bits: start 0, 8 data bits LSB first, odd parity, stop 1. There are no gaps.
- **Message:** `3B 16 LEN ... CRC CRC LRC`.
  - LEN counts all bytes (12, 20, 23, 24 or 28 so far).
  - CRC-16: polynomial 0x8005, initial value 0, MSB first, over all bytes before it, high byte first.
  - LRC: XOR of all bytes = 0.
- **Carrier:** it is up only ~12 ms before the first bit, with a steady 1300 Hz tone. There is no preamble.

| Byte | Content |
|---|---|
| 3 | `43` lead, `C4` remote, `4B` repeated copy of a lead message (see below) |
| 4-5 | address of the transmitting unit (not a road number) |
| 6 | same on the lead and remote of a train (`train_key`), meaning unknown |
| 7 | bits 0-4: sequence number, echoed by the remote |
| 8 | flags, unknown |

| Message | Fields by byte |
|---|---|
| lead, 12 | poll, nothing else |
| lead, 20 | 9 throttle for the remotes, 12 lead mode, 13 lead dynamic brake, 15 automatic brake, 16 independent brake |
| lead, 23 | the same with three more bytes after byte 9 (perhaps throttles of further remote groups) |
| remote, 24 / 28 | 9 throttle, 11 mode, 12 equalizing reservoir (psi x 2), 13 brake pipe (psi x 2), 14 brake cylinder (psi x 2), 15 main reservoir (psi), 16 flow, 17 tractive effort |

- **Throttle:** `8A` idle, `8B`-`92` notch 1-8, below `8A` dynamic brake, `0A` off. Bit 5 is set for a moment on a change.
- **Mode:** `11` idle, `13` power, `15` dynamic set-up, `1D` dynamic.
- **Automatic brake:** `80` released, else psi reduction x 2.
- **Unverified:** flow and tractive effort units, lead dynamic brake, dynamic brake steps.
- **Unknown:** bytes 8 and 18 on.

**Repeated copies.** In one recording from another site, the commands of the lead come a second time about 0.3 s later. The copy is the same message, with
two differences. Bit 3 of byte 3 is set (`43` becomes `4B`), and the LRC fits the new byte. The CRC does not change. It is correct only with that bit
cleared. This is confirmed on the few copies in that recording.

That the bit means "repeated copy" is inferred. Who sends the copy (the lead, a remote or a repeater) is unknown. The captures of the first site have no
such message. fredd reports these messages with `repeated`: true. A remote message with this bit was not heard, and fredd does not accept one.

**The decoder** (`dpu_decoder.rs`):

1. It makes a soft bit stream: a band-pass, then a discriminator around 1700 Hz.
2. It finds the two sync words in the stream by correlation. This also gives the bit timing.
3. It samples the rest from there.
4. When the checksums fail, it tries the two weakest bits of at most three words with bad parity. It accepts the result only if both checksums then
   pass.

A strong signal can also be decoded on the neighboring channel. Thus fredd sends identical messages on two channels within 0.5 s only once: the
strongest. For this, it holds each message for 1 s of received signal. With one DPU channel, it holds nothing.
