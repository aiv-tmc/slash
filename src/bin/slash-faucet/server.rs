//! HTTP server, rate limiting, and request handling for the faucet.
//!
//! Mutex guards never live in async fn bodies: every locked section
//! runs inside a synchronous helper so the handler futures stay Send.

use crate::payout::build_payout;
use crate::rpc::{save_wallet, scan, today};
use crate::{Config, Wallet};
use axum::http::StatusCode as Code;
use serde_json::{json, Value};
use slash::chain;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub struct App {
    pub cfg: Config,
    pub wallet: Mutex<Wallet>,
    seen_ip: Mutex<HashMap<String, Instant>>,
    seen_addr: Mutex<HashMap<[u8; 32], Instant>>,
    window: Mutex<(u64, u64)>,
}

type Reply = (Code, axum::Json<Value>);

pub fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub async fn serve(cfg: Config, wallet: Wallet, listen: &str) -> anyhow::Result<()> {
    let app = Arc::new(App {
        cfg,
        wallet: Mutex::new(wallet),
        seen_ip: Mutex::new(HashMap::new()),
        seen_addr: Mutex::new(HashMap::new()),
        window: Mutex::new((0, 0)),
    });
    let router = axum::Router::new()
        .route("/request", axum::routing::post(handle_request))
        .route("/info", axum::routing::get(handle_info))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(listen).await?;
    println!("slash-faucet listening on {listen}");
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

fn reply(code: Code, msg: &str) -> Reply {
    (code, axum::Json(json!({ "error": msg })))
}

fn cooldown_left<K: Eq + std::hash::Hash>(
    seen: &Mutex<HashMap<K, Instant>>,
    key: &K,
    cooldown: Duration,
) -> Option<u64> {
    let mut map = guard(seen);
    if map.len() > 10_000 {
        let now = Instant::now();
        map.retain(|_, at| now.duration_since(*at) < cooldown);
    }
    let elapsed = map.get(key)?.elapsed();
    (elapsed < cooldown).then_some((cooldown - elapsed).as_secs())
}

fn check_window(app: &App) -> Result<(), &'static str> {
    let mut window = guard(&app.window);
    if window.0 != today() {
        *window = (today(), 0);
    }
    if window.1 + app.cfg.amount > app.cfg.daily_cap {
        return Err("daily faucet cap reached; retry tomorrow");
    }
    Ok(())
}

fn build_for(
    app: &App,
    payee: [u8; 32],
) -> Result<(chain::Tx, Vec<(u64, u64)>, Option<(u64, u64)>), &'static str> {
    build_payout(&guard(&app.wallet), &app.cfg, payee)
}

fn commit_spend(app: &App, picked: &[(u64, u64)], change_range: Option<(u64, u64)>) {
    let mut wallet = guard(&app.wallet);
    for range in picked {
        wallet.utxos.retain(|owned| owned != range);
    }
    if let Some(range) = change_range {
        wallet.utxos.push(range);
    }
}

fn record_payout(app: &App, ip: &str, payee: [u8; 32]) {
    guard(&app.window).1 += app.cfg.amount;
    guard(&app.seen_ip).insert(ip.to_string(), Instant::now());
    guard(&app.seen_addr).insert(payee, Instant::now());
}

fn info_json(app: &App) -> Value {
    let wallet = guard(&app.wallet);
    json!({
        "chain": app.cfg.chain_id,
        "amount": app.cfg.amount,
        "address": hex::encode(app.cfg.public),
        "balance": wallet.utxos.iter().map(|r| r.1 - r.0).sum::<u64>(),
        "last_scanned": wallet.last_scanned,
        "daily_cap": app.cfg.daily_cap,
    })
}

async fn handle_request(
    axum::extract::State(app): axum::extract::State<Arc<App>>,
    connect_info: axum::extract::ConnectInfo<SocketAddr>,
    body: Value,
) -> Reply {
    let Some(address) = body.get("address").and_then(Value::as_str) else {
        return reply(Code::BAD_REQUEST, "missing address");
    };
    let Ok(bytes) = hex::decode(address) else {
        return reply(Code::BAD_REQUEST, "address is not hex");
    };
    let Ok(payee) = <[u8; 32]>::try_from(bytes.as_slice()) else {
        return reply(Code::BAD_REQUEST, "address must be 32 bytes");
    };
    let ip = connect_info.0.ip().to_string();
    if let Some(wait) = cooldown_left(&app.seen_ip, &ip, app.cfg.cooldown) {
        return reply(
            Code::TOO_MANY_REQUESTS,
            &format!("IP cooldown: retry in {wait}s"),
        );
    }
    if let Some(wait) = cooldown_left(&app.seen_addr, &payee, app.cfg.cooldown) {
        return reply(
            Code::TOO_MANY_REQUESTS,
            &format!("address cooldown: retry in {wait}s"),
        );
    }
    if let Err(msg) = check_window(&app) {
        return reply(Code::SERVICE_UNAVAILABLE, msg);
    }
    if let Err(e) = scan(&app.cfg, &app.wallet) {
        return reply(Code::SERVICE_UNAVAILABLE, &e);
    }
    let (tx, picked, change_range) = match build_for(&app, payee) {
        Ok(built) => built,
        Err(msg) => return reply(Code::SERVICE_UNAVAILABLE, msg),
    };
    let raw = match bincode::serialize(&tx) {
        Ok(bytes) => hex::encode(bytes),
        Err(e) => return reply(Code::INTERNAL_SERVER_ERROR, &format!("encode: {e}")),
    };
    let txid = match crate::rpc::send_raw(&app.cfg, &raw) {
        Ok(txid) => txid,
        Err(e) => return reply(Code::SERVICE_UNAVAILABLE, &e),
    };
    commit_spend(&app, &picked, change_range);
    if let Err(e) = save_wallet(&app.cfg, &app.wallet) {
        return reply(
            Code::INTERNAL_SERVER_ERROR,
            &format!("payout broadcast as {txid} but state save failed: {e}"),
        );
    }
    record_payout(&app, &ip, payee);
    (
        Code::OK,
        axum::Json(json!({ "txid": txid, "amount": app.cfg.amount })),
    )
}

async fn handle_info(axum::extract::State(app): axum::extract::State<Arc<App>>) -> Reply {
    (Code::OK, axum::Json(info_json(&app)))
}
