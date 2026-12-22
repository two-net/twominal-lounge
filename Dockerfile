# The service with the web app built into it. OPERATING.md has the steps to run
# it, and compose.yaml the containers it needs.

FROM node:22-trixie-slim AS node
RUN npm install --global pnpm@11.24.0

FROM rust:1.96-trixie AS build
COPY --from=node /usr/local/bin /usr/local/bin
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
WORKDIR /src
COPY . .
# The caches keep an update from building everything again. They are not part of
# the image, so the program has to be copied out of them.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked && cp target/release/twominal-lounge /

FROM debian:trixie-slim
COPY --from=build /twominal-lounge /app/
# The config file has to belong to this account.
USER 10001
ENTRYPOINT ["/app/twominal-lounge"]
