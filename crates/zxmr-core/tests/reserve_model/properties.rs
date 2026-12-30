//! What must hold in every state, read from the bridge's public state.

use std::collections::BTreeMap;

use monero_lightclient::Hash;
use zxmr_core::{
    AccountId, Bridge, ChallengeStatus, Collateral, DepositStatus, Effect, HandoverStatus, MarketId, OutputStatus,
    Piconero, RedemptionStatus, VaultStatus,
};

use super::{
    chain::{ModelChain, Place, FEE},
    steps::State,
};

/// What the bridge's effects did to the tokens: each market's escrow, by
/// token, and its zXMR supply.
#[derive(Clone, Default)]
pub struct Tokens {
    pub escrow: BTreeMap<(MarketId, AccountId), Collateral>,
    pub supply: BTreeMap<MarketId, Piconero>,
}

impl Tokens {
    pub fn apply(&mut self, effects: &[Effect]) -> Result<(), String> {
        for e in effects {
            match *e {
                Effect::MintZxmr { market, amount, .. } => *self.supply.entry(market).or_default() += amount,
                Effect::BurnZxmr { market, amount, .. } => {
                    let s = self.supply.entry(market).or_default();
                    *s = s.checked_sub(amount).ok_or("supply: burns more zXMR than there is")?;
                }
                Effect::LockCollateral { market, token, amount, .. } => {
                    *self.escrow.entry((market, token)).or_default() += amount;
                }
                Effect::PayCollateral { market, token, amount, .. } => {
                    let held = self.escrow.entry((market, token)).or_default();
                    *held = held.checked_sub(amount).ok_or("escrow: pays more than the market's escrow holds")?;
                }
            }
        }
        Ok(())
    }
}

/// The first property `s` breaks, if any.
pub fn check(s: &State, on_monero: bool) -> Result<(), String> {
    backing(&s.bridge, &s.chain)?;
    if on_monero {
        backing_on_monero(&s.bridge, &s.chain)?;
    }
    counters(&s.bridge, &s.chain)?;
    tokens(&s.bridge, &s.tokens)
}

/// The XMR of `vault` the bridge watches (live registered outputs, and paid
/// handovers whose key image is still due, or the vault is slashed), and the
/// Monero fees its justified spends paid.
fn watched(b: &Bridge, chain: &ModelChain, vault: usize, exists: impl Fn(Option<usize>) -> bool) -> (u128, u128) {
    let id = chain.menu.vaults[vault];
    let (mut xmr, mut spenders) = (0u128, Vec::new());
    for (ki, made_by, _) in chain.menu.reserve_outputs() {
        match b.registered_output(&ki) {
            Some(o) if o.vault == id => match o.status {
                OutputStatus::Live if exists(made_by) => xmr += u128::from(o.amount),
                OutputStatus::Spent { tx_hash, .. } => spenders.push(tx_hash),
                _ => {}
            },
            _ => {}
        }
    }
    for h in (1..b.globals().next_id).filter_map(|i| b.handover(i)) {
        if let HandoverStatus::Paid { to, output, .. } = h.status {
            if to == id {
                xmr += u128::from(output.amount);
            }
        }
    }
    spenders.sort_unstable();
    spenders.dedup();
    (xmr, u128::from(FEE) * spenders.len() as u128)
}

/// THE property. An active vault's watched XMR covers what it owes: zXMR
/// issued, redemptions not paid, and what late payments may still take. Less
/// means XMR left the reserve and nobody can report it.
fn backing(b: &Bridge, chain: &ModelChain) -> Result<(), String> {
    for (i, id) in chain.menu.vaults.iter().enumerate() {
        let v = b.vault(*id).expect("vault");
        if v.status != VaultStatus::Active {
            continue;
        }
        let (xmr, fees) = watched(b, chain, i, |_| true);
        let owed = u128::from(v.issued) + u128::from(v.to_be_redeemed) + u128::from(v.left_over);
        if xmr + fees < owed {
            return Err(format!("backing: vault {i} is watched for {xmr} piconero (+{fees} of fees) and owes {owed}"));
        }
    }
    Ok(())
}

