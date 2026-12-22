//! The market's changes on the timelock, in words.

use super::fmt;
use super::model::{Change, Env, Market};
use super::params;

/// Where a change on the timelock is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    /// Anyone may execute it.
    Due,
    /// Only cancelling clears it.
    Expired,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Due => "due",
            State::Expired => "expired",
        }
    }
}

/// A pending change with its timing.
#[derive(Clone, Debug)]
pub struct Pend<'a> {
    pub id: u64,
    pub change: &'a Change,
    pub executable_at: u64,
    pub expires_at: u64,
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
            let expires_at = p.executable_at.saturating_add(market.params.timelock);
            let state = if now < p.executable_at {
                State::Waiting
            } else if now > expires_at {
                State::Expired
            } else {
                State::Due
            };
            Pend { id, change: &p.change, executable_at: p.executable_at, expires_at, state }
        })
        .collect();
    out.sort_by_key(|p| (p.executable_at, p.id));
    out
}

/// The approval of `operator` on the timelock that is not expired: the one
/// that takes effect first. `None` if there is none (an expired one does not
/// count: it can no longer be executed).
pub fn approval_proposal<'a>(market: &'a Market, operator: &str, now: u64) -> Option<Pend<'a>> {
    let who = fmt::hex(operator);
    pending(market, now).into_iter().find(|p| {
        p.state != State::Expired
            && matches!(p.change, Change::ApproveOperator { operator: o, .. } if fmt::hex(o) == who)
    })
}

/// A pending `SetParams` that would set a parameter to another value than it
/// has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingParam {
    pub id: u64,
    /// The value it would set.
    pub value: u128,
    pub executable_at: u64,
    pub expires_at: u64,
    pub state: State,
}

/// The pending `SetParams` that would set `key` to another value than it has,
/// the last to execute among them (it wins); `None` if there is none, or only
/// expired ones.
pub fn pending_param(market: &Market, key: &str, now: u64) -> Option<PendingParam> {
    let mut found = None;
    for p in pending(market, now) {
        let Change::SetParams(next) = p.change else { continue };
        if p.state == State::Expired {
            continue;
        }
        let value = params::get(next, key);
        if value != params::get(&market.params, key) {
            found = Some(PendingParam {
                id: p.id,
                value,
                executable_at: p.executable_at,
                expires_at: p.expires_at,
                state: p.state,
            });
        }
    }
    found
}

