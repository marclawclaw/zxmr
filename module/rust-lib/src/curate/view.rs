//! `curate_view`: one market's derived state for the curator's pages.

use serde_json::{json, Map, Value};

use super::changes::{self, Pend, State};
use super::duties;
use super::fmt;
use super::health::{self, Applicant, OperatorRow};
use super::model::{Change, Env, Market, Records};
use super::params;

/// The curator's pages' derived state of one market, which is not in its
/// record. `Err` only when the market is not in the records. Keys are
/// camelCase; an amount that can exceed 2^53 is a decimal string; times are
/// milliseconds (numbers). Every sentence is for the page to show as it is.
///
/// ```text
/// { "market": 1,
///   // every parameter, by key (params::groups order is the page's own):
///   "params": { "<key>": { "text": "10%",            // as a row reads
///                          "input": "10",             // as a field starts
///                          "pending": "" } },         // or the row's pending line:
///                         //  "Pending: 1%, due now. Anyone may execute it until <when>."
///                         //  "Pending: 1%, effective in 3 days (<when>)."
///                         // (the last non-expired SetParams that would change it)
///   // the market's changes on the timelock, soonest first (then by id), all kinds,
///   // expired ones included (a card lists the kinds it shows):
///   "pending": [ { "id": 22, "kind": "SetParams" | "ApproveOperator" | "ListCollateral"
///                                   | "SetFeed" | "SetMinCollateral" | "Unstake",
///                  "state": "waiting" | "due" | "expired",
///                  "executableAt": ms, "expiresAt": ms,
///                  "line": "Approve North · abcd…wxyz with a cap of 20 XMR",
///                  "timing": "Effective in 3 days (<when>); expires <when> if nobody executes it."
///                          | "Due now: anyone may execute it until <when>."
///                          | "Expired 2 h ago: it can no longer be executed; cancelling clears it.",
///                  "executeReason": "" (executable) | "Not due yet: it can be executed from …"
///                                   | "It expired …: it can no longer be executed.",
///                  // ApproveOperator only:
///                  "operator": hex, "rowText": "Pending: cap 20 XMR, due now." | "…, effective in 3 days (<when>).",
///                  // SetFeed only:
///                  "feedIndex": 1, "feedText": "Pending: price feed 9e1a…5413, due now." | "…, effective …." } ],
///   // the last non-expired SetFeed's text, by collateral index (a collateral row's pending text):
///   "feedPending": { "1": "Pending: price feed 9e1a…5413, effective …." },
///   // the same for the least collateral a vault registers with (SetMinCollateral):
///   "minimum": { "0": { "text": "1,000 USDL", "pending": "" | "Pending: 2,000 USDL, effective …." } },
///   // what is pending for each collateral (its feed's and its minimum's lines), by index, one per line:
///   "collateralPending": { "0": "", "1": "Pending: price feed 9e1a…5413, effective …." },
///   "health": {
///     "stake": { "have": "40000000000", "needed": "…",   // the stake token's base units
///                "state": "ok" | "short" | "none" | "noprice",
///                "haveText": "40,000 USDL", "neededText": "…" },
///     "prices": [ { "index": 0, "state": "fresh" | "stale" | "none",
///                   "age": ms | null } ],               // one per collateral, retired too
///     "vaults": { "active", "winding", "liquidated", "other",
///                 "belowSecure", "belowLiquidation", "flagged", "due" } },  // numbers
///   // each operator approved or running an active vault:
///   "operators": [ { "operator": hex,
///                    "approval": null | { "cap": "20000000000000" },     // piconero
///                    "vault": id | null,                                  // its last active one
///                    "winding": null | { "kind": "Leaving" | "Removed", "deadline": ms },
///                    "windingText": "" | "Leaving, 2 days 4 h of notice left" | "Removed, …",
///                    "pending": "" | "Pending: cap 20 XMR, due now." } ],  // its approval on the timelock
///   // operators of any market that could be approved here (not approved, not proposed):
///   "applicants": [ { "operator": hex, "vaults": [market ids] } ],
///   // the market's vaults waiting for their operator's approval, the largest collateral
///   // (by its worth in XMR) first (see `waiting::list`): the operator, its collateral,
///   // reserve and terms, and the approval where one is proposed
///   "waiting": [ { "vault": 12, "name": "north-1 · 7651…72ba", "collateralText": "10,000 USDL",
///                  "reserve": "<address>", "termsText": "…", "approval": "none" | "waiting" | "due",
///                  "approvalText": "Approval proposed, takes effect at 2026-12-15 10:00 UTC", … } ],
///   // for each ACTIVE vault of the market, by vault id:
///   "vaults": { "4": { "next": { "text": "Nothing due", "tone": "bad" | "wait" | "info" | "ok",
///                                "due": ms | null },
///                      "actions": { "flag": "", "liquidate": "", "liquidateExited": "", "settleExit": "" },
///                      // "" = can be done now; otherwise why not (and when)
///                      "ratio": "176%" | "—",
///                      "ratioTone": "bad" (below liquidation) | "wait" (below secure) | "",
///                      "owed": "410200000000000",                          // piconero
///                      "settlement": false,   // its operator announced its settlement: Settle is offered
///                      "duties": "Leaving, 9 days of notice left" | "2 redemptions pending"
///                                | "1 spends challenged" | "All on time" } },
///   // newest first:
///   "activity": [ { "id": 25, "kind": "vault" | "deposit" | "redemption" | "change",
///                   "text": "…", "tone": "bad" | "wait" | "" } ],
///   // what the curator fee has paid, by collateral index:
///   "fees": [ { "index": 0, "amount": "780000", "deposits": 1, "text": "0.78 USDL" } ] }
/// ```
pub fn build(records: &Records, market_id: u64, env: &Env) -> Result<Value, String> {
    let market = records.market(market_id).ok_or_else(|| format!("market {market_id} is not in the records"))?;
    let vaults = records.vaults_of(market_id);
    let list = changes::pending(market, env.now);
    let now = env.now;

    // Parameters, with what is pending on each. A time is typed in the unit of its value (minutes under an hour).
    let mut params_json = Map::new();
    for (_, fields) in params::groups() {
        for f in *fields {
            params_json.insert(
                f.key.to_owned(),
                json!({ "text": params::text(f, &market.params), "input": params::input(f, &market.params),
                        "suffix": params::suffix(f, &market.params),
                        "pending": pending_param(market, &list, f, env) }),
            );
        }
    }

    // The timelock's changes.
    let pending: Vec<Value> = list.iter().map(|p| pending_json(market, p, env)).collect();
    let mut feed_pending = Map::new();
    for p in list.iter().filter(|p| p.state != State::Expired) {
        if let Change::SetFeed { index, feed, .. } = p.change {
            feed_pending.insert(index.to_string(), json!(feed_text(feed, p, now)));
        }
    }

    // The least collateral of each listed token, and what is proposed for it.
    let mut minimum = Map::new();
    let mut collateral_pending = Map::new();
    for (index, c) in market.collaterals.iter().enumerate() {
        let meta = env.token_meta(&c.spec.token);
        let pending = list
            .iter()
            .filter(|p| p.state != State::Expired)
            .filter_map(|p| match p.change {
                Change::SetMinCollateral { index: i, amount } if *i == index => Some((p, *amount)),
                _ => None,
            })
            .next_back()
            .map_or(String::new(), |(p, amount)| {
                format!("Pending: {}, {}.", fmt::units(amount, meta.as_ref()), due_or_effective(p, now))
            });
        minimum.insert(
            index.to_string(),
            json!({ "text": fmt::units(c.spec.min_collateral, meta.as_ref()), "pending": pending }),
        );
        let lines: Vec<&str> = [feed_pending.get(&index.to_string()).and_then(Value::as_str), Some(pending.as_str())]
            .into_iter()
            .flatten()
            .filter(|l| !l.is_empty())
            .collect();
        collateral_pending.insert(index.to_string(), json!(lines.join("\n")));
    }

    // Health, with the stake in words.
    let h = health::health(market, &vaults, env);
    let mut hj = h.to_json();
    let meta = env.stake_meta(market);
    hj["stake"]["haveText"] = json!(fmt::units(h.stake.have, meta.as_ref()));
    hj["stake"]["neededText"] = json!(fmt::units(h.stake.needed, meta.as_ref()));

    // Operators and their approvals on the timelock.
    let operators: Vec<Value> =
        health::operators(market, &vaults).iter().map(|row| operator_json(row, &list, now)).collect();
    let applicants: Vec<Value> = health::applicants(market, &records.vaults, env)
        .iter()
        .map(|Applicant { operator, vaults }| json!({ "operator": operator, "vaults": vaults }))
        .collect();

    // Each active vault's next duty and what it can do now.
    let mut vaults_json = Map::new();
    for v in vaults.iter().filter(|v| v.is_active()) {
        let next = health::next_action(v, market, env);
        let a = duties::vault_actions(v, market, env);
        let price = env.price_of(market, v.collateral_index);
        let ratio_tone = match market.collaterals.get(v.collateral_index) {
            Some(c) if v.below(c.spec.liquidation_ratio_bps, price.as_ref()) => "bad",
            Some(c) if v.below(c.spec.secure_ratio_bps, price.as_ref()) => "wait",
            _ => "",
        };
        let pend = records.redemptions.iter().filter(|r| r.vault == v.id && r.tag() == "Pending").count();
        let duties = if let Some(exit) = &v.exit {
            format!("Leaving, {} of notice left", fmt::duration(exit.deadline.saturating_sub(now)))
        } else if pend == 1 {
            "1 redemption pending".to_owned()
        } else if pend > 1 {
            format!("{pend} redemptions pending")
        } else if v.open_challenges > 0 {
            format!("{} spends challenged", v.open_challenges)
        } else {
            "All on time".to_owned()
        };
        vaults_json.insert(
            v.id.to_string(),
            json!({
                "next": { "text": next.text, "tone": next.tone, "due": next.due },
                "actions": { "flag": a.flag, "liquidate": a.liquidate, "liquidateExited": a.liquidate_exited, "settleExit": a.settle_exit },
                "ratio": v.ratio(price.as_ref()).text(),
                "ratioTone": ratio_tone,
                "owed": v.owed().to_string(),
                "settlement": v.exit.as_ref().is_some_and(|e| e.settling.is_some()),
                "duties": duties,
            }),
        );
    }

    let activity: Vec<Value> = health::activity(market, &vaults, &records.deposits, &records.redemptions, env)
        .iter()
        .map(|a| json!({ "id": a.id, "kind": a.kind, "text": a.text, "tone": a.tone }))
        .collect();
    let fees: Vec<Value> = health::fees_earned(&vaults, &records.deposits)
        .iter()
        .map(|f| {
            let meta = market.collaterals.get(f.index).and_then(|c| env.token_meta(&c.spec.token));
            json!({ "index": f.index, "amount": f.amount.to_string(), "deposits": f.deposits,
                    "text": fmt::units(f.amount, meta.as_ref()) })
        })
        .collect();

    Ok(json!({
        "market": market.id,
        "params": params_json,
        "pending": pending,
        "feedPending": feed_pending,
        "health": hj,
        "operators": operators,
        "applicants": applicants,
        "waiting": super::waiting::list(market, &vaults, env),
        "minimum": minimum,
        "collateralPending": collateral_pending,
        "vaults": vaults_json,
        "activity": activity,
        "fees": fees,
    }))
}

