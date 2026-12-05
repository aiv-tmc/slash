//! src/rpc/mod.rs — the axum HTTP server and the JSON-RPC 2.0 router.
//!
//! The server parses a single JSON-RPC request per HTTP POST, routes the
//! method name to its handler in `handlers`, and answers with the
//! standard success or error envelope. Rate limiting runs per client IP
//! with token buckets sized for an honest wallet or explorer: refill
//! bounds the long-run request rate and the burst cap absorbs scripted
//! polling. The bucket map is swept periodically so a distributed flood
//! cannot grow it without bound: entries idle past the sweep horizon are
//! dropped, and the sweep itself runs only when the map exceeds a
//! watermark, so steady-state serving pays nothing for it. Every mutex
//! is poison-safe: a panicking request task degrades its own request to
//! an internal error instead of poisoning the lock for the process
//! lifetime. The two control methods, `stop` and `mine`, reach the node
//! through the command channel installed at startup; an endpoint without
//! a configured channel answers them with a plain internal error. The
//! server binds loopback by default: exposing it beyond loopback requires
//! a control token, and the control methods refuse every call that does
//! not present it — an unauthenticated control socket on a public
//! interface would be a remote shutdown and a remote hashrate trigger.
//!
//! Layout:
//! - `handlers` — the individual JSON-RPC method handlers
//! - `rpc_tests` (test-only, sibling file) — the envelope, dispatch,
//!   rate-limit, sweep, poison-safety, and control-authorization tests

mod handlers;

/// Validate the RPC bind configuration before the node spends resources on
/// the rest of startup. An external control socket without a token is a
/// remote shutdown vector, so the configuration is rejected outright
/// rather than leaving a half-started node that silently runs p2p-only.
pub fn validate_rpc_binding(external: bool, token: Option<&str>) -> Result<(), String> {
    if external && token.is_none() {
        return Err(
            "--rpc-external requires --rpc-token: an unauthenticated external control socket is a remote shutdown vector"
                .to_string(),
        );
    }
    Ok(())
}

use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "rpc_tests.rs"]
mod rpc_tests;

/// The maximum number of per-IP rate-limit buckets retained before the
/// sweep pass runs. Distributed sources can create many entries; the
/// watermark bounds the map between sweeps and bounds the sweep's own
/// cost.
const BUCKET_SWEEP_WATERMARK: usize = 4096;

/// A per-IP entry is dropped once it has been idle at least this long.
const BUCKET_IDLE_HORIZON: Duration = Duration::from_secs(600);

/// The per-IP burst capacity in tokens: a new bucket starts full, and
/// refill adds two tokens per second up to this cap.
const BUCKET_CAPACITY: f64 = 5.0;

/// The linear refill rate in tokens per second.
const BUCKET_REFILL_PER_SEC: f64 = 2.0;

/// Shared RPC state: the per-IP rate-limit buckets, the node command
/// channel, and the control token. Handlers receive it as axum state, so
/// no global mutable state backs the HTTP surface.
pub(super) struct RpcShared {
    /// Per-IP token buckets. The map grows by one small entry per new
    /// source address and is swept at the watermark, so its size is
    /// bounded by `BUCKET_SWEEP_WATERMARK` plus the peak number of
    /// distinct active sources between sweeps.
    pub(super) buckets: Mutex<HashMap<String, (f64, Instant)>>,
    /// The node command channel: the sender installed at startup lets
    /// the control methods reach the event loop; None when this endpoint
    /// was started without node control (for example an external
    /// fronting server that owns the node).
    pub(super) cmd: Option<tokio::sync::mpsc::Sender<crate::p2p::NodeCommand>>,
    /// The token external control calls must present. None on a
    /// loopback bind, where the socket itself is the trust boundary and
    /// local tooling controls the node without ceremony.
    control_token: Option<Arc<str>>,
}

