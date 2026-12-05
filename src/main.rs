use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use anyhow::{Context, Result};
use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header::CONTENT_TYPE},
    middleware::{self, Next},
    response::{IntoResponse, Response, sse::Event, Sse},
    routing::{get, post},
    Router,
};
use axum::body::Bytes;
use dashmap::DashMap;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;
use tokio_stream::{Stream, StreamExt};
use tracing::{debug, error, info, warn};
use uuid::Uuid;

/// Configuration for the FreeFlowPack Gateway
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GatewayConfig {
    /// Gateway listen address
    #[serde(default = "default_listen_addr")]
    pub listen_addr: String,
    /// Port for the gateway HTTP server
    #[serde(default = "default_gateway_port")]
    pub gateway_port: u16,
    /// Daemon (upstream) address
    #[serde(default = "default_daemon_addr")]
    pub daemon_addr: String,
    /// Daemon (upstream) port
    #[serde(default = "default_daemon_port")]
    pub daemon_port: u16,
    /// Path to token file
    #[serde(default = "default_token_path")]
    pub token_path: String,
    /// Enable Prometheus metrics
    #[serde(default = "default_true")]
    pub enable_metrics: bool,
    /// Request body size limit (bytes)
    #[serde(default = "default_body_limit")]
    pub max_body_bytes: usize,
    /// Upstream request timeout
    #[serde(default = "default_upstream_timeout")]
    pub upstream_timeout_secs: u64,
    /// Enable relay pool
    #[serde(default = "default_false")]
    pub relay_enabled: bool,
    /// Relay URLs (comma-separated)
    #[serde(default)]
    pub relay_urls: String,
}

fn default_listen_addr() -> String { "127.0.0.1".to_string() }
fn default_gateway_port() -> u16 { 28181 }
fn default_daemon_addr() -> String { "127.0.0.1".to_string() }
fn default_daemon_port() -> u16 { 28180 }
fn default_token_path() -> String { ".pi/agent/token".to_string() }
fn default_true() -> bool { true }
fn default_false() -> bool { false }
fn default_body_limit() -> usize { 32 * 1024 * 1024 } // 32 MB
fn default_upstream_timeout_secs() -> u64 { 300 }

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            listen_addr: default_listen_addr(),
            gateway_port: default_gateway_port(),
            daemon_addr: default_daemon_addr(),
            daemon_port: default_daemon_port(),
            token_path: default_token_path(),
            enable_metrics: default_true(),
            max_body_bytes: default_body_limit(),
            upstream_timeout_secs: default_upstream_timeout_secs(),
            relay_enabled: default_false(),
            relay_urls: String::new(),
        }
    }
}

/// Shared application state
#[derive(Clone)]
pub struct AppState {
    pub config: GatewayConfig,
    pub http_client: Client,
    pub token: String,
    pub models: Arc<DashMap<String, ModelInfo>>,
    pub metrics: Arc<Metrics>,
    pub relay_pool: Arc<RelayPool>,
    pub start_time: Instant,
}

/// Model information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub context_window: u64,
    pub max_tokens: u64,
    pub reasoning: bool,
    pub source: String,
}

/// Prometheus metrics
#[derive(Debug, Default)]
pub struct Metrics {
    pub requests_total: AtomicU64,
    pub requests_by_status: DashMap<String, AtomicU64>,
    pub upstream_requests: AtomicU64,
    pub upstream_errors: AtomicU64,
    pub active_connections: AtomicU64,
}

/// Relay pool for load balancing
#[derive(Debug)]
pub struct RelayPool {
    pub urls: Vec<String>,
    pub health: DashMap<String, RelayHealth>,
    pub current: AtomicU64,
}

#[derive(Debug, Default)]
pub struct RelayHealth {
    pub healthy: bool,
    pub last_check: Option<Instant>,
    pub failures: u32,
    pub latency_ms: u64,
}

/// Model catalog from upstream
#[derive(Debug, Deserialize)]
struct UpstreamModelsResponse {
    data: Vec<UpstreamModel>,
    object: String,
}

#[derive(Debug, Deserialize)]
struct UpstreamModel {
    id: String,
    name: Option<String>,
    context_window: Option<u64>,
    max_tokens: Option<u64>,
    max_output_tokens: Option<u64>,
    reasoning: Option<bool>,
    owned_by: Option<String>,
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let config = GatewayConfig::default();
    
