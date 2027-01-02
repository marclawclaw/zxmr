//! The market's changes on the timelock, in words.

use super::fmt;
use super::model::{Change, Env, Market};
use super::params;

/// Where a change on the timelock is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    /// Anyone may execute it, however long after: a change does not expire.
    Due,
    /// A replacement of the parameters made before they last changed: the program refuses it
    /// (`StaleParams`), and only cancelling clears it.
    Stale,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Due => "due",
            State::Stale => "stale",
        }
    }
}

/// A pending change with its timing.
#[derive(Clone, Debug)]
pub struct Pend<'a> {
    pub id: u64,
    pub change: &'a Change,
    pub executable_at: u64,
    pub state: State,
}

impl Pend<'_> {
    pub fn kind(&self) -> &'static str {
        self.change.kind()
    }
}

/// The market's changes, soonest to execute first (then by id).
pub fn pending<'a>(market: &'a Market, now: u64) -> Vec<Pend<'a>> {
    let mut out: Vec<Pend<'a>> = market
        .pending
        .iter()
        .map(|(&id, p)| {
            let stale = matches!(p.change, Change::SetParams(_)) && p.params_version != market.params_version;
            let state = if stale {
                State::Stale
            } else if now < p.executable_at {
                State::Waiting
            } else {
                State::Due
            };
            Pend { id, change: &p.change, executable_at: p.executable_at, state }
        })
        .collect();
    out.sort_by_key(|p| (p.executable_at, p.id));
    out
}

/// Why the market takes no proposal now, or "": it holds the most changes it may
/// ([`zxmr_core::MAX_PENDING_CHANGES`]), and none expires.
pub fn full_reason(market: &Market) -> String {
    let waiting = market.pending.len();
    if waiting < zxmr_core::MAX_PENDING_CHANGES {
        return String::new();
    }
    format!("{waiting} changes are waiting on the timelock, the most a market may have. Execute or cancel one first.")
}

/// The approval of `operator` on the timelock: the one that takes effect first. `None` if there is none.
pub fn approval_proposal<'a>(market: &'a Market, operator: &str, now: u64) -> Option<Pend<'a>> {
    let who = fmt::hex(operator);
    pending(market, now)
        .into_iter()
        .find(|p| matches!(p.change, Change::ApproveOperator { operator: o, .. } if fmt::hex(o) == who))
}

/// A pending `SetParams` that would set a parameter to another value than it
/// has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingParam {
    pub id: u64,
    /// The value it would set.
    pub value: u128,
    pub executable_at: u64,
    pub state: State,
}

/// The pending `SetParams` that would set `key` to another value than it has,
/// the first to execute among them (the others are stale once it has: the program
/// refuses them); `None` if there is none, or only stale ones.
pub fn pending_param(market: &Market, key: &str, now: u64) -> Option<PendingParam> {
    let mut found = None;
    for p in pending(market, now) {
        let Change::SetParams(next) = p.change else { continue };
        if p.state == State::Stale {
            continue;
        }
        let value = params::get(next, key);
        if value != params::get(&market.params, key) {
            found = Some(PendingParam { id: p.id, value, executable_at: p.executable_at, state: p.state });
            break;
        }
    }
    found
}

