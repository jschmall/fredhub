# syntax=docker/dockerfile:1
# Multi-arch build: the Rust stage runs on the build host and cross-compiles,
# so arm64 images build without emulating the compiler.
#   docker buildx build -f docker/Dockerfile --target fredd   --platform linux/amd64,linux/arm64 .
#   docker buildx build -f docker/Dockerfile --target fredhub --platform linux/amd64,linux/arm64 .
#   docker buildx build -f docker/Dockerfile --target fredhub-source .     the source of the Debian packages in fredhub

# Debian of the fredhub image. DEBIAN (image) and SNAPSHOT (its packages and their source, below) are the same day: change
# both together, at each release.
ARG DEBIAN=debian:trixie-20261218-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979

FROM --platform=$BUILDPLATFORM rust:1-bookworm AS build
ARG BUILDARCH TARGETARCH
RUN set -eu; case "$TARGETARCH" in \
      amd64) echo x86_64-unknown-linux-gnu > /rust-target ;; \
      arm64) echo aarch64-unknown-linux-gnu > /rust-target; \
             if [ "$BUILDARCH" != arm64 ]; then \
               apt-get update; apt-get install -y --no-install-recommends gcc-aarch64-linux-gnu libc6-dev-arm64-cross; \
               rm -rf /var/lib/apt/lists/*; \
             fi ;; \
      *) echo "unsupported TARGETARCH $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    rustup target add "$(cat /rust-target)"
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
    AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=fredhub-target-${TARGETARCH} \
    set -eu; t=$(cat /rust-target); \
    cargo build --release --locked --target "$t" -p fredd -p fredhub; \
    mkdir /out; cp "target/$t/release/fredd" "target/$t/release/fredhub" /out/

# Licence texts for the images: /out/fredd and /out/fredhub each go to /usr/share/doc/ of their image.
FROM build AS notices
COPY scripts/rust-notices.py /rust-notices.py
COPY LICENSE NOTICE.md docker/LICENSES.md /texts/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    set -eu; t=$(cat /rust-target); \
    cargo fetch --locked --target "$t"; \
    rm -rf /out; \
    for p in fredd fredhub; do \
      mkdir -p "/out/$p"; cp /texts/* "/out/$p/"; \
      python3 /rust-notices.py "$p" "$t" > "/out/$p/rust-libraries.txt"; \
    done; \
    cp crates/hub/static/vendor/leaflet/LICENSE /out/fredhub/leaflet.txt

FROM ${DEBIAN} AS debian
ARG SNAPSHOT=20261218T000000Z
RUN set -eu; \
    sed -i -e 's|^Types: deb$|Types: deb deb-src|' \
        -e "s|http://deb.debian.org/debian-security|http://snapshot.debian.org/archive/debian-security/${SNAPSHOT}|" \
        -e "s|http://deb.debian.org/debian\$|http://snapshot.debian.org/archive/debian/${SNAPSHOT}|" \
        /etc/apt/sources.list.d/debian.sources; \
    test "$(grep -c "snapshot.debian.org.*${SNAPSHOT}" /etc/apt/sources.list.d/debian.sources)" -ge 2; \
    printf 'Acquire::Check-Valid-Until "false";\nAcquire::Retries "5";\n' > /etc/apt/apt.conf.d/80-snapshot

FROM ghcr.io/sdr-enthusiasts/docker-baseimage:rtlsdr AS fredd
LABEL org.opencontainers.image.title="fredd" \
      org.opencontainers.image.description="Railroad EOT telemetry decoder (fredhub)" \
      org.opencontainers.image.licenses="MIT"
ENV FREDD_INPUT="rtlsdr:index=0" \
    FREDD_OUTPUT="json:stdout" \
    FREDD_STATS_INTERVAL=60 \
    FREDD_STATUS_FILE=/run/fredd/status.json
# SoapySDR for soapy: inputs (fredd loads libSoapySDR at run time). The base image has its own SoapySDR 0.8
# in /usr/local that searches only /usr/local/lib/SoapySDR/modules0.8, so link Debian's remote (SoapyRemote
# client) and Airspy modules there.
RUN apt-get update \
    && apt-get install -y --no-install-recommends soapysdr0.8-module-remote soapysdr0.8-module-airspy \
    && rm -rf /var/lib/apt/lists/* \
    && for m in remote airspy; do \
         ln -sf "$(ls /usr/lib/*/SoapySDR/modules0.8/lib${m}Support.so)" /usr/local/lib/SoapySDR/modules0.8/; \
       done \
    && SoapySDRUtil --info | grep 'Available factories.*remote' >/dev/null
COPY docker/rootfs-fredd/ /
COPY --from=build /out/fredd /usr/local/bin/fredd
HEALTHCHECK --start-period=120s --interval=60s --timeout=10s CMD ["/usr/local/bin/healthcheck.sh"]

# Source images: the source of every Debian package in an image, in the same version. The GPL asks for it. An image is never
# published without its source image (.github/workflows/images.yml).
# The fredd image needs a stage "fredd-source" here before it can be published. It must hold the Debian source and also the
# source of the rtl-sdr that is compiled for it.
FROM debian AS fredhub-packages
RUN apt-get update \
    && apt-get install -y --no-install-recommends tini \
    && rm -rf /var/lib/apt/lists/*

FROM fredhub-packages AS fetch-fredhub-source
WORKDIR /source
RUN set -eu; \
    dpkg-query -W -f '${source:Package}=${source:Version}\n' | sort -u > PACKAGES; \
    apt-get update; \
    xargs apt-get source --download-only < PACKAGES; \
    test "$(ls ./*.dsc | wc -l)" -eq "$(wc -l < PACKAGES)"

FROM scratch AS fredhub-source
LABEL org.opencontainers.image.title="fredhub source" \
      org.opencontainers.image.description="Source of the Debian packages in the fredhub image of the same version" \
      org.opencontainers.image.source="https://github.com/jschmall/fredhub"
COPY --from=fetch-fredhub-source /source /source
COPY docker/LICENSES.md /source/

FROM fredhub-packages AS fredhub
LABEL org.opencontainers.image.title="fredhub" \
      org.opencontainers.image.description="Web hub for fredd railroad EOT frames" \
      org.opencontainers.image.source="https://github.com/jschmall/fredhub" \
      org.opencontainers.image.licenses="MIT"
ENV FREDHUB_UDP=0.0.0.0:5550 \
    FREDHUB_HTTP=0.0.0.0:8080 \
    FREDHUB_DB=/data/fredhub.sqlite
COPY docker/rootfs-fredhub/ /
COPY --from=notices /out/fredhub/ /usr/share/doc/fredhub/
COPY --from=build /out/fredhub /usr/local/bin/fredhub
EXPOSE 8080/tcp 5550/udp
VOLUME /data
HEALTHCHECK --start-period=30s --interval=60s --timeout=10s CMD ["/usr/local/bin/fredhub", "--healthcheck"]
# -e 143: a stop before the hub is ready to handle it is a clean stop too
ENTRYPOINT ["/usr/bin/tini", "-e", "143", "--", "/usr/local/bin/start-fredhub.sh"]
