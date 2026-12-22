# Development

How the program works: [architecture.md](technical/architecture.md). Rules for the web pages: [web-ui.md](technical/web-ui.md).

| Path | Content |
|---|---|
| `crates/core` | Signal processing and the EOT, HOT, DPU and ITC protocols. No input or output |
| `crates/fredd` | The decoder program |
| `crates/hub` | The hub program `fredhub`; its web pages are in `crates/hub/static` |
| `docker/` | Dockerfile and service files of both images |
| `scripts/` | Development and line data tools |
| `fixtures/` | Test data |

## Ground rules

- Receive only. Never transmit on railroad channels, and never try to forge or replay messages on the air.
- No code from GPL projects (PyEOT, EOTDecode, OpenITC): fredhub is MIT. Facts about a protocol are fine; write them in
  [protocols.md](technical/protocols.md) or [itc.md](technical/itc.md), with their confidence: confirmed, inferred or unknown.
- Nothing that identifies a person or a site: no host names, internal addresses, serial numbers, station names, positions or real
  recordings. Use `192.0.2.x`, `my-station` and `Hilltop`. Screenshots come from demo data.
- Each change that a user can see gets a line under `## Unreleased` in [CHANGELOG.md](../CHANGELOG.md), in the same commit.

## Build and test

No Rust on your computer is necessary: `scripts/cargo.sh` runs cargo in a container (`rust:1-bookworm`), with its cache in
`~/.cache/fredhub-cargo` (`FREDHUB_CARGO_CACHE` changes that).

```sh
fixtures/fetch.sh                                  # once: a public EOT recording (GPL, never commit it)
scripts/cargo.sh fmt --all --check
scripts/cargo.sh clippy --workspace --all-targets -- -D warnings
scripts/cargo.sh test --release --workspace
scripts/js-test.sh                                 # browser code; Node 20 or its container
```

Try the decoder with the recording:

```sh
scripts/cargo.sh run --release -q -p fredd -- -i wav:fixtures/thirdparty/demo3eot.wav
```

Some tests need private recordings and print `SKIP` without them. `FREDHUB_DOCKER_ARGS` gives options to the container, for example a
volume and a variable. [itc.md](technical/itc.md#tests) lists the ITC tests; `FREDHUB_DPU_SAMPLES` is the folder for the DPU tests.

## Web pages

The pages are plain JavaScript modules without a build step. To try a change without a build:

```sh
scripts/ui-dev.sh http://192.0.2.10:8080           # your files on 127.0.0.1:8090, the data of a running hub (read-only)
scripts/js-test.sh --smoke http://127.0.0.1:8090   # opens each page in Chromium
```

Shared words are in `crates/hub/static/js/words.js`. After a change there, or in `scripts/js/glossary-data.mjs`, run
`node scripts/js/build-glossary.mjs`. It writes [glossary.html](glossary.html); a test fails if that file is old.

### Demo data

```sh
mkdir -p target
FREDHUB_DOCKER_ARGS="-e FREDHUB_DEMO_DB=/src/target/demo.sqlite -e FREDHUB_DEMO_NOW=$(date +%s%3N)" \
  scripts/cargo.sh test -p fredhub demo_db -- --ignored    # a database with made-up trains
scripts/cargo.sh build --release -p fredhub
FREDHUB_DB=target/demo.sqlite target/release/fredhub       # needs a system with glibc 2.36 or later
scripts/demo-feed.py --hub 127.0.0.1:5550                  # made-up live messages
```

`scripts/itc-replay.py` sends a file of decoded ITC packets to a hub, and `scripts/itc-feed.py` the log of OpenITC's `monitor`.

## Images

`docker compose build fredd-eot fredhub` makes images for your own computer. For amd64 and arm64:

```sh
docker buildx build -f docker/Dockerfile --target fredd   --platform linux/amd64,linux/arm64 -t REGISTRY/fredd:X.Y.Z --push .
docker buildx build -f docker/Dockerfile --target fredhub --platform linux/amd64,linux/arm64 -t REGISTRY/fredhub:X.Y.Z --push .
```

The Rust stage runs on the build computer and cross-compiles, so arm64 does not need a slow emulated compiler. The other stages
need QEMU for the other platform. To build for one small computer without a registry, use one platform and `--load`, then
`docker save ... | ssh HOST docker load`.

`.github/workflows/images.yml` tests and builds both images. It runs only by hand, and no images are published yet.

## Releases

- [Semantic versioning](https://semver.org/) (0.x), one version for all crates: `version` in the root `Cargo.toml`.
- The JSON `schema` number changes only when the message format breaks.

1. Rename `## Unreleased` in `CHANGELOG.md` to `## X.Y.Z - date`.
2. Set the version in `Cargo.toml` and `Cargo.lock`.
3. Commit "Release X.Y.Z", and make the annotated tag `vX.Y.Z`.
4. Push the branch and the tag.
