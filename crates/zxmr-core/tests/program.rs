//! The program entry point: instructions as a client would encode them.

mod common;

use std::collections::BTreeMap;

use common::*;
use zxmr_core::{deposit_message, Context, Error, Instruction, Outcome, Program, ProgramHead, Returned};
use zxmr_monero::{
    merkle::root_from_branch,
    sim::UncheckedPow,
    store::{run_loading, Misses, Partial, StoredKey},
};

/// Encode as a client would (JSON, then borsh, as both must round-trip) and
/// run, on the whole state and, as a program keeping each record in an
/// account would, on only the records the instruction needs.
fn run(p: &mut Program, who: u8, now: u64, ix: Instruction) -> Result<Returned, Error> {
    let json = serde_json::to_string(&ix).unwrap();
    let ix: Instruction = serde_json::from_str(&json).unwrap();
    let ix: Instruction = borsh::from_slice(&borsh::to_vec(&ix).unwrap()).unwrap();
    p.settle();
    let mut stored = Stored::of(p);
    let before = borsh::to_vec(p).unwrap();
    let ctx = Context { caller: acct(who), now, monero_tip: None };
    let out = p.execute(&ctx, ix.clone(), &UncheckedPow);
    if out.is_err() {
        assert_eq!(borsh::to_vec(p).unwrap(), before, "a refused instruction changed the state");
    }
    assert_eq!(stored.execute(&ctx, ix), out, "the partial run returned otherwise");
    if out.is_ok() {
        assert_eq!(stored, Stored::of(p), "the partial run left another state");
    }
    out.map(|o| o.value)
}

/// A program's state as a LEZ program keeps it: the head, and each record
/// under its stored key.
#[derive(Debug, PartialEq)]
struct Stored {
    head: ProgramHead,
    records: BTreeMap<StoredKey, Vec<u8>>,
}

impl Stored {
    fn of(p: &Program) -> Self {
        Stored { head: p.head(), records: p.records().into_iter().map(|(k, v)| (k, v.unwrap())).collect() }
    }

    /// Run on the records the instruction needs, learnt as a client would,
    /// check those are exactly the records it needs, and store its changes.
    fn execute(&mut self, ctx: &Context, ix: Instruction) -> Result<Outcome<Returned>, Error> {
        let head = self.head.clone();
        let records = &self.records;
        let fetch = |k: &[u8]| Ok::<_, ()>(records.get(k).cloned());
        let (out, state, loaded) =
            run_loading(|| Program::partial(head.clone()), fetch, |p| p.execute(ctx, ix.clone(), &UncheckedPow))
                .expect("no record lacks and nothing is scanned");
        // Without any one of them, the run misses it.
        for skip in 0..loaded.len() {
            let mut p = Program::partial(head.clone());
            for (i, (k, v)) in loaded.iter().enumerate() {
                if i != skip {
                    p.load(k, v.as_deref()).unwrap();
                }
            }
            let _ = p.execute(ctx, ix.clone(), &UncheckedPow);
            let mut misses = Misses::default();
            p.misses(&mut misses);
            assert!(misses.keys.contains(&loaded[skip].0), "record {skip} is needed");
        }
        if out.is_ok() {
            let mut changes = Vec::new();
            state.changes(&mut changes);
            for (k, v) in changes {
                assert!(loaded.iter().any(|(l, _)| *l == k), "a change to a record not loaded");
                match v {
                    Some(v) => self.records.insert(k, v),
                    None => self.records.remove(&k),
                };
            }
            self.head = state.head();
        }
        out
    }
}

#[test]
fn a_deposit_runs_through_instructions() {
    let mut w = World::new();
    let mut p = Program::new(w.chain.chain.clone(), 1);
    p.bridge = w.bridge.clone();
    let (vault, now) = (w.vault, w.now);

    let Returned::Id(d) =
        run(&mut p, ALICE, now, Instruction::RequestDeposit { vault, amount: XMR, terms: TERMS, curator_fee_bps: 0 })
            .unwrap()
    else {
        panic!("a request returns its id")
    };
    let tx = w.pay_vault(XMR);
    let inclusion = w.confirm(&tx);
    let output = tx.prove_output(0, &deposit_message(&w.vault_domain(vault), d), &mut w.rng);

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
    let mut p = Program::new(w.chain.chain.clone(), 1);
    p.bridge = w.bridge.clone();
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
    let mut p = Program::new(w.chain.chain.clone(), 1);
    p.bridge = w.bridge.clone();
    let _ = w.market;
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
    assert_eq!(p.bridge.caught_up_since(lag), now);
}
