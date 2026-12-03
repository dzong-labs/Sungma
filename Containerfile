#   podman build -t sungma:local -f Containerfile .

FROM docker.io/library/rust:1-bookworm AS build
WORKDIR /src
COPY . .
# The toolchain rust-toolchain.toml pins, without the editor's components.
ENV RUSTUP_TOOLCHAIN=stable
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    scripts/release-build.sh /out

FROM docker.io/library/debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 sungma \
    && useradd --system --uid 10001 --gid sungma --home-dir /nonexistent --no-create-home sungma
COPY --from=build /out/ /usr/local/bin/
USER 10001:10001
WORKDIR /
# The binaries listen on 127.0.0.1 by default, which nothing outside the
# container reaches.
ENV SUNGMA_ADDR=0.0.0.0:8080 \
    SUNGMA_AUTHOR_ADDR=0.0.0.0:8090
EXPOSE 8080 8090
CMD ["sungma-check"]
