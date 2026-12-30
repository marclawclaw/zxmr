//! Attacks and accounting defects found in review, each kept as a test of
//! the behaviour that stops it.

mod common;

use common::*;
use monero_lightclient::{
    sim::{SimTx, SimTxBuilder, SimWallet},
    Error as MoneroError,
};
use zxmr_core::{Change, DepositTerms, Error, HandoverStatus, LiquidationReason, MarketParams, OutputClaim, OutputUse};

const FEE: u64 = 40_000_000;

/// An honest handover payment stays justified when the acceptor is
/// liquidated before the payer justifies it. The obligations follow the XMR
/// into the acceptor's liquidation, which counted them.
#[test]
fn a_handover_paid_to_a_vault_liquidated_since_is_still_justified() {
    let mut w = World::new();
    let old = w.vault;
    let (new, wallet2) = w.second_vault();
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    w.deposit_at(new, &wallet2, BOB, 20 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    let spend = SimTxBuilder::new().spend(ki).pay(wallet2.address(), 2 * XMR).fee(FEE).build(&mut w.rng);
    let proof = w.confirm(&spend);

    // XMR rises 40%: the new vault falls below 120%, the old one does not.
    w.set_price(420_000_000);
    w.liquidate(new, 420_000_000).unwrap();
    let l = *w.bridge.vault(new).unwrap().liquidation().unwrap();
    assert_eq!(l.obligations, u128::from(22 * XMR), "the accepted handover is counted");

    let claims = [OutputClaim { output: w.spend_proof(&spend, 0, old), used_for: OutputUse::Handover(h) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, old, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.handover(h).unwrap().status, HandoverStatus::Stranded { .. }));
    assert_eq!(w.bridge.vault(old).unwrap().issued, 0);
    assert_eq!(w.bridge.vault(new).unwrap().issued, 22 * XMR);
    w.check_books();
    w.await_payouts();
    // Alice's zXMR is settled from the new vault's collateral like Bob's.
    let alice = w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, new, 2 * XMR)).unwrap();
    let bob = w.run(BOB, |b, ctx, _| b.redeem_liquidated(ctx, new, 20 * XMR)).unwrap();
    assert_eq!(alice * 10, bob);
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, new)).unwrap();
    w.check_books();
}

/// The same when it is the payer that is liquidated, by a price move: holders
/// cannot burn what it set aside, so the payment is still justified after
/// their payouts, and the accepting vault owes it.
#[test]
fn a_handover_paid_by_a_vault_liquidated_since_is_still_justified() {
    let mut w = World::new();
    let old = w.vault;
    let (new, wallet2) = w.second_vault();
    let (_, _, ki) = w.deposit(ALICE, 22 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    let own = w.reserve_wallet.clone();
    let change = 20 * XMR - FEE;
    let tx =
        SimTxBuilder::new().spend(ki).pay(wallet2.address(), 2 * XMR).change(&own, change).fee(FEE).build(&mut w.rng);
    let p = w.confirm(&tx);
    w.set_price(450_000_000);
    w.liquidate(old, 450_000_000).unwrap();
    w.await_payouts();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, old, 20 * XMR + 1)), Err(Error::ExceedsIssued));
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, old, 20 * XMR)).unwrap();
    let (key_image, proof) = own.key_image_proof(&tx, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&tx, 0, old), used_for: OutputUse::Handover(h) },
        OutputClaim { output: w.spend_proof(&tx, 1, old), used_for: OutputUse::Change { key_image, proof } },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, old, chain, &tx.evidence, &p, &claims)).unwrap();
    let vault = |v| w.bridge.vault(v).unwrap();
    assert_eq!((vault(old).issued, vault(old).handing_over, vault(new).issued), (0, 0, 2 * XMR));
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, old)).unwrap();
    w.check_books();
}

/// A handover never paid does not hold up a liquidated payer's holders:
/// anyone cancels it at once, and they burn the rest.
#[test]
fn an_unpaid_handover_does_not_block_a_liquidated_payers_holders() {
    let mut w = World::new();
    let old = w.vault;
    let (new, _) = w.second_vault();
    w.deposit(ALICE, 22 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    w.set_price(450_000_000);
    w.liquidate(old, 450_000_000).unwrap();
    w.await_payouts();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, old, 22 * XMR)), Err(Error::ExceedsIssued));
    w.run(ALICE, |b, ctx, _| b.cancel_handover(ctx, h)).unwrap();
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, old, 22 * XMR)).unwrap();
    w.check_books();
}

