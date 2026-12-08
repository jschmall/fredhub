# syntax=docker/dockerfile:1
# Multi-arch build: the Rust stage runs on the build host and cross-compiles,
# so arm64 images build without emulating the compiler.
#   docker buildx build -f docker/Dockerfile --target fredd   --platform linux/amd64,linux/arm64 .
#   docker buildx build -f docker/Dockerfile --target fredhub --platform linux/amd64,linux/arm64 .

FROM --platform=$BUILDPLATFORM rust:1-bookworm AS build
ARG TARGETARCH
RUN set -eu; case "$TARGETARCH" in \
      amd64) echo x86_64-unknown-linux-gnu > /rust-target ;; \
      arm64) echo aarch64-unknown-linux-gnu > /rust-target; \
             apt-get update && apt-get install -y --no-install-recommends gcc-aarch64-linux-gnu libc6-dev-arm64-cross \
             && rm -rf /var/lib/apt/lists/* ;; \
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

FROM ghcr.io/sdr-enthusiasts/docker-baseimage:base AS fredhub
LABEL org.opencontainers.image.title="fredhub" \
      org.opencontainers.image.description="Web hub for fredd railroad EOT frames" \
      org.opencontainers.image.licenses="MIT"
ENV FREDHUB_UDP=0.0.0.0:5550 \
    FREDHUB_HTTP=0.0.0.0:8080 \
    FREDHUB_DB=/data/fredhub.sqlite
COPY docker/rootfs-fredhub/ /
COPY --from=build /out/fredhub /usr/local/bin/fredhub
EXPOSE 8080/tcp 5550/udp
VOLUME /data
HEALTHCHECK --start-period=30s --interval=60s --timeout=10s CMD ["/usr/local/bin/fredhub", "--healthcheck"]