/// A change's words, for the lists: "Approve North · abcd…wxyz with a cap of 20 XMR".
pub fn change_line(market: &Market, p: &Pend, env: &Env) -> String {
    match p.change {
        Change::ApproveOperator { operator, cap } => {
            let current = market.approvals.get(&fmt::hex(operator));
            let who = env.name_of(operator);
            match current {
                Some(c) => format!(
                    "Raise the cap of {who} from {} to {} XMR",
                    fmt::xmr(u128::from(c.cap), 2),
                    fmt::xmr(u128::from(*cap), 2)
                ),
                None => format!("Approve {who} with a cap of {} XMR", fmt::xmr(u128::from(*cap), 2)),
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
            format!("Point {what} at the price feed {}", fmt::short(feed, 4))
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

/// What a proposal on the timelock does: when it is due and when it expires.
pub fn timelock_effect(market: &Market, now: u64) -> String {
    let at = now.saturating_add(market.params.timelock);
    let expires = at.saturating_add(market.params.timelock);
    format!(
        "Proposed now, not applied yet. It waits out the market's timelock of {}: anyone may execute it from about {}, and it expires, unexecuted, after about {}. Until then holders and operators can still leave under today's rules.",
        fmt::duration(market.params.timelock),
        fmt::when_text(at),
        fmt::when_text(expires)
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
        assert_eq!(by(24).expires_at, 1_797_066_000_000 + 259_200_000);
        assert_eq!(by(24).kind(), "SetFeed");
        assert_eq!(by(24).state.as_str(), "due");
        // Change 22 sets the same fee as now, so nothing differs for it.
        assert_eq!(pending_param(m, "curator_fee_bps", env.now), None);
        assert!(change_line(m, by(22), &env).ends_with("no value differs from today's"));
        assert!(change_line(m, by(24), &env).contains("price feed 9e1a"));
        assert!(change_line(m, by(25), &env).starts_with("Withdraw 5,000 USDL"));
        assert_eq!(change_line(m, by(23), &env), "Approve quarry-2 · zZeMcY…vYio with a cap of 200 XMR");
        assert_eq!(change_line(m, by(24), &env), "Point LGO (native) at the price feed 9e1a…5413");

        // A pending SetParams that differs: the last to execute wins.
        let mut f2 = fixture();
        f2["calls"]["records"]["market"][0]["pending"]["22"]["change"]["SetParams"]["penalty_bps"] = 1500.into();
        let r2 = records_of(&f2);
        let m2 = r2.market(1).unwrap();
        let pp = pending_param(m2, "penalty_bps", env.now).unwrap();
        assert_eq!((pp.id, pp.value, pp.state), (22, 1500, State::Waiting));
        assert!(change_line(m2, &pending(m2, env.now)[3], &env)
            .starts_with("Market parameters: Default penalty 10% to 15%"));
        // Later still, every change has expired and none counts.
        let late = env.now + 4 * 259_200_000;
        assert!(pending(m2, late).iter().all(|c| c.state == State::Expired));
        assert_eq!(pending_param(m2, "penalty_bps", late), None);
        // Another proposal executing after change 22 wins over it.
        f2["calls"]["records"]["market"][0]["pending"]["27"] = serde_json::json!({
            "change": { "SetParams": f2["calls"]["records"]["market"][0]["pending"]["22"]["change"]["SetParams"].clone() },
            "executable_at": 1_797_328_800_001u64
        });
        f2["calls"]["records"]["market"][0]["pending"]["27"]["change"]["SetParams"]["penalty_bps"] = 1600.into();
        let r3 = records_of(&f2);
        let pp = pending_param(r3.market(1).unwrap(), "penalty_bps", env.now).unwrap();
        assert_eq!((pp.id, pp.value), (27, 1600));
    }

    #[test]
    fn says_what_a_cap_raise_and_a_listing_are() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let north = f["personas"]["operate"].as_str().unwrap();
        let mut m2 = m.clone();
        let change = Change::ApproveOperator { operator: north.to_owned(), cap: 700_000_000_000_000 };
        m2.pending.clear();
        let p = Pend { id: 1, change: &change, executable_at: 0, expires_at: 0, state: State::Waiting };
        assert_eq!(change_line(&m2, &p, &env), "Raise the cap of north-1 · 8xsY6Y…u1Bf from 600 to 700 XMR");
        let spec = m.collaterals[1].spec.clone();
        let listed = Change::ListCollateral(spec);
        let p = Pend { id: 1, change: &listed, executable_at: 0, expires_at: 0, state: State::Waiting };
        assert_eq!(change_line(m, &p, &env), "List LGO (native) as collateral, secure at 175%, liquidated below 130%");
        let missing = Change::SetFeed { index: 9, feed: "ab".repeat(32), feed_program: "cd".repeat(32) };
        let p = Pend { id: 1, change: &missing, executable_at: 0, expires_at: 0, state: State::Waiting };
        assert_eq!(change_line(m, &p, &env), "Point collateral 9 at the price feed abab…abab");
    }

    #[test]
    fn timelock_effect_says_when() {
        let f = fixture();
        let r = records_of(&f);
        let t = timelock_effect(r.market(1).unwrap(), 1_797_069_600_000);
        assert!(t.contains("timelock of 3 days"));
        assert!(t.contains("from about 2026-12-15 10:00 UTC"));
        assert!(t.contains("after about 2026-12-18 10:00 UTC"));
    }
}
