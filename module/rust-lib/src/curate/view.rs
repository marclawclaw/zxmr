//! `curate_view`: one market's derived state for the curator's pages.

use serde_json::{json, Map, Value};

use super::changes::{self, Pend, State};
use super::duties;
use super::fmt;
use super::health;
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
///                          // max_per_operator only: the immediate lowering (action "lower_max", { text }):
///                          "lowerNow": { "action": "lower_max", "label": "Lower it now",
///                                        "reason": "" | "It is at the least it may be, …" },
///                          "pending": "" } },         // or the row's pending line:
///                         //  "Pending: 1%, due now. Anyone may execute it."
///                         //  "Pending: 1%, effective in 3 days (<when>)."
///                         // (the first SetParams to execute that would change it, not a stale one)
///   // the market's changes on the timelock, soonest first (then by id), all kinds,
///   // stale ones included (a card lists the kinds it shows); a change does not expire:
///   // "Only one of these can apply: whichever is executed first makes the others stale." while more than one
///   // SetParams waits (not a stale one), else "":
///   "paramsNote": "",
///   "pending": [ { "id": 22, "kind": "SetParams" | "ApproveOperator" | "ListCollateral"
///                                   | "SetFeed" | "SetMinCollateral" | "Unstake",
///                  "state": "waiting" | "due" | "stale",   // stale: a replacement of the parameters made before they changed
///                  "executableAt": ms,
///                  "line": "Approve North · abcd…wxyz",
///                  "timing": "Effective in 3 days (<when>)."
///                          | "Due now: anyone may execute it."
///                          | "Out of date: the market's parameters changed after it was proposed; cancel it.",
///                  "executeReason": "" (executable) | "Not due yet: it can be executed in 3 days (<when>)."
///                                   | "Out of date: …: the program refuses it." | what the program would refuse it
///                                   // for ("USDL is listed already: …", "It would leave …"),
///                  // ApproveOperator only ("extra": not the one its operator's row shows, a second for it):
///                  "operator": hex, "extra": false, "rowText": "Pending: due now." | "Pending: effective in 3 days (<when>).",
///                  // SetFeed only:
///                  "feedIndex": 1, "feedText": "Pending: price feed 9e1a…5413, due now." | "…, effective …." } ],
///   // the last SetFeed's text, by collateral index (a collateral row's pending text):
///   "feedPending": { "1": "Pending: price feed 9e1a…5413, effective …." },
///   // the same for the least collateral a vault registers with (SetMinCollateral):
///   "minimum": { "0": { "text": "1,000 USDL", "pending": "" | "Pending: 2,000 USDL, effective …." } },
///   // what is pending for each collateral (its feed's and its minimum's lines), by index, one per line:
///   // why nothing more can be proposed (the timelock holds the most changes it may), or "":
///   "proposeReason": "",
///   // why the feed of a collateral cannot be changed (no other feed prices its token), by index, or "":
///   "feedReason": { "0": "" },
///   "collateralPending": { "0": "", "1": "Pending: price feed 9e1a…5413, effective …." },
///   "health": {
///     "stake": { "have": "40000000000", "needed": "…",   // the stake token's base units
///                "state": "ok" | "short" | "none" | "noprice",
///                "haveText": "40,000 USDL", "neededText": "…" },
///     "prices": [ { "index": 0, "state": "fresh" | "stale" | "none",
///                   "age": ms | null } ],               // one per collateral, retired too
///     "vaults": { "active", "winding", "liquidated", "other",
///                 "belowSecure", "belowLiquidation", "flagged", "due" } },  // numbers
///   // the market's operators, by where each stands, each with what can be done with it now
///   // (operators.rs: groups waiting, proposed, ready, approved, ended; every vault's ratio and
///   // duties are in its row):
///   "operatorList": { "groups": [ { "key": "waiting", "title": "Waiting for your approval", "help": "…",
///                                   "compact": false, "shown": null, "count": 1, "rows": [ { "name": "dune",
///                                   "short": "7VDm7Y…oain", "status": "ready", "statusText": "…",
///                                   "summary": "…", "facts": […], "actions": […], … } ] }, … ],
///                     "count": 7, "empty": "No operator has registered a vault …", "emptyHelp": "…" },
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
            let mut row = json!({ "text": params::text(f, &market.params), "input": params::input(f, &market.params),
                        "suffix": params::suffix(f, &market.params),
                        "pending": pending_param(market, &list, f, env) });
            // The one parameter the curator may also lower at once, and why not now.
            if f.key == "max_per_operator" {
                let reason = if market.params.max_per_operator <= market.params.min_amount {
                    format!(
                        "It is at the least it may be, the market's least deposit ({} XMR).",
                        fmt::xmr_amount(u128::from(market.params.min_amount), 6)
                    )
                } else {
                    String::new()
                };
                row["lowerNow"] = json!({ "action": "lower_max", "label": "Lower it now", "reason": reason });
            }
            params_json.insert(f.key.to_owned(), row);
        }
    }

    // The timelock's changes.
    let pending: Vec<Value> = list.iter().map(|p| pending_json(market, &list, p, env)).collect();
    // Two replacements of the parameters waiting: the first to be executed (by anyone) makes the other stale.
    let params_note =
        if list.iter().filter(|p| matches!(p.change, Change::SetParams(_)) && p.state != State::Stale).count() > 1 {
            PARAMS_NOTE
        } else {
            ""
        };
    let mut feed_pending = Map::new();
    for p in &list {
        if let Change::SetFeed { index, feed, .. } = p.change {
            feed_pending.insert(index.to_string(), json!(feed_text(feed, p, now)));
        }
    }

    // The least collateral of each listed token, and what is proposed for it.
    let mut minimum = Map::new();
    let mut collateral_pending = Map::new();
    let mut feed_reason = Map::new();
    for (index, c) in market.collaterals.iter().enumerate() {
        let meta = env.token_meta(&c.spec.token);
        let pending = list
            .iter()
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
        // (feeds that were not read say nothing)
        let other = env.oracle.is_none()
            || env
                .feeds_for(&c.spec.token)
                .iter()
                .any(|f| f.account != c.spec.feed || f.program != c.spec.feed_program);
        let why =
            if other { "" } else { "No other feed prices XMR in this token. Create one on Relay · Oracle first." };
        feed_reason.insert(index.to_string(), json!(why));
    }

    // Health, with the stake in words.
    let h = health::health(market, &vaults, env);
    let mut hj = h.to_json();
    let meta = env.stake_meta(market);
    hj["stake"]["haveText"] = json!(fmt::units(h.stake.have, meta.as_ref()));
    hj["stake"]["neededText"] = json!(fmt::units(h.stake.needed, meta.as_ref()));

    // The operators, by where each stands.
    let operator_list = super::operators::build(records, market, env);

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
        "paramsNote": params_note,
        "feedPending": feed_pending,
        "health": hj,
        "operatorList": operator_list,
        "minimum": minimum,
        "collateralPending": collateral_pending,
        "proposeReason": changes::full_reason(market),
        "feedReason": feed_reason,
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
    format!("Pending: price feed {}, {}.", crate::address::account_short(&fmt::hex(feed)), due_or_effective(p, now))
}

