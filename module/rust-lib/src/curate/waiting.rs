//! The vaults that wait for the curator's approval: an operator registers
//! first, with its collateral locked and its reserve and terms set, and the
//! curator approves it after. The vault takes no deposit until then.
//!
//! What such a vault is worth and secures, and where its approval is; the curator's list is
//! [`super::operators`].

use monero_lightclient::wide::mul_div;

use super::changes::{self, State};
use super::fmt;
use super::model::{Env, Market, Vault};

/// What the vault's collateral is worth in XMR (piconero) at the market's
/// price; `None` without a price.
pub fn worth(v: &Vault, market: &Market, env: &Env) -> Option<u128> {
    let price = env.price_of(market, v.collateral_index)?.collateral_per_xmr;
    mul_div(v.collateral, fmt::PICONERO, price, false)
}

/// What the vault's collateral secures at the secure ratio and the market's
/// price: the most XMR (piconero) the vault could owe with it; `None` without
/// a price.
pub fn secured(v: &Vault, market: &Market, env: &Env) -> Option<u128> {
    let price = env.price_of(market, v.collateral_index)?.collateral_per_xmr;
    let ratio = u128::from(market.collaterals.get(v.collateral_index)?.spec.secure_ratio_bps);
    let num = v.collateral.checked_mul(fmt::PICONERO)?.checked_mul(10_000)?;
    num.checked_div(ratio.checked_mul(price)?)
}

/// The approval's words, from where the approval of the vault's operator is:
/// `(kind, text)`, the kind being `"none"` (nothing proposed), `"waiting"` (on
/// the timelock) or `"due"` (it takes effect when someone executes it).
pub fn approval_line(market: &Market, operator: &str, now: u64) -> (&'static str, String) {
    match changes::approval_proposal(market, operator, now) {
        None => ("none", "Waiting for the curator's approval".to_owned()),
        Some(p) if p.state == State::Due => {
            ("due", "Approval proposed, due: it takes effect once it is executed".to_owned())
        }
        Some(p) => ("waiting", format!("Approval proposed, takes effect at {}", fmt::when_text(p.executable_at))),
    }
}

/// The vault's reserve address as the records write it, or "".
pub fn reserve_text(v: &Vault) -> String {
    v.reserve_address.as_str().unwrap_or_default().to_owned()
}

/// "bond 5%, fee 0.3%".
pub fn terms_text(v: &Vault) -> String {
    format!(
        "Bond {} of each deposit, operator fee {}",
        fmt::bps(u64::from(v.terms.bond_bps)),
        fmt::bps(u64::from(v.terms.operator_fee_bps))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};

    #[test]
    fn what_a_waiting_vault_is_worth_and_secures() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let dune = r.vault(27).unwrap();
        // 10,000 USDL is about 60 XMR at the price; at the secure ratio it covers less.
        assert_eq!(worth(dune, m, &env), Some(60_313_630_880_579));
        let secured = secured(dune, m, &env).unwrap();
        assert!(secured > 0 && secured < 60_313_630_880_579);
        assert_eq!(reserve_text(dune).len(), 95);
        assert_eq!(terms_text(dune), "Bond 5% of each deposit, operator fee 0.25%");
    }

    #[test]
    fn the_approval_line_says_where_the_approval_is() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let dune = "33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c";
        let reed = "42ba71c77bea2bee92a84110f60fd4b5dd8a7b804c668b8587b92ace831252f4";
        assert_eq!(approval_line(m, dune, env.now).0, "due");
        assert_eq!(approval_line(m, reed, env.now), ("none", "Waiting for the curator's approval".to_owned()));
    }
}