/// A change's words, for the lists: "Approve North · abcd…wxyz".
pub fn change_line(market: &Market, p: &Pend, env: &Env) -> String {
    match p.change {
        Change::ApproveOperator { operator } => {
            let who = env.name_of(operator);
            if market.approvals.contains_key(&fmt::hex(operator)) {
                format!("Approve {who} (approved already: nothing changes)")
            } else {
                format!("Approve {who}")
            }
        }
        Change::SetParams(next) => {
            let diffs: Vec<String> = params::fields()
                .filter(|f| params::get(next, f.key) != params::get(&market.params, f.key))
                .map(|f| format!("{} {} to {}", f.label, params::text(f, &market.params), params::text(f, next)))
                .collect();
            let what = if diffs.is_empty() { "no value differs from today's".to_owned() } else { diffs.join("; ") };
            format!("Market parameters: {what}")
        }
        Change::ListCollateral(spec) => format!(
            "List {} as collateral, secure at {}, liquidated below {}",
            env.token_label(&spec.token),
            fmt::bps(u64::from(spec.secure_ratio_bps)),
            fmt::bps(u64::from(spec.liquidation_ratio_bps))
        ),
        Change::SetFeed { index, feed, .. } => {
            let what = match market.collaterals.get(*index) {
                Some(c) => env.token_label(&c.spec.token),
                None => format!("collateral {index}"),
            };
            format!("Point {what} at the price feed {}", crate::address::account_short(&fmt::hex(feed)))
        }
        Change::Unstake { amount } => {
            let meta = env.stake_meta(market);
            format!("Withdraw {} of the first-loss stake", fmt::units(*amount, meta.as_ref()))
        }
        Change::SetMinCollateral { index, amount } => match market.collaterals.get(*index) {
            Some(c) => {
                let meta = env.token_meta(&c.spec.token);
                format!(
                    "A vault registers with {} (now {})",
                    if *amount == 0 {
                        "no minimum".to_owned()
                    } else {
                        format!("at least {}", fmt::units(*amount, meta.as_ref()))
                    },
                    fmt::minimum(c.spec.min_collateral, meta.as_ref())
                )
            }
            None => format!("A vault registers with at least {amount} of collateral {index}"),
        },
    }
}

/// What a proposal on the timelock does: when it is due. It stays until it is executed or cancelled.
pub fn timelock_effect(market: &Market, now: u64) -> String {
    let at = now.saturating_add(market.params.timelock);
    format!(
        "Proposed now, not applied yet. It waits out the market's timelock of {}: anyone may execute it from about {}, whenever after that, until it is executed or you cancel it. Until then holders and operators can still leave under today's rules.",
        fmt::duration(market.params.timelock),
        fmt::when_text(at)
    )
}

/// The demo fixture, for the tests of the curator's files.
#[cfg(test)]
pub(crate) mod testkit {
    use serde_json::Value;

    use crate::curate::model::{Env, Records};

    const FIXTURE: &str = include_str!("../../../../ui/tests/fixtures/demo.json");

    pub fn fixture() -> Value {
        serde_json::from_str(FIXTURE).unwrap()
    }

    pub fn records_of(f: &Value) -> Records {
        Records::from_json(&f["calls"]["records"]).unwrap()
    }

    /// The view's context at the fixture's clock.
    pub fn env_of(f: &Value) -> Env {
        let env = serde_json::json!({
            "now": f["now"], "names": f["extras"]["names"], "meta": f["extras"]["tokens"],
            "oracle": f["calls"]["oracle_status"]
        });
        Env::from_json(&env.to_string()).unwrap()
    }
}

#[cfg(test)]
mod tests {

    use super::testkit::{env_of, fixture, records_of};
    use super::*;

    #[test]
    fn pending_changes_and_their_timing() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let list = pending(m, env.now);
        // Soonest first: the two that are due (24, 26), then the ones that execute in 2 and 3 days.
        assert_eq!(list.iter().map(|c| c.id).collect::<Vec<_>>(), [24, 26, 23, 22, 25]);
        let by = |id: u64| list.iter().find(|c| c.id == id).unwrap();
        assert_eq!(by(24).state, State::Due);
        assert_eq!(by(23).state, State::Waiting);
        assert_eq!(by(24).kind(), "SetFeed");
        assert_eq!(by(24).state.as_str(), "due");
        // Change 22 sets the same fee as now, so nothing differs for it.
        assert_eq!(pending_param(m, "curator_fee_bps", env.now), None);
        assert!(change_line(m, by(22), &env).ends_with("no value differs from today's"));
        assert!(change_line(m, by(24), &env).contains("price feed BeAYLy…FJ6E"));
        assert!(change_line(m, by(25), &env).starts_with("Withdraw 5,000 USDL"));
        assert_eq!(change_line(m, by(23), &env), "Approve quarry-2 · zZeMcY…vYio");
        assert_eq!(change_line(m, by(24), &env), "Point LGO (native) at the price feed BeAYLy…FJ6E");

