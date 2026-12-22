//! Cascading risks: failures in one place that could spread to others. Each
//! test sets up the cascade a review found and checks that it is contained.

mod common;

use common::*;
use monero_lightclient::{
    block::InclusionProof,
    sim::{SimTx, SimTxBuilder, SimWallet},
};
use zxmr_core::{
    Change, DepositStatus, Error, ExitKind, HandoverStatus, Hash, LiquidationReason, MarketParams, OutputClaim,
    OutputUse, RedemptionStatus, Time, VaultId,
};

const FEE: u64 = 40_000_000;

fn bal(w: &World, token: u8, who: u8) -> u128 {
    w.ledger.collateral_of(&acct(token), &acct(who))
}

/// A vault of `OPERATOR2` posting `TOKEN2` (index 1), priced at half of `PRICE`.
fn token2_vault(w: &mut World) -> (VaultId, SimWallet) {
    let market = w.market;
    let (wallet, address) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    let v = w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 1, address, &sig, COLLATERAL, TERMS)).unwrap();
    (v, wallet)
}

fn price(w: &mut World, index: u16, p: u128) {
    let (feed, token) = if index == 0 { (FEED, TOKEN) } else { (FEED2, TOKEN2) };
    w.post(feed, token, p);
}

/// Flag `vault`, wait out the delay, set `TOKEN` at `PRICE` and token
/// `index` at `p`, and liquidate.
fn liquidate_at(w: &mut World, vault: VaultId, index: u16, p: u128) {
    price(w, index, p);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)), Ok(true));
    w.advance(w.params().liquidation_delay);
    price(w, 0, PRICE);
    price(w, index, p);
    w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)).unwrap();
}

/// Mine `tx` with only `n` blocks on top: the relay stalls short of the
/// confirmations.
fn mine_stalled(w: &mut World, tx: &SimTx, n: u64) {
    w.chain.mine(&[tx.hash]);
    w.chain.mine_empty(n);
}

/// The light client's tip is now at LEZ time `tip`: tell the bridge, as the
/// program does when a header is submitted.
fn relay(w: &mut World, tip: Time) {
    let before = w.monero_tip.expect("following a light client");
    w.monero_tip = Some(tip);
    w.stalls.advance(w.now, before, tip);
}

/// The operator moves output `ki` (worth `amount`) back to its own reserve
/// and confirms it.
fn self_spend(w: &mut World, ki: Hash, amount: u64) -> (SimTx, InclusionProof) {
    let to = w.reserve_wallet.address();
    let tx = SimTxBuilder::new().spend(ki).pay(to, amount - FEE).fee(FEE).build(&mut w.rng);
    let p = w.confirm(&tx);
    (tx, p)
}

/// Justify a self-spend, registering its change. Returns the change key image.
fn justify_self_spend(w: &mut World, tx: &SimTx, p: &InclusionProof) -> Hash {
    let vault = w.vault;
    let (kc, kp) = w.reserve_wallet.key_image_proof(tx, 0, &mut w.rng);
    let claims =
        [OutputClaim { output: w.spend_proof(tx, 0, vault), used_for: OutputUse::Change { key_image: kc, proof: kp } }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &tx.evidence, p, &claims)).unwrap();
    kc
}

// ---------------------------------------------------------------------------
// 1. A light client stall: no deadline waiting for Monero evidence runs.
// ---------------------------------------------------------------------------

/// The old vault pays a handover an hour before its deadline and the relay
/// stalls for 7 hours. The acceptor cannot cancel while the chain is behind,
/// nor for `payment_grace` after it catches up, and the payer justifies.
#[test]
fn a_stall_does_not_let_the_acceptor_cancel_a_paid_handover() {
    let mut w = World::new();
    w.monero_tip = Some(w.now);
    let old = w.vault;
    let (new, wallet2) = w.second_vault();
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    w.advance(w.params().handover_period - 3600);
    let now = w.now;
    relay(&mut w, now);
    let spend = SimTxBuilder::new().spend(ki).pay(wallet2.address(), 2 * XMR).fee(FEE).build(&mut w.rng);
    mine_stalled(&mut w, &spend, 5);
    w.advance(3600 + w.params().payment_grace + 1);
    w.set_price(PRICE);
    assert_eq!(w.run(OPERATOR2, |b, ctx, _| b.cancel_handover(ctx, h)), Err(Error::ChainBehind));

    // Relaying resumes: the deadline moves to `payment_grace` from now.
    w.chain.mine_empty(30);
    let now = w.now;
    relay(&mut w, now);
    assert_eq!(w.run(OPERATOR2, |b, ctx, _| b.cancel_handover(ctx, h)), Err(Error::DeadlineNotPassed));
    let proof = w.chain.prove(&spend.hash);
    let claims = [OutputClaim { output: w.spend_proof(&spend, 0, old), used_for: OutputUse::Handover(h) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, old, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.handover(h).unwrap().status, HandoverStatus::Paid { .. }));
    assert!(w.bridge.vault(old).unwrap().liquidation().is_none());
    w.check_books();
}

