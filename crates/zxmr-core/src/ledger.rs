//! A toy token ledger that executes [`Effect`]s, for tests and demos.
//!
//! On LEZ, zXMR would be a token whose mint authority is the bridge program and
//! the collateral another token; the effects would become calls to the token
//! program in the same transaction.

use alloc::collections::BTreeMap;

use crate::{AccountId, Collateral, Effect, Piconero};

/// Balances of zXMR and of the collateral asset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    /// zXMR balances.
    pub zxmr: BTreeMap<AccountId, Piconero>,
    /// Collateral balances outside the bridge.
    pub collateral: BTreeMap<AccountId, Collateral>,
    /// Collateral held by the bridge.
    pub bridge_collateral: Collateral,
    /// zXMR supply.
    pub supply: Piconero,
}

/// An effect the ledger could not execute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsufficientBalance;

impl Ledger {
    /// The zXMR balance of `who`.
    pub fn zxmr_of(&self, who: &AccountId) -> Piconero {
        self.zxmr.get(who).copied().unwrap_or(0)
    }

    /// The collateral balance of `who`.
    pub fn collateral_of(&self, who: &AccountId) -> Collateral {
        self.collateral.get(who).copied().unwrap_or(0)
    }

    /// Execute `effects` in order; on failure nothing changes.
    pub fn apply(&mut self, effects: &[Effect]) -> Result<(), InsufficientBalance> {
        let mut next = self.clone();
        for e in effects {
            match *e {
                Effect::MintZxmr { to, amount } => {
                    *next.zxmr.entry(to).or_default() += amount;
                    next.supply += amount;
                }
                Effect::BurnZxmr { from, amount } => {
                    let bal = next.zxmr.entry(from).or_default();
                    *bal = bal.checked_sub(amount).ok_or(InsufficientBalance)?;
                    next.supply -= amount;
                }
                Effect::LockCollateral { from, amount } => {
                    let bal = next.collateral.entry(from).or_default();
                    *bal = bal.checked_sub(amount).ok_or(InsufficientBalance)?;
                    next.bridge_collateral += amount;
                }
                Effect::PayCollateral { to, amount } => {
                    next.bridge_collateral = next.bridge_collateral.checked_sub(amount).ok_or(InsufficientBalance)?;
                    *next.collateral.entry(to).or_default() += amount;
                }
            }
        }
        *self = next;
        Ok(())
    }
}