        // A pending SetParams that differs: the last to execute wins.
        let mut f2 = fixture();
        f2["calls"]["records"]["market"][0]["pending"]["22"]["change"]["SetParams"]["penalty_bps"] = 1500.into();
        let r2 = records_of(&f2);
        let m2 = r2.market(1).unwrap();
        let pp = pending_param(m2, "penalty_bps", env.now).unwrap();
        assert_eq!((pp.id, pp.value, pp.state), (22, 1500, State::Waiting));
        assert!(change_line(m2, &pending(m2, env.now)[3], &env)
            .starts_with("Market parameters: Default penalty 10% to 15%"));
        // Later still, every change is due and none has expired: it stays until executed or cancelled.
        let late = env.now + 4000 * 259_200_000;
        assert!(pending(m2, late).iter().all(|c| c.state == State::Due));
        assert_eq!(pending_param(m2, "penalty_bps", late).map(|p| (p.id, p.state)), Some((22, State::Due)));
        // A replacement of the parameters made before they last changed is stale: the program refuses it, so it
        // does not count as pending for a parameter, and it is not offered for execution.
        f2["calls"]["records"]["market"][0]["params_version"] = 4.into();
        let r_stale = records_of(&f2);
        let m_stale = r_stale.market(1).unwrap();
        let listed = pending(m_stale, late);
        assert_eq!(listed.iter().find(|c| c.id == 22).unwrap().state, State::Stale);
        assert_eq!(listed.iter().find(|c| c.id == 22).unwrap().state.as_str(), "stale");
        // (Only a replacement of the parameters can be stale: the others are checked against the state when executed.)
        assert_eq!(listed.iter().find(|c| c.id == 24).unwrap().state, State::Due);
        assert_eq!(pending_param(m_stale, "penalty_bps", late), None);
        // One proposed on the version the market has now is good.
        f2["calls"]["records"]["market"][0]["pending"]["22"]["params_version"] = 4.into();
        let r_good = records_of(&f2);
        assert_eq!(pending(r_good.market(1).unwrap(), late).iter().find(|c| c.id == 22).unwrap().state, State::Due);
        f2["calls"]["records"]["market"][0]["params_version"] = 0.into();
        f2["calls"]["records"]["market"][0]["pending"]["22"]["params_version"] = 0.into();
        // Another proposal executing after change 22: the first to execute is shown (the other is stale once it has).
        f2["calls"]["records"]["market"][0]["pending"]["27"] = serde_json::json!({
            "change": { "SetParams": f2["calls"]["records"]["market"][0]["pending"]["22"]["change"]["SetParams"].clone() },
            "executable_at": 1_797_328_800_001u64
        });
        f2["calls"]["records"]["market"][0]["pending"]["27"]["change"]["SetParams"]["penalty_bps"] = 1600.into();
        let r3 = records_of(&f2);
        let pp = pending_param(r3.market(1).unwrap(), "penalty_bps", env.now).unwrap();
        assert_eq!((pp.id, pp.value), (22, 1500));
    }

    #[test]
    fn says_what_an_approval_and_a_listing_are() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let north = f["personas"]["operate"].as_str().unwrap();
        let mut m2 = m.clone();
        let change = Change::ApproveOperator { operator: north.to_owned() };
        m2.pending.clear();
        let p = Pend { id: 1, change: &change, executable_at: 0, state: State::Waiting };
        assert_eq!(change_line(&m2, &p, &env), "Approve north-1 · 8xsY6Y…u1Bf (approved already: nothing changes)");
        let spec = m.collaterals[1].spec.clone();
        let listed = Change::ListCollateral(spec);
        let p = Pend { id: 1, change: &listed, executable_at: 0, state: State::Waiting };
        assert_eq!(change_line(m, &p, &env), "List LGO (native) as collateral, secure at 175%, liquidated below 130%");
        let missing = Change::SetFeed { index: 9, feed: "ab".repeat(32), feed_program: "cd".repeat(32) };
        let p = Pend { id: 1, change: &missing, executable_at: 0, state: State::Waiting };
        assert_eq!(change_line(m, &p, &env), "Point collateral 9 at the price feed CZ8YUV…ky9t");
    }

    #[test]
    fn timelock_effect_says_when() {
        let f = fixture();
        let r = records_of(&f);
        let t = timelock_effect(r.market(1).unwrap(), 1_797_069_600_000);
        assert!(t.contains("timelock of 3 days"));
        assert!(t.contains("from about 2026-12-15 10:00 UTC"));
        assert!(t.contains("until it is executed or you cancel it"), "{t}");
        assert!(!t.contains("expire"), "{t}");
    }
}
