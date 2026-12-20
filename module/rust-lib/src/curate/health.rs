//! What a curator watches: the stake against its minimum, each price against
//! the oldest the market accepts, the vaults by state, each vault's next duty,
//! the operators, the market's activity and the fees earned.
//!
//! The ratio tests are the program's own, on integers ([`Vault::below`]); the
//! amounts are `u128`, so none passes through a double.

use std::collections::BTreeMap;

use monero_lightclient::wide::mul_div;
use serde_json::{json, Value};

use super::changes::{self, State};
use super::fmt;
use super::model::{self, Approval, Env, Exit, Market, Request, Status, Vault};

/// The next thing the rules give the curator to do for a vault, and when it
/// is due: `tone` is `bad`, `wait`, `info` or `ok`; `due` the time from which
/// it can be done (none: nothing is due).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    pub text: String,
    pub tone: &'static str,
    pub due: Option<u64>,
}

impl Next {
    fn new(text: impl Into<String>, tone: &'static str, due: Option<u64>) -> Next {
        Next { text: text.into(), tone, due }
    }
}

/// The ratios (basis points) a vault's collateral is held to, or none for a
/// collateral index the market does not list.
fn ratios(v: &Vault, market: &Market) -> Option<(u32, u32)> {
    market.collaterals.get(v.collateral_index).map(|c| (c.spec.liquidation_ratio_bps, c.spec.secure_ratio_bps))
}

/// The next thing the program's rules give the curator to do for vault `v`
/// (liquidation.rs): flag a vault below its liquidation ratio, liquidate it
/// from `liquidation_delay` after the flag until the flag lapses (twice that),
/// and liquidate a vault that still owes at its exit deadline. Anyone may do
/// each; the curator's stake is what is lost if it is late, so it is the
/// curator's duty in practice.
pub fn next_action(v: &Vault, market: &Market, env: &Env) -> Next {
    if !v.is_active() {
        return Next::new(format!("Nothing: the vault is {}", v.status.name().to_lowercase()), "info", None);
    }
    let price = env.price_of(market, v.collateral_index);
    let below = ratios(v, market).is_some_and(|(liq, _)| v.below(liq, price.as_ref()));
    let delay = v.rules(market).liquidation_delay;
    let t = env.now;
    if below {
        if delay == 0 {
            return Next::new("Liquidate under-collateralised · due now", "bad", Some(t));
        }
        let flag = v.flagged_at.unwrap_or(0);
        let lapses = flag.saturating_add(delay.saturating_mul(2));
        if v.flagged_at.is_none() || t > lapses {
            let what =
                if v.flagged_at.is_some() { "Flag again (the last flag lapsed)" } else { "Flag under-collateralised" };
            return Next::new(format!("{what} · due now"), "bad", Some(t));
        }
        let opens = flag.saturating_add(delay);
        if t < opens {
            return Next::new(
                format!("Liquidate under-collateralised · due {}", fmt::relative(opens, t)),
                "wait",
                Some(opens),
            );
        }
        return Next::new(
            format!("Liquidate under-collateralised · due now, until the flag lapses {}", fmt::relative(lapses, t)),
            "bad",
            Some(opens),
        );
    }
    if let Some(exit) = &v.exit {
        if let (Some(announced), true) = (exit.settling, v.liable() > 0) {
            // Announced: it is settled, not liquidated for its deadline, by anyone once a later price is posted.
            let from = announced.saturating_add(crate::exits::settlement_delay_ms(market));
            return if t < from {
                Next::new(
                    format!("Settlement announced · a price observed after {} settles it", fmt::when_text(from)),
                    "info",
                    Some(from),
                )
            } else {
                Next::new("Settle the vault (its settlement is announced) · due now", "bad", Some(from))
            };
        }
        if v.liable() > 0 {
            return if t < exit.deadline {
                Next::new(
                    format!("Liquidate at its exit deadline · due {}", fmt::relative(exit.deadline, t)),
                    "info",
                    Some(exit.deadline),
                )
            } else {
                Next::new("Liquidate at its exit deadline · due now", "bad", Some(exit.deadline))
            };
        }
    }
    if price.is_none() && v.liable() > 0 {
        return Next::new("Nothing until a price is set", "wait", None);
    }
    Next::new("Nothing due", "ok", None)
}