/// A redemption paid before the stall cannot default during it, and the
/// operator justifies its payment once the relay resumes.
#[test]
fn a_stall_does_not_make_operators_pay_redemptions_twice() {
    let mut w = World::new();
    w.monero_tip = Some(w.now);
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 2 * XMR, addr)).unwrap();
    w.advance(3600);
    let now = w.now;
    relay(&mut w, now);
    let spend = SimTxBuilder::new().spend(ki).pay(addr, 2 * XMR).fee(FEE).build(&mut w.rng);
    mine_stalled(&mut w, &spend, 5);
    w.advance(w.params().redemption_period);
    w.set_price(PRICE);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Err(Error::ChainBehind));
    w.chain.mine_empty(30);
    let now = w.now;
    relay(&mut w, now);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Err(Error::DeadlineNotPassed));
    let proof = w.chain.prove(&spend.hash);
    let claims = [OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::Paid { .. }));
}

/// A deposit paid before the stall cannot be cancelled during it, and is
/// proven once the relay resumes.
#[test]
fn a_stall_does_not_hand_a_paid_deposit_to_the_operator() {
    let mut w = World::new();
    w.monero_tip = Some(w.now);
    let vault = w.vault;
    let d = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, 2 * XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(2 * XMR);
    mine_stalled(&mut w, &tx, 5);
    w.advance(w.params().deposit_period + w.params().payment_grace + 1);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.cancel_deposit(ctx, d)), Err(Error::ChainBehind));
    w.chain.mine_empty(30);
    let now = w.now;
    relay(&mut w, now);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.cancel_deposit(ctx, d)), Err(Error::DeadlineNotPassed));
    let proof = w.chain.prove(&tx.hash);
    let out = w.deposit_proof(&tx, 0, d);
    w.set_price(PRICE);
    w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, d, chain, &tx.evidence, &proof, &out)).unwrap();
    assert!(matches!(w.bridge.deposit(d).unwrap().status, DepositStatus::AwaitingKeyImage { .. }));
}

/// A slash waits for the chain too: the operator's justification may be
/// stuck behind the stall.
#[test]
fn a_stall_does_not_slash() {
    let mut w = World::new();
    w.monero_tip = Some(w.now);
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (t, p) = self_spend(&mut w, ki, 2 * XMR);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &t.evidence, &p)).unwrap();
    w.advance(w.params().justification_period + 1);
    w.set_price(PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &t.hash)), Err(Error::ChainBehind));
    let now = w.now;
    relay(&mut w, now);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &t.hash)), Err(Error::DeadlineNotPassed));
    justify_self_spend(&mut w, &t, &p);
}

// ---------------------------------------------------------------------------
// 2. A curator's change cannot reach an operator who leaves.
// ---------------------------------------------------------------------------

/// The curator proposes a 100x penalty and no redemption period. The
/// operator leaves within the timelock, which freezes the rules for its
/// vault: the curator's redemption gets the old period and penalty. The
/// operator then settles what is left at the price.
#[test]
fn leaving_freezes_the_rules_against_a_timelocked_change() {
    let mut w = World::new();
    let (vault, market) = (w.vault, w.market);
    w.deposit(ALICE, 10 * XMR);
    w.deposit(CURATOR, XMR);
    let old = w.params();
    let params = MarketParams { penalty_bps: 1_000_000, redemption_period: old.redemption_period / 2, ..w.params() };
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(params))).unwrap();
    w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
    let exit = w.bridge.vault(vault).unwrap().exit.clone().unwrap();
    assert_eq!((exit.kind, exit.deadline, &exit.params), (ExitKind::Leaving, w.now + old.removal_notice, &old));

    w.advance(w.params().timelock);
    w.set_price(PRICE);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)).unwrap();
    assert_eq!(w.params().penalty_bps, 1_000_000);
    let (_, addr) = w.user_address();
    let rid = w.run(CURATOR, |b, ctx, _| b.request_redemption(ctx, vault, 4 * XMR / 10, addr)).unwrap();
    // The new, shorter period would have passed by now: the old one holds.
    w.advance(old.redemption_period / 2 + 1);
    w.set_price(PRICE);
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Err(Error::DeadlineNotPassed));
    w.advance(old.redemption_period);
    w.set_price(PRICE);
    // 0.4 XMR at 300 plus the old 10%: 132 units.
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Ok(132_000_000));

    // The operator settles the rest at the price, with no penalty.
    w.settle_exit(vault);
    w.await_payouts();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)), Ok(3_000_000_000));
    w.check_books();
}