/// "due now" or "effective <when>", as a pending line ends.
fn due_or_effective(p: &Pend, now: u64) -> String {
    if p.state == State::Due {
        "due now".to_owned()
    } else {
        format!("effective {}", fmt::when_within(p.executable_at, now))
    }
}

fn feed_text(feed: &str, p: &Pend, now: u64) -> String {
    format!("Pending: price feed {}, {}.", fmt::short(feed, 4), due_or_effective(p, now))
}

/// The row's pending line of a parameter: the last (to execute) non-expired
/// SetParams that would give it another value than it has, or "".
fn pending_param(market: &Market, list: &[Pend], f: &params::Field, env: &Env) -> String {
    let mut found = None;
    for p in list.iter().filter(|p| p.state != State::Expired) {
        if let Change::SetParams(next) = p.change {
            if params::get(next, f.key) != params::get(&market.params, f.key) {
                found = Some((p, next));
            }
        }
    }
    match found {
        None => String::new(),
        Some((p, next)) if p.state == State::Due => format!(
            "Pending: {}, due now. Anyone may execute it until {}.",
            params::text(f, next),
            fmt::when_text(p.expires_at)
        ),
        Some((p, next)) => {
            format!("Pending: {}, effective {}.", params::text(f, next), fmt::when_within(p.executable_at, env.now))
        }
    }
}

