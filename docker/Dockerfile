# syntax=docker/dockerfile:1
# Multi-arch build: the Rust stage runs on the build host and cross-compiles,
# so arm64 images build without emulating the compiler.
#   docker buildx build -f docker/Dockerfile --target fredd   --platform linux/amd64,linux/arm64 .
#   docker buildx build -f docker/Dockerfile --target fredhub --platform linux/amd64,linux/arm64 .
#   docker buildx build -f docker/Dockerfile --target fredhub-source .     the source of the Debian packages in fredhub
#   docker buildx build -f docker/Dockerfile --target fredd-source .       the same for fredd, with the source of rtl-sdr

# Debian of both images. DEBIAN (image) and SNAPSHOT (its packages and their source, below) are the same day: change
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
    cp crates/hub/static/vendor/leaflet/LICENSE /out/fredhub/leaflet.txt; \
    for f in crates/hub/static/vendor/fonts/*-OFL.txt; do echo "== $(basename "$f" -OFL.txt)"; cat "$f"; echo; done > /out/fredhub/fonts.txt

FROM ${DEBIAN} AS debian
ARG SNAPSHOT=20261218T000000Z
RUN set -eu; \
    sed -i -e 's|^Types: deb$|Types: deb deb-src|' \
        -e "s|http://deb.debian.org/debian-security|http://snapshot.debian.org/archive/debian-security/${SNAPSHOT}|" \
        -e "s|http://deb.debian.org/debian\$|http://snapshot.debian.org/archive/debian/${SNAPSHOT}|" \
        /etc/apt/sources.list.d/debian.sources; \
    test "$(grep -c "snapshot.debian.org.*${SNAPSHOT}" /etc/apt/sources.list.d/debian.sources)" -ge 2; \
    printf 'Acquire::Check-Valid-Until "false";\nAcquire::Retries "5";\n' > /etc/apt/apt.conf.d/80-snapshot

# rtl-sdr is compiled here because Debian's package reads USB with zero-copy on, and fredd is tested without it.
FROM debian AS rtl-sdr
RUN apt-get update \
    && apt-get install -y --no-install-recommends gcc libc6-dev make cmake pkg-config libusb-1.0-0-dev \
    && rm -rf /var/lib/apt/lists/*
# Release v2.0.2. For another version, change the commit and RTL_SDR_VERSION together.
ARG RTL_SDR_VERSION=v2.0.2
ARG RTL_SDR_COMMIT=619ac3186ea0ffc092615e1f59f7397e5e6f668c
ADD https://gitea.osmocom.org/sdr/rtl-sdr.git#${RTL_SDR_COMMIT} /src
RUN set -eu; \
    cmake -S /src -B /build -DCMAKE_BUILD_TYPE=Release -DDETACH_KERNEL_DRIVER=ON -DENABLE_ZEROCOPY=OFF; \
    make -C /build -j"$(nproc)"; \
    make -C /build install DESTDIR=/staging; \
    mkdir -p /out/usr/local/lib /out/usr/local/bin /out/usr/share/doc/rtl-sdr; \
    cp -P /staging/usr/local/lib/librtlsdr.so.* /out/usr/local/lib/; \
    cp /staging/usr/local/bin/rtl_* /out/usr/local/bin/; \
    cp /src/COPYING /out/usr/share/doc/rtl-sdr/; \
    printf 'rtl-sdr %s, commit %s, https://gitea.osmocom.org/sdr/rtl-sdr.git\nNot changed. Compiled with DETACH_KERNEL_DRIVER=ON and ENABLE_ZEROCOPY=OFF.\n' \
        "$RTL_SDR_VERSION" "$RTL_SDR_COMMIT" > /out/usr/share/doc/rtl-sdr/SOURCE

# The Debian packages of the fredd image. SoapySDR is for soapy: inputs (fredd loads libSoapySDR at run time), with the
# Airspy and remote (SoapyRemote client) modules only: Debian's rtlsdr module would bring a second librtlsdr.
FROM debian AS fredd-packages
RUN apt-get update \
    && apt-get install -y --no-install-recommends tini libusb-1.0-0 \
        libsoapysdr0.8 soapysdr0.8-module-remote soapysdr0.8-module-airspy soapysdr-tools \
    && rm -rf /var/lib/apt/lists/*

FROM fredd-packages AS fredd
LABEL org.opencontainers.image.title="fredd" \
      org.opencontainers.image.description="Railroad EOT telemetry decoder (fredhub)" \
      org.opencontainers.image.source="https://github.com/jschmall/fredhub" \
      org.opencontainers.image.licenses="MIT AND GPL-2.0-or-later"
ENV FREDD_INPUT="rtlsdr:index=0" \
    FREDD_OUTPUT="json:stdout" \
    FREDD_STATS_INTERVAL=60 \
    FREDD_STATUS_FILE=/run/fredd/status.json
COPY --from=rtl-sdr /out/ /
COPY docker/rootfs-fredd/ /
COPY --from=notices /out/fredd/ /usr/share/doc/fredd/
COPY --from=build /out/fredd /usr/local/bin/fredd
# Stop the build if librtlsdr is not the one we want, or if a program or a SoapySDR module does not load.
RUN set -eu; \
    fail() { echo "image check: $*" >&2; exit 1; }; \
    ldconfig; \
    mkdir -p /run/fredd; \
    libs=$(find / -xdev -name 'librtlsdr*' -type f ! -path '/proc/*'); \
    [ "$(echo "$libs" | wc -l)" = 1 ] || fail "not exactly one librtlsdr: $libs"; \
    case "$libs" in /usr/local/lib/librtlsdr.so.*) ;; *) fail "librtlsdr is not ours: $libs" ;; esac; \
    if grep -aq libusb_dev_mem_alloc "$libs"; then fail "librtlsdr has zero-copy"; fi; \
    grep -aq libusb_detach_kernel_driver "$libs" || fail "librtlsdr does not detach the kernel driver"; \
    grep -aq 'RTL-SDR Blog V4 Detected' "$libs" || fail "librtlsdr does not know the RTL-SDR Blog V4"; \
    for f in /usr/local/bin/fredd /usr/local/bin/rtl_*; do \
      deps=$(ldd "$f") || fail "ldd $f"; \
      case "$deps" in *"not found"*) fail "$f: $deps" ;; esac; \
    done; \
    ldd /usr/local/bin/rtl_sdr | grep -q /usr/local/lib/librtlsdr.so || fail "rtl_sdr uses another librtlsdr"; \
    /usr/local/bin/fredd --version; \
    factories=$(SoapySDRUtil --info | grep 'Available factories'); echo "$factories"; \
    for m in airspy remote; do case "$factories" in *"$m"*) ;; *) fail "SoapySDR module $m is missing" ;; esac; done
HEALTHCHECK --start-period=120s --interval=60s --timeout=10s CMD ["/usr/local/bin/healthcheck.sh"]
# -e: a stop before the start script is ready (exit code 130 or 143) is a clean stop too
ENTRYPOINT ["/usr/bin/tini", "-e", "130", "-e", "143", "--", "/usr/local/bin/start-fredd.sh"]

# Source images: the source of every Debian package in an image, in the same version. The GPL asks for it. An image is never
# published without its source image (.github/workflows/images.yml).
FROM fredd-packages AS fetch-fredd-source
WORKDIR /source
RUN set -eu; \
    dpkg-query -W -f '${source:Package}=${source:Version}\n' | sort -u > PACKAGES; \
    apt-get update; \
    xargs apt-get source --download-only < PACKAGES; \
    test "$(ls ./*.dsc | wc -l)" -eq "$(wc -l < PACKAGES)"

# With the rtl-sdr that is compiled for the image
FROM scratch AS fredd-source
LABEL org.opencontainers.image.title="fredd source" \
      org.opencontainers.image.description="Source of the Debian packages and of rtl-sdr in the fredd image of the same version" \
      org.opencontainers.image.source="https://github.com/jschmall/fredhub"
COPY --from=fetch-fredd-source /source /source
COPY --from=rtl-sdr /src /source/rtl-sdr
COPY --from=rtl-sdr /out/usr/share/doc/rtl-sdr/SOURCE /source/rtl-sdr.SOURCE
COPY docker/LICENSES.md /source/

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
