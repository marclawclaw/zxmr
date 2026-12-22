//! Curated markets: opening, curation, the first-loss stake, collateral
//! tokens, and how operators join and leave.

mod common;

use common::*;
use monero_lightclient::sim::{random_key_image, SimTxBuilder, SimWallet};
use zxmr_core::{
    Change, DepositTerms, Error, HandoverStatus, LiquidationReason, MarketParams, OutputClaim, OutputStatus, OutputUse,
    VaultStatus,
};

const FEE: u64 = 40_000_000;

#[test]
fn anyone_opens_a_market_with_its_own_token() {
    let mut w = World::new();
    let params = MarketParams::with_defaults(1);
    // Refused: no collateral, the same token twice, a stake in no listed token.
    let p = params.clone();
    assert_eq!(w.run(BOB, |b, ctx, c| b.open_market(ctx, source(c), p, vec![], 0, 0)), Err(Error::InvalidParams));
    let p = params.clone();
    let twice = vec![spec(TOKEN, FEED), spec(TOKEN, FEED2)];
    assert_eq!(w.run(BOB, |b, ctx, c| b.open_market(ctx, source(c), p, twice, 0, 0)), Err(Error::DuplicateCollateral));
    let p = params.clone();
    assert_eq!(
        w.run(BOB, |b, ctx, c| b.open_market(ctx, source(c), p, vec![spec(TOKEN, FEED)], 1, 0)),
        Err(Error::UnknownCollateral)
    );

    let bob = w.balance(BOB);
    let other =
        w.run(BOB, |b, ctx, c| b.open_market(ctx, source(c), params, vec![spec(TOKEN, FEED)], 0, STAKE)).unwrap();
    assert_ne!(other, w.market);
    assert_eq!(bob - w.balance(BOB), STAKE);
    assert_eq!(w.bridge.market(other).unwrap().curator, acct(BOB));
    // Another curator's approval does not carry over: registering is open,
    // but the vault waits, and takes no deposit, until this curator approves.
    let wallet = SimWallet::random(&mut w.rng);
    let address = wallet.address();
    let sig = wallet.sign(reserve_message(&w.domain(other), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    let vault =
        w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, other, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
    assert!(w.bridge.waiting_for_approval(vault));
    w.set_price(PRICE);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)), Err(Error::NotApproved));
    let id =
        w.run(BOB, |b, ctx, _| b.propose(ctx, other, Change::ApproveOperator { operator: acct(OPERATOR2) })).unwrap();
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, other, id)).unwrap();
    // The vault was waiting; it takes deposits now, with no further step.
    // The feed is the same account as market 1's: one price serves both.
    assert!(!w.bridge.waiting_for_approval(vault));
    w.set_price(PRICE);

    // Each market mints its own zXMR.
    w.deposit(ALICE, XMR);
    w.deposit_at(vault, &wallet, ALICE, 2 * XMR);
    assert_eq!(w.zxmr(ALICE), XMR);
    assert_eq!(w.ledger.zxmr_of(other, &acct(ALICE)), 2 * XMR);
    assert_eq!(w.bridge.market_supply(other), u128::from(2 * XMR));
    w.check_books();
}

#[test]
fn the_curator_approves_operators_through_the_timelock() {
    let mut w = World::new();
    let market = w.market;
    let approve = Change::ApproveOperator { operator: acct(BOB) };
    assert_eq!(w.run(BOB, |b, ctx, _| b.propose(ctx, market, approve.clone())), Err(Error::Unauthorized));
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, approve.clone())).unwrap();
    w.advance(w.params().timelock - 1);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)), Err(Error::TimelockNotPassed));
    // The curator may withdraw a proposal; holders who left lose nothing.
    w.run(CURATOR, |b, ctx, _| b.cancel_change(ctx, market, id)).unwrap();
    w.advance(1);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)), Err(Error::UnknownChange));

    // One open vault per operator and market.
    let (op_wallet, address) = w.user_address();
    let sig = op_wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR)).as_bytes(), &mut w.rng);
    assert_eq!(
        w.run(OPERATOR, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)),
        Err(Error::AlreadyHasVault)
    );

    // An approval is yes or no: it carries no amount, and approving again
    // changes nothing.
    assert!(w.bridge.market(market).unwrap().approvals.contains(&acct(OPERATOR)));
    w.approve(OPERATOR);
    assert_eq!(w.bridge.market(market).unwrap().approvals.len(), 2);
    w.approve(BOB);
    assert!(w.bridge.market(market).unwrap().approvals.contains(&acct(BOB)));
    assert_eq!(w.bridge.market(market).unwrap().approvals.len(), 3);
}