// ── Health ──────────────────────────────────────────────────────────────

/// The first-loss stake against its minimum, in the stake token's units.
/// `state`: `ok`, `short`, `none` (no supply, or no minimum) or `noprice`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StakeHealth {
    pub have: u128,
    pub needed: u128,
    pub state: &'static str,
}

/// A collateral's price against the oldest the market accepts. `state`:
/// `fresh`, `stale` or `none`; `age` (ms) is none with no price (and negative
/// if the feed's timestamp is ahead of the clock).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceHealth {
    pub index: usize,
    pub state: &'static str,
    pub age: Option<i64>,
}

/// The vaults of the market by state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Operating and approved: vaults that take deposits.
    pub active: u64,
    /// Operating, but waiting for the curator to approve their operator.
    pub waiting: u64,
    pub winding: u64,
    pub liquidated: u64,
    pub other: u64,
    pub below_secure: u64,
    pub below_liquidation: u64,
    pub flagged: u64,
    pub due: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    pub stake: StakeHealth,
    pub prices: Vec<PriceHealth>,
    pub vaults: Counts,
}

/// What a curator watches. `vaults` are the market's (others are ignored).
pub fn health(market: &Market, vaults: &[&Vault], env: &Env) -> Health {
    let supply = market.supply;
    let bps = u128::from(market.params.min_stake_bps);
    let mut stake = StakeHealth { have: market.stake, needed: 0, state: "none" };
    if supply > 0 && bps > 0 {
        match env.price_of(market, market.stake_index) {
            None => stake.state = "noprice",
            Some(p) => {
                // ceil(supply * bps / 10000 valued at the stake token's price).
                stake.needed = supply
                    .checked_mul(bps)
                    .and_then(|s| mul_div(s, p.collateral_per_xmr, fmt::PICONERO * 10_000, true))
                    .unwrap_or(u128::MAX);
                stake.state = if stake.have >= stake.needed { "ok" } else { "short" };
            }
        }
    }
    let prices = (0..market.collaterals.len())
        .map(|index| match env.price_of(market, index) {
            None => PriceHealth { index, state: "none", age: None },
            Some(p) => {
                let age = i128::from(env.now) - i128::from(p.updated_at);
                let state = if age > i128::from(market.params.max_price_age) { "stale" } else { "fresh" };
                PriceHealth { index, state, age: Some(i64::try_from(age).unwrap_or(i64::MAX)) }
            }
        })
        .collect();
    let mut c = Counts::default();
    for v in vaults.iter().filter(|v| v.market == market.id) {
        match v.status {
            Status::Liquidated(_) => {
                c.liquidated += 1;
                continue;
            }
            Status::Closed => {
                c.other += 1;
                continue;
            }
            Status::Active => {}
        }
        if v.exit.is_some() {
            c.winding += 1;
        } else if v.is_waiting(market) {
            c.waiting += 1;
        } else {
            c.active += 1;
        }
        if let Some((liq, secure)) = ratios(v, market) {
            let price = env.price_of(market, v.collateral_index);
            if v.below(liq, price.as_ref()) {
                c.below_liquidation += 1;
            } else if v.below(secure, price.as_ref()) {
                c.below_secure += 1;
            }
        }
        if v.flagged_at.is_some() {
            c.flagged += 1;
        }
        if next_action(v, market, env).due.is_some_and(|d| d <= env.now) {
            c.due += 1;
        }
    }
    Health { stake, prices, vaults: c }
}

