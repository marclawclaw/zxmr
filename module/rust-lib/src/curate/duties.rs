//! What each duty on a vault is now, and why not.
//!
//! The tests of a vault being under-collateralised are the program's own
//! (`Vault::below`, on integers), not a ratio read as a number.

use super::fmt;
use super::model::{required_collateral, Env, Market, Vault};

/// What each duty on a vault is now: "" if it can be done, otherwise why not
/// and, where time is the reason, when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    pub flag: String,
    pub liquidate: String,
    pub liquidate_exited: String,
    /// Settling a vault whose operator announced it (anyone may; the curator's duty in practice).
    pub settle_exit: String,
}

/// Why the price of collateral `index` cannot be used now (one older than `max_age` is refused), or "" (also when it
/// was not read). `what` is
/// what waits for it ("flagging").
pub fn price_reason(market: &Market, index: usize, max_age: u64, env: &Env, what: &str) -> String {
    let token = || market.collaterals.get(index).map_or_else(String::new, |c| env.token_label(&c.spec.token));
    let Some(p) = env.price_of(market, index) else {
        if !env.feed_empty(market, index) {
            return String::new();
        }
        return format!("{} has no price yet: {what} waits for one.", token());
    };
    let age = env.now.saturating_sub(p.updated_at);
    if age > max_age {
        return format!(
            "The price of {} is {} old, and it may be {} at most: {what} waits for a new price.",
            token(),
            fmt::duration(age),
            fmt::duration(max_age)
        );
    }
    String::new()
}

/// Why the stake could not pay what the collateral of `v` falls short of, or "": the program then needs a fresh price
/// of the stake's token too (`shortfall_stake`).
fn stake_reason(v: &Vault, market: &Market, env: &Env, what: &str) -> String {
    let short = env
        .price_of(market, v.collateral_index)
        .and_then(|p| required_collateral(v.liable(), 10_000, p.collateral_per_xmr))
        .is_some_and(|owed| v.collateral < owed);
    if !short || market.stake == 0 {
        return String::new();
    }
    price_reason(market, market.stake_index, market.params.max_price_age, env, what)
}

/// Why `deadline`, the exit deadline of `v`, has not passed for the program (`check_deadline`), or "". It waits for
/// Monero evidence: not while the attestation is behind, nor for the payment grace after it caught up.
fn deadline_reason(v: &Vault, market: &Market, env: &Env, deadline: u64) -> String {
    let (now, rules) = (env.now, v.rules(market));
    if now <= deadline {
        return format!("Its exit deadline has not passed: it opens {}.", fmt::when_within(deadline, now));
    }
    let Some(chain) = env.clock_of(market) else {
        return String::new();
    };
    let lag = now.saturating_sub(chain.tip);
    if lag > rules.max_chain_lag {
        return format!(
            "The Monero attestation is {} behind, and it may be {} at most: it opens once that catches up.",
            fmt::duration(lag),
            fmt::duration(rules.max_chain_lag)
        );
    }
    let caught_up = chain.stalls.caught_up_since(rules.max_chain_lag);
    let opens = caught_up.saturating_add(rules.payment_grace);
    if now <= opens {
        return format!(
            "The Monero attestation caught up {}: it opens {}.",
            fmt::relative(caught_up, now),
            fmt::when_within(opens, now)
        );
    }
    String::new()
}

/// What holds a liquidation while a handover paid to the vault is overdue.
const SLASH_FIRST: &str = "A handover to this vault is overdue, so it can't be liquidated: first its operator registers the handover's key image, or the vault is slashed for it.";

