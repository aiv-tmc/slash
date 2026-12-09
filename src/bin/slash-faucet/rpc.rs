//! JSON-RPC plumbing and the unspent-set scan for the faucet.

use crate::{Config, Wallet};
use serde_json::{json, Value};
use slash::chain;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const DAY_SECS: u64 = 86_400;

/// Minimal HTTP/1.1 JSON-RPC client over a plain TCP socket; the faucet
/// talks to a node on a trusted network, so plain HTTP keeps the
/// dependency set identical to the workspace.
fn rpc_call(rpc: &str, method: &str, params: Value) -> Result<Value, String> {
    let body = json!({ "jsonrpc": "2.0", "method": method, "params": params, "id": 1 }).to_string();
    let mut stream = TcpStream::connect(rpc).map_err(|e| format!("connect {rpc}: {e}"))?;
    let request = format!(
        "POST / HTTP/1.1\r\nHost: {rpc}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .and_then(|()| stream.shutdown(Shutdown::Write))
        .map_err(|e| format!("write: {e}"))?;
    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|e| format!("read: {e}"))?;
    let start = raw.find("\r\n\r\n").ok_or("malformed HTTP response")? + 4;
    let response: Value =
        serde_json::from_str(&raw[start..]).map_err(|e| format!("decode: {e}"))?;
    response
        .get("result")
        .cloned()
        .ok_or_else(|| response["error"].to_string())
}

/// Advance the scan cursor to `tip - confirmations`, removing spent
/// inputs and collecting faucet-keyed unlocked outputs block by block.
pub fn scan(cfg: &Config, wallet: &Mutex<Wallet>) -> Result<(), String> {
    let tip = rpc_call(&cfg.rpc, "getTip", json!([]))?
        .get("height")
        .and_then(Value::as_u64)
        .ok_or_else(|| "getTip response missing height".to_string())?;
    let target = tip.saturating_sub(cfg.confirmations);
    let key = cfg.public;
    let mut wallet = crate::server::guard(wallet);
    while wallet.last_scanned < target {
        let height = wallet.last_scanned + 1;
        let value = rpc_call(&cfg.rpc, "getBlock", json!([height]))?;
        if !value.is_null() {
            let block: chain::Block =
                serde_json::from_value(value).map_err(|e| format!("decode block {height}: {e}"))?;
            for tx in &block.txs {
                for input in &tx.inputs {
                    wallet.utxos.retain(|range| range != input);
                }
            }
            let mut collect = |outputs: &[chain::Output]| {
                for output in outputs {
                    if output.to == key && output.lock.is_none() {
                        wallet.utxos.push((output.start, output.end));
                    }
                }
            };
            for tx in &block.txs {
                collect(&tx.outputs);
            }
            collect(&block.fee_claims);
        }
        wallet.last_scanned = height;
    }
    Ok(())
}

pub fn save_wallet(cfg: &Config, wallet: &Mutex<Wallet>) -> anyhow::Result<()> {
    let wallet = crate::server::guard(wallet);
    let tmp = format!("{}.tmp", cfg.state_path);
    std::fs::write(&tmp, serde_json::to_string(&*wallet)?)?;
    std::fs::rename(&tmp, &cfg.state_path)?;
    Ok(())
}

/// Broadcast a pre-serialized transaction, returning its content id.
pub fn send_raw(cfg: &Config, raw_hex: &str) -> Result<String, String> {
    match rpc_call(&cfg.rpc, "sendRawTx", json!([raw_hex]))? {
        Value::String(txid) => Ok(txid),
        other => Err(other.to_string()),
    }
}

/// The UTC-day index, used by the payout window.
pub fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / DAY_SECS)
        .unwrap_or(0)
}