#[test]
fn the_market_caps_what_each_operator_may_back() {
    let mut w = World::new();
    let (market, vault) = (w.market, w.vault);
    let deposit = |w: &mut World, amount| {
        let terms = w.bridge.vault(vault).unwrap().terms;
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, amount, terms, 0))
    };
    // The cap is a parameter of the market: changed through the timelock only.
    assert_eq!(w.params().max_per_operator, CAP);
    let lower = MarketParams { max_per_operator: 3 * XMR, ..w.params() };
    assert_eq!(
        w.run(BOB, |b, ctx, _| b.propose(ctx, market, Change::SetParams(lower.clone()))),
        Err(Error::Unauthorized)
    );
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(lower))).unwrap();
    assert_eq!(w.params().max_per_operator, CAP);
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)).unwrap();
    w.set_price(PRICE);
    assert_eq!(w.params().max_per_operator, 3 * XMR);
    // Over it: refused. At exactly it: accepted.
    assert_eq!(deposit(&mut w, 3 * XMR + 1), Err(Error::OverCap));
    w.deposit(ALICE, 3 * XMR);
    assert_eq!(deposit(&mut w, 1_000_000_000), Err(Error::OverCap));
    // The same cap holds for every operator: a vault of another is held to it too.
    let (other, wallet) = w.second_vault();
    w.deposit_at(other, &wallet, ALICE, 3 * XMR);
    // Raising it goes through the timelock too; the vault takes deposits again.
    w.set_max_per_operator(4 * XMR);
    w.deposit(ALICE, XMR);
    assert_eq!(deposit(&mut w, 1_000_000_000), Err(Error::OverCap));
    // Lowering it under what a vault owes leaves what it owes, and takes no more.
    w.set_max_per_operator(2 * XMR);
    assert_eq!(w.bridge.vault(vault).unwrap().issued, 4 * XMR);
    assert_eq!(deposit(&mut w, 1_000_000_000), Err(Error::OverCap));
    w.check_books();
}

#[test]
fn the_curator_lowers_the_cap_at_once_and_a_stale_proposal_does_not_raise_it() {
    let mut w = World::new();
    let (market, vault) = (w.market, w.vault);
    let lower = |w: &mut World, who, max| w.run(who, |b, ctx, _| b.lower_max_per_operator(ctx, market, max));
    let ask = |w: &mut World, amount| {
        let terms = w.bridge.vault(vault).unwrap().terms;
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, amount, terms, 0))
    };
    // Only the curator; only lower; and a cap a deposit can fit under.
    assert_eq!(lower(&mut w, BOB, 3 * XMR), Err(Error::Unauthorized));
    assert_eq!(lower(&mut w, CURATOR, CAP), Err(Error::InvalidParams));
    assert_eq!(lower(&mut w, CURATOR, CAP + 1), Err(Error::InvalidParams));
    let under = w.params().min_amount - 1;
    assert_eq!(lower(&mut w, CURATOR, under), Err(Error::InvalidParams));
    assert_eq!(w.params().max_per_operator, CAP);
    // A proposal of the whole parameters, made before, with a higher cap and one with a lower.
    let high = MarketParams { max_per_operator: 2 * CAP, ..w.params() };
    let low = MarketParams { max_per_operator: XMR, ..w.params() };
    let stale = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(high))).unwrap();
    let lower_one = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(low))).unwrap();
    // At once, with no timelock.
    lower(&mut w, CURATOR, 3 * XMR).unwrap();
    assert_eq!(w.params().max_per_operator, 3 * XMR);
    assert_eq!(ask(&mut w, 3 * XMR + 1), Err(Error::OverCap));
    // The pending replacements cannot raise it: the higher is cut to the new cap, the lower stays.
    let cap_of = |w: &World, id| match &w.bridge.market(market).unwrap().pending[&id].change {
        Change::SetParams(p) => p.max_per_operator,
        _ => unreachable!(),
    };
    assert_eq!((cap_of(&w, stale), cap_of(&w, lower_one)), (3 * XMR, XMR));
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, stale)).unwrap();
    assert_eq!(w.params().max_per_operator, 3 * XMR);
    // Raising it again is still the timelock's.
    w.set_max_per_operator(5 * XMR);
    assert_eq!(w.params().max_per_operator, 5 * XMR);
}

#[test]
fn a_vault_may_back_the_least_of_the_cap_and_what_its_collateral_covers() {
    let mut w = World::new();
    let market = w.market;
    // A small vault: its collateral covers less than the cap.
    let wallet = SimWallet::random(&mut w.rng);
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(BOB)).as_bytes(), &mut w.rng);
    let small = w
        .run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, wallet.address(), &sig, MIN_COLLATERAL, TERMS))
        .unwrap();
    w.approve(BOB);
    let ask = |w: &mut World, vault, amount| w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, amount, TERMS, 0));
    // The cap is far above: the collateral binds.
    assert_eq!(ask(&mut w, small, 3 * XMR), Err(Error::InsufficientCollateral));
    // The cap is below what the collateral covers: the cap binds, not the collateral.
    w.set_max_per_operator(XMR);
    assert_eq!(ask(&mut w, small, XMR + 1), Err(Error::OverCap));
    assert!(ask(&mut w, small, XMR).is_ok());
}

#[test]
fn the_cap_holds_for_handovers_an_operator_accepts() {
    let mut w = World::new();
    let (old, market) = (w.vault, w.market);
    let (new, wallet2) = w.second_vault();
    w.deposit(ALICE, 2 * XMR);
    w.deposit_at(new, &wallet2, ALICE, 2 * XMR);
    w.set_max_per_operator(3 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    // 2 XMR owed already plus the 2 XMR handed over is over 3 XMR.
    assert_eq!(w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)), Err(Error::OverCap));
    // At exactly the cap it is taken.
    w.set_max_per_operator(4 * XMR);
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    assert_eq!(w.bridge.vault(new).unwrap().to_be_received, 2 * XMR);
    let _ = market;
    w.check_books();
}