/// If the handover is cancelled instead, the liquidated acceptor's holders
/// share its collateral without it.
#[test]
fn a_cancelled_handover_leaves_the_acceptors_liquidation() {
    let mut w = World::new();
    let old = w.vault;
    let (new, wallet2) = w.second_vault();
    w.deposit(ALICE, 2 * XMR);
    w.deposit_at(new, &wallet2, BOB, 20 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    w.set_price(420_000_000);
    w.liquidate(new, 420_000_000).unwrap();
    // The old operator need not pay a liquidated vault: it cancels at once,
    // and keeps the bond.
    let operator = w.balance(OPERATOR);
    w.run(OPERATOR, |b, ctx, _| b.cancel_handover(ctx, h)).unwrap();
    assert_eq!(w.balance(OPERATOR) - operator, 100_000_000);
    assert_eq!(w.bridge.vault(new).unwrap().liquidation().unwrap().obligations, u128::from(20 * XMR));
    assert_eq!(w.bridge.vault(old).unwrap().issued, 2 * XMR);
    w.check_books();
}

/// Deposit requests nobody paid neither trigger a liquidation nor dilute it.
#[test]
fn unpaid_deposit_requests_do_not_count_in_a_liquidation() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 10 * XMR);
    let bob = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, 12 * XMR, TERMS, 0)).unwrap();
    // XMR doubles: 10,000 units back Alice's 10 XMR (6,000 units) at 167%.
    w.set_price(600_000_000);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)), Ok(false));
    // At 900 units per XMR it is below 120%: the liquidation counts Alice only.
    w.set_price(900_000_000);
    w.liquidate(vault, 900_000_000).unwrap();
    let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
    assert_eq!(l.obligations, u128::from(10 * XMR));
    w.await_payouts();
    // At the cap, 990 units per XMR; the rest goes back to the operator.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)), Ok(9_900_000_000));
    w.advance(DAY + w.params().payment_grace + 1);
    w.run(WATCHER, |b, ctx, _| b.cancel_deposit(ctx, bob)).unwrap();
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    w.check_books();
}

/// A thief cannot dilute its slash with a request it never pays.
#[test]
fn a_thief_cannot_dilute_its_slash_with_an_unpaid_request() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let thief = SimWallet::random(&mut w.rng);
    let theft = SimTxBuilder::new().spend(ki).pay(thief.address(), 2 * XMR - FEE).fee(FEE).build(&mut w.rng);
    let tp = w.confirm(&theft);
    w.run(OPERATOR, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &tp)).unwrap();
    w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, 20 * XMR, TERMS, 0)).unwrap();
    w.advance(DAY + 1);
    w.set_price(PRICE);
    w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
    // Alice's 2 XMR get all that is left after the reporter's 5%.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 2 * XMR)), Ok(9_500_000_000));
    w.check_books();
}

/// What is left below the minimum amount can still be redeemed, so a
/// leaving vault can close.
#[test]
fn dust_below_the_minimum_can_be_redeemed() {
    let mut w = World::new();
    let vault = w.vault;
    let min = w.params().min_amount;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 2 * XMR - min / 2, addr)).unwrap();
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(addr, 2 * XMR - min / 2)
        .pay(w.reserve_wallet.address(), min / 2 - FEE)
        .fee(FEE)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (cki, cproof) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 1, vault),
            used_for: OutputUse::Change { key_image: cki, proof: cproof },
        },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert_eq!(w.bridge.vault(vault).unwrap().issued, min / 2);
    let (_, addr2) = w.user_address();
    // Only all of it: no new dust.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, min / 4, addr2)), Err(Error::AmountTooSmall));
    w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, min / 2, addr2)).unwrap();
}

/// A capped liquidation does not let a thief escape its slash: its payouts
/// wait for the open spend report, and the slash turns it into a theft
/// liquidation with no cap.
#[test]
fn an_open_theft_report_turns_a_capped_liquidation_into_a_slash() {
    let mut w = World::new();
    let (vault, market) = (w.vault, w.market);
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    w.run(CURATOR, |b, ctx, _| b.remove_operator(ctx, market, acct(OPERATOR))).unwrap();
    w.advance(w.params().removal_notice - DAY / 2);
    let thief = SimWallet::random(&mut w.rng);
    let theft = SimTxBuilder::new().spend(ki).pay(thief.address(), 2 * XMR - FEE).fee(FEE).build(&mut w.rng);
    let proof = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
    w.advance(DAY / 2 + 1);
    w.set_price(PRICE);
    w.settle_exit(vault);
    // Approved again meanwhile: the slash takes that away.
    w.approve(OPERATOR);
    assert!(w.bridge.market(market).unwrap().approvals.contains(&acct(OPERATOR)));
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 2 * XMR)), Err(Error::OpenChallenge));
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)), Err(Error::ObligationsOutstanding));
    w.advance(DAY);
    w.set_price(PRICE);
    let watcher = w.balance(WATCHER);
    w.run(OPERATOR, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
    let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
    assert!(matches!(l.reason, LiquidationReason::Theft { .. }));
    assert_eq!((l.cap_per_xmr, l.reporter), (None, Some(acct(WATCHER))));
    assert!(!w.bridge.market(market).unwrap().approvals.contains(&acct(OPERATOR)));
    assert_eq!(w.balance(WATCHER) - watcher, COLLATERAL / 20);
    // Alice gets all the rest: 9,500 units for 2 XMR.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 2 * XMR)), Ok(COLLATERAL - COLLATERAL / 20));
    w.check_books();
}

