FROM rust:1-slim AS build
RUN apt-get update && apt-get install -y --no-install-recommends musl-tools && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY rust/ ./
RUN rustup target add x86_64-unknown-linux-musl && \
    cargo build --release --target x86_64-unknown-linux-musl

FROM scratch
WORKDIR /app
COPY --from=build /src/target/x86_64-unknown-linux-musl/release/workday-server /app/workday-server
COPY static/ /app/static/
ENV TZ=Asia/Shanghai WORKDAY_HOST=0.0.0.0 WORKDAY_PORT=8686 WORKDAY_STATIC=/app/static WORKDAY_DB=/data/data.db
EXPOSE 8686
ENTRYPOINT ["/app/workday-server"]
