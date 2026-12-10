//! The program entry point: instructions as a client would encode them.

mod common;

use std::collections::BTreeMap;

use common::*;
use zxmr_core::{
    deposit_message, ChallengeStatus, Context, Error, Instruction, Outcome, OutputClaim, OutputUse, Program,
    ProgramHead, RedemptionStatus, Returned, SpendOutputUse,
};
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

/// A redemption paid with change to the reserve, ready to justify.
struct ChangeSpend {
    tx: zxmr_monero::sim::SimTx,
    inclusion: zxmr_monero::block::InclusionProof,
    redemption: zxmr_core::RequestId,
    pay: zxmr_monero::payment::OutputProof,
    change: zxmr_monero::payment::OutputProof,
    key_image: zxmr_monero::Hash,
    key_image_proof: zxmr_monero::key_image::KeyImageProof,
}

fn change_spend(w: &mut World) -> ChangeSpend {
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, alice) = w.user_address();
    let redemption = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, alice)).unwrap();
    let fee = 30_000_000;
    let reserve = w.reserve_wallet.address();
    let tx = zxmr_monero::sim::SimTxBuilder::new()
        .spend(ki)
        .pay(alice, XMR)
        .pay(reserve, XMR - fee)
        .fee(fee)
        .build(&mut w.rng);
    let inclusion = w.confirm(&tx);
    let (key_image, key_image_proof) = w.reserve_wallet.key_image_proof(&tx, 1, &mut w.rng);
    let (pay, change) = (w.spend_proof(&tx, 0, vault), w.spend_proof(&tx, 1, vault));
    ChangeSpend { tx, inclusion, redemption, pay, change, key_image, key_image_proof }
}

/// The per-output messages justify a spend as one `JustifySpend` does, each
/// on only the records it needs: open, a claim per output, the change key
/// image, settle. Settling waits for every output and key image.
#[test]
fn a_spend_is_justified_one_output_at_a_time() {
    let mut w = World::new();
    let s = change_spend(&mut w);
    let (vault, now) = (w.vault, w.now);
    let mut p = Program::new(w.chain.chain.clone(), 1);
    p.bridge = w.bridge.clone();
    let tx_hash = s.tx.hash;
    let settle = Instruction::SettleJustification { vault, tx_hash };
    let claim = |output, used_for| Instruction::ClaimSpendOutput { vault, tx: s.tx.evidence.clone(), output, used_for };

    assert_eq!(run(&mut p, OPERATOR, now, settle.clone()), Err(Error::NoJustificationOpen));
    let pay = claim(s.pay, SpendOutputUse::Redemption(s.redemption));
    assert_eq!(run(&mut p, OPERATOR, now, pay.clone()), Err(Error::NoJustificationOpen));
    let open = Instruction::OpenJustification { vault, tx: s.tx.evidence.clone(), inclusion: s.inclusion.clone() };
    assert_eq!(run(&mut p, ALICE, now, open.clone()), Err(Error::Unauthorized));
    run(&mut p, OPERATOR, now, open.clone()).unwrap();
    assert_eq!(run(&mut p, OPERATOR, now, open), Err(Error::JustificationOpen));
    run(&mut p, OPERATOR, now, pay.clone()).unwrap();
    assert_eq!(run(&mut p, OPERATOR, now, pay), Err(Error::DuplicateClaim));
    assert_eq!(run(&mut p, OPERATOR, now, settle.clone()), Err(Error::OutputsNotCovered));
    run(&mut p, OPERATOR, now, claim(s.change, SpendOutputUse::Change)).unwrap();
    assert_eq!(run(&mut p, OPERATOR, now, settle.clone()), Err(Error::KeyImageMissing));
    let register = Instruction::RegisterChangeKeyImage {
        vault,
        tx_hash,
        index: 1,
        key_image: s.key_image,
        proof: s.key_image_proof,
    };
    run(&mut p, WATCHER, now, register).unwrap();
    // The one-call form refuses while the other is in progress.
    let claims = vec![
        OutputClaim { output: s.pay, used_for: OutputUse::Redemption(s.redemption) },
        OutputClaim {
            output: s.change,
            used_for: OutputUse::Change { key_image: s.key_image, proof: s.key_image_proof },
        },
    ];
    let whole = Instruction::JustifySpend { vault, tx: s.tx.evidence.clone(), inclusion: s.inclusion.clone(), claims };
    assert_eq!(run(&mut p, OPERATOR, now, whole.clone()), Err(Error::JustificationOpen));
    run(&mut p, OPERATOR, now, settle.clone()).unwrap();
    assert_eq!(run(&mut p, OPERATOR, now, settle), Err(Error::NoJustificationOpen));
    assert!(p.bridge.pending_justification(vault, &tx_hash).is_none());

    // The same end as the one-call form.
    w.run(OPERATOR, |b, ctx, chain| match whole {
        Instruction::JustifySpend { vault, ref tx, ref inclusion, ref claims } => {
            b.justify_spend(ctx, vault, chain, tx, inclusion, claims)
        }
        _ => unreachable!(),
    })
    .unwrap();
    assert_eq!(p.bridge.vault(vault), w.bridge.vault(vault));
    assert_eq!(p.bridge.redemption(s.redemption), w.bridge.redemption(s.redemption));
    assert_eq!(p.bridge.registered_output(&s.key_image), w.bridge.registered_output(&s.key_image));
    assert!(matches!(p.bridge.redemption(s.redemption).unwrap().status, RedemptionStatus::Paid { .. }));
}