#[test]
fn the_first_loss_stake_bounds_the_supply() {
    let mut w = World::new();
    let market = w.market;
    let vault = w.vault;
    // A stake of 100% of the supply's value: STAKE covers 3.33 XMR.
    assert_eq!(w.run(BOB, |b, ctx, _| b.raise_min_stake(ctx, market, 10_000)), Err(Error::Unauthorized));
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.raise_min_stake(ctx, market, 1_000)), Err(Error::InvalidParams));
    w.run(CURATOR, |b, ctx, _| b.raise_min_stake(ctx, market, 10_000)).unwrap();
    w.deposit(ALICE, 2 * XMR);
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 2 * XMR, TERMS, 0)),
        Err(Error::InsufficientStake)
    );
    // Anyone may add to the stake.
    w.run(BOB, |b, ctx, _| b.add_stake(ctx, market, 300_000_000)).unwrap();
    w.deposit(ALICE, 2 * XMR);
    assert_eq!(w.bridge.market(market).unwrap().stake, STAKE + 300_000_000);

    // Withdrawing waits for the timelock and may not leave the supply uncovered:
    // 4 XMR need 1,200 units.
    let curator = w.balance(CURATOR);
    let too_much = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::Unstake { amount: 101_000_000 })).unwrap();
    let enough = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::Unstake { amount: 100_000_000 })).unwrap();
    w.advance(w.params().timelock);
    w.set_price(PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, too_much)), Err(Error::InsufficientStake));
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, enough)).unwrap();
    assert_eq!(w.balance(CURATOR) - curator, 100_000_000);
    assert_eq!(w.bridge.market(market).unwrap().stake, 1_200_000_000);
    w.check_books();
}

#[test]
fn the_stake_covers_a_liquidation_shortfall() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 20 * XMR);
    // XMR doubles: the 10,000 units of collateral back 12,000 units of XMR.
    w.set_price(2 * PRICE);
    w.liquidate(vault, 2 * PRICE).unwrap();
    let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
    // The 2,000-unit shortfall takes the whole 1,000-unit stake.
    assert_eq!((l.collateral, l.stake_drawn), (COLLATERAL, STAKE));
    assert_eq!(w.bridge.market(w.market).unwrap().stake, 0);
    w.check_books();
    w.await_payouts();
    let alice = w.balance(ALICE);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 20 * XMR)), Ok(COLLATERAL));
    assert_eq!(w.balance(ALICE) - alice, COLLATERAL + STAKE);
    w.check_books();
    // With its stake gone, the market takes no more deposits.
    w.set_price(2 * PRICE);
    let (v2, _) = w.second_vault();
    assert_eq!(w.run(BOB, |b, ctx, _| b.request_deposit(ctx, v2, XMR, TERMS, 0)), Err(Error::InsufficientStake));
}

#[test]
fn stake_not_needed_goes_back_to_the_market() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 10 * XMR);
    w.deposit(BOB, 10 * XMR);
    w.set_price(2 * PRICE);
    w.liquidate(vault, 2 * PRICE).unwrap();
    w.await_payouts();
    // Bob takes his share; Alice's comes at the same rate however late.
    w.run(BOB, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)).unwrap();
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)).unwrap();
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
    assert_eq!(l.stake_left, 0);
    w.check_books();
}

#[test]
fn vaults_post_any_listed_token_priced_by_its_own_feed() {
    let mut w = World::new();
    let market = w.market;
    let wallet = SimWallet::random(&mut w.rng);
    let address = wallet.address();
    // 1 XMR is 150 TOKEN2 against 300 TOKEN: the same collateral backs twice as much.
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    let v2 = w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 1, address, &sig, COLLATERAL, TERMS)).unwrap();
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, v2, 45 * XMR, TERMS, 0)),
        Err(Error::InsufficientCollateral)
    );
    // (The stake, at 10% of the supply, covers 33 XMR.)
    let d = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, v2, 30 * XMR, TERMS, 0)).unwrap();
    // Its 1% bond is in TOKEN2: 45 units.
    assert_eq!(w.bridge.deposit(d).unwrap().bond, 45_000_000);
    let token2 = w.ledger.collateral_of(&acct(TOKEN2), &acct(ALICE));
    w.deposit_at(v2, &wallet, ALICE, XMR);
    // The bond was in TOKEN2 and came back in TOKEN2.
    assert_eq!(w.ledger.collateral_of(&acct(TOKEN2), &acct(ALICE)), token2);
    w.check_books();

    // Retiring a token stops its vaults' deposits at once; the stake's cannot be retired.
    assert_eq!(w.run(BOB, |b, ctx, _| b.retire_collateral(ctx, market, 1)), Err(Error::Unauthorized));
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.retire_collateral(ctx, market, 0)), Err(Error::StakeCollateral));
    w.run(CURATOR, |b, ctx, _| b.retire_collateral(ctx, market, 1)).unwrap();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, v2, XMR, TERMS, 0)), Err(Error::CollateralRetired));

    // Adding one goes through the timelock.
    w.timelocked(Change::ListCollateral(spec(30, FEED)));
    assert_eq!(w.bridge.market(market).unwrap().collaterals.len(), 3);
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::ListCollateral(spec(30, FEED)))).unwrap();
    w.advance(w.params().timelock);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)), Err(Error::DuplicateCollateral));
}

/// Pay redemption `rid` of `amount` from `vault`'s reserve, spending `ki`
/// whole, and justify it.
fn pay_redemption(
    w: &mut World,
    vault: u64,
    ki: zxmr_core::Hash,
    rid: u64,
    to: monero_lightclient::keys::Address,
    amount: u64,
) {
    let spend = SimTxBuilder::new().spend(ki).pay(to, amount).fee(FEE).build(&mut w.rng);
    let proof = w.confirm(&spend);
    let claims = [OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) }];
    let operator = if vault == w.vault { OPERATOR } else { OPERATOR2 };
    w.run(operator, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
}