/// A vault that has left and still owes at its deadline is liquidated with
/// the removal penalty, like a removed one.
#[test]
fn a_leaver_that_misses_its_deadline_is_liquidated() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 10 * XMR);
    w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_exited(ctx, vault)), Err(Error::DeadlineNotPassed));
    w.advance(w.params().removal_notice + 1);
    w.set_price(PRICE);
    w.run(WATCHER, |b, ctx, _| b.liquidate_exited(ctx, vault)).unwrap();
    let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
    assert_eq!((l.reason, l.cap_per_xmr), (LiquidationReason::Expired, Some(345_000_000)));
}

// ---------------------------------------------------------------------------
// 3. Self-reports cannot block a liquidation.
// ---------------------------------------------------------------------------

/// The operator keeps a self-spend reported, but the vault is liquidated
/// anyway; its payouts wait until the report is settled.
#[test]
fn an_open_report_does_not_block_a_liquidation() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki1) = w.deposit(ALICE, 10 * XMR);
    w.deposit(BOB, 10 * XMR);
    let (t1, p1) = self_spend(&mut w, ki1, 10 * XMR);
    w.run(OPERATOR, |b, ctx, chain| b.report_spend(ctx, vault, chain, &t1.evidence, &p1)).unwrap();
    // XMR +50%: 10,000 units back 9,000 owed, 111% < 120%.
    w.set_price(450_000_000);
    w.liquidate(vault, 450_000_000).unwrap();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)), Err(Error::OpenChallenge));
    justify_self_spend(&mut w, &t1, &p1);
    w.await_payouts();
    // The price then plus 10%: 495 per XMR.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)), Ok(4_950_000_000));
    w.check_books();
}

// ---------------------------------------------------------------------------
// 4. One price print cannot liquidate, nor drain the stake.
// ---------------------------------------------------------------------------

/// A single 26.7% print flags the vault but cannot liquidate it: the price
/// is back when the delay is over.
#[test]
fn one_price_print_cannot_liquidate() {
    let mut w = World::new();
    let vault = w.vault;
    // 22 XMR need 9,900 at 150%: the vault posts 10,000.
    w.deposit(ALICE, 22 * XMR);
    w.set_price(380_000_000);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)), Err(Error::NotFlagged));
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)), Ok(true));
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)), Err(Error::DeadlineNotPassed));
    w.advance(w.params().liquidation_delay);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)), Err(Error::BreachNotConfirmed));
    w.set_price(PRICE);
    assert_eq!(
        w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)),
        Err(Error::NotUndercollateralized)
    );
    // Anyone may clear the flag now.
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)), Ok(false));
    assert_eq!(w.bridge.vault(vault).unwrap().flagged_at, None);
}

/// The price that flags a vault is not the price that confirms the flag,
/// whatever `now` the flagger gave: a flagger whose clock trails the block's
/// has the flag dated before the price it used.
#[test]
fn the_price_that_flags_a_vault_does_not_confirm_the_flag() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 22 * XMR);
    w.set_price(380_000_000);
    let printed = w.now;
    // The flagger's `now` trails the print by a second.
    w.now = printed - 1;
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)), Ok(true));
    w.now = printed;
    // The flag is dated no earlier than the print it used.
    assert_eq!(w.bridge.vault(vault).unwrap().flagged_at, Some(printed));
    w.advance(w.params().liquidation_delay);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)), Err(Error::BreachNotConfirmed));
    // A print after it does.
    w.set_price(380_000_000);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)), Ok(()));
}