/// A swept vault is finished: its operator may open another vault in the
/// market, and its reserve's spend key is free again.
#[test]
fn a_swept_vault_is_finished() {
    let mut w = World::new();
    let (vault, market) = (w.vault, w.market);
    w.deposit(ALICE, 20 * XMR);
    w.set_price(450_000_000);
    w.liquidate(vault, 450_000_000).unwrap();
    w.await_payouts();
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 20 * XMR)).unwrap();
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)), Err(Error::WrongStatus));
    assert!(w.bridge.vault(vault).unwrap().liquidation().unwrap().swept);
    w.check_books();

    // The old reserve, now under the second operator.
    let address = w.reserve_wallet.address();
    let sig = w.reserve_wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
    // A new reserve for the first operator.
    let (wallet, fresh) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR)).as_bytes(), &mut w.rng);
    w.run(OPERATOR, |b, ctx, _| b.register_vault(ctx, market, 0, fresh, &sig, COLLATERAL, TERMS)).unwrap();
}

/// A handover paid within its period can still be justified while it
/// confirms: nobody may cancel it until `payment_grace` after the deadline.
#[test]
fn a_handover_payment_confirming_after_the_deadline_is_justified() {
    let mut w = World::new();
    let old = w.vault;
    let (new, wallet2) = w.second_vault();
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    w.advance(w.params().handover_period - 60);
    let spend = SimTxBuilder::new().spend(ki).pay(wallet2.address(), 2 * XMR).fee(FEE).build(&mut w.rng);
    w.advance(3600);
    w.set_price(PRICE);
    assert_eq!(w.run(OPERATOR2, |b, ctx, _| b.cancel_handover(ctx, h)), Err(Error::DeadlineNotPassed));
    let proof = w.confirm(&spend);
    let claims = [OutputClaim { output: w.spend_proof(&spend, 0, old), used_for: OutputUse::Handover(h) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, old, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.handover(h).unwrap().status, HandoverStatus::Paid { .. }));
    w.check_books();
}

/// A spend with a non-zero `unlock_time` is still a spend: it can be reported.
#[test]
fn a_timelocked_theft_can_be_reported() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let thief = SimWallet::random(&mut w.rng);
    let theft =
        SimTxBuilder::new().spend(ki).pay(thief.address(), 2 * XMR - FEE).fee(FEE).unlock_time(1).build(&mut w.rng);
    let proof = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
    assert_eq!(
        w.run(OPERATOR, |b, ctx, _| b.withdraw_collateral(ctx, vault, COLLATERAL - 900_000_000)),
        Err(Error::OpenChallenge)
    );
    // A timelocked payment pays nobody now, so it proves no deposit.
    let d = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = SimTxBuilder::new()
        .spend(monero_lightclient::sim::random_key_image(&mut w.rng))
        .pay(w.reserve_wallet.address(), XMR)
        .unlock_time(1)
        .build(&mut w.rng);
    let p = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, d);
    assert_eq!(
        w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, d, chain, &tx.evidence, &p, &out)),
        Err(Error::Monero(MoneroError::Timelocked))
    );
}

/// An output already spent by a justified transaction cannot then be
/// registered as held.
#[test]
fn an_output_spent_by_a_justified_transaction_cannot_be_registered() {
    let mut w = World::new();
    let vault = w.vault;
    let min = w.params().min_amount;
    w.deposit(OPERATOR, XMR);
    let own = SimWallet::random(&mut w.rng);
    let rid = w.run(OPERATOR, |b, ctx, _| b.request_redemption(ctx, vault, min, own.address())).unwrap();
    let d = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, 10 * XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(10 * XMR);
    let p = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, d);
    w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, d, chain, &tx.evidence, &p, &out)).unwrap();
    let (ki, kp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);

    let loot = SimWallet::random(&mut w.rng);
    let sweep = SimTxBuilder::new()
        .spend(ki)
        .pay(own.address(), min)
        .pay(loot.address(), 10 * XMR - min - FEE)
        .fee(FEE)
        .build(&mut w.rng);
    let sp = w.confirm(&sweep);
    let claims = [OutputClaim { output: w.spend_proof(&sweep, 0, vault), used_for: OutputUse::Redemption(rid) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &sweep.evidence, &sp, &claims)).unwrap();
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, d, &ki, &kp)), Err(Error::KeyImageSpent));
    assert!(w.bridge.registered_output(&ki).is_none());
    assert_eq!(w.zxmr(BOB), 0);
}

