//! The program entry point: instructions as a client would encode them.

mod common;

use std::collections::BTreeMap;

use common::*;
use monero_lightclient::{
    attestation::Attestation,
    store::{run_loading, Misses, Partial, StoredKey},
};
use zxmr_core::{
    deposit_message, ChallengeStatus, Checked, Context, Error, Instruction, Outcome, OutputClaim, OutputUse, Program,
    ProgramHead, RedemptionStatus, Returned, SpendOutputUse,
};

/// Encode as a client would (JSON, then borsh, as both must round-trip) and
/// run, on the whole state and, as a program keeping each record in an
/// account would, on only the records the instruction needs.
fn run(p: &mut Program, att: &Attestation, who: u8, now: u64, ix: Instruction) -> Result<Returned, Error> {
    let json = serde_json::to_string(&ix).unwrap();
    let ix: Instruction = serde_json::from_str(&json).unwrap();
    let ix: Instruction = borsh::from_slice(&borsh::to_vec(&ix).unwrap()).unwrap();
    p.settle();
    let mut stored = Stored::of(p);
    let before = borsh::to_vec(p).unwrap();
    let ctx = Context { caller: acct(who), now };
    let out = p.execute(&ctx, ix.clone(), Some(att));
    if out.is_err() {
        assert_eq!(borsh::to_vec(p).unwrap(), before, "a refused instruction changed the state");
    }
    assert_eq!(stored.execute(&ctx, att, ix), out, "the partial run returned otherwise");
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
    fn execute(&mut self, ctx: &Context, att: &Attestation, ix: Instruction) -> Result<Outcome<Returned>, Error> {
        let head = self.head.clone();
        let records = &self.records;
        let fetch = |k: &[u8]| Ok::<_, ()>(records.get(k).cloned());
        let (out, state, loaded) =
            run_loading(|| Program::partial(head.clone()), fetch, |p| p.execute(ctx, ix.clone(), Some(att)))
                .expect("no record lacks and nothing is scanned");
        // Without any one of them, the run misses it.
        for skip in 0..loaded.len() {
            let mut p = Program::partial(head.clone());
            for (i, (k, v)) in loaded.iter().enumerate() {
                if i != skip {
                    p.load(k, v.as_deref()).unwrap();
                }
            }
            let _ = p.execute(ctx, ix.clone(), Some(att));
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
    let mut p = Program::new(1);
    p.bridge = w.bridge.clone();
    let (vault, now) = (w.vault, w.now);

    let Returned::Id(d) = run(
        &mut p,
        &w.attestation(),
        ALICE,
        now,
        Instruction::RequestDeposit { vault, amount: XMR, terms: TERMS, curator_fee_bps: 0 },
    )
    .unwrap() else {
        panic!("a request returns its id")
    };
    let stale = w.attestation();
    let tx = w.pay_vault(XMR);
    let inclusion = w.confirm(&tx);
    let output = tx.prove_output(0, &deposit_message(&w.vault_domain(vault), d), &mut w.rng);

    // The block is not known to the attestation until a relay submits it.
    let prove = Instruction::ProveDeposit { deposit: d, tx: tx.evidence.clone(), inclusion: inclusion.clone(), output };
    assert!(run(&mut p, &stale, ALICE, now, prove.clone()).is_err());
    // Without the attestation, nothing is proven.
    let ctx = Context { caller: acct(ALICE), now };
    assert_eq!(p.clone().execute(&ctx, prove.clone(), None).err(), Some(Error::AttestationMissing));
    assert_eq!(run(&mut p, &w.attestation(), ALICE, now, prove), Ok(Returned::Amount(u128::from(XMR))));

    let (key_image, proof) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    run(&mut p, &w.attestation(), OPERATOR, now, Instruction::RegisterDepositKeyImage { deposit: d, key_image, proof })
        .unwrap();
    assert_eq!(p.bridge.vault(vault).unwrap().issued, XMR);
}

/// A price dated after the sender's `now` is accepted as far as the message
/// kind lets that `now` trail the block: an instruction proved off the root
/// is dated at the proof, up to `PRICE_PROVING_SKEW` before the block that
/// carries it, so the feed may post in between.
#[test]
fn a_checked_run_accepts_a_price_posted_since_its_proof() {
    let w = World::new();
    let (vault, now) = (w.vault, w.now);
    let request = Instruction::RequestDeposit { vault, amount: XMR, terms: TERMS, curator_fee_bps: 0 };
    let att = w.attestation();
    let ctx = Context { caller: acct(ALICE), now };
    let after = |p: &mut Program, ahead: u64| {
        p.bridge = w.bridge.clone();
        p.bridge.put_feed(acct(FEED_PROGRAM), acct(FEED), feed_data(acct(TOKEN), PRICE, now + ahead));
        p.bridge.forget_changes();
    };
    let mut p = Program::new(1);
    let (skew, proving) = (zxmr_core::PRICE_CLOCK_SKEW, zxmr_core::PRICE_PROVING_SKEW);
    assert!(skew < proving);
    // Within the clock skew, both kinds take it.
    after(&mut p, skew);
    assert!(p.clone().execute(&ctx, request.clone(), Some(&att)).is_ok());
    assert!(p.clone().execute_checked(&ctx, request.clone(), Some(&att), Checked::default()).is_ok());
    // Past it, an instruction run in the root's transaction refuses, and a checked one does not
    // until the proving skew.
    after(&mut p, skew + 1);
    assert_eq!(p.clone().execute(&ctx, request.clone(), Some(&att)).err(), Some(Error::StalePrice));
    assert!(p.clone().execute_checked(&ctx, request.clone(), Some(&att), Checked::default()).is_ok());
    after(&mut p, proving);
    assert!(p.clone().execute_checked(&ctx, request.clone(), Some(&att), Checked::default()).is_ok());
    after(&mut p, proving + 1);
    assert_eq!(
        p.clone().execute_checked(&ctx, request.clone(), Some(&att), Checked::default()).err(),
        Some(Error::StalePrice)
    );
    // A run does not leave its skew behind for the next.
    let mut q = p.clone();
    after(&mut q, skew + 1);
    assert!(q.execute_checked(&ctx, request.clone(), Some(&att), Checked::default()).is_ok());
    assert_eq!(q.execute(&ctx, request, Some(&att)).err(), Some(Error::StalePrice));
}

/// A redemption paid with change to the reserve, ready to justify.
struct ChangeSpend {
    tx: monero_lightclient::sim::SimTx,
    inclusion: monero_lightclient::block::InclusionProof,
    redemption: zxmr_core::RequestId,
    pay: monero_lightclient::payment::OutputProof,
    change: monero_lightclient::payment::OutputProof,
    key_image: monero_lightclient::Hash,
    key_image_proof: monero_lightclient::key_image::KeyImageProof,
}

fn change_spend(w: &mut World) -> ChangeSpend {
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, alice) = w.user_address();
    let redemption = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, alice)).unwrap();
    let fee = 30_000_000;
    let reserve = w.reserve_wallet.address();
    let tx = monero_lightclient::sim::SimTxBuilder::new()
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
    let mut p = Program::new(1);
    p.bridge = w.bridge.clone();
    let tx_hash = s.tx.hash;
    let settle = Instruction::SettleJustification { vault, tx_hash };
    let claim = |output, used_for| Instruction::ClaimSpendOutput { vault, tx: s.tx.evidence.clone(), output, used_for };

    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, settle.clone()), Err(Error::NoJustificationOpen));
    let pay = claim(s.pay, SpendOutputUse::Redemption(s.redemption));
    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, pay.clone()), Err(Error::NoJustificationOpen));
    let open = Instruction::OpenJustification { vault, tx: s.tx.evidence.clone(), inclusion: s.inclusion.clone() };
    assert_eq!(run(&mut p, &w.attestation(), ALICE, now, open.clone()), Err(Error::Unauthorized));
    run(&mut p, &w.attestation(), OPERATOR, now, open.clone()).unwrap();
    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, open), Err(Error::JustificationOpen));
    run(&mut p, &w.attestation(), OPERATOR, now, pay.clone()).unwrap();
    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, pay), Err(Error::DuplicateClaim));
    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, settle.clone()), Err(Error::OutputsNotCovered));
    run(&mut p, &w.attestation(), OPERATOR, now, claim(s.change, SpendOutputUse::Change)).unwrap();
    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, settle.clone()), Err(Error::KeyImageMissing));
    let register = Instruction::RegisterChangeKeyImage {
        vault,
        tx_hash,
        index: 1,
        key_image: s.key_image,
        proof: s.key_image_proof,
    };
    run(&mut p, &w.attestation(), WATCHER, now, register).unwrap();
    // The one-call form refuses while the other is in progress.
    let claims = vec![
        OutputClaim { output: s.pay, used_for: OutputUse::Redemption(s.redemption) },
        OutputClaim {
            output: s.change,
            used_for: OutputUse::Change { key_image: s.key_image, proof: s.key_image_proof },
        },
    ];
    let whole = Instruction::JustifySpend { vault, tx: s.tx.evidence.clone(), inclusion: s.inclusion.clone(), claims };
    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, whole.clone()), Err(Error::JustificationOpen));
    run(&mut p, &w.attestation(), OPERATOR, now, settle.clone()).unwrap();
    assert_eq!(run(&mut p, &w.attestation(), OPERATOR, now, settle), Err(Error::NoJustificationOpen));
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