/// A flagged operator adds collateral and is no longer flagged; a flag that
/// nobody acted on lapses.
#[test]
fn a_flag_clears_with_collateral_and_lapses() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 22 * XMR);
    w.set_price(380_000_000);
    w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)).unwrap();
    w.run(OPERATOR, |b, ctx, _| b.add_collateral(ctx, vault, COLLATERAL)).unwrap();
    assert_eq!(w.bridge.vault(vault).unwrap().flagged_at, None);

    w.set_price(760_000_000);
    w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)).unwrap();
    w.advance(2 * w.params().liquidation_delay + 1);
    w.set_price(760_000_000);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)), Err(Error::NotFlagged));
    // Flagged again, it is liquidated once the breach lasts.
    w.liquidate(vault, 760_000_000).unwrap();
}

/// A crash of TOKEN2 liquidates its vault, which draws only its share of
/// the stake: the TOKEN vault's holders keep theirs.
#[test]
fn one_vault_cannot_drain_the_whole_stake() {
    let mut w = World::new();
    let (market, a) = (w.market, w.vault);
    let (b2, wallet2) = token2_vault(&mut w);
    w.deposit(ALICE, 10 * XMR);
    w.deposit_at(b2, &wallet2, BOB, 20 * XMR);
    // 10,000 TOKEN2 back 20 XMR worth 30,000 TOKEN2.
    liquidate_at(&mut w, b2, 1, 1_500_000_000);
    // 20 of the 30 XMR owed in the market: two thirds of the stake.
    let drawn = w.bridge.vault(b2).unwrap().liquidation().unwrap().stake_drawn;
    assert_eq!(drawn, STAKE * 2 / 3);
    assert_eq!(w.bridge.market(market).unwrap().stake, STAKE - drawn);
    // The rest is still there for the TOKEN vault's holders, should it fail too.
    liquidate_at(&mut w, a, 0, 2_000_000_000);
    assert_eq!(w.bridge.vault(a).unwrap().liquidation().unwrap().stake_drawn, STAKE - drawn);
    w.check_books();
}

// ---------------------------------------------------------------------------
// 5. A dead feed does not strand its vaults.
// ---------------------------------------------------------------------------

/// TOKEN2's feed stops. A redemption its operator ignores defaults at the
/// last price; the operator can still hand its obligations over; and the
/// curator points the token at a new feed through the timelock.
#[test]
fn a_dead_feed_does_not_strand_its_vaults() {
    let mut w = World::new();
    let market = w.market;
    let (b2, wallet2) = token2_vault(&mut w);
    w.deposit_at(b2, &wallet2, ALICE, 10 * XMR);
    w.advance(w.params().max_price_age + 1);
    price(&mut w, 0, PRICE);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, b2, 5 * XMR, addr)).unwrap();
    w.advance(w.params().redemption_period + 1);
    price(&mut w, 0, PRICE);
    // 5 XMR at the last price, 150 TOKEN2, plus 10%.
    let alice = bal(&w, TOKEN2, ALICE);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Ok(825_000_000));
    assert_eq!(bal(&w, TOKEN2, ALICE) - alice, 825_000_000);
    // The handover bond needs no price: 1% of the collateral behind 5 XMR.
    let h = w.run(OPERATOR2, |b, ctx, _| b.request_handover(ctx, b2, 5 * XMR)).unwrap();
    assert_eq!(w.bridge.handover(h).unwrap().bond, (COLLATERAL - 825_000_000) / 100);

    let set_feed = Change::SetFeed { index: 1, feed: acct(WATCHER), feed_program: acct(FEED_PROGRAM) };
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, set_feed)).unwrap();
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)).unwrap();
    // The old feed's prices no longer count; the new one's do.
    w.post(FEED2, TOKEN2, PRICE / 2);
    assert_eq!(w.bridge.is_undercollateralized(b2, w.now), Err(Error::NoPrice));
    w.post(WATCHER, TOKEN2, PRICE / 2);
    price(&mut w, 0, PRICE);
    assert!(!w.bridge.is_undercollateralized(b2, w.now).unwrap());
    w.check_books();
}

// ---------------------------------------------------------------------------
// 6. Fungibility: one vault's loss is shared by every holder.
// ---------------------------------------------------------------------------