impl Health {
    /// `{ stake: { have, needed (decimal strings), state }, prices: [{ index,
    /// state, age }], vaults: { active, winding, … } }`.
    pub fn to_json(&self) -> Value {
        json!({
            "stake": { "have": self.stake.have.to_string(), "needed": self.stake.needed.to_string(), "state": self.stake.state },
            "prices": self.prices.iter().map(|p| json!({ "index": p.index, "state": p.state, "age": p.age })).collect::<Vec<_>>(),
            "vaults": {
                "active": self.vaults.active, "waiting": self.vaults.waiting, "winding": self.vaults.winding,
                "liquidated": self.vaults.liquidated,
                "other": self.vaults.other, "belowSecure": self.vaults.below_secure,
                "belowLiquidation": self.vaults.below_liquidation, "flagged": self.vaults.flagged,
                "due": self.vaults.due,
            },
        })
    }
}

// ── Operators ───────────────────────────────────────────────────────────

/// An operator of the market: approved, or running a vault that is active
/// (not one that waits for approval: those are [`super::waiting`]'s).
#[derive(Clone, Debug)]
pub struct OperatorRow<'a> {
    pub operator: String,
    pub approval: Option<&'a Approval>,
    pub vault: Option<&'a Vault>,
    /// The vault's exit, if it is leaving or was removed.
    pub winding: Option<&'a Exit>,
}

/// The vault an operator runs: the last active one, else the first it has.
fn vault_of<'a>(vaults: &[&'a Vault], operator: &str) -> Option<&'a Vault> {
    let mut found = None;
    for v in vaults.iter().filter(|v| v.operator == operator) {
        if v.is_active() || found.is_none() {
            found = Some(*v);
        }
    }
    found
}

/// Every operator of the market that is approved (by account), or has a vault
/// that is still active (by the order of the vaults). `vaults` are the
/// market's.
pub fn operators<'a>(market: &'a Market, vaults: &[&'a Vault]) -> Vec<OperatorRow<'a>> {
    let mut rows: Vec<OperatorRow<'a>> = vec![];
    let mut at: Vec<String> = vec![];
    for (k, approval) in &market.approvals {
        let op = fmt::hex(k);
        let v = vault_of(vaults, &op);
        rows.push(OperatorRow {
            operator: op.clone(),
            approval: Some(approval),
            vault: v,
            winding: v.and_then(|v| v.exit.as_ref()),
        });
        at.push(op);
    }
    for v in vaults {
        if at.contains(&v.operator) || !v.is_active() || v.is_waiting(market) {
            continue;
        }
        at.push(v.operator.clone());
        rows.push(OperatorRow {
            operator: v.operator.clone(),
            approval: None,
            vault: Some(v),
            winding: v.exit.as_ref(),
        });
    }
    rows
}

/// An operator that could be approved in the market, and where it runs a vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applicant {
    pub operator: String,
    pub vaults: Vec<u64>,
}

/// The operators that could be approved in `market`: those that run an active
/// vault anywhere on the bridge (`vaults`, every market's) and are not
/// approved here, nor already proposed for approval on the timelock (an
/// expired proposal does not count). An operator whose vault waits for
/// approval here is not one: it is on the curator's waiting list
/// ([`super::waiting`]). In the order their first vault was opened.
pub fn applicants(market: &Market, vaults: &[Vault], env: &Env) -> Vec<Applicant> {
    let approved: Vec<String> = market.approvals.keys().map(|k| fmt::hex(k)).collect();
    let proposed: Vec<String> = changes::pending(market, env.now)
        .iter()
        .filter(|c| c.state != State::Expired)
        .filter_map(|c| match c.change {
            model::Change::ApproveOperator { operator, .. } => Some(fmt::hex(operator)),
            _ => None,
        })
        .collect();
    let here: Vec<&str> =
        vaults.iter().filter(|v| v.market == market.id && v.is_waiting(market)).map(|v| v.operator.as_str()).collect();
    let mut out: Vec<Applicant> = vec![];
    for v in vaults.iter().filter(|v| v.is_active()) {
        if approved.contains(&v.operator) || proposed.contains(&v.operator) || here.contains(&v.operator.as_str()) {
            continue;
        }
        let i = match out.iter().position(|a| a.operator == v.operator) {
            Some(i) => i,
            None => {
                out.push(Applicant { operator: v.operator.clone(), vaults: vec![] });
                out.len() - 1
            }
        };
        if !out[i].vaults.contains(&v.market) {
            out[i].vaults.push(v.market);
        }
    }
    out
}

