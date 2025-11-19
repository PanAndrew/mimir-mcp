FROM rust:latest

RUN apt-get update && apt-get install -y protobuf-compiler && rm -rf /var/lib/apt/lists/*

WORKDIR /root/mimir_mcp_server

COPY src ./src
COPY proto ./proto
COPY build.rs .
COPY Cargo.toml .
COPY config.toml .

RUN cargo build --release

EXPOSE 8060

CMD ["cargo", "run", "--release"]