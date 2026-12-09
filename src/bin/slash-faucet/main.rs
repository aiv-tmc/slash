//! The Slash testnet faucet.
//!
//! Pays a fixed amount of cells to any address that asks, funding
//! itself from ranges paid to its key (the operator mines to the faucet
//! key). Unspent ranges are tracked by scanning blocks through the
//! node's public JSON-RPC: the node owns chain truth, the faucet owns
//! only the secret key and a local copy of its unspent set.
//!
//! Builds with the `test-utils` feature because it reuses the shared
//! transaction builders from the public fixture API.

mod payout;
mod rpc;
mod server;

use clap::Parser;
use serde::{Deserialize, Serialize};
use slash::{chain, crypto, state, TESTNET_MODE};
use std::sync::atomic::Ordering;
use std::time::Duration;

const DAY_SECS: u64 = 86_400;

#[derive(Parser)]
#[command(name = "slash-faucet", about = "Slash testnet faucet")]
struct Cli {
    /// JSON-RPC host:port of a node on the network to pay out on.
    #[arg(long, default_value = "127.0.0.1:9944")]
    rpc: String,
    /// Address the HTTP faucet listens on.
    #[arg(long, default_value = "0.0.0.0:8080")]
    listen: String,
    /// Secret as 64 hex chars, or a path to an encrypted secret file
    /// written by --init (then --password is required).
    #[arg(long)]
    secret: String,
    /// Password for an encrypted secret file (or env:VAR).
    #[arg(long)]
    password: Option<String>,
    /// Sign and pay on the testnet replay domain.
    #[arg(long)]
    testnet: bool,
    /// Cells paid per request.
    #[arg(long, default_value_t = 5_000)]
    amount: u64,
    /// Seconds between payouts to the same IP or address.
    #[arg(long, default_value_t = 3_600)]
    cooldown_secs: u64,
    /// Total cells paid per UTC day across all requesters.
    #[arg(long, default_value_t = 500_000)]
    daily_cap: u64,
    /// Blocks a funding output must be buried under to be spendable.
    #[arg(long, default_value_t = 3)]
    confirmations: u64,
    /// State file holding the scan position and the unspent set.
    #[arg(long, default_value = "faucet-state.json")]
    state: String,
    /// Generate a fresh keypair, encrypt it, write it to --secret, exit.
    #[arg(long)]
    init: bool,
}

#[derive(Clone)]
pub struct Config {
    pub rpc: String,
    pub chain_id: &'static str,
    pub amount: u64,
    pub cooldown: Duration,
    pub daily_cap: u64,
    pub confirmations: u64,
    pub secret: [u8; 32],
    pub public: [u8; 32],
    pub state_path: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Wallet {
    pub last_scanned: u64,
    pub utxos: Vec<(u64, u64)>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Cli::parse();
    if args.init {
        return init_secret(&args);
    }
    TESTNET_MODE.store(args.testnet, Ordering::Relaxed);
    let chain_id = if args.testnet {
        chain::TESTNET_ID
    } else {
        chain::MAINNET_ID
    };
    let secret = load_secret(&args)?;
    let public = crypto::public_from_secret(&secret);
    let cfg = Config {
        rpc: args.rpc.clone(),
        chain_id,
        amount: args.amount.max(state::MIN),
        cooldown: Duration::from_secs(args.cooldown_secs),
        daily_cap: args.daily_cap,
        confirmations: args.confirmations,
        secret,
        public,
        state_path: args.state.clone(),
    };
    let wallet = std::fs::read_to_string(&args.state)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    server::serve(cfg, wallet, &args.listen).await
}

fn init_secret(args: &Cli) -> anyhow::Result<()> {
    let password = password(args)?;
    let (secret, public) = crypto::generate_keypair();
    let (salt, nonce, ciphertext) = crypto::encrypt_wallet(&secret, &password);
    std::fs::write(
        &args.secret,
        [salt.as_slice(), &nonce[..], &ciphertext[..]].concat(),
    )?;
    println!("faucet secret written to {}", args.secret);
    println!("faucet address (public key): {}", hex::encode(public));
    println!("fund it by mining with --miner-key {}", hex::encode(secret));
    Ok(())
}

fn load_secret(args: &Cli) -> anyhow::Result<[u8; 32]> {
    if let Ok(bytes) = hex::decode(&args.secret) {
        if let Ok(secret) = <[u8; 32]>::try_from(bytes.as_slice()) {
            return Ok(secret);
        }
    }
    let blob = std::fs::read(&args.secret)?;
    if blob.len() < 16 + 12 + 32 {
        anyhow::bail!("encrypted secret file is truncated");
    }
    let password = password(args)?;
    let salt: [u8; 16] = blob[..16].try_into()?;
    let nonce: [u8; 12] = blob[16..28].try_into()?;
    let secret = crypto::decrypt_wallet(&salt, &nonce, &blob[28..], &password)
        .ok_or_else(|| anyhow::anyhow!("wrong password or corrupted secret file"))?;
    Ok(<[u8; 32]>::try_from(secret.as_slice())?)
}

fn password(args: &Cli) -> anyhow::Result<String> {
    if let Some(raw) = &args.password {
        if let Some(var) = raw.strip_prefix("env:") {
            let err = || anyhow::anyhow!("environment variable {var} is not set");
            return std::env::var(var).map_err(|_| err());
        }
        return Ok(raw.clone());
    }
    Ok(rpassword::prompt_password("faucet secret password: ")?)
}