#[test]
fn an_operator_leaves_and_closes_its_vault() {
    let mut w = World::new();
    let vault = w.vault;
    let market = w.market;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.leave(ctx, vault)), Err(Error::Unauthorized));
    w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)).unwrap();
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.leave(ctx, vault)), Err(Error::VaultExiting));
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)),
        Err(Error::NotAcceptingDeposits)
    );
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.set_accepting_deposits(ctx, vault, true)), Err(Error::VaultExiting));
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.close_vault(ctx, vault)), Err(Error::ObligationsOutstanding));

    // Holders redeem; once nothing is owed the vault closes.
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 2 * XMR, addr)).unwrap();
    pay_redemption(&mut w, vault, ki, rid, addr, 2 * XMR);
    let operator = w.balance(OPERATOR);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.close_vault(ctx, vault)), Ok(COLLATERAL));
    assert_eq!(w.balance(OPERATOR) - operator, COLLATERAL);
    assert_eq!(w.bridge.vault(vault).unwrap().status, VaultStatus::Closed);
    let sig = w.reserve_wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR)).as_bytes(), &mut w.rng);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.add_collateral(ctx, vault, 1)), Err(Error::VaultNotActive));
    w.check_books();

    // Still approved, the operator may open a new vault on the same reserve.
    let address = w.reserve_wallet.address();
    w.run(OPERATOR, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
}

#[test]
fn a_removed_operator_that_does_not_wind_down_is_liquidated_at_a_premium() {
    let mut w = World::new();
    let vault = w.vault;
    let market = w.market;
    w.deposit(ALICE, 2 * XMR);
    assert_eq!(w.run(BOB, |b, ctx, _| b.remove_operator(ctx, market, acct(OPERATOR))), Err(Error::Unauthorized));
    assert_eq!(w.run(CURATOR, |b, ctx, _| b.remove_operator(ctx, market, acct(BOB))), Err(Error::NotApproved));
    w.run(CURATOR, |b, ctx, _| b.remove_operator(ctx, market, acct(OPERATOR))).unwrap();
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)),
        Err(Error::NotAcceptingDeposits)
    );
    // Redemptions still work during the notice.
    let notice = w.params().removal_notice;
    assert_eq!(notice, 4 * DAY);
    w.advance(notice);
    w.set_price(PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_exited(ctx, vault)), Err(Error::DeadlineNotPassed));
    w.advance(1);
    w.set_price(PRICE);
    w.run(WATCHER, |b, ctx, _| b.liquidate_exited(ctx, vault)).unwrap();
    let l = *w.bridge.vault(vault).unwrap().liquidation().unwrap();
    assert_eq!(l.reason, LiquidationReason::Expired);
    // Price plus the 10% penalty plus the 5% removal penalty.
    assert_eq!(l.cap_per_xmr, Some(345_000_000));
    w.await_payouts();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 2 * XMR)), Ok(690_000_000));
    let operator = w.balance(OPERATOR);
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    assert_eq!(w.balance(OPERATOR) - operator, COLLATERAL - 690_000_000);
    w.check_books();
}

#[test]
fn a_removed_operator_hands_its_obligations_over_and_closes() {
    let mut w = World::new();
    let (old, market) = (w.vault, w.market);
    let (new, wallet2) = w.second_vault();
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    w.run(CURATOR, |b, ctx, _| b.remove_operator(ctx, market, acct(OPERATOR))).unwrap();

    // The old operator asks, locking a 1% griefing bond.
    let operator = w.balance(OPERATOR);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 3 * XMR)), Err(Error::ExceedsIssued));
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    // 1% of the collateral backing the 2 XMR: here all 10,000 units.
    assert_eq!(operator - w.balance(OPERATOR), 100_000_000);
    // A request sets nothing aside; an accepted handover does.
    assert_eq!(w.bridge.vault(old).unwrap().handing_over, 0);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.accept_handover(ctx, h, old)), Err(Error::WrongVault));
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    let (_, addr) = w.user_address();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, old, XMR, addr)), Err(Error::ExceedsIssued));
    assert_eq!(w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)), Err(Error::WrongStatus));
    assert_eq!(w.bridge.vault(new).unwrap().to_be_received, 2 * XMR);
    w.check_books();

    // The old reserve pays the new one exactly, keeping a little change.
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(wallet2.address(), 2 * XMR)
        .pay(w.reserve_wallet.address(), 1_000)
        .fee(FEE)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (change_ki, change_proof) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, old), used_for: OutputUse::Handover(h) },
        OutputClaim {
            output: w.spend_proof(&spend, 1, old),
            used_for: OutputUse::Change { key_image: change_ki, proof: change_proof },
        },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, old, chain, &spend.evidence, &proof, &claims)).unwrap();
    // The obligations moved and the bond came back.
    assert_eq!(w.balance(OPERATOR), operator);
    let o = w.bridge.vault(old).unwrap();
    assert_eq!((o.issued, o.handing_over, o.held), (0, 0, 1_000));
    let n = w.bridge.vault(new).unwrap();
    assert_eq!((n.issued, n.to_be_received, n.held), (2 * XMR, 0, 0));
    assert!(matches!(w.bridge.handover(h).unwrap().status, HandoverStatus::Paid { .. }));
    w.check_books();

    // The new operator registers the key image; the reserve now holds it.
    let (ki2, kp2) = wallet2.key_image_proof(&spend, 0, &mut w.rng);
    w.run(OPERATOR2, |b, ctx, _| b.register_handover_key_image(ctx, h, &ki2, &kp2)).unwrap();
    assert_eq!(w.bridge.vault(new).unwrap().held, 2 * XMR);
    assert_eq!(w.bridge.registered_output(&ki2).unwrap().vault, new);
    // Holders redeem from the new vault.
    w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, new, XMR, addr)).unwrap();

    // The old vault owes nothing and closes before its deadline.
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.close_vault(ctx, old)), Ok(COLLATERAL));
    assert_eq!(w.bridge.registered_output(&change_ki).unwrap().status, OutputStatus::Released);
    w.advance(5 * DAY);
    w.set_price(PRICE);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_exited(ctx, old)), Err(Error::VaultNotActive));
    w.check_books();
}