/// The same, counting only outputs that exist on Monero, once every spend an
/// orphaned block had justified was reported and nothing is open.
fn backing_on_monero(b: &Bridge, chain: &ModelChain) -> Result<(), String> {
    let orphaned = |t: usize| matches!(chain.at[t], Place::Orphaned(_));
    for (i, id) in chain.menu.vaults.iter().enumerate() {
        let v = b.vault(*id).expect("vault");
        let stale = chain.menu.reserve_outputs().any(|(ki, _, _)| {
            matches!(b.registered_output(&ki).map(|o| o.status), Some(OutputStatus::Spent { tx_hash, .. })
                if chain.menu.txs.iter().enumerate().any(|(t, tx)| tx.sim.hash == tx_hash && orphaned(t)))
        });
        if v.status != VaultStatus::Active || v.open_challenges > 0 || stale {
            continue;
        }
        let (xmr, fees) = watched(b, chain, i, |by| by.is_none_or(|t| chain.mined(t)));
        let owed = u128::from(v.issued) + u128::from(v.to_be_redeemed);
        if xmr + fees < owed {
            return Err(format!(
                "backing on Monero: vault {i} is watched for {xmr} piconero that exist (+{fees} of fees) and owes {owed}"
            ));
        }
    }
    Ok(())
}

/// Each vault's counters are the sums of the records behind them.
fn counters(b: &Bridge, chain: &ModelChain) -> Result<(), String> {
    let ids = 1..b.globals().next_id;
    for (i, id) in chain.menu.vaults.iter().enumerate() {
        let v = b.vault(*id).expect("vault");
        let is = |what: &str, counter: u64, records: u64| {
            if counter == records {
                Ok(())
            } else {
                Err(format!("counters: vault {i}'s {what} is {counter}, its records add up to {records}"))
            }
        };
        let live =
            |ki: &Hash| b.registered_output(ki).copied().filter(|o| o.vault == *id && o.status == OutputStatus::Live);
        is("held", v.held, chain.menu.reserve_outputs().filter_map(|(ki, _, _)| live(&ki).map(|o| o.amount)).sum())?;
        let pending = ids.clone().filter_map(|r| b.redemption(r)).filter(|r| r.vault == *id);
        let pending = pending.filter(|r| matches!(r.status, RedemptionStatus::Pending { .. }));
        is("to_be_redeemed", v.to_be_redeemed, pending.map(|r| r.amount).sum())?;
        let accepted = || {
            ids.clone().filter_map(|h| b.handover(h)).filter_map(|h| match h.status {
                HandoverStatus::Accepted { to, .. } => Some((h.from, to, h.amount)),
                _ => None,
            })
        };
        is("handing_over", v.handing_over, accepted().filter(|h| h.0 == *id).map(|h| h.2).sum())?;
        is("to_be_received", v.to_be_received, accepted().filter(|h| h.1 == *id).map(|h| h.2).sum())?;
        let deposits = ids.clone().filter_map(|d| b.deposit(d)).filter(|d| d.vault == *id);
        let to_be_issued = deposits.map(|d| match d.status {
            DepositStatus::AwaitingPayment { .. } => d.requested,
            DepositStatus::AwaitingKeyImage { credit, .. } => credit,
            _ => 0,
        });
        is("to_be_issued", v.to_be_issued, to_be_issued.sum())?;
        let open = chain.menu.txs.iter().filter_map(|t| b.challenge(*id, &t.sim.hash));
        let open = open.filter(|c| c.status == ChallengeStatus::Open).count();
        is("open_challenges", v.open_challenges.into(), open as u64)?;
        // Once liquidated, holders burn `issued` whatever was being handed over.
        if v.status == VaultStatus::Active && v.handing_over > v.issued {
            return Err(format!("counters: vault {i} hands over more than it issued"));
        }
        if v.is_finished() && (v.obligations() > 0 || v.to_be_received > 0) {
            return Err(format!("finished: vault {i} gave its collateral back and still owes {}", v.committed()));
        }
        if let Some(l) = v.liquidation() {
            // Or the first to claim leave nothing for the last.
            if v.liable() > l.obligations {
                return Err(format!("counters: vault {i} owes {} at a rate fixed for {}", v.liable(), l.obligations));
            }
        }
    }
    Ok(())
}

/// Escrow holds exactly what the records say, and the zXMR in circulation is
/// what the vaults issued.
fn tokens(b: &Bridge, t: &Tokens) -> Result<(), String> {
    for ((market, token), held) in &t.escrow {
        let recorded = b.total_collateral(token);
        if *held != recorded {
            return Err(format!("escrow: market {market} holds {held}, its records say {recorded}"));
        }
    }
    for (market, supply) in &t.supply {
        let issued: u64 = b.vaults().filter(|v| v.market == *market).map(|v| v.issued).sum();
        if *supply != issued {
            return Err(format!("supply: {supply} piconero of zXMR circulate, the vaults issued {issued}"));
        }
    }
    Ok(())
}