// ── Money made, and the market's activity ───────────────────────────────

/// What the curator's fee has paid in one token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fee {
    /// The collateral's index in the market.
    pub index: usize,
    pub amount: u128,
    pub deposits: u64,
}

/// A number in a record, written as a JSON number or a decimal string.
pub fn big(v: &Value) -> u128 {
    match v {
        Value::Number(n) => n.as_u64().map_or(0, u128::from),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// What the curator's fee has paid so far: for each token a vault of the
/// market holds, from the deposits minted. The program pays it to the curator
/// when each deposit is minted, so there is nothing left to claim. `vaults`
/// are the market's.
pub fn fees_earned(vaults: &[&Vault], deposits: &[Request]) -> Vec<Fee> {
    let mut by: BTreeMap<usize, Fee> = BTreeMap::new();
    for d in deposits.iter().filter(|d| d.tag() == "Minted") {
        let Some(v) = vaults.iter().find(|v| v.id == d.vault) else { continue };
        let fee = big(d.body().get("curator_fee").unwrap_or(&Value::Null));
        let e = by.entry(v.collateral_index).or_insert(Fee { index: v.collateral_index, amount: 0, deposits: 0 });
        e.amount = e.amount.saturating_add(fee);
        e.deposits += 1;
    }
    by.into_values().collect()
}

/// One line of a market's activity. `kind`: `deposit`, `redemption`,
/// `vault`, `change`; `tone`: `bad`, `wait` or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub id: u64,
    pub kind: &'static str,
    pub text: String,
    pub tone: &'static str,
}

/// The market's activity, newest first. Every request, vault and change takes
/// its id from one counter, so the ids order them in time. A change that was
/// executed or cancelled is no longer in the records. `vaults` are the
/// market's; a request of another market's vault is not listed.
pub fn activity(
    market: &Market,
    vaults: &[&Vault],
    deposits: &[Request],
    redemptions: &[Request],
    env: &Env,
) -> Vec<Activity> {
    let who = |r: &Request, mine: &Vault| format!("{} · vault {}", env.name_of(&mine.operator), r.vault);
    let mut out = vec![];
    for v in vaults {
        let st = v.status.name();
        out.push(Activity {
            id: v.id,
            kind: "vault",
            tone: if matches!(v.status, Status::Liquidated(_)) { "bad" } else { "" },
            text: format!(
                "Vault {} of {} opened{}",
                v.id,
                env.name_of(&v.operator),
                if v.is_active() { String::new() } else { format!(", now {}", st.to_lowercase()) }
            ),
        });
    }
    for d in deposits {
        let Some(mine) = vaults.iter().find(|v| v.id == d.vault) else { continue };
        let st = d.tag();
        let text = match st.as_str() {
            "Minted" => format!(
                "Deposit {} minted {} zXMR ({})",
                d.id,
                fmt::xmr(big(d.body().get("credit").unwrap_or(&Value::Null)), 4),
                who(d, mine)
            ),
            "AwaitingKeyImage" => {
                format!("Deposit {}: payment proven, waiting for the operator's key image ({})", d.id, who(d, mine))
            }
            "AwaitingPayment" => format!(
                "Deposit {} of {} XMR requested, waiting for the payment ({})",
                d.id,
                fmt::xmr(u128::from(d.requested.unwrap_or(0)), 4),
                who(d, mine)
            ),
            _ => format!("Deposit {} {} ({})", d.id, st.to_lowercase(), who(d, mine)),
        };
        out.push(Activity {
            id: d.id,
            kind: "deposit",
            text,
            tone: if st == "AwaitingKeyImage" { "wait" } else { "" },
        });
    }
    for r in redemptions {
        let Some(mine) = vaults.iter().find(|v| v.id == r.vault) else { continue };
        let st = r.tag();
        let amount = fmt::xmr(u128::from(r.amount.unwrap_or(0)), 4);
        let text = match st.as_str() {
            "Paid" => format!("Redemption {} of {amount} XMR paid ({})", r.id, who(r, mine)),
            "Pending" => format!(
                "Redemption {} of {amount} XMR waiting to be paid, due {} ({})",
                r.id,
                fmt::when_text(big(r.body().get("deadline").unwrap_or(&Value::Null)) as u64),
                who(r, mine)
            ),
            "Defaulted" => format!(
                "Redemption {} of {amount} XMR not paid in time: the user was paid collateral ({})",
                r.id,
                who(r, mine)
            ),
            "LateSettled" => format!(
                "Redemption {} of {amount} XMR not paid in time: the user was paid collateral, and the late payment is accounted for ({})",
                r.id,
                who(r, mine)
            ),
            _ => format!("Redemption {} {} ({})", r.id, st.to_lowercase(), who(r, mine)),
        };
        let tone = match st.as_str() {
            "Defaulted" | "LateSettled" => "bad",
            "Pending" => "wait",
            _ => "",
        };
        out.push(Activity { id: r.id, kind: "redemption", text, tone });
    }
    for c in changes::pending(market, env.now) {
        let when = match c.state {
            State::Waiting => format!("effective {}", fmt::when_text(c.executable_at)),
            State::Due => "due now".to_owned(),
            State::Expired => "expired".to_owned(),
        };
        out.push(Activity {
            id: c.id,
            kind: "change",
            tone: if c.state == State::Expired { "bad" } else { "wait" },
            text: format!("Change proposed: {}, {when}", changes::change_line(market, &c, env)),
        });
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.id));
    out
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::curate::model::Records;

    const FIXTURE: &str = include_str!("../../../../ui/tests/fixtures/demo.json");

    pub(crate) fn fixture() -> Value {
        serde_json::from_str(FIXTURE).expect("the demo fixture is JSON")
    }

    pub(crate) fn env_of(f: &Value) -> Env {
        let e = serde_json::json!({ "now": f["now"], "names": f["extras"]["names"], "meta": f["extras"]["tokens"],
                                    "oracle": f["calls"]["oracle_status"] });
        Env::from_json(&e.to_string()).unwrap()
    }

    pub(crate) fn records_of(f: &Value) -> Records {
        Records::from_json(&f["calls"]["records"]).unwrap()
    }

    fn vault_json(f: &mut Value, id: u64) -> &mut Value {
        f["calls"]["records"]["vault"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == id).unwrap()
    }

    fn setup(f: &Value) -> (Records, Env) {
        (records_of(f), env_of(f))
    }

    #[test]
    fn next_action_vault_by_vault() {
        let mut f = fixture();
        let now = f["now"].as_u64().unwrap();
        let (r, env) = setup(&f);
        let m = r.market(1).unwrap();
        assert_eq!(next_action(r.vault(4).unwrap(), m, &env).text, "Nothing due");
        // Leaving, owing: liquidate at the deadline, 9 days off.
        let leaving = next_action(r.vault(12).unwrap(), m, &env);
        assert_eq!(leaving.text, "Liquidate at its exit deadline · due in 9 days");
        assert_eq!(leaving.due, r.vault(12).unwrap().exit.as_ref().map(|e| e.deadline));
        // Below the liquidation ratio and not flagged: flag, now.
        vault_json(&mut f, 4)["collateral"] = "70000000000".into();
        let low = |f: &Value| {
            let (r, env) = setup(f);
            next_action(r.vault(4).unwrap(), r.market(1).unwrap(), &env)
        };
        assert_eq!(low(&f).text, "Flag under-collateralised · due now");
        // Flagged 20 min ago, one hour of delay: liquidation opens in 40 min.
        vault_json(&mut f, 4)["flagged_at"] = (now - 20 * 60_000).into();
        assert_eq!(low(&f).text, "Liquidate under-collateralised · due in 40 min");
        // Past the delay: due now, until the flag lapses.
        vault_json(&mut f, 4)["flagged_at"] = (now - 90 * 60_000).into();
        assert!(low(&f).text.starts_with("Liquidate under-collateralised · due now, until the flag lapses in 30 min"));
        // A lapsed flag is set again.
        vault_json(&mut f, 4)["flagged_at"] = (now - 3 * 3_600_000).into();
        assert_eq!(low(&f).text, "Flag again (the last flag lapsed) · due now");
        assert_eq!(low(&f).tone, "bad");
        let mut g = fixture();
        vault_json(&mut g, 4)["status"] = "Closed".into();
        assert_eq!(low(&g).text, "Nothing: the vault is closed");
        assert_eq!(low(&g).due, None);
    }

    #[test]
    fn next_action_without_a_price_or_a_delay() {
        let f = fixture();
        let (r, mut env) = setup(&f);
        // Market 8's feed holds no price.
        let m8 = r.market(8).unwrap();
        assert_eq!(next_action(r.vault(13).unwrap(), m8, &env).text, "Nothing until a price is set");
        // No oracle at all, on market 1.
        env.oracle = None;
        let m = r.market(1).unwrap();
        assert_eq!(next_action(r.vault(4).unwrap(), m, &env).tone, "wait");
    }

    #[test]
    fn health_of_the_market() {
        let mut f = fixture();
        let now = f["now"].as_u64().unwrap();
        let (r, env) = setup(&f);
        let m = r.market(1).unwrap();
        let vaults = r.vaults_of(1);
        let h = health(m, &vaults, &env);
        assert_eq!(h.stake.state, "ok");
        assert_eq!(h.prices.iter().map(|p| p.state).collect::<Vec<_>>(), ["fresh", "fresh"]);
        assert_eq!(h.vaults.active, 4);
        assert_eq!(h.vaults.winding, 1);
        // Vault 11 is under its liquidation ratio and unflagged: its flag is due.
        assert_eq!(h.vaults.below_liquidation, 1);
        assert_eq!(h.vaults.due, 1);
        // The stake needed: ceil(supply * 10% at the stake's price): 120,460 XMR at 165.8 USDL.
        assert_eq!(h.stake.have, 40_000_000_000);
        assert_eq!(h.stake.needed, 1_204_600_000_000_000u128 * 1000 * 165_800_000 / 10_000 / fmt::PICONERO);
        let j = h.to_json();
        assert_eq!(j["stake"]["state"], "ok");
        assert_eq!(j["vaults"]["belowLiquidation"], 1);
        assert_eq!(j["prices"][0]["age"], 120_000);
        // A stake of 1,000 is short.
        f["calls"]["records"]["market"][0]["stake"] = "1000".into();
        let (r, env) = setup(&f);
        let h = health(r.market(1).unwrap(), &r.vaults_of(1), &env);
        assert_eq!(h.stake.state, "short");
        // Two hours later both prices are stale.
        let mut later = env.clone();
        later.now = now + 2 * 3_600_000;
        let h = health(r.market(1).unwrap(), &r.vaults_of(1), &later);
        assert_eq!(h.prices.iter().map(|p| p.state).collect::<Vec<_>>(), ["stale", "stale"]);
    }

    #[test]
    fn health_stake_states() {
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["supply"] = 0.into();
        let (r, env) = setup(&f);
        let h = health(r.market(1).unwrap(), &r.vaults_of(1), &env);
        assert_eq!((h.stake.state, h.stake.needed), ("none", 0));
        // Market 8's stake token has no price on its feed.
        let (r, env) = setup(&fixture());
        let h = health(r.market(8).unwrap(), &r.vaults_of(8), &env);
        assert_eq!(h.stake.state, "noprice");
        assert_eq!(h.prices[0].state, "none");
        assert_eq!(h.prices[0].age, None);
    }

    #[test]
    fn operators_and_applicants() {
        let f = fixture();
        let (r, env) = setup(&f);
        let m = r.market(1).unwrap();
        let rows = operators(m, &r.vaults_of(1));
        // Five approved, plus the operators with an active vault that are not approved.
        assert!(rows.len() >= 5);
        for a in m.approvals.keys() {
            assert!(rows.iter().any(|row| &row.operator == a && row.approval.is_some()));
        }
        // An operator row's vault is its last active one.
        for row in &rows {
            if let Some(v) = row.vault {
                assert_eq!(v.operator, row.operator);
            }
        }
        // The leaving vault is shown as winding.
        let leaving = r.vault(12).unwrap();
        let row = rows.iter().find(|row| row.operator == leaving.operator).unwrap();
        assert_eq!(row.winding.map(|e| e.kind.as_str()), Some("Leaving"));
        // Applicants are not approved here nor proposed (an approval is pending for 0ebf…).
        let people = applicants(m, &r.vaults, &env);
        for a in &people {
            assert!(!m.approvals.contains_key(&a.operator));
            assert_ne!(a.operator, "0ebf0451b85b7df378e8a549ec48882842459fdbcfa5b879c33223ed086abadc");
            assert!(!a.vaults.is_empty());
        }
        // No operator is listed twice.
        let mut names: Vec<_> = people.iter().map(|a| &a.operator).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), people.len());
    }

    #[test]
    fn fees_of_the_market() {
        let f = fixture();
        let (r, _) = setup(&f);
        let fees = fees_earned(&r.vaults_of(1), &r.deposits);
        assert_eq!(fees.len(), 1);
        assert_eq!(fees[0].index, 0);
        assert_eq!(fees[0].amount, 780_000);
        assert_eq!(fees[0].deposits, 1);
        assert!(fees_earned(&r.vaults_of(1), &[]).is_empty());
        // Sums past 2^64 are exact.
        let mut g = fixture();
        for d in g["calls"]["records"]["deposit"].as_array_mut().unwrap() {
            if let Some(b) = d["status"].get_mut("Minted") {
                b["curator_fee"] = "18446744073709551615".into();
            }
        }
        let (r, _) = setup(&g);
        let fees = fees_earned(&r.vaults_of(1), &r.deposits);
        assert_eq!(fees[0].amount, 18_446_744_073_709_551_615u128 * u128::from(fees[0].deposits));
    }

    #[test]
    fn activity_newest_first() {
        let f = fixture();
        let (r, env) = setup(&f);
        let m = r.market(1).unwrap();
        let vaults = r.vaults_of(1);
        let feed = activity(m, &vaults, &r.deposits, &r.redemptions, &env);
        assert!(feed.len() > 5);
        for w in feed.windows(2) {
            assert!(w[0].id > w[1].id, "newest first");
        }
        assert_eq!(feed[0].id, 28);
        assert!(feed[0].text.starts_with("Vault 28 of reed"), "{}", feed[0].text);
        assert_eq!(feed[0].kind, "vault");
        let change = feed.iter().find(|a| a.id == 25).unwrap();
        assert!(change.text.starts_with("Change proposed: Withdraw"), "{}", change.text);
        assert_eq!(change.kind, "change");
        // Another market's deposits are not this one's.
        assert!(feed.iter().all(|a| a.kind != "deposit" || a.text.contains('(')));
        let minted = feed.iter().find(|a| a.id == 14).unwrap();
        assert_eq!(minted.kind, "deposit");
        assert!(minted.text.starts_with("Deposit 14 minted 4.75 zXMR ("), "{}", minted.text);
        let key = feed.iter().find(|a| a.id == 15).unwrap();
        assert_eq!(key.tone, "wait");
        let paid = feed.iter().find(|a| a.id == 16).unwrap();
        assert!(paid.text.starts_with("Redemption 16 of 0.8 XMR paid ("), "{}", paid.text);
        let pending = feed.iter().find(|a| a.id == 19).unwrap();
        assert!(pending.text.contains("waiting to be paid, due 2026-12-"), "{}", pending.text);
        assert_eq!(pending.tone, "wait");
        let opened = feed.iter().find(|a| a.id == 12).unwrap();
        assert!(opened.text.ends_with("opened"), "{}", opened.text);
    }
}