#[test]
fn an_unpaid_handover_is_cancelled_and_its_bond_compensates_the_acceptor() {
    let mut w = World::new();
    let old = w.vault;
    let (new, _) = w.second_vault();
    w.deposit(ALICE, 2 * XMR);

    // Not yet accepted: the old operator may withdraw it, bond back.
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, XMR)).unwrap();
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.cancel_handover(ctx, h)), Err(Error::Unauthorized));
    let operator = w.balance(OPERATOR);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.cancel_handover(ctx, h)), Ok(50_000_000));
    assert_eq!(w.balance(OPERATOR) - operator, 50_000_000);

    // Accepted and never paid: after the period, the bond goes to the acceptor.
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.cancel_handover(ctx, h)), Err(Error::DeadlineNotPassed));
    // The payment may still be confirming for `payment_grace` after the deadline.
    w.advance(w.params().handover_period + w.params().payment_grace);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.cancel_handover(ctx, h)), Err(Error::DeadlineNotPassed));
    w.advance(1);
    let operator2 = w.balance(OPERATOR2);
    w.run(WATCHER, |b, ctx, _| b.cancel_handover(ctx, h)).unwrap();
    assert_eq!(w.balance(OPERATOR2) - operator2, 50_000_000);
    assert_eq!(w.bridge.vault(new).unwrap().to_be_received, 0);
    assert_eq!(w.bridge.vault(old).unwrap().handing_over, 0);
    assert_eq!(w.bridge.handover(h).unwrap().status, HandoverStatus::Cancelled);
    w.check_books();
}

#[test]
fn an_acceptor_that_never_registers_the_key_image_is_slashed() {
    let mut w = World::new();
    let old = w.vault;
    let (new, wallet2) = w.second_vault();
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let h = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, old, 2 * XMR)).unwrap();
    w.run(OPERATOR2, |b, ctx, _| b.accept_handover(ctx, h, new)).unwrap();
    let spend = SimTxBuilder::new().spend(ki).pay(wallet2.address(), 2 * XMR).fee(FEE).build(&mut w.rng);
    let proof = w.confirm(&spend);
    // Paying any other amount does not count.
    let wrong = SimTxBuilder::new()
        .spend(random_key_image(&mut w.rng))
        .pay(wallet2.address(), 2 * XMR - 1)
        .fee(FEE)
        .build(&mut w.rng);
    let wrong_proof = w.confirm(&wrong);
    let claims = [OutputClaim { output: w.spend_proof(&wrong, 0, old), used_for: OutputUse::Handover(h) }];
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, old, chain, &wrong.evidence, &wrong_proof, &claims)),
        Err(Error::WrongAmount)
    );
    let claims = [OutputClaim { output: w.spend_proof(&spend, 0, old), used_for: OutputUse::Handover(h) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, old, chain, &spend.evidence, &proof, &claims)).unwrap();

    assert_eq!(w.run(WATCHER, |b, ctx, _| b.slash_handover(ctx, h)), Err(Error::DeadlineNotPassed));
    w.advance(w.params().key_image_period + 1);
    w.set_price(PRICE);
    let watcher = w.balance(WATCHER);
    let reward = w.run(WATCHER, |b, ctx, _| b.slash_handover(ctx, h)).unwrap();
    assert_eq!(reward, COLLATERAL / 20);
    assert_eq!(w.balance(WATCHER) - watcher, reward);
    let l = *w.bridge.vault(new).unwrap().liquidation().unwrap();
    assert_eq!(l.reason, LiquidationReason::UnregisteredHandover { handover: h });
    // Its operator is no longer approved; the other is.
    assert!(!w.bridge.market(w.market).unwrap().approvals.contains(&acct(OPERATOR2)));
    assert!(w.bridge.market(w.market).unwrap().approvals.contains(&acct(OPERATOR)));
    assert_eq!(l.obligations, u128::from(2 * XMR));
    // Alice's zXMR is now redeemed against the slashed vault's collateral.
    let share = (COLLATERAL - reward) / 2;
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, new, 2 * XMR)), Ok(2 * share));
    w.check_books();
}