impl RpcShared {
    fn new(cmd: Option<tokio::sync::mpsc::Sender<crate::p2p::NodeCommand>>) -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
            cmd,
            control_token: None,
        }
    }

    /// Install a control token. Consumed by `serve_with_config` when the
    /// operator exposes the RPC port beyond loopback.
    fn with_control_token(mut self, token: Option<String>) -> Self {
        self.control_token = token.map(Arc::from);
        self
    }

    /// Admits one request from `ip`, refilling the bucket linearly since
    /// the caller's last request. The map sweep runs only past the
    /// watermark, so a quiet node never pays for it. The lock is
    /// poison-safe: a panicked holder cannot take the rate limiter down
    /// for every later request.
    fn rate_limit(&self, ip: &str) -> bool {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if buckets.len() > BUCKET_SWEEP_WATERMARK {
            let now = Instant::now();
            buckets.retain(|_, (_, last)| now.duration_since(*last) <= BUCKET_IDLE_HORIZON);
        }
        let entry = buckets
            .entry(ip.to_string())
            .or_insert((BUCKET_CAPACITY, Instant::now()));
        let (ref mut tokens, ref mut last) = *entry;
        let now = Instant::now();
        let elapsed = now.duration_since(*last).as_secs_f64();
        *last = now;
        *tokens = (*tokens + elapsed * BUCKET_REFILL_PER_SEC).min(BUCKET_CAPACITY);
        if *tokens >= 1.0 {
            *tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// A JSON-RPC error: numeric code, message, and optional structured
/// data. Codes follow the JSON-RPC 2.0 convention: -32700 parse, -32600
/// invalid request, -32601 method not found, -32602 invalid params,
/// -32603 internal error; -32001 marks a refused control authorization
/// and -32003 a rejected transaction.
#[derive(Debug)]
pub(super) struct RpcError {
    pub(super) code: i64,
    pub(super) message: String,
    pub(super) data: Option<Value>,
}

impl RpcError {
    fn invalid_params(message: &str) -> Self {
        Self {
            code: -32602,
            message: format!("invalid params: {message}"),
            data: None,
        }
    }

    fn invalid_tx(message: &str) -> Self {
        Self {
            code: -32003,
            message: format!("invalid transaction: {message}"),
            data: None,
        }
    }

    fn internal(message: &str) -> Self {
        Self {
            code: -32603,
            message: message.to_string(),
            data: None,
        }
    }

    /// A control method refused a caller that did not present the
    /// configured token on a socket that accepts non-loopback
    /// connections. The call never reaches the command channel.
    fn server_error(code: i64, message: &str) -> Self {
        Self {
            code,
            message: message.to_string(),
            data: None,
        }
    }

    fn unauthorized(message: &str) -> Self {
        Self {
            code: -32001,
            message: format!("unauthorized: {message}"),
            data: None,
        }
    }
}

/// Start the JSON-RPC HTTP server on `port` without node control: the
/// control methods answer with an internal error on this endpoint.
/// Binds loopback only.
pub async fn serve(port: u16) -> std::io::Result<()> {
    serve_shared(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        port,
        Arc::new(RpcShared::new(None)),
    )
    .await
}

/// Start the JSON-RPC HTTP server on `port` with a node command channel
/// installed, loopback only. Loopback is the safe default for the node
/// binary: `stop` and `mine` reach the event loop without a token because
/// only local processes can touch the socket. Exposing the port beyond
/// loopback requires `serve_with_config` with a control token.
pub async fn serve_with(
    port: u16,
    cmd: Option<tokio::sync::mpsc::Sender<crate::p2p::NodeCommand>>,
) -> std::io::Result<()> {
    serve_shared(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        port,
        Arc::new(RpcShared::new(cmd)),
    )
    .await
}

/// Start the JSON-RPC HTTP server with an explicit exposure policy.
/// `external` binds every interface and is refused without a control
/// token: an unauthenticated control socket on a public interface is a
/// remote shutdown and a remote hashrate trigger, so the token is
/// mandatory whenever the socket leaves loopback.
pub async fn serve_with_config(
    port: u16,
    cmd: Option<tokio::sync::mpsc::Sender<crate::p2p::NodeCommand>>,
    external: bool,
    token: Option<String>,
) -> std::io::Result<()> {
    if external && token.is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "external RPC bind requires --rpc-token for the control methods",
        ));
    }
    let bind = if external {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    } else {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    };
    serve_shared(
        bind,
        port,
        Arc::new(RpcShared::new(cmd).with_control_token(token)),
    )
    .await
}

/// The shared server bootstrap: one POST route, the listener, and the
/// connection-info extractor that feeds the per-IP rate limiter.
async fn serve_shared(bind: IpAddr, port: u16, shared: Arc<RpcShared>) -> std::io::Result<()> {
    let app = Router::new().route("/", post(handle)).with_state(shared);
    let listener = tokio::net::TcpListener::bind((bind, port)).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}

