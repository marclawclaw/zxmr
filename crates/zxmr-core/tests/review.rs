//! Attacks found by a review of the whole program, each kept as a test of
//! the behaviour that stops it.

mod common;

use common::*;
use monero_lightclient::{
    sim::{SimTx, SimTxBuilder, SimWallet},
    Error as MoneroError,
};
use zxmr_core::{
    deposit_message, reserve_message, surplus_message, Change, DepositTerms, Error, MarketParams, OutputClaim,
    OutputUse, RedemptionStatus, MAX_PENDING_CHANGES,
};

const FEE: u64 = 40_000_000;

/// Bob deposits 5 XMR; Alice, with the operator, deposits 1 and lets its
/// redemption default. Returns Bob's and Alice's key images and the request.
fn default_alice(w: &mut World, to: monero_lightclient::keys::Address) -> ([u8; 32], [u8; 32], u64) {
    let vault = w.vault;
    let (_, _, bob) = w.deposit(BOB, 5 * XMR);
    let (_, _, alice) = w.deposit(ALICE, XMR);
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, to)).unwrap();
    w.advance(DAY + 1);
    w.set_price(PRICE);
    w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)).unwrap();
    (bob, alice, rid)
}

/// Pay `rid` from the output `input` of `amount`, the rest as change, and
/// justify it.
fn pay_late(
    w: &mut World,
    input: [u8; 32],
    amount: u64,
    to: monero_lightclient::keys::Address,
    rid: u64,
) -> (Result<(), Error>, SimTx, [u8; 32]) {
    let (vault, reserve) = (w.vault, w.reserve_wallet.clone());
    let spend = SimTxBuilder::new()
        .spend(input)
        .pay(to, XMR)
        .pay(reserve.address(), amount - XMR - FEE)
        .fee(FEE)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (key_image, kp) = reserve.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim { output: w.spend_proof(&spend, 1, vault), used_for: OutputUse::Change { key_image, proof: kp } },
    ];
    let r = w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims));
    (r.map(|_| ()), spend, key_image)
}

/// A defaulted redemption justifies one late payment, not one after another
/// until the reserve is empty.
#[test]
fn a_defaulted_redemption_justifies_one_spend() {
    let mut w = World::new();
    let (_, to) = w.user_address();
    let (bob, _, rid) = default_alice(&mut w, to);
    let (first, _, change) = pay_late(&mut w, bob, 5 * XMR, to, rid);
    first.unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::LateSettled { .. }));
    let (second, _, _) = pay_late(&mut w, change, 4 * XMR - FEE, to, rid);
    assert_eq!(second, Err(Error::WrongStatus));
    w.check_books();
}

/// Nor can the operator take back the XMR a default left over and then pay
/// as much late out of what backs the holders.
#[test]
fn a_late_payment_does_not_follow_a_release() {
    let mut w = World::new();
    let (_, to) = w.user_address();
    let (bob, alice, rid) = default_alice(&mut w, to);
    w.run(OPERATOR, |b, ctx, _| b.release_output(ctx, &alice)).unwrap();
    let (late, _, _) = pay_late(&mut w, bob, 5 * XMR, to, rid);
    assert_eq!(late, Err(Error::WouldUnderback));
}

/// The operator holds the reserve's view key, and could prove as a receiver
/// that anyone's payment is its own surplus, or its own deposit.
#[test]
fn an_operator_cannot_claim_a_depositors_payment() {
    let mut w = World::new();
    let vault = w.vault;
    let alice = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let own = w.run(OPERATOR2, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let (wallet, domain) = (w.reserve_wallet.clone(), w.vault_domain(vault));
    let refused = Err(Error::Monero(MoneroError::BadPaymentProof));
    let out = tx.prove_received(0, &wallet, &surplus_message(&domain, vault), &mut w.rng);
    let (ki, kp) = wallet.key_image_proof(&tx, 0, &mut w.rng);
    let surplus = w.run(OPERATOR, |b, ctx, chain| {
        b.register_surplus_output(ctx, vault, chain, &tx.evidence, &proof, &out, &ki, &kp)
    });
    assert_eq!(surplus, refused);
    let out = tx.prove_received(0, &wallet, &deposit_message(&domain, own), &mut w.rng);
    let deposit = w.run(OPERATOR2, |b, ctx, chain| b.prove_deposit(ctx, own, chain, &tx.evidence, &proof, &out));
    assert_eq!(deposit, Err(Error::Monero(MoneroError::BadPaymentProof)));
    let out = w.deposit_proof(&tx, 0, alice);
    let paid = w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, alice, chain, &tx.evidence, &proof, &out));
    assert_eq!(paid, Ok(XMR));
}