/// A key image spent by a reported transaction cannot be registered either.
#[test]
fn an_output_spent_by_a_reported_transaction_cannot_be_registered() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, XMR);
    let d = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, 10 * XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(10 * XMR);
    let p = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, d);
    w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, d, chain, &tx.evidence, &p, &out)).unwrap();
    let (ki, kp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    // A spend of a live output and of Bob's, reported for the live one.
    let (_, _, ki_alice) = w.deposit(ALICE, XMR);
    let loot = SimWallet::random(&mut w.rng);
    let theft =
        SimTxBuilder::new().spend(ki_alice).spend(ki).pay(loot.address(), 11 * XMR - FEE).fee(FEE).build(&mut w.rng);
    let tp = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &tp)).unwrap();
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, d, &ki, &kp)), Err(Error::KeyImageSpent));
}

/// A vault with a spend report open cannot accept a handover, so it cannot
/// take the XMR and then get itself slashed.
#[test]
fn a_vault_with_an_open_report_cannot_accept_a_handover() {
    let mut w = World::new();
    let old = w.vault;
    let (new, wallet2) = w.second_vault();
    w.deposit(ALICE, 2 * XMR);
    let min = w.params().min_amount;
    let (_, _, ki_own) = w.deposit_at(new, &wallet2, OPERATOR2, min);
    let back = SimWallet::random(&mut w.rng);
    let theft = SimTxBuilder::new().spend(ki_own).pay(back.address(), min - FEE).fee(FEE).build(&mut w.rng);
    let tp = w.confirm(&theft);
    w.run(OPERATOR2, |b, ctx, chain| b.report_spend(ctx, new, chain, &theft.evidence, &tp)).unwrap();
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    assert_eq!(w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)), Err(Error::OpenChallenge));
}

/// A removed operator settles at the price, with no penalty, before its
/// deadline: a curator holding zXMR gains nothing by removing it.
#[test]
fn a_removed_operator_settles_without_penalty() {
    let mut w = World::new();
    let (vault, market) = (w.vault, w.market);
    w.deposit(CURATOR, 10 * XMR);
    w.run(CURATOR, |b, ctx, _| b.remove_operator(ctx, market, acct(OPERATOR))).unwrap();
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.announce_settlement(ctx, vault)), Err(Error::Unauthorized));
    w.settle_exit(vault);
    assert_eq!(w.bridge.vault(vault).unwrap().liquidation().unwrap().reason, LiquidationReason::Settled);
    w.await_payouts();
    // 10 XMR worth 3,000 units are paid 3,000.
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)), Ok(3_000_000_000));
    let operator = w.balance(OPERATOR);
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    assert_eq!(w.balance(OPERATOR) - operator, COLLATERAL - 3_000_000_000);
    w.check_books();
}

/// An operator commits to settling before the price is known, cannot take it
/// back, and cannot hold out for a better one: anyone settles at the first
/// price that counts.
#[test]
fn an_operator_does_not_pick_the_price_it_settles_at() {
    let mut w = World::new();
    let vault = w.vault;
    let hour = 30 * 120;
    w.deposit(ALICE, 2 * XMR);
    let announce = |w: &mut World| w.run(OPERATOR, |b, ctx, _| b.announce_settlement(ctx, vault));
    let settle = |w: &mut World, who| w.run(who, |b, ctx, _| b.settle_exit(ctx, vault));
    assert_eq!(announce(&mut w), Err(Error::WrongStatus));
    w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
    assert_eq!(settle(&mut w, OPERATOR), Err(Error::WrongStatus), "not announced");
    announce(&mut w).unwrap();
    assert_eq!(announce(&mut w), Err(Error::WrongStatus));
    // A price the operator could have known, its clock trailing an hour.
    w.advance(hour);
    w.set_price(PRICE / 2);
    assert_eq!(settle(&mut w, OPERATOR), Err(Error::StalePrice));
    w.advance(1);
    assert_eq!(settle(&mut w, OPERATOR), Err(Error::StalePrice));
    // XMR rallied: the operator would wait, Alice does not.
    w.set_price(2 * PRICE);
    settle(&mut w, ALICE).unwrap();
    assert_eq!(w.bridge.vault(vault).unwrap().liquidation().unwrap().cap_per_xmr, Some(2 * PRICE));
    w.await_payouts();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 2 * XMR)), Ok(4 * PRICE));
    w.check_books();
}

