//! A toy token ledger that executes [`Effect`]s, for tests and demos.
//!
//! On LEZ the effects become calls to the token program in the same
//! transaction (`program/zxmr_program_types`): each market's zXMR is a token
//! the program mints, and each market keeps its collateral in an escrow
//! holding of its own, as this ledger does. LEZ's native token is one more
//! token here, under its id [`crate::NATIVE_TOKEN`].

use alloc::collections::BTreeMap;

use crate::{AccountId, Collateral, Effect, MarketId, Piconero};

/// Balances of each market's zXMR and of each collateral token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    /// zXMR balances, by market and holder.
    pub zxmr: BTreeMap<(MarketId, AccountId), Piconero>,
    /// Collateral balances outside the bridge, by token and holder.
    pub collateral: BTreeMap<(AccountId, AccountId), Collateral>,
    /// Collateral held by the bridge, by market and token: each market's
    /// escrow.
    pub bridge_collateral: BTreeMap<(MarketId, AccountId), Collateral>,
    /// zXMR supply, by market.
    pub supply: BTreeMap<MarketId, Piconero>,
}

/// An effect the ledger could not execute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsufficientBalance;

impl Ledger {
    /// The balance of `who` in `market`'s zXMR.
    pub fn zxmr_of(&self, market: MarketId, who: &AccountId) -> Piconero {
        self.zxmr.get(&(market, *who)).copied().unwrap_or(0)
    }

    /// The balance of `who` in collateral `token`.
    pub fn collateral_of(&self, token: &AccountId, who: &AccountId) -> Collateral {
        self.collateral.get(&(*token, *who)).copied().unwrap_or(0)
    }

    /// The bridge's holding of `token`, over all markets.
    pub fn held(&self, token: &AccountId) -> Collateral {
        self.bridge_collateral.iter().filter(|((_, t), _)| t == token).map(|(_, c)| c).sum()
    }

    /// `market`'s escrow of `token`.
    pub fn held_in(&self, market: MarketId, token: &AccountId) -> Collateral {
        self.bridge_collateral.get(&(market, *token)).copied().unwrap_or(0)
    }

    /// `market`'s zXMR supply.
    pub fn supply_of(&self, market: MarketId) -> Piconero {
        self.supply.get(&market).copied().unwrap_or(0)
    }

    /// Execute `effects` in order; on failure nothing changes.
    pub fn apply(&mut self, effects: &[Effect]) -> Result<(), InsufficientBalance> {
        let mut next = self.clone();
        for e in effects {
            match *e {
                Effect::MintZxmr { market, to, amount } => {
                    *next.zxmr.entry((market, to)).or_default() += amount;
                    *next.supply.entry(market).or_default() += amount;
                }
                Effect::BurnZxmr { market, from, amount } => {
                    let bal = next.zxmr.entry((market, from)).or_default();
                    *bal = bal.checked_sub(amount).ok_or(InsufficientBalance)?;
                    *next.supply.entry(market).or_default() -= amount;
                }
                Effect::LockCollateral { market, token, from, amount } => {
                    let bal = next.collateral.entry((token, from)).or_default();
                    *bal = bal.checked_sub(amount).ok_or(InsufficientBalance)?;
                    *next.bridge_collateral.entry((market, token)).or_default() += amount;
                }
                Effect::PayCollateral { market, token, to, amount } => {
                    // A market pays only from its own escrow.
                    let held = next.bridge_collateral.entry((market, token)).or_default();
                    *held = held.checked_sub(amount).ok_or(InsufficientBalance)?;
                    *next.collateral.entry((token, to)).or_default() += amount;
                }
            }
        }
        *self = next;
        Ok(())
    }
}