/// Holding a vault's capacity costs its part of the bond, even if a little
/// XMR is paid at the end.
#[test]
fn capacity_held_and_not_used_costs_its_bond() {
    let mut w = World::new();
    let vault = w.vault;
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 50 };
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, terms)).unwrap();
    let (alice, operator) = (w.balance(ALICE), w.balance(OPERATOR));
    let hold = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 20 * XMR, terms, 0)).unwrap();
    let bond = alice - w.balance(ALICE);
    let tx = w.pay_vault(5 * XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, hold);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, hold, chain, &tx.evidence, &proof, &out)).unwrap();
    // 15 of the 20 XMR were not paid; the fee on the 5, half their bond, is held.
    assert_eq!(w.balance(OPERATOR) - operator, bond * 3 / 4);
    assert_eq!(alice - w.balance(ALICE), bond * 3 / 4 + bond / 8);
    w.check_books();
}

/// Removing an operator is not undone by an approval proposed before.
#[test]
fn an_approval_proposed_before_does_not_undo_a_removal() {
    let mut w = World::new();
    let market = w.market;
    let approve = |who| Change::ApproveOperator { operator: acct(who) };
    let first = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, approve(OPERATOR))).unwrap();
    let other = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, approve(OPERATOR2))).unwrap();
    let pending = |w: &World| w.bridge.market(market).unwrap().pending.keys().copied().collect::<Vec<_>>();
    w.run(CURATOR, |b, ctx, _| b.remove_operator(ctx, market, acct(OPERATOR))).unwrap();
    assert_eq!(pending(&w), [other]);
    w.advance(w.params().timelock);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, first)), Err(Error::UnknownChange));
    assert!(!w.bridge.market(market).unwrap().approvals.contains(&acct(OPERATOR)));
}

/// A curator cannot grow its market's record until no instruction fits.
#[test]
fn pending_changes_are_bounded_and_never_dropped_but_by_the_curator() {
    let mut w = World::new();
    let market = w.market;
    let propose = |w: &mut World, i: usize| {
        let change = Change::ApproveOperator { operator: acct(100 + i as u8) };
        w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, change))
    };
    for i in 0..MAX_PENDING_CHANGES {
        propose(&mut w, i).unwrap();
    }
    assert_eq!(propose(&mut w, 50), Err(Error::TooManyChanges));
    // They do not expire, so time does not make room: the curator does, by cancelling one.
    w.advance(1000 * w.params().timelock);
    assert_eq!(propose(&mut w, 50), Err(Error::TooManyChanges));
    assert_eq!(w.bridge.market(market).unwrap().pending.len(), MAX_PENDING_CHANGES);
    let first = *w.bridge.market(market).unwrap().pending.keys().next().unwrap();
    w.run(CURATOR, |b, ctx, _| b.cancel_change(ctx, market, first)).unwrap();
    propose(&mut w, 50).unwrap();
    assert_eq!(w.bridge.market(market).unwrap().pending.len(), MAX_PENDING_CHANGES);
}

/// An approval is for the operator, whatever vault it has when it applies:
/// what it may issue stays bound by the cap and by its collateral.
#[test]
fn an_approval_does_not_lift_the_limits_of_another_vault() {
    let mut w = World::new();
    let market = w.market;
    let wallet = SimWallet::random(&mut w.rng);
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    let small = w
        .run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 1, wallet.address(), &sig, MIN_COLLATERAL, TERMS))
        .unwrap();
    w.approve(OPERATOR2);
    let deposit = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, small, 10 * XMR, TERMS, 0));
    assert_eq!(deposit, Err(Error::InsufficientCollateral));
}

/// A thief that makes two spends cannot lock the holders' payouts: once one
/// is slashed, the other report changes nothing.
#[test]
fn a_second_report_does_not_block_a_theft_liquidation() {
    for capped in [false, true] {
        let mut w = World::new();
        let vault = w.vault;
        let thief = SimWallet::random(&mut w.rng);
        let thefts: Vec<_> = [ALICE, BOB]
            .into_iter()
            .map(|who| {
                let (_, _, ki) = w.deposit(who, 10 * XMR);
                SimTxBuilder::new().spend(ki).pay(thief.address(), 10 * XMR - FEE).fee(FEE).build(&mut w.rng)
            })
            .collect();
        let proofs: Vec<_> = thefts.iter().map(|t| w.confirm(t)).collect();
        if capped {
            w.set_price(450_000_000);
            w.liquidate(vault, 450_000_000).unwrap();
        }
        for (t, p) in thefts.iter().zip(&proofs) {
            w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &t.evidence, p)).unwrap();
        }
        w.advance(DAY + 1);
        w.set_price(PRICE);
        w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &thefts[0].hash)).unwrap();
        w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)).unwrap();
        w.run(BOB, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)).unwrap();
        w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
        w.check_books();
    }
}