/// An announced settlement outlasts the exit's deadline: a feed that is
/// late does not cost the operator the removal penalty.
#[test]
fn an_announced_settlement_is_not_liquidated_at_the_deadline() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 2 * XMR);
    w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
    w.advance(w.params().removal_notice);
    w.run(OPERATOR, |b, ctx, _| b.announce_settlement(ctx, vault)).unwrap();
    w.advance(30 * 120 + 1);
    w.set_price(PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_exited(ctx, vault)), Err(Error::WrongStatus));
    w.run(WATCHER, |b, ctx, _| b.settle_exit(ctx, vault)).unwrap();
    w.check_books();
}

/// Have the operator leave and settle at once, and return what it stole: a
/// spend of Alice's 2 XMR that was not yet on the attested chain.
fn steal_and_settle(w: &mut World) -> SimTx {
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let thief = SimWallet::random(&mut w.rng);
    let theft = SimTxBuilder::new().spend(ki).pay(thief.address(), 2 * XMR - FEE).fee(FEE).build(&mut w.rng);
    w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
    w.settle_exit(vault);
    theft
}

/// Issue #4: an operator that steals its reserve and settles its exit before
/// the spend has its confirmations is reported all the same, and slashed.
#[test]
fn a_theft_settled_before_it_can_be_reported_is_still_slashed() {
    let mut w = World::new();
    let vault = w.vault;
    let theft = steal_and_settle(&mut w);
    // Nothing is paid out while the spend may still turn up.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, XMR)), Err(Error::DeadlineNotPassed));
    w.advance(w.params().max_chain_lag + w.params().payment_grace);
    let proof = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
    w.advance(1);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, XMR)), Err(Error::OpenChallenge));
    w.advance(DAY);
    w.set_price(PRICE);
    let watcher = w.balance(WATCHER);
    w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
    assert_eq!(w.balance(WATCHER) - watcher, COLLATERAL / 20);
    // A theft liquidation pays at once, with all the collateral.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 2 * XMR)), Ok(COLLATERAL - COLLATERAL / 20));
    let operator = w.balance(OPERATOR);
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    assert_eq!(w.balance(OPERATOR), operator, "the thief gets nothing back");
    w.check_books();
}

/// The other capped liquidations are no way out either.
#[test]
fn a_theft_before_any_capped_liquidation_is_still_slashed() {
    for expired in [false, true] {
        let mut w = World::new();
        let vault = w.vault;
        let (_, _, ki) = w.deposit(ALICE, 20 * XMR);
        let thief = SimWallet::random(&mut w.rng);
        let theft = SimTxBuilder::new().spend(ki).pay(thief.address(), 20 * XMR - FEE).fee(FEE).build(&mut w.rng);
        if expired {
            w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
            w.advance(w.params().removal_notice + 1);
            w.set_price(PRICE);
            w.run(OPERATOR, |b, ctx, _| b.liquidate_exited(ctx, vault)).unwrap();
        } else {
            w.set_price(450_000_000);
            w.liquidate(vault, 450_000_000).unwrap();
        }
        let proof = w.confirm(&theft);
        w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
        w.advance(DAY + 1);
        w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
        let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
        assert!(matches!(l.reason, LiquidationReason::Theft { .. }));
        assert_eq!(l.cap_per_xmr, None);
        w.check_books();
    }
}

/// Once the reports are over, the reserve is the operator's: spending it is
/// no theft, and nothing reopens them, be it a stall or a caller's old clock.
#[test]
fn a_settled_operator_may_spend_its_reserve_once_reports_are_over() {
    let mut w = World::new();
    let vault = w.vault;
    let spend = steal_and_settle(&mut w);
    let settled = w.now;
    w.await_payouts();
    let proof = w.confirm(&spend);
    let report =
        |w: &mut World| w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &spend.evidence, &proof));
    assert_eq!(report(&mut w), Err(Error::VaultNotActive));
    // The attestation stalls for a day after that, then catches up.
    let before = w.now;
    w.advance(DAY);
    w.monero_tip = Some(before);
    assert_eq!(report(&mut w), Err(Error::VaultNotActive));
    w.stalls.advance(w.now, before, w.now);
    w.monero_tip = None;
    assert_eq!(report(&mut w), Err(Error::VaultNotActive));
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, XMR)).unwrap();
    // A reporter whose time trails cannot report after a payout.
    w.now = settled + 1;
    assert_eq!(report(&mut w), Err(Error::VaultNotActive));
    w.check_books();
}