/// The axum handler: one JSON-RPC request per POST, routed by method
/// name to the handlers. Malformed JSON is the node's problem to report
/// as a parse error, not the transport's, so unparsable bodies get the
/// -32700 envelope with a 200 status instead of an HTTP error.
async fn handle(
    State(shared): State<Arc<RpcShared>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    body: String,
) -> impl IntoResponse {
    if !shared.rate_limit(&addr.ip().to_string()) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "rate limited" })),
        );
    }
    let Ok(request) = serde_json::from_str::<Value>(&body) else {
        return (
            StatusCode::OK,
            Json(
                json!({"jsonrpc": "2.0", "error": {"code": -32700, "message": "parse error"}, "id": null}),
            ),
        );
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    match dispatch(&shared, method, &params).await {
        Ok(result) => (
            StatusCode::OK,
            Json(json!({"jsonrpc": "2.0", "result": result, "id": id})),
        ),
        Err(err) => {
            let mut error = json!({"code": err.code, "message": err.message});
            if let Some(data) = err.data {
                error["data"] = data;
            }
            (
                StatusCode::OK,
                Json(json!({"jsonrpc": "2.0", "error": error, "id": id})),
            )
        }
    }
}

/// Route a JSON-RPC method name to its handler. Every data method lives
/// in `handlers`; the two control methods pass the authorization gate
/// first and then forward to the node command channel installed in the
/// shared state.
pub(super) async fn dispatch(
    shared: &RpcShared,
    method: &str,
    params: &Value,
) -> Result<Value, RpcError> {
    match method {
        "getBalance" => handlers::handle_get_balance(params).await,
        "getBlock" => handlers::handle_get_block(params).await,
        "sendRawTx" => handlers::handle_send_raw_tx(params).await,
        "getTip" => handlers::handle_get_tip().await,
        "getDifficulty" => handlers::handle_get_difficulty().await,
        "getPageProof" => handlers::handle_get_page_proof(params).await,
        "getStatus" => handlers::handle_get_status().await,
        "getMempool" => handlers::handle_get_mempool(params).await,
        "getTreasuryState" => handlers::handle_get_treasury_state(params).await,
        "buildTreasuryBuy" => handlers::handle_build_treasury_buy(params).await,
        "buildTreasurySell" => handlers::handle_build_treasury_sell(params).await,
        "stop" => {
            control_authorized(shared, params)?;
            handlers::handle_stop(shared).await
        }
        "mine" => {
            control_authorized(shared, params)?;
            handlers::handle_mine(shared).await
        }
        _ => Err(RpcError {
            code: -32601,
            message: format!("method not found: {method}"),
            data: None,
        }),
    }
}

/// Control authorization. On a loopback bind every control call is
/// local and passes. On an external bind the configured token must be
/// presented as the first string param or as the `token` string field of
/// the first object param; a missing or mismatched token refuses the
/// call with the dedicated authorization error before it reaches the
/// command channel, so an unauthenticated network peer can neither
/// shut the node down nor trigger its miner. The token comparison runs
/// in constant time: an early-exit string equality would leak the
/// token prefix through response timing on an external socket.
fn control_authorized(shared: &RpcShared, params: &Value) -> Result<(), RpcError> {
    let Some(expected) = &shared.control_token else {
        return Ok(());
    };
    let presented = params.as_array().and_then(|a| a.first()).and_then(|v| {
        v.as_str()
            .or_else(|| v.get("token").and_then(Value::as_str))
    });
    match presented {
        Some(p) if token_matches(p, expected) => Ok(()),
        _ => Err(RpcError::unauthorized(
            "control methods require the configured RPC token",
        )),
    }
}

/// Constant-time token equality. Every byte position contributes to the
/// accumulator through XOR, so no prefix mismatch short-circuits the scan
/// and the running time is independent of how much of the presented
/// value is correct.
fn token_matches(presented: &str, expected: &str) -> bool {
    let (p, e) = (presented.as_bytes(), expected.as_bytes());
    let mut acc = p.len() ^ e.len();
    for i in 0..p.len().max(e.len()) {
        let a = p.get(i).copied().unwrap_or(0);
        let b = e.get(i).copied().unwrap_or(0);
        acc |= (a ^ b) as usize;
    }
    acc == 0
}

#[cfg(test)]
mod tests {
    use super::validate_rpc_binding;

    #[test]
    fn validate_rpc_binding_rejects_external_without_token() {
        assert!(validate_rpc_binding(true, None).is_err());
        assert!(validate_rpc_binding(true, Some("secret")).is_ok());
        assert!(validate_rpc_binding(false, None).is_ok());
        assert!(validate_rpc_binding(false, Some("secret")).is_ok());
    }
}