fn pending_json(market: &Market, p: &Pend, env: &Env) -> Value {
    let now = env.now;
    let timing = match p.state {
        State::Waiting => format!(
            "Effective {}; expires {} if nobody executes it.",
            fmt::when_within(p.executable_at, now),
            fmt::when_text(p.expires_at)
        ),
        State::Due => format!("Due now: anyone may execute it until {}.", fmt::when_text(p.expires_at)),
        State::Expired => {
            format!("Expired {}: it can no longer be executed; cancelling clears it.", fmt::relative(p.expires_at, now))
        }
    };
    let execute_reason = match p.state {
        State::Waiting => {
            format!("Not due yet: it can be executed from {}.", fmt::when_within(p.executable_at, now))
        }
        State::Expired => {
            format!("It expired {}: it can no longer be executed.", fmt::relative(p.expires_at, now))
        }
        State::Due => String::new(),
    };
    let mut o = json!({
        "id": p.id, "kind": p.kind(), "state": p.state.as_str(),
        "executableAt": p.executable_at, "expiresAt": p.expires_at,
        "line": changes::change_line(market, p, env),
        "timing": timing, "executeReason": execute_reason,
    });
    match p.change {
        Change::ApproveOperator { operator, cap } => {
            o["operator"] = json!(operator);
            o["rowText"] = json!(approval_text(*cap, p, now));
        }
        Change::SetFeed { index, feed, .. } => {
            o["feedIndex"] = json!(index);
            o["feedText"] = json!(feed_text(feed, p, now));
        }
        _ => {}
    }
    o
}