/// An attestation behind when the reports should end keeps them open until
/// it has caught up, and payouts closed; a dead one does not for good.
#[test]
fn a_stalled_attestation_keeps_reports_open() {
    let redeem = |w: &mut World, vault| w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, XMR));
    for dead in [false, true] {
        let mut w = World::new();
        let vault = w.vault;
        let theft = steal_and_settle(&mut w);
        let stalled = w.now;
        w.monero_tip = Some(stalled);
        w.await_payouts();
        assert_eq!(redeem(&mut w, vault), Err(Error::DeadlineNotPassed));
        if dead {
            w.advance(w.params().removal_notice - 1);
            assert_eq!(redeem(&mut w, vault), Err(Error::DeadlineNotPassed));
            w.advance(1);
            redeem(&mut w, vault).unwrap();
            w.check_books();
            continue;
        }
        w.stalls.advance(w.now, stalled, w.now);
        w.monero_tip = None;
        w.advance(w.params().payment_grace);
        assert_eq!(redeem(&mut w, vault), Err(Error::DeadlineNotPassed));
        let proof = w.confirm(&theft);
        w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
    }
}

/// Headers that come every hour are no stall: they do not delay payouts.
#[test]
fn ordinary_gaps_between_headers_do_not_delay_payouts() {
    let mut w = World::new();
    let vault = w.vault;
    steal_and_settle(&mut w);
    w.advance(w.params().max_chain_lag + w.params().payment_grace);
    w.stalls.advance(w.now, w.now - w.params().max_chain_lag, w.now);
    w.advance(1);
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, XMR)).unwrap();
}

/// A depositor that paid a vault liquidated since is not cancelled while
/// it cannot prove its payment yet.
#[test]
fn a_paid_deposit_outlives_the_wait_for_payouts() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 20 * XMR);
    let id = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let pay = w.pay_vault(XMR);
    // Liquidated just before the request may be cancelled.
    w.advance(DAY + w.params().payment_grace - w.params().liquidation_delay);
    w.set_price(450_000_000);
    w.liquidate(vault, 450_000_000).unwrap();
    let proof = w.confirm(&pay);
    let out = w.deposit_proof(&pay, 0, id);
    w.advance(1);
    let prove =
        |w: &mut World| w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &pay.evidence, &proof, &out));
    assert_eq!(prove(&mut w), Err(Error::DeadlineNotPassed));
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.cancel_deposit(ctx, id)), Err(Error::DeadlineNotPassed));
    w.await_payouts();
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.cancel_deposit(ctx, id)), Err(Error::DeadlineNotPassed));
    prove(&mut w).unwrap();
    w.check_books();
}

/// Nobody can claim a reserve address without its spend key.
#[test]
fn a_reserve_address_cannot_be_squatted() {
    let mut w = World::new();
    let mut p = test_params();
    p.min_stake_bps = 0;
    let timelock = p.timelock;
    let squat = w.run(BOB, |b, ctx, c| b.open_market(ctx, source(c), p, vec![spec(TOKEN, BOB)], 0, 0)).unwrap();
    let id = w.run(BOB, |b, ctx, _| b.propose(ctx, squat, Change::ApproveOperator { operator: acct(BOB) })).unwrap();
    w.advance(timelock);
    w.run(BOB, |b, ctx, _| b.execute(ctx, squat, id)).unwrap();
    let victim = SimWallet::random(&mut w.rng);
    let address = victim.address();
    // A signature by another wallet, or by the owner for someone else.
    let other = SimWallet::random(&mut w.rng);
    let forged = other.sign(reserve_message(&w.domain(squat), &acct(BOB)).as_bytes(), &mut w.rng);
    let replayed = victim.sign(reserve_message(&w.domain(w.market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    for sig in [forged, replayed] {
        assert_eq!(
            w.run(BOB, |b, ctx, _| b.register_vault(
                ctx,
                squat,
                0,
                address,
                &sig,
                MIN_COLLATERAL,
                DepositTerms::default()
            )),
            Err(Error::Monero(MoneroError::BadSignature))
        );
    }
    let market = w.market;
    w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 0, address, &replayed, COLLATERAL, TERMS)).unwrap();
}

/// A handover request sets nothing aside: redemptions go on until another
/// vault accepts it.
#[test]
fn a_handover_request_does_not_freeze_redemptions() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 2 * XMR);
    w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, vault, 2 * XMR)).unwrap();
    let (_, addr) = w.user_address();
    w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
}