#[test]
fn the_curator_charges_its_own_fee() {
    let mut p = MarketParams::with_defaults(1);
    p.curator_fee_bps = 20;
    let mut w = World::with_params(p);
    let vault = w.vault;
    // The bond must cover both fees.
    let bad = DepositTerms { bond_bps: 100, operator_fee_bps: 90 };
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, bad)), Err(Error::InvalidTerms));
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 80 };
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, terms)).unwrap();
    // A depositor states the curator fee it accepts.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 0)), Err(Error::TermsChanged));
    let (curator, operator, alice) = (w.balance(CURATOR), w.balance(OPERATOR), w.balance(ALICE));
    w.deposit(ALICE, 10 * XMR);
    // 10 XMR are worth 3,000 units: 0.8% to the operator, 0.2% to the curator.
    assert_eq!(w.balance(OPERATOR) - operator, 24_000_000);
    assert_eq!(w.balance(CURATOR) - curator, 6_000_000);
    assert_eq!(alice - w.balance(ALICE), 30_000_000);
    w.check_books();

    // Raising it waits for the timelock; operators whose bond no longer covers
    // both fees take no deposits until they change their terms.
    let mut p = w.params();
    p.curator_fee_bps = 50;
    w.timelocked(Change::SetParams(p));
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 50)), Err(Error::InvalidTerms));
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 50 };
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, terms)).unwrap();
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 50)).unwrap();
    assert_eq!(w.bridge.deposit(id).unwrap().curator_fee, 1_500_000);
}

#[test]
fn a_silent_operator_earns_neither_fee() {
    let mut p = MarketParams::with_defaults(1);
    p.curator_fee_bps = 20;
    let mut w = World::with_params(p);
    let vault = w.vault;
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 80 };
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, terms)).unwrap();
    let (curator, alice) = (w.balance(CURATOR), w.balance(ALICE));
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 20)).unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
    // Both fees are held from the bond: 3 units of it.
    assert_eq!(alice - w.balance(ALICE), 3_000_000);
    w.advance(DAY + 1);
    w.set_price(PRICE);
    let paid = w.run(WATCHER, |b, ctx, _| b.claim_deposit_default(ctx, id)).unwrap();
    assert_eq!(w.balance(ALICE) - alice, paid);
    assert_eq!(w.balance(CURATOR), curator);
    w.check_books();
}

/// A market reads each price from the feed account its listing names, owned
/// by the program it names, and only if that account prices XMR in the
/// listed token, recently.
#[test]
fn prices_come_from_the_named_feed_of_xmr_in_that_token() {
    let mut w = World::new();
    let vault = w.vault;
    let deposit = |w: &mut World| w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).map(|_| ());
    assert_eq!(deposit(&mut w), Ok(()));
    // The feed's account priced in another token (TOKEN2's quote): refused.
    let wrong_quote = feed_data(acct(TOKEN2), PRICE, w.now);
    w.bridge.put_feed(acct(FEED_PROGRAM), acct(FEED), wrong_quote);
    assert_eq!(deposit(&mut w), Err(Error::WrongFeed));
    // Another base than XMR: refused.
    let wrong_base = zxmr_core::PriceAccount { base_asset: [9; 32], ..feed_data(acct(TOKEN), PRICE, w.now) };
    w.bridge.put_feed(acct(FEED_PROGRAM), acct(FEED), wrong_base);
    assert_eq!(deposit(&mut w), Err(Error::WrongFeed));
    // The same account under another program is not the feed: no price.
    let mut other = World::new();
    let v = other.vault;
    other.bridge.put_feed(
        acct(FEED_PROGRAM),
        acct(FEED),
        zxmr_core::PriceAccount { price: 0, ..feed_data(acct(TOKEN), PRICE, other.now) },
    );
    other.bridge.put_feed(acct(WATCHER), acct(FEED), feed_data(acct(TOKEN), PRICE, other.now));
    assert_eq!(other.run(ALICE, |b, ctx, _| b.request_deposit(ctx, v, XMR, TERMS, 0)), Err(Error::NoPrice));
    // A price older than max_price_age: stale.
    w.post(FEED, TOKEN, PRICE);
    w.advance(w.params().max_price_age + 1);
    assert_eq!(deposit(&mut w), Err(Error::StalePrice));
    // One observed after the message's `now` is as fresh as the sender's
    // clock may trail the block's (`PRICE_CLOCK_SKEW`), and no more.
    let skew = zxmr_core::PRICE_CLOCK_SKEW;
    let ahead = feed_data(acct(TOKEN), PRICE, w.now + skew + 1);
    w.bridge.put_feed(acct(FEED_PROGRAM), acct(FEED), ahead);
    assert_eq!(deposit(&mut w), Err(Error::StalePrice));
    let within = feed_data(acct(TOKEN), PRICE, w.now + skew);
    w.bridge.put_feed(acct(FEED_PROGRAM), acct(FEED), within);
    assert_eq!(deposit(&mut w), Ok(()));
    w.post(FEED, TOKEN, PRICE);
    assert_eq!(deposit(&mut w), Ok(()));
}

