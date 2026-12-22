# Licences of what is in the images

fredhub and fredd have the MIT licence (`LICENSE`). Credits are in `NOTICE.md`. The images also have software of other people,
with their own licences.

## fredhub

| Part | Licence | Text in the image |
|---|---|---|
| Rust libraries in fredhub | MIT, Apache-2.0, ISC and similar | `/usr/share/doc/fredhub/rust-libraries.txt` |
| SQLite (in the library `libsqlite3-sys`) | Public domain | none needed |
| Leaflet (the map) | BSD-2-Clause | `/usr/share/doc/fredhub/leaflet.txt` |
| Debian system packages | many, also GPL and LGPL | `/usr/share/doc/*/copyright`, `/usr/share/common-licenses/` |

## Source

The source of all Debian packages in an image, in the same versions, is in a second image with `-source` after the version:

```sh
docker create --name fredhub-source ghcr.io/jschmall/fredhub:VERSION-source none
docker cp fredhub-source:/source .
docker rm fredhub-source
```