    // Load token from file
    let token = tokio::fs::read_to_string(&config.token_path)
        .await
        .unwrap_or_else(|_| {
            warn!("Token file not found at {}, using empty token", config.token_path);
            String::new()
        })
        .trim()
        .to_string();

    // Create HTTP client
    let http_client = Client::builder()
        .timeout(Duration::from_secs(config.upstream_timeout_secs))
        .build()
        .context("Failed to create HTTP client")?;

    // Initialize model catalog
    let models = Arc::new(DashMap::new());
    refresh_models(&config, &http_client, &token, models.clone()).await?;

    // Start periodic model refresh
    let models_clone = models.clone();
    let config_clone = config.clone();
    let http_client_clone = http_client.clone();
    let token_clone = token.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600)); // 1 hour
        loop {
            interval.tick().await;
            if let Err(e) = refresh_models(&config_clone, &http_client_clone, &token_clone, models_clone.clone()).await {
                warn!("Failed to refresh models: {}", e);
            }
        }
    });

    // Initialize relay pool
    let relay_pool = Arc::new(RelayPool::new(config.relay_urls.clone()));

    // Initialize metrics
    let metrics = Arc::new(Metrics::default());

    let state = AppState {
        config,
        http_client,
        token,
        models,
        metrics,
        relay_pool,
        start_time: Instant::now(),
    };

    // Build router
    let app = build_router(state.clone()).await;

    let addr = format!("{}:{}", state.config.listen_addr, state.config.gateway_port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    info!("FreeFlowPack Gateway listening on {}", addr);
    info!("Daemon: {}:{}", state.config.daemon_addr, state.config.daemon_port);

    axum::serve(listener, app).await?;
    Ok(())
}

async fn refresh_models(
    config: &GatewayConfig,
    client: &Client,
    token: &str,
    models: Arc<DashMap<String, ModelInfo>>,
) -> Result<()> {
    let url = format!("http://{}:{}/v1/models", config.daemon_addr, config.daemon_port);
    let mut req = client.get(&url);
    if !token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", token));
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        return Err(anyhow::anyhow!("Failed to fetch models: {}", resp.status()));
    }
    let upstream: UpstreamModelsResponse = resp.json().await?;
    models.clear();
    for m in upstream.data {
        let model = ModelInfo {
            id: m.id.clone(),
            name: m.name.unwrap_or(m.id),
            context_window: m.context_window.or(m.extra.get("contextWindow").and_then(|v| v.as_u64())).unwrap_or(4096),
            max_tokens: m.max_tokens.or(m.max_output_tokens.or(m.extra.get("maxTokens").and_then(|v| v.as_u64()))).unwrap_or(2048),
            reasoning: m.reasoning.unwrap_or(false),
            source: m.owned_by.unwrap_or("unknown".to_string()),
        };
        models.insert(m.id, model);
    }
    info!("Refreshed model catalog: {} models", models.len());
    Ok(())
}

async fn build_router(state: AppState) -> Router {
    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/metrics", get(metrics_handler))
        .route("/v1/models", get(models_handler))
        .route("/v1/messages", post(messages_handler))
        .route("/v1/messages/count_tokens", post(count_tokens_handler))
        .route("/v1/chat/completions", post(chat_completions_handler))
        .route("/v1/responses", post(responses_handler))
        .with_state(state)
        .layer(middleware::from_fn(request_metrics_middleware))
        .layer(middleware::from_fn(auth_middleware))
        .layer(middleware::from_fn(host_guard_middleware));

    #[cfg(feature = "cors")]
    {
        use tower_http::cors::{Any, CorsLayer};
        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any);
        return app.layer(cors);
    }
    app
}

async fn request_metrics_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    state.metrics.active_connections.fetch_add(1, Ordering::Relaxed);
    let start = Instant::now();
    let response = next.run(request).await;
    state.metrics.active_connections.fetch_sub(1, Ordering::Relaxed);
    let status = response.status().as_u16().to_string();
    state.metrics
        .requests_by_status
        .entry(status)
        .or_insert_with(AtomicU64::default)
        .fetch_add(1, Ordering::Relaxed);
    let latency = start.elapsed().as_millis() as u64;
    debug!("Request completed in {}ms", latency);
    response
}

