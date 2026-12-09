//! The program entry point: instructions as a client would encode them.

mod common;

use common::*;
use zxmr_core::{deposit_message, Context, Error, Instruction, Program, Returned};
use zxmr_monero::{merkle::root_from_branch, sim::UncheckedPow};

/// Encode as a client would (JSON, then borsh, as both must round-trip) and run.
fn run(p: &mut Program, who: u8, now: u64, ix: Instruction) -> Result<Returned, Error> {
    let json = serde_json::to_string(&ix).unwrap();
    let ix: Instruction = serde_json::from_str(&json).unwrap();
    let ix: Instruction = borsh::from_slice(&borsh::to_vec(&ix).unwrap()).unwrap();
    let before = borsh::to_vec(p).unwrap();
    let out = p.execute(&Context { caller: acct(who), now, monero_tip: None }, ix, &UncheckedPow);
    if out.is_err() {
        assert_eq!(borsh::to_vec(p).unwrap(), before, "a refused instruction changed the state");
    }
    out.map(|o| o.value)
}

#[test]
fn a_deposit_runs_through_instructions() {
    let mut w = World::new();
    let mut p = Program { bridge: w.bridge.clone(), chain: w.chain.chain.clone(), second: 1 };
    let (vault, now) = (w.vault, w.now);

    let Returned::Id(d) =
        run(&mut p, ALICE, now, Instruction::RequestDeposit { vault, amount: XMR, terms: TERMS, curator_fee_bps: 0 })
            .unwrap()
    else {
        panic!("a request returns its id")
    };
    let tx = w.pay_vault(XMR);
    let inclusion = w.confirm(&tx);
    let output = tx.prove_output(0, &deposit_message(d), &mut w.rng);

    // The block is not known to the program until a relay submits it.
    let prove = Instruction::ProveDeposit { deposit: d, tx: tx.evidence.clone(), inclusion: inclusion.clone(), output };
    assert!(run(&mut p, ALICE, now, prove.clone()).is_err());
    p.chain = w.chain.chain.clone();
    assert_eq!(run(&mut p, ALICE, now, prove), Ok(Returned::Amount(u128::from(XMR))));

    let (key_image, proof) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    run(&mut p, OPERATOR, now, Instruction::RegisterDepositKeyImage { deposit: d, key_image, proof }).unwrap();
    assert_eq!(p.bridge.vault(vault).unwrap().issued, XMR);
}

#[test]
fn a_known_header_is_accepted_again() {
    let mut w = World::new();
    let mut p = Program { bridge: w.bridge.clone(), chain: w.chain.chain.clone(), second: 1 };
    let tx = w.pay_vault(XMR);
    let inclusion = w.confirm(&tx);
    p.chain = w.chain.chain.clone();
    let tx_root = root_from_branch(&tx.hash, inclusion.tx_index, inclusion.tx_count, &inclusion.branch).unwrap();
    let hash = inclusion.block(&tx.hash).unwrap().hash;
    let header = Instruction::SubmitHeader { header: inclusion.header, tx_root, tx_count: inclusion.tx_count };
    assert_eq!(run(&mut p, WATCHER, w.now, header), Ok(Returned::Block(hash)));
}

/// A header that brings the light client back within `max_chain_lag` of
/// LEZ time records the catch-up, from which deadlines waiting for Monero
/// evidence run again.
#[test]
fn a_header_after_a_stall_records_the_catch_up() {
    let mut w = World::new();
    let mut p = Program { bridge: w.bridge.clone(), chain: w.chain.chain.clone(), second: 1 };
    let market = w.market;
    let lag = w.params().max_chain_lag;
    let before = p.tip_time();
    let tx = w.pay_vault(XMR);
    w.chain.mine(&[tx.hash]);
    let inclusion = w.chain.prove(&tx.hash);
    let tx_root = root_from_branch(&tx.hash, inclusion.tx_index, inclusion.tx_count, &inclusion.branch).unwrap();
    let header = Instruction::SubmitHeader { header: inclusion.header, tx_root, tx_count: inclusion.tx_count };
    // Behind by more than the lag; one block (two minutes) brings it within.
    let now = before + lag + 60;
    run(&mut p, WATCHER, now, header).unwrap();
    assert_eq!(p.tip_time(), before + 120);
    assert_eq!(p.bridge.market(market).unwrap().caught_up_since, now);
}