/// Whoever liquidates cannot skip the first-loss stake by picking a moment
/// when the stake token's price is stale.
#[test]
fn a_stale_stake_price_blocks_a_liquidation_with_a_shortfall() {
    let mut w = World::new();
    let market = w.market;
    let (wallet, address) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    let v2 = w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 1, address, &sig, COLLATERAL, TERMS)).unwrap();
    w.deposit_at(v2, &wallet, ALICE, 30 * XMR);
    w.advance(w.params().max_price_age + 1);
    w.post(FEED2, TOKEN2, 3 * PRICE / 2);
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.flag_undercollateralized(ctx, v2)), Ok(true));
    w.advance(w.params().liquidation_delay);
    w.post(FEED2, TOKEN2, 3 * PRICE / 2);
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.liquidate_undercollateralized(ctx, v2)), Err(Error::StalePrice));
    w.post(FEED, TOKEN, PRICE);
    w.run(CURATOR, |b, ctx, _| b.liquidate_undercollateralized(ctx, v2)).unwrap();
    assert_eq!(w.bridge.vault(v2).unwrap().liquidation().unwrap().stake_drawn, STAKE);
    w.check_books();
}

/// A slash goes ahead with a stale stake price; the stake is drawn later.
#[test]
fn a_slash_with_a_stale_stake_price_draws_the_stake_later() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 20 * XMR);
    let thief = SimWallet::random(&mut w.rng);
    let theft = SimTxBuilder::new().spend(ki).pay(thief.address(), 20 * XMR - FEE).fee(FEE).build(&mut w.rng);
    let tp = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &tp)).unwrap();
    w.advance(w.params().justification_period + 1);
    w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
    let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
    assert!(l.stake_pending);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.draw_stake(ctx, vault)), Err(Error::StalePrice));
    // 20 XMR at 600 units are owed 12,000 against 9,500: the whole stake.
    w.set_price(2 * PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.draw_stake(ctx, vault)), Ok(STAKE));
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.draw_stake(ctx, vault)), Err(Error::WrongStatus));
    let alice = w.balance(ALICE);
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 20 * XMR)).unwrap();
    assert_eq!(w.balance(ALICE) - alice, 9_500_000_000 + STAKE);
    w.check_books();
}

/// A pending change does not expire: it executes however long after it is due, and until then
/// the curator may still cancel it.
#[test]
fn a_pending_change_does_not_expire() {
    let mut w = World::new();
    let market = w.market;
    let propose = |w: &mut World, who: u8| {
        w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::ApproveOperator { operator: acct(who) })).unwrap()
    };
    let (late, cancelled) = (propose(&mut w, BOB), propose(&mut w, ALICE));
    let timelock = w.params().timelock;
    // Not before it is due ...
    w.advance(timelock - 1);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, late)), Err(Error::TimelockNotPassed));
    // ... and a year, and many timelocks, past it (the old rule refused it after one more timelock).
    w.advance(1 + 1000 * timelock);
    assert!(w.bridge.market(market).unwrap().pending.contains_key(&late));
    w.run(CURATOR, |b, ctx, _| b.cancel_change(ctx, market, cancelled)).unwrap();
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, cancelled)), Err(Error::UnknownChange));
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, late)).unwrap();
    assert!(w.bridge.market(market).unwrap().approvals.contains(&acct(BOB)));
    // Nothing else is left of them.
    assert!(w.bridge.market(market).unwrap().pending.is_empty());
}

/// A pending replacement of the parameters carries the whole parameters as they were: it cannot
/// undo an immediate `raise_min_stake`, so it is refused as stale (and may be cancelled).
#[test]
fn raising_the_minimum_stake_makes_a_pending_replacement_stale() {
    let mut w = World::new();
    let market = w.market;
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(w_params()))).unwrap();
    w.run(CURATOR, |b, ctx, _| b.raise_min_stake(ctx, market, 2_000)).unwrap();
    w.advance(w.params().timelock);
    w.set_price(PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)), Err(Error::StaleParams));
    assert_eq!(w.params().min_stake_bps, 2_000);
    // Still there, long after: stale does not mean gone. The curator cancels it and proposes again.
    w.advance(1000 * w.params().timelock);
    w.set_price(PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)), Err(Error::StaleParams));
    w.run(CURATOR, |b, ctx, _| b.cancel_change(ctx, market, id)).unwrap();
    w.timelocked(Change::SetParams(MarketParams { min_stake_bps: 2_500, ..w.params() }));
    assert_eq!(w.params().min_stake_bps, 2_500);
}