async fn auth_middleware(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let path = request.uri().path();
    // Skip auth for health, metrics, and root
    if path == "/health" || path == "/" || path == "/metrics" || path == "/v1/models" {
        return Ok(next.run(request).await);
    }
    let auth_header = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let expected = format!("Bearer {}", state.token);
    if state.token.is_empty() || auth_header == expected {
        return Ok(next.run(request).await);
    }
    // Also accept x-api-key for Anthropic
    let api_key = request
        .headers()
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if api_key == "freeflow" || api_key == state.token {
        return Ok(next.run(request).await);
    }
    Err(StatusCode::UNAUTHORIZED)
}

async fn host_guard_middleware(
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let host = request
        .headers()
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    // Only allow loopback hosts
    if host.starts_with("127.0.0.1") || host.starts_with("localhost") || host.starts_with("[::1]") {
        return Ok(next.run(request).await);
    }
    Err(StatusCode::FORBIDDEN)
}

async fn health_handler(State(state): State<AppState>) -> impl IntoResponse {
    let models = state.models.len();
    let daemon_healthy = check_daemon_health(&state.config, &state.http_client, &state.token).await;
    let status = if daemon_healthy { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    (
        status,
        axum::Json(serde_json::json!({
            "ok": daemon_healthy,
            "service": "freeflowpack-gateway",
            "models": models,
            "daemon_port": state.config.daemon_port,
            "daemon_connected": daemon_healthy,
        })),
    )
}

async fn check_daemon_health(config: &GatewayConfig, client: &Client, token: &str) -> bool {
    let url = format!("http://{}:{}/health", config.daemon_addr, config.daemon_port);
    let mut req = client.get(&url);
    if !token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", token));
    }
    req.send().await.map(|r| r.status().is_success()).unwrap_or(false)
}

async fn metrics_handler(State(state): State<AppState>) -> impl IntoResponse {
    if !state.config.enable_metrics {
        return (StatusCode::NOT_FOUND, "Metrics disabled").into_response();
    }
    let uptime = state.start_time.elapsed().as_secs();
    let mut lines = Vec::new();
    lines.push("# HELP gateway_requests_total Total number of HTTP requests received".to_string());
    lines.push("# TYPE gateway_requests_total counter".to_string());
    lines.push(format!("gateway_requests_total {}", state.metrics.requests_total.load(Ordering::Relaxed)));
    lines.push("".to_string());
    lines.push("# HELP gateway_requests_by_status Total number of HTTP requests by status code".to_string());
    lines.push("# TYPE gateway_requests_by_status counter".to_string());
    for entry in state.metrics.requests_by_status.iter() {
        lines.push(format!("gateway_requests_by_status{{status=\"{}\"}} {}", entry.key(), entry.value().load(Ordering::Relaxed)));
    }
    lines.push("".to_string());
    lines.push("# HELP gateway_uptime_seconds Gateway uptime in seconds".to_string());
    lines.push("# TYPE gateway_uptime_seconds gauge".to_string());
    lines.push(format!("gateway_uptime_seconds {}", uptime));
    lines.push("".to_string());
    lines.push("# HELP gateway_models_count Number of models in the catalog".to_string());
    lines.push("# TYPE gateway_models_count gauge".to_string());
    lines.push(format!("gateway_models_count {}", state.models.len()));
    lines.push("".to_string());
    lines.push("# HELP gateway_upstream_requests_total Total upstream requests".to_string());
    lines.push("# TYPE gateway_upstream_requests_total counter".to_string());
    lines.push(format!("gateway_upstream_requests_total {}", state.metrics.upstream_requests.load(Ordering::Relaxed)));
    lines.push("".to_string());
    lines.push("# HELP gateway_upstream_errors_total Total upstream errors".to_string());
    lines.push("# TYPE gateway_upstream_errors_total counter".to_string());
    lines.push(format!("gateway_upstream_errors_total {}", state.metrics.upstream_errors.load(Ordering::Relaxed)));
    lines.push("".to_string());

    (
        StatusCode::OK,
        [(CONTENT_TYPE, "text/plain; version=0.0.4")],
        lines.join("\n"),
    ).into_response()
}

async fn models_handler(State(state): State<AppState>) -> impl IntoResponse {
    let models: Vec<_> = state.models.iter().map(|m| m.value().clone()).collect();
    let openai_format = serde_json::json!({
        "object": "list",
        "data": models.iter().map(|m| serde_json::json!({
            "id": m.id,
            "object": "model",
            "created": 0,
            "owned_by": m.source,
            "display_name": m.name,
            "context_window": m.context_window,
            "max_output_tokens": m.max_tokens,
            "supports_reasoning": m.reasoning,
        })).collect::<Vec<_>>()
    });
    (StatusCode::OK, axum::Json(openai_format)).into_response()
}

