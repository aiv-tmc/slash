//! Payout construction for the faucet.

use crate::{Config, Wallet};
use slash::{chain, state};

/// Build a payout transaction from the tracked unspent set. The caller
/// broadcasts it and only then commits the spend to the wallet, so a
/// failed sendRawTx never strands tracked funds.
/// Transaction plus the wallet ranges it spends and the change range
/// it returns, if any.
pub type Payout = (chain::Tx, Vec<(u64, u64)>, Option<(u64, u64)>);

pub fn build_payout(
    wallet: &Wallet,
    cfg: &Config,
    payee: [u8; 32],
) -> Result<Payout, &'static str> {
    let amount = cfg.amount;
    // Packing gate: outputs must tile the full contiguous span of the
    // inputs, so only a maximal run of adjacent owned ranges is
    // spendable in one transaction. Select the first run whose total
    // covers the payout and its fee.
    let mut utxos = wallet.utxos.clone();
    utxos.sort_unstable();
    let mut picked: Vec<(u64, u64)> = Vec::new();
    for range in utxos {
        if let Some(last) = picked.last() {
            if range.0 != last.1 {
                if run_covers(&picked, amount) {
                    break;
                }
                picked.clear();
            }
        }
        picked.push(range);
    }
    if !run_covers(&picked, amount) {
        return Err("faucet is empty; retry after the next blocks");
    }
    let total: u64 = picked.iter().map(|r| r.1 - r.0).sum();
    let fee = total.div_ceil(state::MIN_FEE_DENOMINATOR);
    let change = total - amount - fee;
    let start = picked[0].0;
    let pay_output = state::Output {
        start,
        end: start + amount,
        to: payee,
        lock: None,
    };
    let fee_output = state::Output {
        start: start + amount,
        end: start + amount + fee,
        to: state::FEE_VAULT,
        lock: None,
    };
    let mut outputs = vec![pay_output, fee_output];
    if change > 0 {
        outputs.push(state::Output {
            start: start + amount + fee,
            end: start + amount + fee + change,
            to: cfg.public,
            lock: None,
        });
    }
    let tx = slash::test_fixtures::make_tx(
        cfg.public,
        &cfg.secret,
        &picked,
        &outputs,
        cfg.chain_id.as_bytes(),
    );
    let change_range =
        (change > 0).then_some((start + amount + fee, start + amount + fee + change));
    Ok((tx, picked, change_range))
}

/// A run pays when its total covers the payout plus the 0.5% fee.
fn run_covers(run: &[(u64, u64)], amount: u64) -> bool {
    let total: u64 = run.iter().map(|r| r.1 - r.0).sum();
    total >= amount + total.div_ceil(state::MIN_FEE_DENOMINATOR)
}
