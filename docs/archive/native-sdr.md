# Native Airspy and HydraSDR input (planned)

> **Plan, not built.** Airspy works today through SoapySDR: see [install.md](../install.md#one-wideband-sdr).

Status: plan (2026-12). Today Airspy devices work through SoapySDR (`soapy:driver=airspy`); HydraSDR devices
are not supported. This plan adds `airspy:` and `hydrasdr:` inputs that talk to the vendor libraries
directly.

## Why

- **Fewer layers.** SoapySDR + SoapyAirspy sit between fredd and libairspy. Start-up problems have been hard to
  pin down through them (the 0.6.1 empty-read stall), and settings such as bit packing are only reachable
  as Soapy string arguments.
- **Control that matters for fredd:** bit packing (12-bit, a quarter less USB traffic), sample type, the
  Airspy gain presets (`linearity` / `sensitivity` 0–21) next to LNA/MIX/VGA, bias tee, and selection by
  the 64-bit serial number (no device-index ambiguity).
- **HydraSDR RFOne** (24 MHz–1.8 GHz, 12-bit, up to 10 MS/s, 3 RF ports): an Airspy-R2-class receiver whose
  host library (libhydrasdr) is derived from libairspy and adds library-side decimation (2x–64x halfband,
  "virtual" sample rates). That decimation could let fredd ask for exactly the span it needs and save CPU.
- **One image, no extra modules:** no `soapysdr0.8-module-*` packages needed for these devices.

Both libraries are BSD-3-Clause (libairspy from airspyone_host, libhydrasdr from hydrasdr-host), compatible
with fredhub's MIT licence. NOTICE gets their attribution when the image ships them.

## Design

- **Loading.** Same pattern as `soapy.rs`: `libloading` opens `libairspy.so.0` / `libhydrasdr.so.*` at run
  time, so fredd still builds and runs without them and only the input that needs a library requires it.
  A missing library gives a clear error naming the package.
- **Input specs** (parsed like `soapy:` key=value lists):
  - `airspy:[serial=0x…][,bitpack=1][,biastee=1][,gain=linearity:15|sensitivity:12]`
  - `hydrasdr:[serial=0x…][,port=ANT|CABLE1|CABLE2][,bitpack=1][,biastee=1][,gain=…]`
  - `FREDD_SAMPLE_RATE`, `FREDD_CENTER`, `FREDD_GAIN` / `FREDD_GAIN_ELEMENTS` (LNA/MIX/VGA) and `FREDD_PPM`
    keep their meaning (the center stays automatic unless `FREDD_CENTER` is set). The rate must be
    one the device reports (`*_get_samplerates`); fredd lists the valid rates in its error message.
- **Streaming.** Both libraries deliver samples through a callback on their own thread. The callback copies
  each block (complex float32, or int16 IQ converted to `C32`) into a bounded channel. `next_block` reads from
  it. A full channel counts as an overflow (the existing `overflows` counter); the library's dropped-sample
  counter is added to it. The callback never blocks.
- **Stalls.** If no block arrives for 10 s, report `Stalled` like the Soapy input, and the main loop reopens
  with back-off (existing code path). Stop/close in `Drop`: `stop_rx` → `close` → `exit`.
- **Gain mapping.** `FREDD_GAIN` (dB): nearest linearity preset by total gain; `auto` = LNA/mixer AGC on.
  `FREDD_GAIN_ELEMENTS`: `LNA=`, `MIX=`, `VGA=` set the stages individually (same names as today on Soapy, so
  existing configurations carry over).
- **Status.** Stats messages get `input` = `airspy serial 0x… (Mini, 6 MS/s, packed)` so the hub shows what
  is in use.

## Image

- `libairspy0` from Debian bookworm. libhydrasdr is not packaged for bookworm (Debian has `hydrasdr-host`
  1.1.0 in newer releases): build it from a pinned hydrasdr-host tag in the build stage, for amd64 and arm64,
  or move the base image to a release that packages it.
- Keep the SoapySDR modules for other devices and for SoapyRemote; the native inputs add, not replace.

## Steps

1. `airspy:` input with dlopen, callback → channel, gain mapping, serial selection; unit tests with a fake
   library (a small test cdylib exporting the same symbols and feeding a synthetic EOT signal).
2. Hardware test on an Airspy Mini and an R2: 6 / 10 MS/s, bitpack on and off, realtime ≈ 1.0, no
   overflows over 24 h, CPU compared with the Soapy path, clean stop/start loops (20 cycles).
3. `hydrasdr:` input (same code with a second symbol table; ports and library decimation as extras).
   Needs an RFOne for testing.
4. Docs: input examples in `docs/configuration.md`, compose example, CHANGELOG; NOTICE entries.

Open questions: whether the Airspy real-sample mode plus fredd's own channelizer is cheaper than the library's
IQ conversion at 6 MS/s, and which libhydrasdr decimation settings keep EOT and HOT (5 MHz apart) in one
stream.