async fn messages_handler(
    State(state): State<AppState>,
    axum::Json(payload): axum::Json<serde_json::Value>,
) -> impl IntoResponse {
    state.metrics.upstream_requests.fetch_add(1, Ordering::Relaxed);
    let model = payload.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let resolved = resolve_model(&state, model);
    
    let mut payload = payload;
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("model".to_string(), serde_json::Value::String(resolved));
    }
    
    let url = format!("http://{}:{}/v1/chat/completions", state.config.daemon_addr, state.config.daemon_port);
    let mut req = state.http_client.post(&url)
        .header("Content-Type", "application/json");
    if !state.token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", state.token));
    }
    let mut resp = match req.json(&payload).send().await {
        Ok(r) => r,
        Err(e) => {
            state.metrics.upstream_errors.fetch_add(1, Ordering::Relaxed);
            return (StatusCode::BAD_GATEWAY, axum::Json(serde_json::json!({"error": e.to_string()}))).into_response();
        }
    };

    if !resp.status().is_success() {
        state.metrics.upstream_errors.fetch_add(1, Ordering::Relaxed);
        return resp.status().into_response();
    }

    let content_type = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("");
    if content_type.contains("text/event-stream") {
        // Stream response - convert to Anthropic SSE
        let stream = resp.bytes_stream();
        let sse_stream = stream.map(|chunk| {
            chunk.map(|bytes| Event::default().data(String::from_utf8_lossy(&bytes).to_string()))
        });
        Sse::new(sse_stream).into_response()
    } else {
        // Non-stream - convert to Anthropic format
        let data: serde_json::Value = resp.json().await.unwrap_or_default();
        let anthropic_resp = convert_chat_to_anthropic(data, &resolved);
        (StatusCode::OK, axum::Json(anthropic_resp)).into_response()
    }
}

async fn count_tokens_handler(
    State(state): State<AppState>,
    axum::Json(payload): axum::Json<serde_json::Value>,
) -> impl IntoResponse {
    let tokens = estimate_tokens(&payload);
    (StatusCode::OK, axum::Json(serde_json::json!({ "input_tokens": tokens }))).into_response()
}

async fn chat_completions_handler(
    State(state): State<AppState>,
    axum::Json(payload): axum::Json<serde_json::Value>,
) -> impl IntoResponse {
    state.metrics.upstream_requests.fetch_add(1, Ordering::Relaxed);
    let model = payload.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let resolved = resolve_model(&state, model);
    
    let mut payload = payload;
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("model".to_string(), serde_json::Value::String(resolved));
    }
    
    let url = format!("http://{}:{}/v1/chat/completions", state.config.daemon_addr, state.config.daemon_port);
    let mut req = state.http_client.post(&url)
        .header("Content-Type", "application/json");
    if !state.token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", state.token));
    }
    let resp = match req.json(&payload).send().await {
        Ok(r) => r,
        Err(e) => {
            state.metrics.upstream_errors.fetch_add(1, Ordering::Relaxed);
            return (StatusCode::BAD_GATEWAY, axum::Json(serde_json::json!({"error": e.to_string()}))).into_response();
        }
    };
    proxy_response(resp, &state.metrics).await
}

async fn responses_handler(
    State(state): State<AppState>,
    axum::Json(payload): axum::Json<serde_json::Value>,
) -> impl IntoResponse {
    state.metrics.upstream_requests.fetch_add(1, Ordering::Relaxed);
    let model = payload.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let resolved = resolve_model(&state, model);
    
    let mut payload = payload;
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("model".to_string(), serde_json::Value::String(resolved));
    }
    
    let url = format!("http://{}:{}/v1/responses", state.config.daemon_addr, state.config.daemon_port);
    let mut req = state.http_client.post(&url)
        .header("Content-Type", "application/json");
    if !state.token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", state.token));
    }
    let resp = match req.json(&payload).send().await {
        Ok(r) => r,
        Err(e) => {
            state.metrics.upstream_errors.fetch_add(1, Ordering::Relaxed);
            return (StatusCode::BAD_GATEWAY, axum::Json(serde_json::json!({"error": e.to_string()}))).into_response();
        }
    };
    proxy_response(resp, &state.metrics).await
}

