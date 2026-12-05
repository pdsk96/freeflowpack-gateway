#!/bin/bash
set -e

# FreeFlowPack Gateway Entrypoint

# Default configuration
export PI_FREEFLOW_GATEWAY_PORT="${PI_FREEFLOW_GATEWAY_PORT:-28181}"
export PI_FREEFLOW_DAEMON_PORT="${PI_FREEFLOW_DAEMON_PORT:-28180}"
export PI_FREEFLOW_DAEMON_ADDR="${PI_FREEFLOW_DAEMON_ADDR:-127.0.0.1}"
export PI_FREEFLOW_GATEWAY_ADDR="${PI_FREEFLOW_GATEWAY_ADDR:-127.0.0.1}"
export PI_FREEFLOW_TOKEN_PATH="${PI_FREEFLOW_TOKEN_PATH:-/data/freeflowpack/token}"
export RUST_LOG="${RUST_LOG:-info}"

# Create data directory
mkdir -p /data/freeflowpack

# Generate token if not exists
if [ ! -f "$PI_FREEFLOW_TOKEN_PATH" ]; then
    echo "Generating new token..."
    head -c 32 /dev/urandom | base64 | tr -d '\n' > "$PI_FREEFLOW_TOKEN_PATH"
    chmod 600 "$PI_FREEFLOW_TOKEN_PATH"
    echo "Token generated at $PI_FREEFLOW_TOKEN_PATH"
fi

# Set token env var
export PI_FREEFLOW_TOKEN="$(cat "$PI_FREEFLOW_TOKEN_PATH")"

# Run gateway
echo "Starting FreeFlowPack Gateway..."
echo "Gateway: http://${PI_FREEFLOW_GATEWAY_ADDR}:${PI_FREEFLOW_GATEWAY_PORT}"
echo "Daemon:  http://${PI_FREEFLOW_DAEMON_ADDR}:${PI_FREEFLOW_DAEMON_PORT}"
echo "Token:   $PI_FREEFLOW_TOKEN_PATH"

exec freeflowpack-gateway \
    --listen-addr "${PI_FREEFLOW_GATEWAY_ADDR}" \
    --gateway-port "${PI_FREEFLOW_GATEWAY_PORT}" \
    --daemon-addr "${PI_FREEFLOW_DAEMON_ADDR}" \
    --daemon-port "${PI_FREEFLOW_DAEMON_PORT}" \
    --token-path "${PI_FREEFLOW_TOKEN_PATH}"