fn approval_text(cap: u64, p: &Pend, now: u64) -> String {
    format!("Pending: cap {} XMR, {}.", fmt::xmr(u128::from(cap), 4), due_or_effective(p, now))
}

fn operator_json(row: &OperatorRow, list: &[Pend], now: u64) -> Value {
    // The last (to execute) approval of it that is still on the timelock.
    let mut pending = String::new();
    for p in list.iter().filter(|p| p.state != State::Expired) {
        if let Change::ApproveOperator { operator, cap } = p.change {
            if fmt::hex(operator) == row.operator {
                pending = approval_text(*cap, p, now);
            }
        }
    }
    let winding_text = row.winding.map_or(String::new(), |e| {
        format!(
            "{}, {} of notice left",
            if e.kind == "Removed" { "Removed" } else { "Leaving" },
            fmt::duration(e.deadline.saturating_sub(now))
        )
    });
    json!({
        "operator": row.operator,
        "approval": row.approval.map(|a| json!({ "cap": a.cap.to_string() })),
        "vault": row.vault.map(|v| v.id),
        "winding": row.winding.map(|e| json!({ "kind": e.kind, "deadline": e.deadline })),
        "windingText": winding_text,
        "pending": pending,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::curate::model::Records;

    const FIXTURE: &str = include_str!("../../../../ui/tests/fixtures/demo.json");

    fn setup() -> (Records, Env) {
        let mut f: Value = serde_json::from_str(FIXTURE).unwrap();
        // The proposal of the fixture changes nothing: make it raise the curator fee.
        f["calls"]["records"]["market"][0]["pending"]["22"]["change"]["SetParams"]["curator_fee_bps"] = 25.into();
        let e = json!({ "now": f["now"], "names": f["extras"]["names"], "meta": f["extras"]["tokens"],
                        "oracle": f["calls"]["oracle_status"] });
        (Records::from_json(&f["calls"]["records"]).unwrap(), Env::from_json(&e.to_string()).unwrap())
    }

    #[test]
    fn a_market_that_is_not_in_the_records_is_an_error() {
        let (r, env) = setup();
        assert!(build(&r, 99, &env).is_err());
    }

    #[test]
    fn the_view_of_a_market() {
        let (r, env) = setup();
        let v = build(&r, 1, &env).unwrap();
        assert_eq!(v["market"], 1);
        // The pending changes, soonest first: 24 (SetFeed) and 26 (an approval), both executable already, then 23, 22 and 25.
        let ids: Vec<u64> = v["pending"].as_array().unwrap().iter().map(|p| p["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, [24, 26, 23, 22, 25]);
        let p24 = &v["pending"][0];
        assert_eq!(p24["kind"], "SetFeed");
        assert_eq!(p24["feedIndex"], 1);
        assert!(p24["feedText"].as_str().unwrap().starts_with("Pending: price feed 9e1a…5413, "));
        let p23 = &v["pending"][2];
        assert_eq!(p23["kind"], "ApproveOperator");
        assert_eq!(p23["state"], "waiting");
        assert!(p23["timing"].as_str().unwrap().starts_with("Effective in "));
        assert!(p23["executeReason"].as_str().unwrap().starts_with("Not due yet: it can be executed from in "));
        assert_eq!(p23["rowText"].as_str().unwrap().split(',').next(), Some("Pending: cap 200 XMR"));
        // The approval shows on its operator's row, if it has one.
        let row = v["operators"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["operator"] == "0ebf0451b85b7df378e8a549ec48882842459fdbcfa5b879c33223ed086abadc");
        assert!(row.is_none_or(|o| o["pending"].as_str().unwrap().starts_with("Pending: cap 200 XMR")));
        // The proposed parameter value is on its row, the others are not.
        assert!(v["params"]["curator_fee_bps"]["pending"]
            .as_str()
            .unwrap()
            .starts_with("Pending: 0.25%, effective in "));
        assert_eq!(v["params"]["min_confirmations"]["pending"], "");
        assert_eq!(v["params"]["penalty_bps"]["text"], "10%");
        // Vaults: only the active ones, each with its duty.
        let vs = v["vaults"].as_object().unwrap();
        assert!(vs.contains_key("4") && vs.contains_key("12"));
        assert!(!vs.contains_key("10"), "another market's vault");
        assert_eq!(vs["4"]["next"]["text"], "Nothing due");
        assert_eq!(vs["4"]["ratio"], "176%");
        assert_eq!(vs["4"]["ratioTone"], "");
        assert_eq!(vs["12"]["duties"].as_str().unwrap().split(',').next(), Some("Leaving"));
        assert_eq!(v["health"]["stake"]["state"], "ok");
        assert_eq!(v["health"]["stake"]["haveText"], "40,000 USDL");
        assert_eq!(v["fees"][0]["text"], "0.78 USDL");
        assert_eq!(v["activity"][0]["id"], 28);
        assert!(v["applicants"].is_array());
        // The vaults waiting for approval, the larger collateral first; the minimum of each token.
        let waiting: Vec<u64> = v["waiting"].as_array().unwrap().iter().map(|w| w["vault"].as_u64().unwrap()).collect();
        assert_eq!(waiting, [27, 28]);
        assert_eq!(
            v["waiting"][0]["approvalText"].as_str().unwrap().split(" (").next(),
            Some("Approval proposed, due: it takes effect once it is executed")
        );
        assert_eq!(v["minimum"]["0"], json!({ "text": "1,000 USDL", "pending": "" }));
        assert_eq!(v["minimum"]["1"]["text"], "10.00 LGO");
        assert_eq!(v["health"]["vaults"]["waiting"], 2);
        // Their operators are not in the operators' list, nor among those that could be approved.
        let operators: Vec<&str> =
            v["operators"].as_array().unwrap().iter().map(|o| o["operator"].as_str().unwrap()).collect();
        assert!(!operators.contains(&"33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c"));
        assert!(v["applicants"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["operator"] != "33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c"));
    }

    #[test]
    fn a_time_reads_and_edits_in_the_unit_of_its_value() {
        let (mut records, mut env) = setup();
        // The market was opened with 3 days: days, on any network.
        let main = build(&records, 1, &env).unwrap();
        assert_eq!(main["params"]["timelock"]["text"], "3 days");
        assert_eq!(
            (main["params"]["timelock"]["input"].as_str(), main["params"]["timelock"]["suffix"].as_str()),
            (Some("3"), Some("days"))
        );
        env.network = "regtest".to_owned();
        let test = build(&records, 1, &env).unwrap();
        assert_eq!(test["params"]["timelock"]["suffix"], "days");
        assert_eq!(test["params"]["max_price_age"]["suffix"], "hours");
        // One opened with 10 minutes: minutes.
        records.markets[0].params.timelock = 600_000;
        let short = build(&records, 1, &env).unwrap();
        assert_eq!(short["params"]["timelock"]["text"], "10 min");
        assert_eq!(
            (short["params"]["timelock"]["input"].as_str(), short["params"]["timelock"]["suffix"].as_str()),
            (Some("10"), Some("minutes"))
        );
    }
}