/// The row's pending line of a parameter: the first (to execute) SetParams, not a
/// stale one, that would give it another value than it has, or "".
fn pending_param(market: &Market, list: &[Pend], f: &params::Field, env: &Env) -> String {
    let mut found = None;
    for p in list.iter().filter(|p| p.state != State::Stale) {
        if let Change::SetParams(next) = p.change {
            if params::get(next, f.key) != params::get(&market.params, f.key) {
                found = Some((p, next));
                break;
            }
        }
    }
    match found {
        None => String::new(),
        Some((p, next)) if p.state == State::Due => {
            format!("Pending: {}, due now. Anyone may execute it.", params::text(f, next))
        }
        Some((p, next)) => {
            format!("Pending: {}, effective {}.", params::text(f, next), fmt::when_within(p.executable_at, env.now))
        }
    }
}

/// What a stale replacement of the parameters says of itself: it was made before they last changed (another
/// replacement was executed, or the stake minimum was raised or the cap per operator lowered at once), so the
/// program refuses it (`StaleParams`): it would undo a newer value.
pub const STALE_TIMING: &str = "Out of date: the market's parameters changed after it was proposed. It can no longer be executed: cancel it, and propose it again if you still want it.";
/// Said where more than one replacement of the parameters waits.
pub const PARAMS_NOTE: &str = "Only one of these can apply: whichever is executed first makes the others stale.";
pub const STALE_REASON: &str = "Out of date: the market's parameters changed after it was proposed, so the program refuses it. Cancel it and propose it again.";

