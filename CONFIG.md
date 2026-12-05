# FreeFlowPack Gateway - Configuration

## Environment Variables

| Variable | Default | Description |
|----------|---------|-------------|
| `PI_FREEFLOW_GATEWAY_PORT` | `28181` | Gateway HTTP server port |
| `PI_FREEFLOW_GATEWAY_ADDR` | `127.0.0.1` | Gateway bind address |
| `PI_FREEFLOW_DAEMON_PORT` | `28180` | Upstream daemon port |
| `PI_FREEFLOW_DAEMON_ADDR` | `127.0.0.1` | Upstream daemon address |
| `PI_FREEFLOW_TOKEN_PATH` | `.pi/agent/token` | Path to auth token file |
| `PI_FREEFLOW_MAX_BODY_BYTES` | `33554432` | Max request body size (bytes) |
| `PI_FREEFLOW_UPSTREAM_TIMEOUT` | `300` | Upstream request timeout (seconds) |
| `RUST_LOG` | `info` | Log level (trace, debug, info, warn, error) |

## Configuration File (TOML)

Create `freeflowpack.toml` or set via environment:

```toml
[gateway]
listen_addr = "127.0.0.1"
port = 28181

[daemon]
addr = "127.0.0.1"
port = 28180

[security]
token_path = ".pi/agent/token"
max_body_bytes = 33554432  # 32MB
upstream_timeout_secs = 300

[relay]
enabled = false
urls = []

[metrics]
enabled = true
```

## Running

### Direct Binary
```bash
cargo build --release
./target/release/freeflowpack-gateway
```

### Docker
```bash
docker build -t freeflowpack-gateway .
docker run -p 28181:28181 \
  -v $(pwd)/data:/data/freeflowpack \
  -e PI_FREEFLOW_DAEMON_ADDR=host.docker.internal \
  freeflowpack-gateway
```

### Docker Compose
```bash
cd freeflowpack-gateway
docker-compose up -d
```

## Client Configuration

### Claude Code
```bash
export ANTHROPIC_BASE_URL=http://localhost:28181
export ANTHROPIC_AUTH_TOKEN=freeflow
export ANTHROPIC_MODEL=nemotron-3.5-super-vl-free
claude
```

### Codex (OpenAI Responses API)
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

## Endpoints

| Method | Path | Description |
|--------|------|-------------|
| GET | `/health` | Health check |
| GET | `/metrics` | Prometheus metrics |
| GET | `/v1/models` | List models (OpenAI format) |
| GET | `/v1/models` | List models (Anthropic format with `anthropic-version` header) |
| POST | `/v1/messages` | Anthropic Messages (Claude Code) |
| POST | `/v1/messages/count_tokens` | Anthropic token estimation |
| POST | `/v1/chat/completions` | OpenAI Chat Completions (OpenClaw) |
| POST | `/v1/responses` | OpenAI Responses (Codex) |

## Endpoints Detail

### GET /health
Returns gateway and daemon connectivity status.

Response:
```json
{
  "ok": true,
  "service": "freeflowpack-gateway",
  "models": 30,
  "daemon_port": 28180,
  "daemon_connected": true
}
```

### GET /metrics
Prometheus-format metrics:
- `gateway_requests_total` - Total HTTP requests
- `gateway_requests_by_status` - Requests by HTTP status
- `gateway_uptime_seconds` - Gateway uptime
- `gateway_models_count` - Number of models in catalog
- `gateway_upstream_requests_total` - Upstream requests
- `gateway_upstream_errors_total` - Upstream errors

### GET /v1/models
Query params:
- `min_context` (optional): Filter models by minimum context window (e.g., `?min_context=1000000`)

Headers:
- `anthropic-version: 2023-06-01` - Returns Anthropic format instead of OpenAI

### POST /v1/messages (Anthropic)
Body:
```json
{
  "model": "nemotron-3.5-super-vl-free",
  "max_tokens": 1024,
  "system": "You are a coding assistant",
  "messages": [
    {"role": "user", "content": "Read file test.rs"}
  ],
  "tools": [
    {"name": "Read", "description": "Read a file", "input_schema": {"type": "object", "properties": {"file_path": {"type": "string"}}}}
  ],
  "tool_choice": {"type": "tool", "name": "Read"},
  "stream": true
}
```

Headers:
- `Authorization: Bearer freeflow` or `X-API-Key: freeflow`
- `anthropic-version: 2023-06-01`
- `Content-Type: application/json`

### POST /v1/chat/completions (OpenAI)
Body:
```json
{
  "model": "nemotron-3.5-super-vl-free",
  "messages": [{"role": "user", "content": "Hello"}],
  "stream": true
}
```

### POST /v1/responses (OpenAI Responses)
Body:
```json
{
  "model": "nemotron-3.5-super-vl-free",
  "input": "Hello",
  "tools": [{"name": "Read", "description": "Read a file", "parameters": {"type": "object", "properties": {"file_path": {"type": "string"}}}}]
}
```

## Model Context Filtering

Filter models by minimum context window:

```bash
# 1M context models only
curl "http://localhost:28181/v1/models?min_context=1000000"

# 200K+ context models
curl "http://localhost:28181/v1/models?min_context=200000"
```

## Token Management

Token is auto-generated on first run:
```bash
# Token file location
cat ~/.pi/agent/freeflowpack.token

# Regenerate
rm ~/.pi/agent/freeflowpack.token
# Restart gateway to regenerate
```

## Docker Environment

```bash
# Run with custom daemon
docker run -d \
  --name freeflowpack-gateway \
  -p 28181:28181 \
  -v $(pwd)/data:/data/freeflowpack \
  -e PI_FREEFLOW_DAEMON_ADDR=host.docker.internal \
  -e PI_FREEFLOW_DAEMON_PORT=28180 \
  ghcr.io/pdsk96/freeflowpack-gateway:latest

# Or with docker-compose
docker-compose up -d
```

## Prometheus Scraping

Add to `prometheus.yml`:
```yaml
scrape_configs:
  - job_name: 'freeflowpack-gateway'
    static_configs:
      - targets: ['localhost:28181']
```

## Development

```bash
# Run with auto-reload (requires cargo-watch)
cargo install cargo-watch
cargo watch -x "run"

# Run tests
cargo test

# Format
cargo fmt

# Lint
cargo clippy --all-targets --all-features -- -D warnings
```
