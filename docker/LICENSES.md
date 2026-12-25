# Licenses of what is in the images

fredhub and fredd have the MIT license (`LICENSE`). Credits are in `NOTICE.md`. The images also have software of other people,
with their own licenses.

## fredhub

| Part | License | Text in the image |
|---|---|---|
| Rust libraries in fredhub | MIT, Apache-2.0, ISC and similar | `/usr/share/doc/fredhub/rust-libraries.txt` |
| SQLite (in the library `libsqlite3-sys`) | Public domain | none needed |
| Leaflet (the map) | BSD-2-Clause | `/usr/share/doc/fredhub/leaflet.txt` |
| Fonts for the headings with railroad colors: Archivo, Michroma, Montserrat, Open Sans, Oswald, Raleway, Roboto Condensed | SIL Open Font License 1.1 | `/usr/share/doc/fredhub/fonts.txt` |
| Debian system packages | many, also GPL and LGPL | `/usr/share/doc/*/copyright`, `/usr/share/common-licenses/` |

## fredd

| Part | License | Text in the image |
|---|---|---|
| Rust libraries in fredd | MIT, Apache-2.0, ISC and similar | `/usr/share/doc/fredd/rust-libraries.txt` |
| rtl-sdr, compiled for the image | GPL-2.0-or-later | `/usr/share/doc/rtl-sdr/COPYING`; exact version in `SOURCE` there |
| Debian system packages, also SoapySDR and libusb | many, also GPL and LGPL | `/usr/share/doc/*/copyright`, `/usr/share/common-licenses/` |

## Source

The source of all Debian packages in an image, in the same versions, is in a second image with `-source` after the version:

```sh
docker create --name fredhub-source ghcr.io/jschmall/fredhub:VERSION-source none
docker cp fredhub-source:/source .
docker rm fredhub-source
```

For fredd, write `fredd` in place of `fredhub`. Its source image also has the source of rtl-sdr, in the folder `rtl-sdr`.