/// What each duty on vault `v` is now: "" if it can be done, otherwise why
/// not and, where time is the reason, when it can. The program lets anyone do
/// them (liquidation.rs); they are the curator's in practice, since its stake
/// pays when one is late.
pub fn vault_actions(v: &Vault, market: &Market, env: &Env) -> Actions {
    let t = env.now;
    if !v.is_active() {
        let gone = format!("The vault is {}: nothing is left to do for it.", v.status.name().to_lowercase());
        return Actions {
            flag: gone.clone(),
            liquidate: gone.clone(),
            liquidate_exited: gone.clone(),
            settle_exit: gone,
        };
    }
    let Some(collateral) = market.collaterals.get(v.collateral_index) else {
        let none = "The vault's collateral is not listed in this market.".to_owned();
        return Actions {
            flag: none.clone(),
            liquidate: none.clone(),
            liquidate_exited: none.clone(),
            settle_exit: none,
        };
    };
    let liquidation_bps = collateral.spec.liquidation_ratio_bps;
    let delay = v.rules(market).liquidation_delay;
    let liable = v.liable();
    let price = env.price_of(market, v.collateral_index);
    let flagged = v.flagged_at.is_some();
    let flag = v.flagged_at.unwrap_or(0);
    let lapses = flag.saturating_add(delay.saturating_mul(2));
    let opens = flag.saturating_add(delay);
    let mut out = Actions::default();

    let owes = "It owes nothing, so it cannot be under-collateralised.";
    let max_age = v.rules(market).max_price_age;
    let price_reason = |what: &str| price_reason(market, v.collateral_index, max_age, env, what);
    let slash_first = v.handover_due.is_some_and(|due| t > due);
    let flag_reason = price_reason("flagging");
    let below = v.below(liquidation_bps, price.as_ref());
    let healthy = format!(
        "Not under-collateralised: its ratio is {}, above the liquidation ratio of {}.",
        v.ratio(price.as_ref()).text(),
        fmt::bps(u64::from(liquidation_bps))
    );

    if liable == 0 {
        out.flag = owes.to_owned();
    } else if !flag_reason.is_empty() {
        out.flag = flag_reason;
    } else if !below && !flagged {
        out.flag = healthy.clone();
    } else if below && flagged && t <= lapses {
        let when = if t < opens {
            format!("opens {}", fmt::when_within(opens, t))
        } else {
            format!("is open until {}", fmt::when_text(lapses))
        };
        out.flag = format!("Already flagged {}: liquidation {when}.", fmt::relative(flag, t));
    }

    let liquidate_reason = price_reason("liquidating");
    if liable == 0 {
        out.liquidate = owes.to_owned();
    } else if slash_first {
        out.liquidate = SLASH_FIRST.to_owned();
    } else if delay > 0 && !flagged {
        out.liquidate =
            format!("Not flagged yet: flag it first. Liquidation opens {} after the flag.", fmt::duration(delay));
    } else if !liquidate_reason.is_empty() {
        out.liquidate.clone_from(&liquidate_reason);
    } else if !below {
        out.liquidate = healthy;
    } else if delay > 0 {
        if t > lapses {
            out.liquidate = format!("The flag lapsed {}: flag it again.", fmt::relative(lapses, t));
        } else if t < opens {
            out.liquidate = format!(
                "The liquidation delay is still running: it opens {}, if a price set since the flag still shows the breach.",
                fmt::when_within(opens, t)
            );
        } else if price.is_some_and(|p| p.updated_at <= flag) {
            out.liquidate = "Waiting for a price set after the flag, to confirm the breach.".to_owned();
        }
    }
    if out.liquidate.is_empty() {
        out.liquidate = stake_reason(v, market, env, "liquidating");
    }

    match &v.exit {
        None => out.liquidate_exited = "The vault is not leaving or removed: it has no exit deadline.".to_owned(),
        Some(_) if liable == 0 => out.liquidate_exited = "It owes nothing: its operator can close it.".to_owned(),
        Some(e) if e.settling.is_some() => {
            out.liquidate_exited =
                "Its operator announced its settlement: anyone settles it at a later price, it is not liquidated for its deadline."
                    .to_owned();
        }
        Some(_) if slash_first => out.liquidate_exited = SLASH_FIRST.to_owned(),
        Some(e) => {
            out.liquidate_exited = [
                deadline_reason(v, market, env, e.deadline),
                liquidate_reason,
                stake_reason(v, market, env, "liquidating"),
            ]
            .into_iter()
            .find(|r| !r.is_empty())
            .unwrap_or_default();
        }
    }
    out.settle_exit = crate::exits::settle_state(market, v, env).0;
    if out.settle_exit.is_empty() {
        out.settle_exit = stake_reason(v, market, env, "settling");
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    /// What the curator's next-action line says of vault `id` at `env`.
    fn next_action_text(r: &super::super::model::Records, id: u64, env: &super::super::model::Env) -> String {
        super::super::health::next_action(r.vault(id).unwrap(), r.market(1).unwrap(), env).text
    }

    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};
    use crate::curate::model::Records;

    /// Vault `id` with `edit` applied, in market 1 of the fixture.
    fn with_vault(id: u64, edit: impl FnOnce(&mut Value)) -> (Records, Env, u64) {
        let mut f = fixture();
        let vaults = f["calls"]["records"]["vault"].as_array_mut().unwrap();
        let v = vaults.iter_mut().find(|v| v["id"] == id).unwrap();
        edit(v);
        (records_of(&f), env_of(&f), id)
    }

    #[test]
    fn vault_actions_say_why_not() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let ok = r.vault(4).unwrap();
        let a = vault_actions(ok, m, &env);
        assert!(
            a.flag.starts_with("Not under-collateralised: its ratio is 176%, above the liquidation ratio of 120%"),
            "{}",
            a.flag
        );
        // It is not flagged, which its flag's reason explains: the two do not say the same twice.
        assert_eq!(a.liquidate, "Not flagged yet: flag it first. Liquidation opens 1 h after the flag.");
        assert_eq!(a.liquidate_exited, "The vault is not leaving or removed: it has no exit deadline.");
    }

    #[test]
    fn a_vault_below_its_ratio_is_flagged_then_liquidated() {
        let now = 1_797_069_600_000u64;
        let (r, env, id) = with_vault(4, |v| v["collateral"] = "70000000000".into());
        let (m, low) = (r.market(1).unwrap(), r.vault(id).unwrap());
        let a = vault_actions(low, m, &env);
        assert_eq!(a.flag, "");
        assert!(
            a.liquidate.starts_with("Not flagged yet: flag it first. Liquidation opens 1 h after the flag."),
            "{}",
            a.liquidate
        );

        let (r, env, id) = with_vault(4, |v| {
            v["collateral"] = "70000000000".into();
            v["flagged_at"] = (now - 20 * 60_000).into();
        });
        let flagged = vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &env);
        assert!(flagged.flag.starts_with("Already flagged"), "{}", flagged.flag);
        assert!(
            flagged
                .liquidate
                .starts_with("The liquidation delay is still running: it opens in 40 min (2026-12-12 10:40 UTC)"),
            "{}",
            flagged.liquidate
        );

        // Open, and the price is newer than the flag.
        let (r, env, id) = with_vault(4, |v| {
            v["collateral"] = "70000000000".into();
            v["flagged_at"] = (now - 90 * 60_000).into();
        });
        assert_eq!(vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &env).liquidate, "");
        let open = vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &env);
        assert!(
            open.flag.starts_with("Already flagged") && open.flag.contains("liquidation is open until"),
            "{}",
            open.flag
        );

        // The flag lapsed: twice the delay after it.
        let (r, env, id) = with_vault(4, |v| {
            v["collateral"] = "70000000000".into();
            v["flagged_at"] = (now - 3 * 3_600_000).into();
        });
        let lapsed = vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &env);
        assert_eq!(lapsed.flag, "");
        assert_eq!(lapsed.liquidate, "The flag lapsed 1 h ago: flag it again.");
    }

    #[test]
    fn a_price_older_than_the_flag_waits_for_a_new_one() {
        let now = 1_797_069_600_000u64;
        let mut f = fixture();
        {
            let vaults = f["calls"]["records"]["vault"].as_array_mut().unwrap();
            let v = vaults.iter_mut().find(|v| v["id"] == 4).unwrap();
            v["collateral"] = "70000000000".into();
            v["flagged_at"] = (now - 90 * 60_000).into();
            f["calls"]["records"]["market"][0]["params"]["max_price_age"] = 36_000_000.into();
            // The stake token's feed (USDL, collateral 0) was set 100 minutes ago.
            let feeds = f["calls"]["oracle_status"]["feeds"].as_array_mut().unwrap();
            feeds[0]["timestamp"] = (now - 100 * 60_000).into();
        }
        let (r, env) = (records_of(&f), env_of(&f));
        let a = vault_actions(r.vault(4).unwrap(), r.market(1).unwrap(), &env);
        assert_eq!(a.liquidate, "Waiting for a price set after the flag, to confirm the breach.");

        // A price 11 hours on is too old: flagging waits.
        let mut env = env;
        env.now = now + 11 * 3_600_000;
        f["calls"]["records"]["market"][0]["params"]["max_price_age"] = 3_600_000.into();
        let r = records_of(&f);
        let a = vault_actions(r.vault(4).unwrap(), r.market(1).unwrap(), &env);
        assert!(a.flag.starts_with("The price of USDL is 12 h 40 min old, and it may be 1 h at most"), "{}", a.flag);
        assert!(a.flag.contains("flagging waits for a new price"), "{}", a.flag);
        assert!(a.liquidate.contains("liquidating waits for a new price"), "{}", a.liquidate);
    }

    #[test]
    fn a_vault_whose_settlement_is_announced_is_settled_not_liquidated_for_its_deadline() {
        let (r, env, id) = with_vault(12, |v| {
            v["exit"]["settling"] = 1_797_069_000_000u64.into();
        });
        let mut late = env.clone();
        late.now += 10 * 86_400_000;
        let a = vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &late);
        assert!(a.liquidate_exited.starts_with("Its operator announced its settlement"), "{}", a.liquidate_exited);
        let next = next_action_text(&r, id, &late);
        assert!(next.starts_with("Settle the vault") || next.starts_with("Settlement announced"), "{next}");
        // The curator may settle it, once a price posted after the delay exists.
        assert!(a.settle_exit.starts_with("Not yet"), "{}", a.settle_exit);
        let a = vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &past_exit(&env));
        assert_eq!(a.settle_exit, "");
        // A vault not announced has nothing to settle.
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let a = vault_actions(r.vault(12).unwrap(), r.market(1).unwrap(), &env);
        assert_eq!(a.settle_exit, "The operator has not announced the settlement yet.");
    }

    #[test]
    fn a_leaving_vault_opens_at_its_deadline() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let exit = vault_actions(r.vault(12).unwrap(), m, &env);
        assert!(
            exit.liquidate_exited.starts_with("Its exit deadline has not passed: it opens in 9 days"),
            "{}",
            exit.liquidate_exited
        );
        // Past the deadline it waits for a fresh price, and then for nothing.
        let mut late = env.clone();
        late.now += 10 * 86_400_000;
        let a = vault_actions(r.vault(12).unwrap(), m, &late);
        assert_eq!(
            a.liquidate_exited,
            "The price of USDL is 10 days old, and it may be 1 h at most: liquidating waits for a new price."
        );
        let a = vault_actions(r.vault(12).unwrap(), m, &past_exit(&env));
        assert_eq!(a.liquidate_exited, "");
        // A vault that owes nothing is closed by its operator.
        let (r, env, id) = with_vault(12, |v| {
            for k in ["issued", "to_be_issued", "unpaid", "to_be_redeemed", "to_be_received"] {
                v[k] = 0.into();
            }
        });
        let a = vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &env);
        assert_eq!(a.liquidate_exited, "It owes nothing: its operator can close it.");
        assert_eq!(a.flag, "It owes nothing, so it cannot be under-collateralised.");
    }

    /// Ten days on, past the exit deadline of vault 12, with fresh prices.
    fn past_exit(env: &Env) -> Env {
        let mut late = env.clone();
        late.now += 10 * 86_400_000;
        let now = late.now;
        late.oracle.as_mut().unwrap().feeds.iter_mut().for_each(|f| f.timestamp = Some(now));
        late
    }

    #[test]
    fn an_exit_deadline_waits_for_the_attestation() {
        const MIN: u64 = 60_000;
        let (r, env, id) = with_vault(12, |_| {});
        let (m, v) = (r.market(1).unwrap(), r.vault(id).unwrap());
        // The market allows a lag of 2 h, and a payment grace of 6 h after it caught up.
        let said = |program: &str, behind: u64, caught_up: Option<(u64, u64)>| {
            let mut env = past_exit(&env);
            let stalls: Vec<Value> =
                caught_up.iter().map(|(ago, stalled)| json!([env.now - ago * MIN, stalled * MIN])).collect();
            env.attestation = serde_json::from_value(json!({ "program": program, "tip": env.now - behind * MIN,
                "stalls": { "advanced_at": env.now, "stalls": stalls } }))
            .unwrap();
            vault_actions(v, m, &env).liquidate_exited
        };
        let program = m.source.program.as_str();
        assert_eq!(said(program, 120, None), "");
        assert_eq!(
            said(program, 180, None),
            "The Monero attestation is 3 h behind, and it may be 2 h at most: it opens once that catches up."
        );
        assert_eq!(
            said(program, 1, Some((60, 180))),
            "The Monero attestation caught up 1 h ago: it opens in 5 h (2026-12-22 15:00 UTC)."
        );
        // A stall the market allows, one whose grace is over, and another market's attestation stop nothing.
        assert_eq!(said(program, 1, Some((60, 100))), "");
        assert_eq!(said(program, 1, Some((361, 180))), "");
        assert_eq!(said(&"ab".repeat(32), 180, None), "");
    }

    #[test]
    fn an_overdue_handover_is_slashed_before_the_vault_is_liquidated_or_settled() {
        let mut f = fixture();
        let late = past_exit(&env_of(&f));
        f["calls"]["records"]["handover"] = json!([
            { "id": 90, "from": 4, "amount": 1, "bond": "1", "status": { "Accepted": { "to": 4, "deadline": 1 } } },
            { "id": 91, "from": 4, "amount": 1, "bond": "1",
              "status": { "Paid": { "to": 12, "output": null, "deadline": late.now - 1 } } }
        ]);
        let at = |now: u64, settling: bool| {
            let mut r = records_of(&f);
            if settling {
                r.vaults.iter_mut().find(|v| v.id == 12).unwrap().exit.as_mut().unwrap().settling = Some(1);
            }
            let env = Env { now, ..late.clone() };
            vault_actions(r.vault(12).unwrap(), r.market(1).unwrap(), &env)
        };
        let overdue = at(late.now, false);
        assert_eq!((overdue.liquidate.as_str(), overdue.liquidate_exited.as_str()), (SLASH_FIRST, SLASH_FIRST));
        let settle = at(late.now, true).settle_exit;
        assert!(settle.starts_with("A handover to this vault is overdue, so it can't be settled"), "{settle}");
        // At the deadline it may still be registered.
        assert_eq!(at(late.now - 1, false).liquidate_exited, "");
        assert_eq!(at(late.now - 1, true).settle_exit, "");
    }

    #[test]
    fn a_shortfall_waits_for_a_fresh_price_of_the_stake_too() {
        // Vault 11 is backed by LGO (collateral 1); the stake is in USDL (collateral 0), whose price is old.
        let f = fixture();
        let said = |collateral: u128| {
            let (mut r, mut env) = (records_of(&f), env_of(&f));
            let (now, usdl) = (env.now, r.market(1).unwrap().collaterals[0].spec.feed.clone());
            let feeds = &mut env.oracle.as_mut().unwrap().feeds;
            feeds.iter_mut().find(|f| f.account == usdl).unwrap().timestamp = Some(now - 2 * 3_600_000);
            r.markets[0].params.liquidation_delay = 0;
            r.vaults.iter_mut().find(|v| v.id == 11).unwrap().collateral = collateral;
            vault_actions(r.vault(11).unwrap(), r.market(1).unwrap(), &env).liquidate
        };
        // Under its ratio but worth what it owes: the stake pays nothing. 128 XMR at 412 LGO are 52,736 LGO.
        assert_eq!(said(52_736_000_000_000), "");
        assert!(said(52_735_999_999_999).starts_with("The price of USDL is 2 h old"));
    }

    #[test]
    fn a_vault_that_is_gone_has_nothing_left() {
        let (r, env, id) = with_vault(4, |v| v["status"] = json!("Closed"));
        let a = vault_actions(r.vault(id).unwrap(), r.market(1).unwrap(), &env);
        let gone = "The vault is closed: nothing is left to do for it.";
        assert_eq!((a.flag.as_str(), a.liquidate.as_str(), a.liquidate_exited.as_str()), (gone, gone, gone));
    }

    #[test]
    fn the_programs_integer_test_decides_not_a_rounded_ratio() {
        // Collateral one unit short of the liquidation ratio's requirement is below it, though
        // its ratio reads as the same whole percent.
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        let m = r.market(1).unwrap();
        let v = r.vault(4).unwrap();
        let price = env.price_of(m, v.collateral_index);
        let bps = m.collaterals[v.collateral_index].spec.liquidation_ratio_bps;
        let need =
            crate::curate::model::required_collateral(v.liable(), bps, price.unwrap().collateral_per_xmr).unwrap();
        let mut at = v.clone();
        at.collateral = need;
        assert!(!at.below(bps, price.as_ref()));
        at.collateral = need - 1;
        assert!(at.below(bps, price.as_ref()));
        let mut records = r.clone();
        records.vaults.iter_mut().find(|x| x.id == 4).unwrap().collateral = need - 1;
        let a = vault_actions(records.vault(4).unwrap(), m, &env);
        assert_eq!(a.flag, "");
    }
}