/// The bridge loads a feed as LEZ's standard price account (`OracleState::Price`,
/// what `twap_oracle` keeps for a price actor) of whatever program, and as
/// nothing else: not the bare struct, not another account of the oracle, not
/// another encoding.
#[test]
fn a_feed_loads_as_the_standard_price_account_of_any_program() {
    use monero_lightclient::store::{Partial, StoreError};
    let w = World::new();
    let price = feed_data(acct(TOKEN), PRICE, w.now);
    let key = |program: u8| {
        let mut k = vec![zxmr_core::tags::FEED];
        k.extend(borsh::to_vec(&(acct(program), acct(FEED))).unwrap());
        k
    };
    let load = |program: u8, value: Option<&[u8]>| {
        let mut b = zxmr_core::Bridge::partial(w.bridge.globals().clone());
        b.load(&key(program), value)
    };
    // Tag 2, then the price: from the feed program or any other.
    let state = price.to_state();
    assert_eq!(load(FEED_PROGRAM, Some(&state)), Ok(()));
    assert_eq!(load(WATCHER, Some(&state)), Ok(()));
    // Bytes after the price are ignored; no account at all is a price absent.
    let mut longer = state.clone();
    longer.extend([1, 2, 3]);
    assert_eq!(load(FEED_PROGRAM, Some(&longer)), Ok(()));
    assert_eq!(load(FEED_PROGRAM, None), Ok(()));
    // Not the struct without its tag, nor another kind of account of the oracle, nor a cut one.
    assert_eq!(load(FEED_PROGRAM, Some(&borsh::to_vec(&price).unwrap())), Err(StoreError::Malformed));
    for tag in [0u8, 1] {
        let mut other = state.clone();
        other[0] = tag;
        assert_eq!(load(FEED_PROGRAM, Some(&other)), Err(StoreError::Malformed));
    }
    assert_eq!(load(FEED_PROGRAM, Some(&state[..state.len() - 1])), Err(StoreError::Malformed));
    // A bridge stores a feed it was given as its stored record does, tagged.
    let mut b = zxmr_core::Bridge::new();
    b.put_feed(acct(FEED_PROGRAM), acct(FEED), price);
    let mut records = Vec::new();
    b.records(&mut records);
    assert!(records.iter().any(|(k, v)| *k == key(FEED_PROGRAM) && v.as_deref() == Some(&state[..])));
}

/// BOB registers a vault in the market without an approval, with `collateral`.
fn register_unapproved(w: &mut World, collateral: u128) -> (zxmr_core::VaultId, SimWallet) {
    let market = w.market;
    let (wallet, address) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(BOB)).as_bytes(), &mut w.rng);
    let vault = w
        .run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, collateral, TERMS))
        .expect("an operator registers before the curator approves it");
    (vault, wallet)
}

#[test]
fn an_operator_registers_before_the_curator_approves_it() {
    let mut w = World::new();
    let market = w.market;
    let bob = w.balance(BOB);
    let (vault, wallet) = register_unapproved(&mut w, COLLATERAL);
    // The vault is there, waiting: collateral locked, reserve recorded, terms set.
    let v = w.bridge.vault(vault).unwrap();
    assert_eq!((v.operator, v.collateral, v.terms, v.issued), (acct(BOB), COLLATERAL, TERMS, 0));
    assert_eq!(v.reserve_address, wallet.address());
    assert_eq!(v.status, VaultStatus::Active);
    assert!(w.bridge.waiting_for_approval(vault));
    assert_eq!(bob - w.balance(BOB), COLLATERAL);
    // Registering again is refused: one vault each.
    let (_, address) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(BOB)).as_bytes(), &mut w.rng);
    assert_eq!(
        w.run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)),
        Err(Error::AlreadyHasVault)
    );
    w.check_books();
}

#[test]
fn a_waiting_vault_takes_no_deposit_and_no_handover() {
    let mut w = World::new();
    let (vault, _) = register_unapproved(&mut w, COLLATERAL);
    let terms = w.bridge.vault(vault).unwrap().terms;
    // Not on the first request, whoever asks, whatever the price.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 0)), Err(Error::NotApproved));
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 0)), Err(Error::NotApproved));
    // Nor by taking over another vault's obligations.
    let source = w.vault;
    w.deposit(ALICE, 2 * XMR);
    let handover = w.run(OPERATOR, |b, ctx, _| b.request_handover(ctx, source, XMR)).unwrap();
    assert_eq!(w.run(BOB, |b, ctx, _| b.accept_handover(ctx, handover, vault)), Err(Error::NotApproved));
    // Opening and closing it to deposits changes nothing.
    w.run(BOB, |b, ctx, _| b.set_accepting_deposits(ctx, vault, false)).unwrap();
    w.run(BOB, |b, ctx, _| b.set_accepting_deposits(ctx, vault, true)).unwrap();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 0)), Err(Error::NotApproved));
    let v = w.bridge.vault(vault).unwrap();
    assert_eq!((v.issued, v.to_be_issued, v.to_be_received), (0, 0, 0));
    w.check_books();
}

#[test]
fn approval_after_registration_activates_the_vault() {
    let mut w = World::new();
    let (vault, wallet) = register_unapproved(&mut w, COLLATERAL);
    assert!(w.bridge.waiting_for_approval(vault));
    w.approve(BOB);
    w.set_max_per_operator(5 * XMR);
    assert!(!w.bridge.waiting_for_approval(vault));
    // No further step: the vault takes deposits, up to the cap.
    w.deposit_at(vault, &wallet, ALICE, 2 * XMR);
    let terms = w.bridge.vault(vault).unwrap().terms;
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 4 * XMR, terms, 0)), Err(Error::OverCap));
    assert_eq!(w.bridge.vault(vault).unwrap().issued, 2 * XMR);
    w.check_books();
}

#[test]
fn approval_before_registration_still_works() {
    let mut w = World::new();
    w.approve(BOB);
    let (vault, wallet) = register_unapproved(&mut w, COLLATERAL);
    // Approved first: it is active from the start, never waiting.
    assert!(!w.bridge.waiting_for_approval(vault));
    w.deposit_at(vault, &wallet, ALICE, XMR);
    assert_eq!(w.bridge.vault(vault).unwrap().issued, XMR);
    w.check_books();
}

#[test]
fn a_registration_below_the_minimum_is_refused() {
    let mut w = World::new();
    let market = w.market;
    let (wallet, address) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(BOB)).as_bytes(), &mut w.rng);
    let bob = w.balance(BOB);
    assert_eq!(
        w.run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, MIN_COLLATERAL - 1, TERMS)),
        Err(Error::BelowMinimumCollateral)
    );
    assert_eq!(w.balance(BOB), bob);
    // The minimum itself is enough.
    w.run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, MIN_COLLATERAL, TERMS)).unwrap();
    w.check_books();
}