/// Alice deposits into the TOKEN vault, Bob into the TOKEN2 vault. TOKEN2
/// crashes; Bob redeems the healthy vault's XMR first, and Alice, whose
/// vault and token never failed, is left with the crashed vault's rate.
/// This is inherent to a fungible token: the README says so.
#[test]
fn fungibility_shares_one_vaults_shortfall_among_all_holders() {
    let mut w = World::new();
    let a = w.vault;
    let (b2, wallet2) = token2_vault(&mut w);
    let (_, _, ki_a) = w.deposit(ALICE, 10 * XMR);
    w.deposit_at(b2, &wallet2, BOB, 20 * XMR);
    // TOKEN2 loses 85%: 1 XMR = 1,000 TOKEN2 instead of 150.
    liquidate_at(&mut w, b2, 1, 1_000_000_000);

    // Bob redeems half his zXMR against the healthy vault, in XMR, at par.
    let (_, bob_addr) = w.user_address();
    let rid = w.run(BOB, |b, ctx, _| b.request_redemption(ctx, a, 10 * XMR, bob_addr)).unwrap();
    let spend = SimTxBuilder::new().spend(ki_a).pay(bob_addr, 10 * XMR).fee(FEE).build(&mut w.rng);
    let p = w.confirm(&spend);
    let claims = [OutputClaim { output: w.spend_proof(&spend, 0, a), used_for: OutputUse::Redemption(rid) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, a, chain, &spend.evidence, &p, &claims)).unwrap();

    // Alice can no longer redeem against the vault she deposited into.
    let (_, alice_addr) = w.user_address();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, a, 10 * XMR, alice_addr)), Err(Error::ExceedsIssued));
    let (al2, al1) = (bal(&w, TOKEN2, ALICE), bal(&w, TOKEN, ALICE));
    w.await_payouts();
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, b2, 10 * XMR)).unwrap();
    // 5,000 TOKEN2 (5 XMR at 1,000) and a third of the stake (1.11 XMR).
    assert_eq!(bal(&w, TOKEN2, ALICE) - al2, 5_000_000_000);
    assert_eq!(bal(&w, TOKEN, ALICE) - al1, STAKE / 3);
    w.check_books();
}

// ---------------------------------------------------------------------------
// 7. A reorg past the confirmations cannot hide a double spend.
// ---------------------------------------------------------------------------

/// The operator pays a redemption and justifies it, then a heavier fork
/// replaces that payment with a spend of the same output to itself. The new
/// spend is reported, the redemption is owed again, and the vault is slashed.
#[test]
fn a_reorg_replacing_a_justified_payment_is_reported() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 2 * XMR, addr)).unwrap();
    let pay = SimTxBuilder::new().spend(ki).pay(addr, 2 * XMR).fee(FEE).build(&mut w.rng);
    let block = w.chain.mine(&[pay.hash]);
    w.chain.mine_empty(29);
    let proof = w.chain.prove(&pay.hash);
    let claims = [OutputClaim { output: w.spend_proof(&pay, 0, vault), used_for: OutputUse::Redemption(rid) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &pay.evidence, &proof, &claims)).unwrap();

    let own = SimWallet::random(&mut w.rng);
    let steal = SimTxBuilder::new().spend(ki).pay(own.address(), 2 * XMR).fee(FEE).build(&mut w.rng);
    let parent = w.chain.chain.get(&block).unwrap().prev;
    let mut tip = w.chain.mine_on(parent, &[steal.hash]);
    for _ in 0..40 {
        tip = w.chain.mine_on(tip, &[]);
    }
    assert_eq!(w.chain.chain.tip().hash, tip);
    let sp = w.chain.prove(&steal.hash);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &steal.evidence, &sp)).unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::Pending { .. }));
    assert_eq!(w.bridge.vault(vault).unwrap().to_be_redeemed, 2 * XMR);
    w.advance(w.params().justification_period + 1);
    w.set_price(PRICE);
    w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &steal.hash)).unwrap();
    // Alice is paid from the slashed collateral: 9,500 units for 2 XMR.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Ok(COLLATERAL - COLLATERAL / 20));
    w.check_books();
}

// ---------------------------------------------------------------------------
// 8. A flood of redemptions queues instead of forcing defaults.
// ---------------------------------------------------------------------------

/// With two redemptions per period, the third and fourth requested at once
/// are due half a period and a whole period later.
#[test]
fn a_redemption_flood_queues() {
    let mut w = World::with_params(MarketParams { redemptions_per_period: 2, ..test_params() });
    let vault = w.vault;
    let period = w.params().redemption_period;
    w.deposit(ALICE, 10 * XMR);
    let (_, addr) = w.user_address();
    let deadlines: Vec<Time> = (0..4)
        .map(|_| {
            let id = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
            match w.bridge.redemption(id).unwrap().status {
                RedemptionStatus::Pending { deadline } => deadline,
                s => panic!("{s:?}"),
            }
        })
        .collect();
    let t = w.now + period;
    assert_eq!(deadlines, [t, t + period / 2, t + period, t + 3 * period / 2]);
}
