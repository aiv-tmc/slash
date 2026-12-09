//! HTTP server, rate limiting, and request handling for the faucet.

use crate::payout::build_payout;
use crate::rpc::{save_wallet, scan, today};
use crate::{Config, Wallet};
use axum::http::StatusCode as Code;
use serde_json::{json, Value};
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

type Reply = (axum::http::StatusCode, axum::Json<Value>);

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
    let elapsed = guard(seen).get(key)?.elapsed();
    (elapsed < cooldown).then_some((cooldown - elapsed).as_secs())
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
    {
        let mut window = guard(&app.window);
        if window.0 != today() {
            *window = (today(), 0);
        }
        if window.1 + app.cfg.amount > app.cfg.daily_cap {
            return reply(
                Code::SERVICE_UNAVAILABLE,
                "daily faucet cap reached; retry tomorrow",
            );
        }
    }
    if let Err(e) = scan(&app.cfg, &app.wallet) {
        return reply(Code::SERVICE_UNAVAILABLE, &e);
    }
    let built = build_payout(&guard(&app.wallet), &app.cfg, payee);
    let (tx, picked, change_range) = match built {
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
    {
        let mut wallet = guard(&app.wallet);
        for range in &picked {
            wallet.utxos.retain(|owned| owned != range);
        }
        if let Some(range) = change_range {
            wallet.utxos.push(range);
        }
    }
    if let Err(e) = save_wallet(&app.cfg, &app.wallet) {
        return reply(
            Code::INTERNAL_SERVER_ERROR,
            &format!("payout broadcast as {txid} but state save failed: {e}"),
        );
    }
    guard(&app.window).1 += app.cfg.amount;
    guard(&app.seen_ip).insert(ip, Instant::now());
    guard(&app.seen_addr).insert(payee, Instant::now());
    (
        Code::OK,
        axum::Json(json!({ "txid": txid, "amount": app.cfg.amount })),
    )
}

async fn handle_info(axum::extract::State(app): axum::extract::State<Arc<App>>) -> Reply {
    let wallet = guard(&app.wallet);
    (
        axum::http::StatusCode::OK,
        axum::Json(json!({
            "chain": app.cfg.chain_id,
            "amount": app.cfg.amount,
            "address": hex::encode(app.cfg.public),
            "balance": wallet.utxos.iter().map(|r| r.1 - r.0).sum::<u64>(),
            "last_scanned": wallet.last_scanned,
            "daily_cap": app.cfg.daily_cap,
        })),
    )
}
