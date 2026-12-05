# FreeFlowPack Gateway - Dockerfile
# Multi-stage build for minimal production image

# Build stage
FROM rust:1.80-slim as builder

# Install build dependencies
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy Cargo files first for better caching
COPY Cargo.toml Cargo.lock ./
COPY src ./src

# Build with optimizations
ENV RUSTFLAGS="-C target-cpu=native"
RUN cargo build --release --locked

# Runtime stage
FROM debian:bookworm-slim

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    libgcc-s1 \
    && rm -rf /var/lib/apt/lists/*

# Create non-root user
RUN useradd -r -s /bin/false -u 1000 freeflowpack

WORKDIR /app

# Copy binary from builder
COPY --from=builder /app/target/release/freeflowpack-gateway /usr/local/bin/freeflowpack-gateway

# Create data directory for token
RUN mkdir -p /data/freeflowpack && chown freeflowpack:freeflowpack /data/freeflowpack

# Copy entrypoint script
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh

USER freeflowpack

EXPOSE 28181

# Health check
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -f http://127.0.0.1:28181/health || exit 1

ENTRYPOINT ["entrypoint.sh"]