/// Another replacement executed first makes the rest stale: the first to execute wins, and nothing
/// older is applied over it later. A proposal made after it is made on its parameters, and is good.
#[test]
fn a_replacement_executed_makes_the_other_pending_ones_stale() {
    let mut w = World::new();
    let market = w.market;
    let old = MarketParams { curator_fee_bps: 10, ..w.params() };
    let newer = MarketParams { curator_fee_bps: 20, ..w.params() };
    let first = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(old))).unwrap();
    let second = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(newer))).unwrap();
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, second)).unwrap();
    assert_eq!(w.params().curator_fee_bps, 20);
    // The older proposal cannot come back over it, now or later.
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, first)), Err(Error::StaleParams));
    w.advance(1000 * w.params().timelock);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, first)), Err(Error::StaleParams));
    assert_eq!(w.params().curator_fee_bps, 20);
    // Cancelling the stale one still works.
    w.run(CURATOR, |b, ctx, _| b.cancel_change(ctx, market, first)).unwrap();
    // A proposal made on the new parameters executes.
    w.timelocked(Change::SetParams(MarketParams { curator_fee_bps: 30, ..w.params() }));
    assert_eq!(w.params().curator_fee_bps, 30);
}

/// An older proposal for a token's feed or minimum cannot come back over a newer one executed.
#[test]
fn an_older_feed_or_minimum_does_not_overwrite_a_newer_one() {
    let mut w = World::new();
    let market = w.market;
    let feed = |f: u8| Change::SetFeed { index: 0, feed: acct(f), feed_program: acct(FEED_PROGRAM) };
    let min = |amount| Change::SetMinCollateral { index: 0, amount };
    let (feed1, min1) = (feed(70), min(MIN_COLLATERAL + 1));
    let p = |w: &mut World, c: Change| w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, c)).unwrap();
    let (old_feed, old_min) = (p(&mut w, feed1), p(&mut w, min1));
    let (new_feed, new_min) = (p(&mut w, feed(71)), p(&mut w, min(MIN_COLLATERAL + 2)));
    // Another token's change does not touch these.
    let other = p(&mut w, Change::SetMinCollateral { index: 1, amount: 5 });
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, new_feed)).unwrap();
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, new_min)).unwrap();
    let m = w.bridge.market(market).unwrap();
    assert_eq!(m.collaterals[0].spec.feed, acct(71));
    assert_eq!(m.collaterals[0].spec.min_collateral, MIN_COLLATERAL + 2);
    // The older ones went with the newer ones' execution: nothing of them can be executed.
    assert!(!m.pending.contains_key(&old_feed) && !m.pending.contains_key(&old_min));
    assert!(m.pending.contains_key(&other));
    w.advance(1000 * w.params().timelock);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, old_feed)), Err(Error::UnknownChange));
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, old_min)), Err(Error::UnknownChange));
    // In their own order, newer last, both apply as they used to.
    let (a, b2) = (p(&mut w, feed(72)), p(&mut w, feed(73)));
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, a)).unwrap();
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, b2)).unwrap();
    assert_eq!(w.bridge.market(market).unwrap().collaterals[0].spec.feed, acct(73));
}

fn w_params() -> MarketParams {
    MarketParams { min_stake_bps: 500, ..test_params() }
}

/// A redemption to a single subaddress publishes `R = rD`, so the reserve's
/// change can only be proven with the reserve's view key. The operator can
/// still justify the spend.
#[test]
fn a_redemption_to_a_subaddress_can_be_justified() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let alice = SimWallet::random(&mut w.rng);
    let sub = subaddress(&alice);
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, sub)).unwrap();
    let reserve = w.reserve_wallet.clone();
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(sub, XMR)
        .change(&reserve, XMR - FEE)
        .fee(FEE)
        .subaddress_main_key()
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    let message = zxmr_core::spend_message(&w.vault_domain(vault), vault, &spend.hash);
    let (cki, cproof) = reserve.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: spend.prove_received(1, &reserve, &message, &mut w.rng),
            used_for: OutputUse::Change { key_image: cki, proof: cproof },
        },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert_eq!(w.bridge.vault(vault).unwrap().held, XMR - FEE);
    w.check_books();
}

/// A subaddress-shaped address of `wallet`: spend key `D = (b + m)G` and view
/// key `aD`, as a real subaddress has, for some `m`.
fn subaddress(wallet: &SimWallet) -> monero_lightclient::keys::Address {
    use curve25519_dalek::{EdwardsPoint, Scalar};
    let spend = EdwardsPoint::mul_base(&(wallet.spend_secret + Scalar::from(7u64)));
    let view = wallet.view_secret * spend;
    monero_lightclient::keys::Address {
        spend: spend.compress().to_bytes(),
        view: view.compress().to_bytes(),
        subaddress: true,
    }
}