/// A report waits on a justification in progress only within its
/// `justification_period`: settled in time, it closes the report; left
/// unsettled, the vault is slashed. A cancelled one may start again.
#[test]
fn a_justification_in_progress_answers_a_report_only_once_settled() {
    let mut w = World::new();
    let s = change_spend(&mut w);
    let vault = w.vault;
    let mut late = World::new();
    let ls = change_spend(&mut late);

    for (w, s, settle) in [(&mut w, &s, true), (&mut late, &ls, false)] {
        let (tx, inclusion) = (&s.tx, &s.inclusion);
        w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &tx.evidence, inclusion)).unwrap();
        w.run(OPERATOR, |b, ctx, chain| b.open_justification(ctx, vault, chain, &tx.evidence, inclusion)).unwrap();
        w.run(OPERATOR, |b, ctx, _| b.cancel_justification(ctx, vault, &tx.hash)).unwrap();
        w.run(OPERATOR, |b, ctx, chain| b.open_justification(ctx, vault, chain, &tx.evidence, inclusion)).unwrap();
        let rid = s.redemption;
        w.run(OPERATOR, |b, ctx, _| {
            b.claim_spend_output(ctx, vault, &tx.evidence, &s.pay, SpendOutputUse::Redemption(rid))
        })
        .unwrap();
        w.run(OPERATOR, |b, ctx, _| b.claim_spend_output(ctx, vault, &tx.evidence, &s.change, SpendOutputUse::Change))
            .unwrap();
        w.run(WATCHER, |b, ctx, _| {
            b.register_change_key_image(ctx, vault, &tx.hash, 1, &s.key_image, &s.key_image_proof)
        })
        .unwrap();
        assert_eq!(w.bridge.challenge(vault, &tx.hash).unwrap().status, ChallengeStatus::Open);
        if settle {
            w.run(OPERATOR, |b, ctx, chain| b.settle_justification(ctx, vault, chain, &tx.hash)).unwrap();
            assert_eq!(w.bridge.challenge(vault, &tx.hash).unwrap().status, ChallengeStatus::Justified);
            w.advance(w.params().justification_period + 1);
            w.set_price(PRICE);
            assert_eq!(w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &tx.hash)), Err(Error::WrongStatus));
        } else {
            w.advance(w.params().justification_period + 1);
            w.set_price(PRICE);
            w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &tx.hash)).unwrap();
            assert_eq!(w.bridge.challenge(vault, &tx.hash).unwrap().status, ChallengeStatus::Slashed);
        }
        w.check_books();
    }
}
