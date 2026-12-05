//! The live mining path must sweep the fee vault into claims.
//!
//! Regression coverage for the private-beta observation that three
//! consecutively mined blocks left the fee vault unclaimed while the
//! miner received exactly the subsidy: the template builder has to
//! discover every unlocked vault cell through the same selection the
//! consensus sweep validates, and the claim-bearing template has to
//! pass the nonce-independent validator.

use super::*;

#[test]
fn mine_template_sweeps_fee_vault_into_claims() {
    let _tmp = setup_test_dir("fee_sweep_mine_path");
    reset_testnet();
    let mut chain = treasury_genesis();
    let (alice_sk, alice) = test_keypair(1);
    let miner = test_keypair(7).1;
    for i in 0..200 {
        mine_cell_for(chain.state_mut(), i, alice);
    }

    // Block 1: no user transactions, so the vault sweep is empty.
    let b = mine_block_at(&chain, 1, 1, miner, 1, vec![]);
    chain.apply(b).unwrap();

    // Block 2: alice pays a 10-cell fee into the vault.
    let tx = make_tx_for(
        &chain,
        alice,
        &alice_sk,
        &[(0, 100)],
        &[(0, 10, state::FEE_VAULT), (10, 100, alice)],
        0,
    );
    let b = mine_block_at(&chain, 2, 2, miner, 1, vec![tx]);
    chain.apply(b).unwrap();
    assert_eq!(chain.state.balance(state::FEE_VAULT), 10);

    // Block 3: mirror Node::mine line for line — the production sweep
    // (`p2p::build_fee_claims`) must discover the unlocked vault cells
    // before the template is assembled.
    let height = chain.tip_height() + 1;
    let claims = slash::p2p::build_fee_claims(&chain.state, miner, height);
    assert!(
        !claims.is_empty(),
        "the vault holds 10 unlocked cells; the mining sweep must find them"
    );
    let mut b = mine_block_at(&chain, height, height, miner, 1, vec![]);
    b.fee_claims = claims
        .iter()
        .map(|o| chain::Output {
            start: o.start,
            end: o.end,
            to: o.to,
            lock: o.lock,
        })
        .collect();
    let b = chain.prepare_block(b);
    assert!(
        chain.validate_block_template(&b),
        "the claim-bearing template must pass the nonce-independent gate"
    );
    chain.apply(b).unwrap();
    assert_eq!(chain.state.balance(state::FEE_VAULT), 0);
    assert_eq!(chain.state.balance(miner), 501 + 501 + 501 + 10);
}