async fn proxy_response(resp: reqwest::Response, metrics: &Metrics) -> Response {
    let status = resp.status();
    let headers = resp.headers().clone();
    let content_type = headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("application/json").to_string();
    
    if !status.is_success() {
        metrics.upstream_errors.fetch_add(1, Ordering::Relaxed);
    }
    
    let stream = resp.bytes_stream();
    let mut response = Response::builder().status(status);
    for (key, value) in headers.iter() {
        response = response.header(key, value);
    }
    let stream = stream.map(|chunk| chunk.map(|bytes| axum::body::Body::from(bytes)));
    response.body(Body::from_stream(stream)).unwrap()
}

fn resolve_model(state: &AppState, model: &str) -> String {
    // Check if model exists in catalog
    let models: Vec<_> = state.models.iter().map(|m| m.key().clone()).collect();
    if models.contains(&model.to_string()) {
        return model.to_string();
    }
    // Try with common prefixes stripped
    for prefix in ["freeflow/", "freeflow:", "openai/", "kilo/", "kilocode/", "cline/", "ovh/"] {
        if let Some(stripped) = model.strip_prefix(prefix) {
            if models.contains(&stripped.to_string()) {
                return stripped.to_string();
            }
        }
    }
    // Return first model as fallback
    models.first().cloned().unwrap_or_else(|| "freeflow".to_string())
}

fn estimate_tokens(payload: &serde_json::Value) -> u64 {
    // Rough estimation: ~4 chars per token
    let system = payload.get("system").and_then(|v| v.as_str()).unwrap_or("");
    let messages = payload.get("messages").and_then(|v| v.as_array()).unwrap_or(&vec![]);
    let mut chars = system.len() as u64;
    for msg in messages {
        if let Some(content) = msg.get("content") {
            chars += content.to_string().len() as u64;
        }
    }
    let tools = payload.get("tools").and_then(|v| v.as_array()).unwrap_or(&vec![]);
    for tool in tools {
        chars += tool.to_string().len() as u64;
    }
    (chars / 4).max(1)
}

fn convert_chat_to_anthropic(data: serde_json::Value, model: &str) -> serde_json::Value {
    let choices = data.get("choices").and_then(|v| v.as_array()).unwrap_or(&vec![]);
    let choice = choices.first().cloned().unwrap_or_default();
    let message = choice.get("message").cloned().unwrap_or_default();
    let content = message.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let tool_calls = message.get("tool_calls").and_then(|v| v.as_array()).unwrap_or(&vec![]);
    let has_tool_use = !tool_calls.is_empty();
    let finish_reason = choice.get("finish_reason").and_then(|v| v.as_str()).unwrap_or("stop");
    
    let mut blocks = Vec::new();
    if !content.is_empty() {
        blocks.push(serde_json::json!({"type": "text", "text": content}));
    }
    for tc in tool_calls {
        let fn_obj = tc.get("function").cloned().unwrap_or_default();
        let name = fn_obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let args = fn_obj.get("arguments").and_then(|v| v.as_str()).unwrap_or("{}");
        let parsed_args: serde_json::Value = serde_json::from_str(args).unwrap_or(serde_json::json!({}));
        blocks.push(serde_json::json!({
            "type": "tool_use",
            "id": tc.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            "name": name,
            "input": parsed_args,
        }));
    }
    if blocks.is_empty() {
        blocks.push(serde_json::json!({"type": "text", "text": ""}));
    }
    let stop_reason = if has_tool_use { "tool_use" } else { 
        match finish_reason {
            "length" => "max_tokens",
            "stop_sequence" => "stop_sequence",
            _ => "end_turn",
        }
    };
    let usage = data.get("usage").cloned().unwrap_or_default();
    let input_tokens = usage.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let output_tokens = usage.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    
    serde_json::json!({
        "id": data.get("id").and_then(|v| v.as_str()).unwrap_or("msg_gateway"),
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": blocks,
        "stop_reason": stop_reason,
        "stop_sequence": null,
        "usage": {
            "input_tokens": input_tokens,
            "output_tokens": output_tokens
        }
    })
}

impl RelayPool {
    pub fn new(urls_str: String) -> Self {
        let urls: Vec<String> = urls_str
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            urls,
            health: DashMap::new(),
            current: AtomicU64::new(0),
        }
    }
}