/// Nobody uses up a depositor's request with a payment of its own of less.
#[test]
fn a_strangers_dust_does_not_prove_a_deposit() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 10 * XMR, TERMS, 0)).unwrap();
    let prove = |w: &mut World, who, tx: &SimTx| {
        let (proof, out) = (w.confirm(tx), w.deposit_proof(tx, 0, id));
        w.run(who, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out))
    };
    let dust = w.pay_vault(1);
    assert_eq!(prove(&mut w, OPERATOR, &dust), Err(Error::Unauthorized));
    // Paid in full, anyone may prove it for her.
    let paid = w.pay_vault(10 * XMR);
    assert_eq!(prove(&mut w, WATCHER, &paid), Ok(10 * XMR));
}

/// The fees of earlier payments do not make a late one a theft.
#[test]
fn earlier_fees_do_not_refuse_a_late_payment() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, to) = w.user_address();
    let (_, _, bob) = w.deposit(BOB, 5 * XMR);
    w.deposit(ALICE, XMR);
    let mut input = (bob, 5 * XMR);
    for late in [false, false, false, true] {
        let rid = w.run(BOB, |b, ctx, _| b.request_redemption(ctx, vault, XMR, to)).unwrap();
        if late {
            // The redemptions before it push its deadline out a little.
            w.advance(DAY + 3600);
            w.set_price(PRICE);
            w.run(WATCHER, |b, ctx, _| b.claim_redemption_default(ctx, rid)).unwrap();
            assert_eq!(w.bridge.vault(vault).unwrap().left_over, XMR);
        }
        let (paid, _, change) = pay_late(&mut w, input.0, input.1, to, rid);
        paid.unwrap();
        input = (change, input.1 - XMR - FEE);
    }
    assert_eq!(w.bridge.vault(vault).unwrap().left_over, 0);
}

/// A depositor that could not prove its payment, while the attestation was
/// stalled or a report open, gets the time to do it before it is cancelled.
#[test]
fn a_paid_deposit_is_not_cancelled_the_moment_it_can_be_proven() {
    for reported in [false, true] {
        let mut w = World::new();
        let vault = w.vault;
        let (_, _, ki) = w.deposit(ALICE, 20 * XMR);
        let id = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
        let pay = w.pay_vault(XMR);
        let (proof, out) = (w.confirm(&pay), w.deposit_proof(&pay, 0, id));
        let p = w.params();
        w.advance(DAY + p.payment_grace - p.liquidation_delay);
        w.set_price(450_000_000);
        w.liquidate(vault, 450_000_000).unwrap();
        if reported {
            let thief = SimWallet::random(&mut w.rng);
            let theft = SimTxBuilder::new().spend(ki).pay(thief.address(), 20 * XMR - FEE).fee(FEE).build(&mut w.rng);
            let tp = w.confirm(&theft);
            w.advance(p.max_chain_lag + p.payment_grace);
            w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &tp)).unwrap();
            w.advance(p.justification_period + 1);
            w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
        } else {
            let stalled = w.now;
            w.advance(p.max_chain_lag + p.payment_grace + 3600);
            w.stalls.advance(w.now, stalled, w.now);
            w.advance(p.payment_grace + 1);
        }
        let cancel = |w: &mut World| w.run(OPERATOR, |b, ctx, _| b.cancel_deposit(ctx, id));
        assert_eq!(cancel(&mut w), Err(Error::DeadlineNotPassed));
        w.advance(p.payment_grace - 1);
        assert_eq!(cancel(&mut w), Err(Error::DeadlineNotPassed));
        w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &pay.evidence, &proof, &out)).unwrap();
        w.check_books();
    }
}

/// A change of the market's rules does not cut short the reports against a
/// vault already liquidated.
#[test]
fn a_rule_change_does_not_end_reports_early() {
    let mut w = World::new();
    let (vault, market) = (w.vault, w.market);
    w.deposit(ALICE, 20 * XMR);
    // Shorter rules, as short as `validate_for` lets them be.
    let params = MarketParams { max_chain_lag: 3600, payment_grace: 3 * 3600, removal_notice: 48 * 3600, ..w.params() };
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(params))).unwrap();
    w.advance(w.params().timelock);
    w.set_price(450_000_000);
    w.liquidate(vault, 450_000_000).unwrap();
    w.run(CURATOR, |b, ctx, _| b.execute(ctx, market, id)).unwrap();
    // Past the new rules' wait (4 hours), within the old (8): the old hold.
    w.advance(5 * 3600);
    let paid = w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, XMR));
    assert_eq!(paid, Err(Error::DeadlineNotPassed));
}