#[test]
fn the_minimum_is_per_token_and_the_curator_changes_it_through_the_timelock() {
    let mut w = World::new();
    let market = w.market;
    let spec = &w.bridge.market(market).unwrap().collaterals[0].spec;
    assert_eq!(spec.min_collateral, MIN_COLLATERAL);
    let more = Change::SetMinCollateral { index: 0, amount: 2 * MIN_COLLATERAL };
    assert_eq!(w.run(BOB, |b, ctx, _| b.propose(ctx, market, more.clone())), Err(Error::Unauthorized));
    assert_eq!(
        w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetMinCollateral { index: 9, amount: 1 })),
        Err(Error::UnknownCollateral)
    );
    let id = w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, more)).unwrap();
    // Not yet: the old minimum holds until it executes.
    assert_eq!(w.bridge.market(market).unwrap().collaterals[0].spec.min_collateral, MIN_COLLATERAL);
    w.advance(w.params().timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)).unwrap();
    assert_eq!(w.bridge.market(market).unwrap().collaterals[0].spec.min_collateral, 2 * MIN_COLLATERAL);
    // The second token's is its own.
    assert_eq!(w.bridge.market(market).unwrap().collaterals[1].spec.min_collateral, MIN_COLLATERAL);
    let (wallet, address) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(BOB)).as_bytes(), &mut w.rng);
    assert_eq!(
        w.run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, 2 * MIN_COLLATERAL - 1, TERMS)),
        Err(Error::BelowMinimumCollateral)
    );
    w.run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, 2 * MIN_COLLATERAL, TERMS)).unwrap();
    // A minimum of zero asks for nothing.
    w.timelocked(Change::SetMinCollateral { index: 1, amount: 0 });
    assert_eq!(w.bridge.market(market).unwrap().collaterals[1].spec.min_collateral, 0);
    w.check_books();
}

#[test]
fn closing_a_waiting_vault_refunds_at_once_and_frees_the_reserve_and_the_place() {
    let mut w = World::new();
    let market = w.market;
    let (vault, wallet) = register_unapproved(&mut w, COLLATERAL);
    let after_register = w.balance(BOB);
    let held = w.bridge.total_collateral(&acct(TOKEN));
    // In one transaction, with no exit to wait for.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.close_vault(ctx, vault)), Err(Error::Unauthorized));
    let refund = w.run(BOB, |b, ctx, _| b.close_vault(ctx, vault)).unwrap();
    assert_eq!(refund, COLLATERAL);
    assert_eq!(w.balance(BOB), after_register + COLLATERAL);
    assert_eq!(w.bridge.total_collateral(&acct(TOKEN)), held - COLLATERAL);
    let v = w.bridge.vault(vault).unwrap();
    assert_eq!((v.status, v.collateral), (VaultStatus::Closed, 0));
    assert!(!w.bridge.waiting_for_approval(vault));
    // The reserve's spend key is free and so is the operator's place: the same
    // wallet registers again.
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(BOB)).as_bytes(), &mut w.rng);
    let address = wallet.address();
    let again = w.run(BOB, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
    assert_ne!(again, vault);
    assert!(w.bridge.waiting_for_approval(again));
    w.check_books();
}

#[test]
fn a_waiting_vault_withdraws_below_the_minimum_only_by_closing() {
    let mut w = World::new();
    let (vault, _) = register_unapproved(&mut w, COLLATERAL);
    let before = w.balance(BOB);
    // Down to the minimum is fine; below it is not.
    w.run(BOB, |b, ctx, _| b.withdraw_collateral(ctx, vault, COLLATERAL - MIN_COLLATERAL)).unwrap();
    assert_eq!(w.balance(BOB), before + COLLATERAL - MIN_COLLATERAL);
    assert_eq!(w.run(BOB, |b, ctx, _| b.withdraw_collateral(ctx, vault, 1)), Err(Error::BelowMinimumCollateral));
    assert_eq!(
        w.run(BOB, |b, ctx, _| b.withdraw_collateral(ctx, vault, MIN_COLLATERAL)),
        Err(Error::BelowMinimumCollateral)
    );
    // All of it, by closing.
    assert_eq!(w.run(BOB, |b, ctx, _| b.close_vault(ctx, vault)).unwrap(), MIN_COLLATERAL);
    assert_eq!(w.balance(BOB), before + COLLATERAL);
    w.check_books();

    // An approved operator is not held to it: nothing is at stake before it issues.
    let operator = w.vault;
    w.run(OPERATOR, |b, ctx, _| b.withdraw_collateral(ctx, operator, COLLATERAL - 1)).unwrap();
}

#[test]
fn an_operator_removed_by_the_curator_is_no_longer_waiting_but_closes_at_once() {
    let mut w = World::new();
    let market = w.market;
    let (vault, _) = register_unapproved(&mut w, COLLATERAL);
    w.run(CURATOR, |b, ctx, _| b.remove_operator(ctx, market, acct(BOB))).unwrap();
    assert!(!w.bridge.waiting_for_approval(vault));
    assert!(w.bridge.vault(vault).unwrap().exit.is_some());
    assert_eq!(w.run(BOB, |b, ctx, _| b.close_vault(ctx, vault)).unwrap(), COLLATERAL);
    w.check_books();
}
