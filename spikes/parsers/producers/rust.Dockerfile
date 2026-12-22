# rust-analyzer SCIP producer. Pinned: base image digest, release tag, binary sha256.
FROM rust@sha256:47145dcd375f5f2a29b245a79009b5a341c6001cf42e9bff5f5e5ab9f4abf16a
ARG TARGETARCH
ARG RA_TAG=2026-12-21
RUN set -eu; \
    case "$TARGETARCH" in \
      arm64) t=aarch64-unknown-linux-gnu; s=4f541d0f7a0d2960bceb84429d4bf572ae50bc5aca9dc05034cb5529e3ab257d ;; \
      amd64) t=x86_64-unknown-linux-gnu; s=bd94a6cf8f3487179a19b5d3f398670ea21054b0e27c75ca69fae6f2dbd6c84c ;; \
      *) echo "unsupported arch $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    apt-get update -qq; apt-get install -y -qq --no-install-recommends curl ca-certificates time >/dev/null; \
    curl -fsSL -o /tmp/ra.gz "https://github.com/rust-lang/rust-analyzer/releases/download/$RA_TAG/rust-analyzer-$t.gz"; \
    echo "$s  /tmp/ra.gz" | sha256sum -c -; \
    mkdir -p /opt/ra; gunzip -c /tmp/ra.gz > /opt/ra/rust-analyzer; chmod 755 /opt/ra/rust-analyzer; rm /tmp/ra.gz; \
    rustup component add rust-src
ENV PATH=/opt/ra:$PATH
