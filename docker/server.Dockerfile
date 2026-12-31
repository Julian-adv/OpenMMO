# syntax=docker/dockerfile:1

# Builds the game server and the terrain baker from one workspace compile.
# Both binaries ship in the same image: compose runs the baker as a separate
# `terrain-init` service via a different entrypoint, which keeps the published
# image count at three while still isolating bake failures from server startup.

FROM rust:1-bookworm AS builder
WORKDIR /build

# Rust embeds tracked data/*.json and JSON generated from data-src/*.csv.
COPY Cargo.toml Cargo.lock clippy.toml ./
COPY test-support/ test-support/
COPY data/ data/
COPY shared/ shared/
COPY terrain/ terrain/
COPY server/ server/
COPY tools/terrain-gen/ tools/terrain-gen/
COPY tools/cargo-build-data.rs tools/
COPY data-src/ data-src/

# Cargo needs every workspace member's manifest. Stubs keep this image's cache
# from busting on unrelated agent-client and openmmo-mcp edits.
COPY agent-client/Cargo.toml agent-client/
COPY openmmo-mcp/Cargo.toml openmmo-mcp/
COPY docker/stub-members.sh docker/
RUN sh docker/stub-members.sh agent-client openmmo-mcp

# The cache mounts keep dependency compiles out of the layer, so the binaries
# must be copied out within the same RUN.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=target-server,target=/build/target \
    cargo build --release --locked -p onlinerpg-server -p terrain-gen -p onlinerpg-terrain \
    && mkdir -p /out \
    && cp target/release/onlinerpg-server target/release/terrain-gen target/release/terrain-manifests target/release/terrain-grass-migrate /out/

FROM debian:bookworm-slim AS server
# curl backs the compose healthcheck; gosu drops root once the entrypoint has
# fixed volume ownership.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl gosu \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd -g 10001 openmmo \
    && useradd -u 10001 -g 10001 -m -s /usr/sbin/nologin openmmo

COPY --from=builder /out/ /usr/local/bin/
COPY docker/entrypoint-lib.sh docker/server-entrypoint.sh docker/terrain-bake.sh /usr/local/bin/
RUN chmod +x /usr/local/bin/server-entrypoint.sh /usr/local/bin/terrain-bake.sh

# Tracked files a fresh volume would otherwise mask. Zone files define town
# no-spawn areas and monster spawn rectangles, and terrain-gen does not
# generate them; NPC schedules and personas drive the official NPCs.
COPY data/terrain/zones/ /opt/openmmo/seed/terrain/zones/
COPY data/announcements/_README.md /opt/openmmo/seed/announcements/
COPY agent-client/data/npcs/ /opt/openmmo/seed/npcs/

ENV STATE_DIR=/state \
    NPC_DATA_DIR=/npcs \
    TERRAIN_DIR=/terrain
WORKDIR /app
EXPOSE 10006 10007
ENTRYPOINT ["/usr/local/bin/server-entrypoint.sh"]
