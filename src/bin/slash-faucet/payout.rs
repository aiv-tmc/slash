//! Payout construction for the faucet.

use crate::{Config, Wallet};
use slash::{chain, state};

/// Build a payout transaction from the tracked unspent set. The caller
/// broadcasts it and only then commits the spend to the wallet, so a
/// failed sendRawTx never strands tracked funds.
pub fn build_payout(
    wallet: &Wallet,
    cfg: &Config,
    payee: [u8; 32],
) -> Result<(chain::Tx, Vec<(u64, u64)>, Option<(u64, u64)>), &'static str> {
    let amount = cfg.amount;
    let mut picked = Vec::new();
    let mut total = 0u64;
    for range in wallet.utxos.iter().copied() {
        picked.push(range);
        total += range.1 - range.0;
        if total >= amount + total.div_ceil(state::MIN_FEE_DENOMINATOR) {
            break;
        }
    }
    let fee = total.div_ceil(state::MIN_FEE_DENOMINATOR);
    if total < amount + fee {
        return Err("faucet is empty; retry after the next blocks");
    }
    let change = total - amount - fee;
    let start = picked[0].0;
    let pay_output = state::Output { start, end: start + amount, to: payee, lock: None };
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