/// Why change `p` cannot be executed now, or "": what the program checks as it executes it.
pub fn execute_reason(market: &Market, p: &Pend, env: &Env) -> String {
    match (p.state, p.change) {
        (State::Waiting, _) => {
            format!("Not due yet: it can be executed {}.", fmt::when_within(p.executable_at, env.now))
        }
        (State::Stale, _) => STALE_REASON.to_owned(),
        (State::Due, Change::Unstake { amount }) => unstake_reason(market, *amount, env),
        (State::Due, Change::ListCollateral(spec)) => {
            if market.collaterals.len() >= zxmr_core::MAX_COLLATERALS {
                format!("The market lists {} tokens, the most it may: cancel this change.", market.collaterals.len())
            } else if market.collaterals.iter().any(|c| !c.retired && c.spec.token == spec.token) {
                format!(
                    "{} is listed already: retire that listing first, or cancel this change.",
                    env.token_label(&spec.token)
                )
            } else {
                String::new()
            }
        }
        (State::Due, _) => String::new(),
    }
}

/// Why `amount` of the stake cannot be paid out now, or "": what is left has to cover the minimum (`check_stake`).
fn unstake_reason(market: &Market, amount: u128, env: &Env) -> String {
    let meta = env.stake_meta(market);
    let Some(left) = market.stake.checked_sub(amount) else {
        return format!(
            "Only {} is staked, less than this takes out: cancel this change.",
            fmt::units(market.stake, meta.as_ref())
        );
    };
    if market.supply == 0 || market.params.min_stake_bps == 0 {
        return String::new();
    }
    let no_price =
        duties::price_reason(market, market.stake_index, market.params.max_price_age, env, "checking what has to stay");
    if !no_price.is_empty() {
        return no_price;
    }
    let needed = env.price_of(market, market.stake_index).and_then(|p| market.stake_needed(p.collateral_per_xmr));
    match needed {
        Some(needed) if left < needed => format!(
            "It would leave {} staked, and the supply needs {}. Add stake first, or cancel this change.",
            fmt::units(left, meta.as_ref()),
            fmt::units(needed, meta.as_ref())
        ),
        _ => String::new(),
    }
}

fn pending_json(market: &Market, list: &[Pend], p: &Pend, env: &Env) -> Value {
    let now = env.now;
    let timing = match p.state {
        State::Waiting => format!("Effective {}.", fmt::when_within(p.executable_at, now)),
        State::Due => "Due now: anyone may execute it.".to_owned(),
        State::Stale => STALE_TIMING.to_owned(),
    };
    let mut o = json!({
        "id": p.id, "kind": p.kind(), "state": p.state.as_str(),
        "executableAt": p.executable_at,
        "line": changes::change_line(market, p, env),
        "timing": timing, "executeReason": execute_reason(market, p, env),
    });
    match p.change {
        Change::ApproveOperator { operator } => {
            o["operator"] = json!(operator);
            o["rowText"] = json!(approval_text(p, now));
            // The operator's row shows and cancels the first approval proposed for it only: a further one is
            // listed apart (the Operators page's card of them), so every pending change can be cancelled.
            let first = list.iter().find(
                |q| matches!(q.change, Change::ApproveOperator { operator: o } if fmt::hex(o) == fmt::hex(operator)),
            );
            o["extra"] = json!(first.is_some_and(|q| q.id != p.id));
        }
        Change::SetFeed { index, feed, .. } => {
            o["feedIndex"] = json!(index);
            o["feedText"] = json!(feed_text(feed, p, now));
        }
        _ => {}
    }
    o
}

