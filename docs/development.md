# Development

How the program works: [architecture.md](technical/architecture.md). Rules for the web pages: [web-ui.md](technical/web-ui.md).

| Path | Content |
|---|---|
| `crates/core` | Signal processing and the EOT, HOT, DPU and ITC protocols. No input or output |
| `crates/mqtt` | A small MQTT client that only publishes. No other libraries |
| `crates/fredd` | The decoder program |
| `crates/hub` | The hub program `fredhub`; its web pages are in `crates/hub/static` |
| `docker/` | Dockerfile and start scripts of both images, and their license list |
| `scripts/` | Development and line data tools |
| `fixtures/` | Test data |

## Ground rules

- Receive only. Never transmit on railroad channels, and never try to forge or replay messages on the air.
- No code from GPL projects (PyEOT, EOTDecode, OpenITC): fredhub is MIT. Facts about a protocol are fine; write them in
  [protocols.md](technical/protocols.md) or [itc.md](technical/itc.md), with their confidence: confirmed, inferred or unknown.
- Nothing that identifies a person or a site: no host names, internal addresses, serial numbers, station names, positions or real
  recordings. Use `192.0.2.x`, `my-station` and `Hilltop`. Screenshots come from demo data.
- Each visible change has its entry in [CHANGELOG.md](../CHANGELOG.md), in the same commit. The rules are in [Changelog](#changelog).

## Build and test

Use `cargo` if Rust is on your computer. The oldest version that can compile fredhub is `rust-version` in the root `Cargo.toml`.
Install the components `rustfmt` and `clippy` too.

```sh
fixtures/fetch.sh                                  # one time: a public EOT recording (GPL, never commit it)
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --release --workspace
scripts/js-test.sh                                 # browser code; Node 20 or its container
scripts/test_check_changelog.py                    # tests of the next script
scripts/check-changelog.py                         # CHANGELOG.md, the version tags and Cargo.toml agree
scripts/test_github_releases.py                    # tests of the script that makes the GitHub releases
scripts/test_data_pack.py                          # tests of the script that makes data packs
scripts/test_fcc_sites.py                          # tests of the script that reads FCC site lists
```

With [just](https://just.systems/), one command runs the checks for each change: formatting, clippy, Rust tests, browser code, changelog and the two scripts for line data.
It stops at the first check that fails:

```sh
just check
```

If Rust is not on your computer, write `scripts/cargo.sh` in place of `cargo`. This script starts `cargo` in a container (`rust:1-bookworm`).
Its cache is in `~/.cache/fredhub-cargo`. To use a different folder, set `FREDHUB_CARGO_CACHE`. The script does not operate with rootless Docker.

Use the decoder with the recording:

```sh
cargo run --release -q -p fredd -- -i wav:fixtures/thirdparty/demo3eot.wav
```

Some tests use private recordings. If a recording is not there, its test prints `SKIP`. A variable gives the folder or the file to the test.
[itc.md](technical/itc.md#tests) lists the variables for ITC. `FREDHUB_DPU_SAMPLES` is the folder for the DPU tests. Use an absolute path:

```sh
FREDHUB_DPU_SAMPLES=/path/to/samples cargo test --release --workspace -- --nocapture
```

The container cannot see your folders or your variables. Give them to `scripts/cargo.sh` with `FREDHUB_DOCKER_ARGS`:

```sh
FREDHUB_DOCKER_ARGS="-v /path/to/samples:/dpu:ro -e FREDHUB_DPU_SAMPLES=/dpu" \
  scripts/cargo.sh test --release --workspace -- --nocapture
```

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
FREDHUB_DEMO_DB="$PWD/target/demo.sqlite" FREDHUB_DEMO_NOW=$(date +%s%3N) \
  cargo test -p fredhub demo_db -- --ignored               # a database with made-up trains
cargo build --release -p fredhub
FREDHUB_DB=target/demo.sqlite target/release/fredhub       # stays in this terminal
scripts/demo-feed.py --hub 127.0.0.1:5550                  # made-up live messages, in a second terminal
```

With `scripts/cargo.sh`, the repository is the folder `/src` in the container. Thus the first command is different:

```sh
FREDHUB_DOCKER_ARGS="-e FREDHUB_DEMO_DB=/src/target/demo.sqlite -e FREDHUB_DEMO_NOW=$(date +%s%3N)" \
  scripts/cargo.sh test -p fredhub demo_db -- --ignored
```

A program from this container starts only on a system with glibc 2.36 or later.

`scripts/itc-replay.py` sends a file of decoded ITC packets to a hub, and `scripts/itc-feed.py` the log of OpenITC's `monitor`.

## Images

[Install](install.md#build-the-images-yourself) has the build for your own computer. For amd64 and arm64:

```sh
docker buildx build -f docker/Dockerfile --target fredd   --platform linux/amd64,linux/arm64 -t REGISTRY/fredd:X.Y.Z --push .
docker buildx build -f docker/Dockerfile --target fredhub --platform linux/amd64,linux/arm64 -t REGISTRY/fredhub:X.Y.Z --push .
```

Test the images. This needs no radio, and takes about one minute for fredd:

```sh
scripts/test-fredd-image.sh fredd:local
scripts/test-fredhub-image.sh fredhub:local
```

Both images are a small Debian with `tini` and the program. The Debian is fixed to one day, so two builds give the same packages. `DEBIAN` (the image, with its digest) and
`SNAPSHOT` (the date of the packages) in `docker/Dockerfile` belong together. Renew both at each release, for the security updates:
take the newest `debian:trixie-YYYYMMDD-slim` from Docker Hub with its digest, and set `SNAPSHOT` to `YYYYMMDDT000000Z`.

The Rust stage runs on the build computer and cross-compiles, so arm64 does not need a slow emulated compiler. The other stages
need QEMU for the other platform. To build for one small computer without a registry, use one platform and `--load`, then
`docker save ... | ssh HOST docker load`.

The images have software of other people. Three things go with them:

- `docker/LICENSES.md`: which parts there are, and where their licenses are. A new part that is not a Debian package needs a line.
- `rust-libraries.txt` in the image: the license texts of the Rust libraries. `scripts/rust-notices.py` makes it during the build.
- The source image (targets `fredd-source` and `fredhub-source`): the source of the Debian packages, in the same versions, and for
  fredd also of rtl-sdr. Never publish an image
  without it. Never delete it while the image can be downloaded.

### Published images

`.github/workflows/images.yml` publishes both images on `ghcr.io/jschmall`, for amd64 and arm64. It starts with each version tag,
or by hand (Actions > images > Run workflow). It tests the code, then builds and tests each image on both kinds of computer.
Nothing gets a name before both images and both source images passed and are uploaded.

- Each version tag publishes `X.Y.Z-source`, then `X.Y.Z` (fredd before fredhub), then `latest`. By hand, it publishes only
  `test-source` and `test`.
- Only the newest version becomes `latest`.
- A published version is never replaced.
- Before a release that changes an image, start the workflow by hand and try the images `test` with a real dongle.

If a run fails, use **Re-run failed jobs** on its page, in the first 7 days. It uses the images that the run already made, keeps the
names that are right, and makes the missing ones. "Re-run all jobs" builds again: if a name of this version exists by then, the run
stops. Then make a new version.

`scripts/publish-images.sh` gives the names. `scripts/test_publish_images.py` tests it without a registry.

## Changelog

[CHANGELOG.md](../CHANGELOG.md) follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). It is for people who use fredhub,
operate it, or read its API. They did not see the code or the private issues.

**Which changes need an entry.** Write the entry under `## [Unreleased]` in the same commit as the change.

| Entry | No entry |
|---|---|
| Pages, texts and behavior that a user sees | Refactors, code comments, formatting, lint |
| Settings, options, defaults, the compose example, the images | Tests and test data |
| The API, the JSON messages, metrics, log messages, exit codes | Changes to a thing that is not released yet: correct its entry |
| The database: new tables, conversions, storage time | Merges and release commits |
| Corrected errors, also in the user guides | Spelling and small changes to documents |
| New guides, and tools in `scripts/` that others can use | Plans and notes |

If you are not sure, ask: must a person who updates know this, or can that person see it? If yes, write an entry.

**Which group.** Only these six, in this order. Leave out empty groups. Documents have no group of their own.

| Group | Content |
|---|---|
| Added | Something new |
| Changed | Something that existed and is different now |
| Deprecated | It still operates, but a later version removes it. Name the replacement |
| Removed | It is gone. Name the replacement |
| Fixed | It was wrong and is correct now. Say what a user saw |
| Security | A weakness that is closed |

**Marks.** Put a mark at the start of the entry when one applies, or before the sentence when it applies to one sentence only:

- `**Breaking:**` an existing setup, script or API client can stop working. Say what to change.
- `**Database:**` the update changes stored data. Say how long the first start takes if you know it, and if the previous version can
  still open the database. If it cannot, tell the reader to copy the database first.
- `**Setting:**` a new or changed setting or option, with its default. Also change [configuration.md](configuration.md).
- `**Update:**` something the reader must do when they update.

**How to write it.**

- Plain words and short sentences. Say what changed for the reader, not how the code does it. No marketing.
- Start with the part: `fredd:`, `Hub:`, `Hub API:`, `Web UI:`, `Documentation:` or the name of the script or file.
- Write exact names of settings, routes and fields in backticks.
- State only what is checked. Say where a measurement comes from in general words, for example "on a real database".
- No issue numbers from the private issue list: on GitHub they point to other issues. Explain the item in words.
- Nothing that identifies a site, as in [Ground rules](#ground-rules). That includes times of real trains, and entries that say where
  such data was before.
- Correct a released entry only when it is wrong, or when the credit for a contributor is missing.

**Credit for contributors.** When a change comes from a pull request or an issue of another person, end the entry with a thank-you:

- Name the person with their GitHub name and an `@`, for example `@octocat`. GitHub then links the name in the release and shows the
  person as a contributor. Use only the public GitHub name.
- Link the pull request or the issue that they opened, with the full GitHub address. A number alone, such as `#5`, is not sufficient: the
  same number is a different item on the Forgejo server.
- Say what the person did: the fix, the idea, the report or the recording.
- If their work has no entry of its own, for example notes on a protocol, add the credit to the entry that is nearest to it.

```markdown
- fredd: what is correct now. Thanks to @octocat for the report ([issue 12](https://github.com/jschmall/fredhub/issues/12)).
```

The text goes to the GitHub release without changes. A release that exists does not change by itself: see [Releases](#releases).

## Releases

- fredhub uses [semantic versioning](https://semver.org/) (0.x). All crates have one version: `version` in the root `Cargo.toml`.
- The JSON `schema` number changes only when the message format breaks.
- Only the owner of the repository merges to `main` and makes version tags. All other persons prepare the release on a branch.

Prepare the release on a branch:

1. Compare `git log vLAST..HEAD` with `## [Unreleased]`. Make sure that each visible change has an entry, and that each pull request
   and issue of another person has its [credit](#changelog).
2. In `CHANGELOG.md`, put `## [X.Y.Z] - YYYY-MM-DD` below `## [Unreleased]`. The entries then belong to the version.
3. Below the new heading, write one sentence that tells what the version brings.
4. At the end of the file, add the compare link of the version. Change the `[Unreleased]` link to start at `vX.Y.Z`.
5. Set the version in `Cargo.toml`, in `Cargo.lock`, and in the `image:` lines of `docker-compose.example.yml`.
6. Renew the Debian date of the images ([Images](#images)). Build the two images.
7. Run `scripts/test-fredd-image.sh` and `scripts/test-fredhub-image.sh` on the new images.
8. Run the [tests](#build-and-test), with `scripts/check-changelog.py`.
9. Commit "Release X.Y.Z". Push the branch and open a pull request.

The owner then publishes the release:

1. Merge the pull request.
2. Make the annotated tag `vX.Y.Z` on the "Release X.Y.Z" commit in `main`, and push it. Do this immediately after the merge. The new
   `docker-compose.example.yml` works only after the workflow publishes the images.
3. Run `git fetch --tags`, then `scripts/check-changelog.py` again.

Never move or delete a tag that is pushed. The tag also starts [the images](#published-images) on GitHub.

GitHub then makes the release of the tag, with its text from the changelog. `.github/workflows/releases.yml` runs
`scripts/github-releases.py` for this. To read the text before the release, use `scripts/github-releases.py --show X.Y.Z`.

GitHub starts nothing when more than three tags arrive together. If a release is missing, open Actions > releases > Run workflow on
GitHub. `list` shows the missing releases, and `make` makes them. A release that exists does not change automatically. After a correction in the changelog,
edit the release on GitHub.
