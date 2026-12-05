# FreeFlowPack Gateway - Rust Implementation

Rust implementation of the FreeFlowPack Gateway providing Anthropic Messages, OpenAI Chat Completions, and OpenAI Responses API endpoints for free models (up to 1M context).

## Features

- **Anthropic Messages API** (`/v1/messages`) - Compatible with Claude Code
- **OpenAI Chat Completions** (`/v1/chat/completions`) - Compatible with OpenClaw
- **OpenAI Responses API** (`/v1/responses`) - Compatible with Codex
- **Model Catalog** (`/v1/models`) - OpenAI & Anthropic format listings with context filtering
- **Prometheus Metrics** (`/metrics`) - Request counts, latency, errors, uptime
- **Health Check** (`/health`) - Gateway & daemon connectivity
- **Authentication** - Bearer token + x-api-key (Anthropic)
- **Loopback-only** - Host guard restricts to 127.0.0.1/localhost
- **Upstream Proxy** - Forwards to FreeFlowPack daemon (port 28180)
- **Token Authentication** - Auto-generated token file
- **Prometheus Metrics** - Built-in `/metrics` endpoint

## Quick Start

### Docker (Recommended)
```bash
docker run -d \
  --name freeflowpack-gateway \
  -p 28181:28181 \
  -v $(pwd)/data:/data/freeflowpack \
  -e PI_FREEFLOW_DAEMON_ADDR=host.docker.internal \
  -e PI_FREEFLOW_DAEMON_PORT=28180 \
  ghcr.io/pdsk96/freeflowpack-gateway:latest
```

### Docker Compose
```bash
docker-compose up -d
```

### Local Build
```bash
cargo build --release
./target/release/freeflowpack-gateway
```

## Client Setup

### Claude Code
```bash
export ANTHROPIC_BASE_URL=http://localhost:28181
export ANTHROPIC_AUTH_TOKEN=freeflow
export ANTHROPIC_MODEL=nemotron-3.5-super-vl-free
claude
```

### Codex
```toml
# ~/.codex/config.toml
base_url = "http://localhost:28181/v1"
wire_api = "responses"
api_key = "freeflow"
```

### OpenClaw
```json
{
  "baseUrl": "http://localhost:28181/v1",
  "apiKey": "freeflow",
  "model": "nemotron-3.5-super-vl-free"
}
```

## API Endpoints

| Method | Endpoint | Description |
|--------|----------|-------------|
| GET | `/health` | Health check |
| GET | `/metrics` | Prometheus metrics |
| GET | `/v1/models` | Model listing (OpenAI format) |
| GET | `/v1/models` | Model listing (Anthropic format with `anthropic-version` header) |
| POST | `/v1/messages` | Anthropic Messages |
| POST | `/v1/messages/count_tokens` | Token estimation |
| POST | `/v1/chat/completions` | OpenAI Chat Completions |
| POST | `/v1/responses` | OpenAI Responses API |

## Configuration

| Environment Variable | Default | Description |
|----------------------|---------|-------------|
| `PI_FREEFLOW_GATEWAY_PORT` | 28181 | Gateway port |
| `PI_FREEFLOW_GATEWAY_ADDR` | 127.0.0.1 | Bind address |
| `PI_FREEFLOW_DAEMON_PORT` | 28180 | Daemon port |
| `PI_FREEFLOW_DAEMON_ADDR` | 127.0.0.1 | Daemon address |
| `PI_FREEFLOW_TOKEN_PATH` | `.pi/agent/token` | Token file path |
| `RUST_LOG` | info | Log level |

## Build

```bash
cargo build --release
```

## License

MIT