fn approval_text(p: &Pend, now: u64) -> String {
    format!("Pending: {}.", due_or_effective(p, now))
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
    fn two_replacements_of_the_parameters_are_said_to_exclude_each_other() {
        let mut f: Value = serde_json::from_str(FIXTURE).unwrap();
        let env = |f: &Value| {
            let e = json!({ "now": f["now"], "names": f["extras"]["names"], "meta": f["extras"]["tokens"],
                            "oracle": f["calls"]["oracle_status"] });
            Env::from_json(&e.to_string()).unwrap()
        };
        let view = |f: &Value| build(&Records::from_json(&f["calls"]["records"]).unwrap(), 1, &env(f)).unwrap();
        // One replacement waits: nothing to say.
        f["calls"]["records"]["market"][0]["pending"]["22"]["change"]["SetParams"]["curator_fee_bps"] = 25.into();
        assert_eq!(view(&f)["paramsNote"], "");
        // A second one: the note says which rule applies.
        let first = f["calls"]["records"]["market"][0]["pending"]["22"].clone();
        f["calls"]["records"]["market"][0]["pending"]["40"] = first;
        f["calls"]["records"]["market"][0]["pending"]["40"]["change"]["SetParams"]["curator_fee_bps"] = 30.into();
        assert_eq!(
            view(&f)["paramsNote"],
            "Only one of these can apply: whichever is executed first makes the others stale."
        );
        // A stale one does not count: only the market's own version can still be executed.
        f["calls"]["records"]["market"][0]["pending"]["40"]["params_version"] = 3.into();
        f["calls"]["records"]["market"][0]["params_version"] = 3.into();
        f["calls"]["records"]["market"][0]["pending"]["22"]["params_version"] = 2.into();
        assert_eq!(view(&f)["paramsNote"], "");
    }

    #[test]
    fn a_second_approval_for_an_operator_is_listed_apart_so_it_can_be_cancelled() {
        let mut f: Value = serde_json::from_str(FIXTURE).unwrap();
        let first = f["calls"]["records"]["market"][0]["pending"]["23"].clone();
        f["calls"]["records"]["market"][0]["pending"]["41"] = first;
        f["calls"]["records"]["market"][0]["pending"]["41"]["executable_at"] = 1_797_328_800_000u64.into();
        let e = json!({ "now": f["now"], "names": f["extras"]["names"], "meta": f["extras"]["tokens"],
                        "oracle": f["calls"]["oracle_status"] });
        let v =
            build(&Records::from_json(&f["calls"]["records"]).unwrap(), 1, &Env::from_json(&e.to_string()).unwrap())
                .unwrap();
        let extra = |id: u64| v["pending"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["extra"].clone();
        // The row shows the first (23); the second (41) is the one the page lists apart.
        assert_eq!((extra(23), extra(41)), (json!(false), json!(true)));
        // Another kind of change has no such field.
        let p24 = v["pending"].as_array().unwrap().iter().find(|p| p["id"] == 24).unwrap();
        assert!(p24.get("extra").is_none());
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
        assert!(p24["feedText"].as_str().unwrap().starts_with(&format!(
            "Pending: price feed {}, ",
            crate::address::account_short("9e1a2586cdd87cd6f970fc4262c4bbc49165811788825fbc1ba3366bfde45413")
        )));
        let p23 = &v["pending"][2];
        assert_eq!(p23["kind"], "ApproveOperator");
        assert_eq!(p23["state"], "waiting");
        assert!(p23["timing"].as_str().unwrap().starts_with("Effective in "));
        assert!(p23["executeReason"].as_str().unwrap().starts_with("Not due yet: it can be executed in "));
        assert!(p23["rowText"].as_str().unwrap().starts_with("Pending: effective in "), "{p23}");
        // The proposed parameter value is on its row, the others are not.
        assert!(v["params"]["curator_fee_bps"]["pending"]
            .as_str()
            .unwrap()
            .starts_with("Pending: 0.25%, effective in "));
        assert_eq!(v["params"]["min_confirmations"]["pending"], "");
        assert_eq!(v["params"]["penalty_bps"]["text"], "10%");
        // Only the cap per operator may also be lowered at once: the view says how, and whether it can.
        assert_eq!(
            v["params"]["max_per_operator"]["lowerNow"],
            json!({ "action": "lower_max", "label": "Lower it now", "reason": "" })
        );
        assert!(v["params"]["penalty_bps"].get("lowerNow").is_none());
        // The operators: each vault's ratio and duty are in its operator's row; another market's vault is not here.
        let rows: Vec<&Value> = v["operatorList"]["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["rows"].as_array().unwrap())
            .collect();
        let vault = |id: u64| rows.iter().find(|r| r["vault"] == id);
        assert!(vault(4).is_some() && vault(12).is_some());
        assert!(vault(10).is_none(), "another market's vault");
        assert!(vault(4).unwrap()["facts"].to_string().contains("176%"));
        assert_eq!(vault(12).unwrap()["status"], "leaving");
        assert_eq!(v["health"]["stake"]["state"], "ok");
        assert_eq!(v["health"]["stake"]["haveText"], "40,000 USDL");
        assert_eq!(v["fees"][0]["text"], "0.78 USDL");
        assert_eq!(v["activity"][0]["id"], 28);
        // The vaults waiting for approval, and the approval proposed for dune's (due), are in their groups.
        let group = |key: &str| -> Vec<u64> {
            v["operatorList"]["groups"].as_array().unwrap().iter().find(|g| g["key"] == key).unwrap()["rows"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|r| r["vault"].as_u64())
                .collect()
        };
        assert_eq!(group("waiting"), [28]);
        assert_eq!(group("ready"), [27]);
        assert_eq!(v["minimum"]["0"], json!({ "text": "1,000 USDL", "pending": "" }));
        assert_eq!(v["minimum"]["1"]["text"], "10.00 LGO");
        assert_eq!(v["health"]["vaults"]["waiting"], 2);
        // The old keys are gone: the list is the one place.
        for key in ["operators", "applicants", "waiting", "vaults"] {
            assert!(v.get(key).is_none(), "{key}");
        }
    }

    /// What `executeReason` says of `change`, due, in market 1 with `edit` applied to it.
    fn due(change: Value, edit: impl FnOnce(&mut Market, &mut Env)) -> String {
        let (mut r, mut env) = setup();
        let p = json!({ "change": change, "executable_at": env.now });
        r.markets[0].pending = [(50, serde_json::from_value(p).unwrap())].into();
        edit(&mut r.markets[0], &mut env);
        build(&r, 1, &env).unwrap()["pending"][0]["executeReason"].as_str().unwrap().to_owned()
    }

    #[test]
    fn a_stake_withdrawal_leaves_the_minimum() {
        // 40,000 USDL staked; the minimum, 10% of 120,460 XMR at 165.8 USDL, is 19,972.268 USDL.
        let take = |amount: u64| json!({ "Unstake": { "amount": amount.to_string() } });
        let most = 40_000_000_000 - 19_972_268_000;
        assert_eq!(due(take(most), |_, _| ()), "");
        assert_eq!(
            due(take(most + 1), |_, _| ()),
            "It would leave 19,972 USDL staked, and the supply needs 19,972 USDL. Add stake first, or cancel this change."
        );
        assert_eq!(
            due(take(40_000_000_001), |_, _| ()),
            "Only 40,000 USDL is staked, less than this takes out: cancel this change."
        );
        // The minimum is checked at a fresh price; a market with no supply has none to check.
        assert!(due(take(1), |_, e| e.now += 3_600_000).starts_with("The price of USDL is 1 h 2 min old"));
        assert_eq!(
            due(take(1), |_, e| e.oracle.as_mut().unwrap().feeds.iter_mut().for_each(|f| f.price = None)),
            "USDL has no price yet: checking what has to stay waits for one."
        );
        // Feeds that were not read say nothing of the price.
        assert_eq!(due(take(1), |_, e| e.oracle = None), "");
        assert_eq!(due(take(40_000_000_000), |m, e| (m.supply, e.oracle) = (0, None)), "");
    }

    #[test]
    fn a_listing_is_not_executed_twice() {
        let (r, _) = setup();
        let listed = serde_json::to_value(&r.markets[0].collaterals[1].spec.token).unwrap();
        let list = json!({ "ListCollateral": { "token": listed, "feed": "", "feed_program": "",
            "secure_ratio_bps": 15000, "liquidation_ratio_bps": 12000 } });
        assert_eq!(
            due(list.clone(), |_, _| ()),
            "LGO (native) is listed already: retire that listing first, or cancel this change."
        );
        assert_eq!(due(list.clone(), |m, _| m.collaterals[1].retired = true), "");
        let full = due(list, |m, _| {
            m.collaterals[1].retired = true;
            m.collaterals.resize(zxmr_core::MAX_COLLATERALS, m.collaterals[1].clone());
        });
        assert_eq!(full, "The market lists 16 tokens, the most it may: cancel this change.");
    }

    #[test]
    fn a_feed_is_changed_only_to_another_one_of_its_token() {
        let (r, mut env) = setup();
        let why = |env: &Env| build(&r, 1, env).unwrap()["feedReason"].clone();
        assert_eq!(why(&env), json!({ "0": "", "1": "" }));
        // Without the second feed of USDL:
        env.oracle.as_mut().unwrap().feeds.retain(|f| f.price.is_some());
        let none = "No other feed prices XMR in this token. Create one on Relay · Oracle first.";
        assert_eq!(why(&env), json!({ "0": none, "1": "" }));
        // Feeds that were not read say nothing.
        env.oracle = None;
        assert_eq!(why(&env), json!({ "0": "", "1": "" }));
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
