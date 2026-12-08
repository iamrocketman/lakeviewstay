# syntax=docker/dockerfile:1
# ---- build ----
FROM rust:1-slim-bookworm AS build
WORKDIR /app
# Cache dependencies separately from sources.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && echo "" > src/lib.rs \
 && cargo build --release --locked && rm -rf src
COPY src ./src
COPY migrations ./migrations
# Touch so cargo rebuilds the real sources (migrations are embedded at compile time).
RUN touch src/main.rs src/lib.rs && cargo build --release --locked

# ---- runtime ----
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tzdata \
 && rm -rf /var/lib/apt/lists/* && useradd --system --uid 10001 app
COPY --from=build /app/target/release/lakeviewstay-api /usr/local/bin/lakeviewstay-api
USER app
ENV PORT=8080 LOG_FORMAT=json RUST_LOG=info,tower_http=info,sqlx=warn
EXPOSE 8080
# Runs migrations on start, then serves the API and the calendar sync scheduler.
CMD ["lakeviewstay-api", "serve"]
