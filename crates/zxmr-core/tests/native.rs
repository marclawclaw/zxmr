//! The flows, markets, cascades and regressions again, with LEZ's native
//! token ([`zxmr_core::NATIVE_TOKEN`]) as the market's first collateral, its
//! stake's and its first vault's, beside a token program token (`TOKEN2`):
//! every path that locks or pays collateral (stakes, vault collateral,
//! deposit bonds and fees, defaults, liquidations, handovers, slashing,
//! sweeps) runs with both kinds, and the books balance for each.
//! `common::acct(TOKEN)` is the native token in this crate.

// Each test file brings its own `common`, as it does in its own crate.
#![allow(clippy::duplicate_mod)]

mod common;

#[path = "flows.rs"]
mod flows;

#[path = "markets.rs"]
mod markets;

#[path = "cascade.rs"]
mod cascade;

#[path = "regressions.rs"]
mod regressions;

use common::*;
use zxmr_core::{CollateralAsset, Effect, NATIVE_TOKEN};

#[test]
fn this_crate_runs_the_flows_in_the_native_token() {
    assert!(native());
    assert_eq!(acct(TOKEN), NATIVE_TOKEN);
    assert_eq!(acct(TOKEN2), [TOKEN2; 32]);
}

/// The native token is the market's first collateral and its stake's, and
/// the second is a token: each sits in the market's escrow of its own kind.
#[test]
fn a_market_lists_the_native_token_beside_a_token() {
    let mut w = World::new();
    let m = w.bridge.market(w.market).unwrap().clone();
    let kinds: Vec<_> = m.collaterals.iter().map(|c| c.spec.asset()).collect();
    assert_eq!(kinds, [CollateralAsset::Native, CollateralAsset::Token { definition: [TOKEN2; 32] }]);
    assert_eq!(m.stake_index, 0);
    assert_eq!(w.ledger.held_in(w.market, &NATIVE_TOKEN), STAKE + COLLATERAL);
    assert_eq!(w.ledger.held_in(w.market, &acct(TOKEN2)), 0);

    // A vault posting the token, beside the native one.
    let wallet = monero_lightclient::sim::SimWallet::random(&mut w.rng);
    let (market, address) = (w.market, wallet.address());
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    let v2 = w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 1, address, &sig, COLLATERAL, TERMS)).unwrap();
    assert_eq!(w.ledger.held_in(market, &acct(TOKEN2)), COLLATERAL);
    assert_eq!(w.ledger.held_in(market, &NATIVE_TOKEN), STAKE + COLLATERAL);

    // A deposit into each: the bond in the vault's own kind.
    let (native_before, token_before) = (w.balance(ALICE), w.ledger.collateral_of(&acct(TOKEN2), &acct(BOB)));
    w.deposit(ALICE, XMR);
    w.deposit_at(v2, &wallet, BOB, XMR);
    // Each bond came back whole (no fee): balances as before.
    assert_eq!(w.balance(ALICE), native_before);
    assert_eq!(w.ledger.collateral_of(&acct(TOKEN2), &acct(BOB)), token_before);
    w.check_books();
}

/// The effects name the native token by its id, as the program reads them.
#[test]
fn native_effects_name_the_native_token() {
    let mut w = World::new();
    let (market, vault) = (w.market, w.vault);
    let out = w.bridge.withdraw_collateral(&w.ctx(OPERATOR), vault, 1).unwrap();
    assert_eq!(out.effects, [Effect::PayCollateral { market, token: NATIVE_TOKEN, to: acct(OPERATOR), amount: 1 }]);
    let out = w.bridge.add_collateral(&w.ctx(OPERATOR), vault, 1).unwrap();
    assert_eq!(out.effects, [Effect::LockCollateral { market, token: NATIVE_TOKEN, from: acct(OPERATOR), amount: 1 }]);
}
