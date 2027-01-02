//! The Operate pages' logic: what an operator sees before and after it
//! registers a vault, computed from the records the module last read, so the
//! view only shows it.
//!
//! An operator registers first and the curator approves after. Registering
//! needs no approval, but a minimum of collateral, set by the curator for each
//! listed token ([`zxmr_core::CollateralSpec::min_collateral`]). A vault whose
//! operator is not approved yet waits: it takes no deposit. While it waits the
//! operator can close it and take all its collateral back at once.
//!
//! `operate_view(request, env)` answers, for the account `request.account`
//! (else `env.account`):
//!
//! ```text
//! request: { "account"?: hex, "market"?: 1, "collateral"?: 0, "amount"?: "1,000", "held"?: "1000000000000", "fee"?: "24404024" }
//!   // the market and collateral being registered in, and the amount typed; what the account holds of the
//!   // collateral and the fee `spend_estimate` gives for `register_vault`, as the view read them (raw units).
//!   // Without a market: the LGO it holds and the fee of `add_collateral`, for `vaults`' `add`
//! answer:
//! { "markets": { "1": { "minimums": [ { "index": 0, "raw": "1000000000", "text": "1,000 USDL" } ],
//!                       "minimumsText": "At least 1,000 USDL, or 10.00 LGO.",
//!                       "line": "" | "You operate vault 4 here" | "Approved, up to 1,000 XMR each" | "Approval proposed, takes effect at …",
//!                       "vault": null | 4 } },
//!   "vaults": { "4": { "market": 1,
//!                      "stage": "" | "waiting" | "proposed" | "due" | "approved",
//!                      "line": "Waiting for the curator's approval" | "Approval proposed, takes effect at …"
//!                              | "Approved, taking deposits" | "",
//!                      "tone": "" | "wait" | "ok",
//!                      "close": { "text": "Withdraw and close", "detail": "…", "reason": "" | "why not" },
//!                      "add": null | { "most": "999960000000", "over": "You hold 1,000 LGO; add at most …" },
//!                        // LGO collateral alone (its fee comes out of the same balance), `held` and `fee` given
//!                      "withdraw": { "most": null | "1000000", "reason": "" | "why nothing may leave now",
//!                                    "over": "why no more than `most` may leave" },
//!                      "exit": null | { … } } },   // a vault that winds down: `exits.rs`
//!   "liquidated": { "4": { … } },                   // the account's liquidated vaults not finished: `exits.rs`
//!   "reserves": { "4AMJ…": "Vault 4 already uses this reserve. Select another account." },   // why no other vault may
//!   "register": null | { "market": 1, "index": 0, "minimum": "1000000000", "minimumText": "1,000 USDL",
//!                        "reason": "" | "Lock at least 1,000 USDL …" | "You hold 1,000 LGO; …",
//!                        "limit": { "text": "Your vault can take up to 600 XMR: the least of …",
//!                                   "warning": "" | "Your collateral covers 900 XMR but this market lets …",
//!                                   "backs": "600000000000000", "cap": "1000000000000000", "covers": null | "900000000000000" } } }
//! ```
//!
//! `vaults` are the account's active vaults. `reason` is "" when nothing in
//! the answer stops the action (the view adds what only it knows, such as the
//! wallet).

use serde_json::{json, Map, Value};

use crate::curate::model::{required_collateral, Env, Market, Records, Vault};
use crate::curate::plans::parse_units;
use crate::curate::{fmt, waiting};
use crate::spending::{kept_for, lgo};
use crate::unsent::Unsent;

/// The Operate pages' answer for `request`, from `records`.
pub fn view(records: &Records, request: &Value, env: &Env) -> Result<Value, String> {
    if !request.is_object() && !request.is_null() {
        return Err("the request is not a JSON object".into());
    }
    let account =
        request["account"].as_str().map(fmt::hex).filter(|a| !a.is_empty()).unwrap_or_else(|| env.account.clone());

    let mut markets = Map::new();
    for m in &records.markets {
        markets.insert(m.id.to_string(), market(records, m, &account, env));
    }
    let mut vaults = Map::new();
    for v in records.vaults.iter().filter(|v| v.operator == account && v.is_active()) {
        if let Some(m) = records.market(v.market) {
            vaults.insert(v.id.to_string(), vault(m, v, request, env));
        }
    }
    // A reserve's spend key belongs to one vault until that one is finished, whoever operates it.
    let reserves: Map<String, Value> = records
        .vaults
        .iter()
        .filter(|v| !v.is_finished())
        .map(|v| {
            let why = format!("Vault {} already uses this reserve. Select another account.", v.id);
            (waiting::reserve_text(v), why.into())
        })
        .collect();
    Ok(json!({
        "markets": markets,
        "vaults": vaults,
        "liquidated": crate::exits::liquidated(records, &account, env),
        "reserves": reserves,
        "register": register(records, request, &account, env),
    }))
}

/// The minimums a market asks, and where `account` stands in it.
fn market(records: &Records, m: &Market, account: &str, env: &Env) -> Value {
    let minimums: Vec<Value> = m
        .collaterals
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.retired)
        .map(|(index, c)| {
            let meta = env.token_meta(&c.spec.token);
            json!({ "index": index, "raw": c.spec.min_collateral.to_string(), "text": fmt::minimum(c.spec.min_collateral, meta.as_ref()) })
        })
        .collect();
    let texts: Vec<String> = minimums.iter().filter_map(|x| x["text"].as_str().map(str::to_owned)).collect();
    let minimums_text = if texts.is_empty() {
        "This market lists no collateral to post.".to_owned()
    } else if minimums.iter().all(|x| x["raw"] == "0") {
        "No minimum collateral.".to_owned()
    } else {
        format!("At least {}.", texts.join(", or "))
    };
    let mine = records.vaults.iter().find(|v| v.market == m.id && v.operator == account && v.is_active());
    let line = match mine {
        Some(v) => format!("You operate vault {} here", v.id),
        None => match m.approval_of(account) {
            Some(_) => format!("Approved, up to {} XMR each", fmt::xmr(u128::from(m.params.max_per_operator), 2)),
            None => String::new(),
        },
    };
    json!({ "minimums": minimums, "minimumsText": minimums_text, "line": line, "vault": mine.map(|v| v.id) })
}

/// The operator's vault `v` in `m`: what the curator's approval comes to, whether the operator may close it at
/// once, and how much collateral it may add and withdraw.
fn vault(m: &Market, v: &Vault, request: &Value, env: &Env) -> Value {
    let meta = m.collaterals.get(v.collateral_index).and_then(|c| env.token_meta(&c.spec.token));
    let waits = v.is_waiting(m);
    let (stage, line, tone) = if v.exit.is_some() {
        ("", String::new(), "")
    } else if waits {
        let (kind, line) = waiting::approval_line(m, &v.operator, env.now);
        let stage = match kind {
            "waiting" => "proposed",
            other => other,
        };
        let stage = if stage == "none" { "waiting" } else { stage };
        (stage, line, "wait")
    } else if v.accepting_deposits {
        ("approved", "Approved, taking deposits".to_owned(), "ok")
    } else {
        ("approved", "Approved, closed to deposits: open them again in Parameters".to_owned(), "ok")
    };
    let reason = if waits {
        String::new()
    } else if v.exit.is_some() {
        "The vault is winding down: once it owes nothing, close it from Parameters.".to_owned()
    } else {
        "Only a vault still waiting for approval closes at once. To stop, leave the market in Parameters: holders get time to redeem."
            .to_owned()
    };
    let detail = format!(
        "The vault closes now and all {} of its collateral comes back to your account, in this one transaction. \
         There is no exit delay: nothing was issued against it. Its reserve address is freed, and you can register again.",
        fmt::units(v.collateral, meta.as_ref())
    );
    json!({
        "market": v.market,
        "stage": stage,
        "line": line,
        "tone": tone,
        "close": { "text": "Withdraw and close", "detail": detail, "reason": reason },
        "add": add(request, m, v),
        "withdraw": withdraw(m, v, env),
        "exit": crate::exits::exit(m, v, env),
    })
}

/// The most LGO the account can add to `v` and still pay the fee, which comes out of the same balance. Null for
/// another token, or when the balance or the fee was not read.
fn add(request: &Value, m: &Market, v: &Vault) -> Value {
    let Some((held, fee)) = m.collaterals.get(v.collateral_index).and_then(|c| lgo_and_fee(request, &c.spec.token))
    else {
        return Value::Null;
    };
    let most = held.saturating_sub(kept_for(fee));
    json!({
        "most": most.to_string(),
        "over": format!(
            "You hold {}; add at most {}, keeping about {} for the fee.",
            lgo_down(held), lgo_down(most), lgo(fee, 2)
        ),
    })
}

/// How much of its collateral the active vault `v` may let go, as the program's `withdraw_collateral` has it.
fn withdraw(m: &Market, v: &Vault, env: &Env) -> Value {
    let Some(spec) = m.collaterals.get(v.collateral_index).map(|c| &c.spec) else { return Value::Null };
    let meta = env.token_meta(&spec.token);
    let units = |amount| fmt::units(amount, meta.as_ref());
    let nothing = |most: Value, reason: String| json!({ "most": most, "reason": reason, "over": "" });
    if v.open_challenges > 0 {
        return nothing("0".into(), "A reported spend is open: justify it first.".to_owned());
    }
    let committed = v.obligations() + u128::from(v.to_be_received);
    let (most, over) = if committed > 0 {
        let Some(price) = env.price_of(m, v.collateral_index) else {
            if !env.feed_empty(m, v.collateral_index) {
                return nothing(Value::Null, String::new());
            }
            let why = "The vault owes XMR and its collateral has no price yet. You can withdraw once one is posted.";
            return nothing(Value::Null, why.to_owned());
        };
        let (age, max_age) = (env.now.saturating_sub(price.updated_at), v.rules(m).max_price_age);
        if age > max_age {
            let why = format!(
                "The price is {} old, and the market accepts {} at most. You can withdraw once a new one is posted.",
                fmt::duration(age),
                fmt::duration(max_age)
            );
            return nothing(Value::Null, why);
        }
        let need = required_collateral(committed, spec.secure_ratio_bps, price.collateral_per_xmr).unwrap_or(u128::MAX);
        let most = v.collateral.saturating_sub(need);
        let over = format!(
            "The secure ratio ({}) needs {} for what the vault may owe: at most {} can leave.",
            fmt::bps(u64::from(spec.secure_ratio_bps)),
            units(need),
            units(most)
        );
        (most, over)
    } else if v.is_waiting(m) && spec.min_collateral > 0 {
        let over = format!(
            "Until the curator approves you, at least {} must stay. To take it all, use Withdraw and close on the \
             Dashboard.",
            units(spec.min_collateral)
        );
        (v.collateral.saturating_sub(spec.min_collateral), over)
    } else {
        (v.collateral, format!("The vault holds {}.", units(v.collateral)))
    };
    json!({ "most": most.to_string(), "reason": if most == 0 { over.as_str() } else { "" }, "over": over })
}

/// Whether the account may register `request.amount` of the collateral
/// `request.collateral` in the market `request.market`, as far as the records
/// say: the minimum, and the one vault a market has for each operator.
fn register(records: &Records, request: &Value, account: &str, env: &Env) -> Value {
    let (Some(id), Some(index)) = (request["market"].as_u64(), request["collateral"].as_u64()) else {
        return Value::Null;
    };
    let Some(m) = records.market(id) else { return Value::Null };
    let Ok(c_index) = usize::try_from(index) else { return Value::Null };
    let Some(c) = m.collaterals.get(c_index) else { return Value::Null };
    let meta = env.token_meta(&c.spec.token);
    let typed = parse_units(request["amount"].as_str().unwrap_or_default(), meta.as_ref());
    let min = c.spec.min_collateral;
    let min_text = fmt::minimum(min, meta.as_ref());
    let reason =
        if let Some(v) = records.vaults.iter().find(|v| v.market == id && v.operator == account && v.is_active()) {
            format!("This account operates vault {} in market {id}: one vault for each operator in a market.", v.id)
        } else if c.retired {
            "The curator retired this collateral: pick another.".to_owned()
        } else if let Some(short) = short_of_lgo(request, &c.spec.token, min, typed) {
            short
        } else if typed.is_some_and(|a| a < min) {
            format!(
                "Lock at least {min_text}: the curator's minimum for {} in market {id}.",
                env.token_label(&c.spec.token)
            )
        } else {
            String::new()
        };
    let limit = limit(env, m, c_index, typed);
    json!({
        "market": id, "index": index, "minimum": min.to_string(), "minimumText": min_text, "reason": reason,
        "limit": limit,
    })
}

/// Why the LGO the account holds (`request.held`) does not cover a vault and its fee (`request.fee`), which both
/// come out of it: the market's minimum is out of reach, or the amount typed leaves too little. None when it does,
/// when the collateral is another token, or when either was not read. An amount above the balance is the view's to say.
fn short_of_lgo(request: &Value, token: &str, min: u128, typed: Option<u128>) -> Option<String> {
    let (held, fee) = lgo_and_fee(request, token)?;
    let most = held.saturating_sub(kept_for(fee));
    let (holds, most_text, fee) = (lgo_down(held), lgo_down(most), lgo(fee, 2));
    if most < min {
        return Some(format!(
            "This market asks at least {}; this account can lock at most {most_text}: it holds {holds}, and the fee \
             (about {fee}) comes out of it too. Add LGO to this account.",
            lgo_down(min)
        ));
    }
    let typed = typed.filter(|a| (most + 1..=held).contains(a))?;
    Some(format!(
        "You hold {holds}; locking {} leaves too little for the fee (about {fee}). Lock at most {most_text}, or add \
         LGO to this account.",
        lgo_down(typed)
    ))
}

/// The LGO the account holds (`request.held`) and the fee (`request.fee`) that comes out of it too, when `token` is
/// LGO and both were read.
fn lgo_and_fee(request: &Value, token: &str) -> Option<(u128, u128)> {
    if fmt::hex(token) != fmt::NATIVE_TOKEN {
        return None;
    }
    let raw = |key: &str| request[key].as_str().and_then(|v| v.parse().ok());
    Some((raw("held")?, raw("fee")?))
}

/// Refuse to lock `collateral` LGO out of the `held` of `operator` (hex) when that leaves too little for the fee
/// of opening the vault, estimated at `fee`.
pub fn vault_funds(operator: &str, held: u128, collateral: u128, fee: u128) -> Result<(), Unsent> {
    let most = held.saturating_sub(kept_for(fee));
    if collateral <= most {
        return Ok(());
    }
    let text = format!(
        "Account {} holds {}. Opening this vault locks {} and pays a fee of about {}. Lock at most {}, or add LGO to \
         the account.",
        crate::account_short(operator),
        lgo_down(held),
        lgo_down(collateral),
        lgo(fee, 2),
        lgo_down(most)
    );
    let technical = format!("balance {held}, collateral {collateral}, estimated fee {fee} (base units of LGO)");
    Err(Unsent::not_enough(&text, &technical))
}

/// An amount of LGO with two decimals, none when they are zeros, rounded down: a "most" that is never too much.
fn lgo_down(v: u128) -> String {
    const CENT: u128 = 10_000_000;
    let text = fmt::fixed(v / CENT * CENT, 9, 2);
    let (whole, cents) = text.split_once('.').unwrap_or((&text, "00"));
    let cents = if cents == "00" { String::new() } else { format!(".{cents}") };
    format!("{}{cents} LGO", fmt::group(whole))
}

/// What a vault with `collateral` (raw units, if an amount was typed) of the
/// market's collateral `index` may owe, and how it is said: the least of the
/// market's cap per operator and what the collateral covers at the secure
/// ratio and the market's price. Collateral beyond the cap is no more capacity
/// (a soft warning, not a refusal: it keeps the vault further from
/// liquidation).
fn limit(env: &Env, m: &Market, index: usize, collateral: Option<u128>) -> Value {
    let cap = u128::from(m.params.max_per_operator);
    let cap_text = fmt::xmr(cap, 4);
    let covers = collateral.zip(m.collaterals.get(index)).and_then(|(c, spec)| {
        let price = env.price_of(m, index)?.collateral_per_xmr;
        let ratio = u128::from(spec.spec.secure_ratio_bps);
        // The XMR the collateral secures: as the program's `required_collateral`, backwards.
        c.checked_mul(fmt::PICONERO)?.checked_mul(10_000)?.checked_div(ratio.checked_mul(price)?)
    });
    let Some(covers) = covers else {
        let text = match collateral {
            Some(_) => format!(
                "This market lets one operator back at most {cap_text} XMR. This collateral has no price yet: what it covers is not known."
            ),
            None => format!("This market lets one operator back at most {cap_text} XMR."),
        };
        return json!({ "text": text, "warning": "", "backs": Value::Null, "cap": cap.to_string(), "covers": Value::Null });
    };
    let backs = covers.min(cap);
    let text = format!(
        "Your vault can take up to {} XMR: the least of the market's limit per operator ({cap_text}) and what your collateral covers ({}).",
        fmt::xmr(backs, 4),
        fmt::xmr(covers, 4)
    );
    let warning = if covers > cap {
        format!(
            "Your collateral covers {} XMR but this market lets one operator back at most {cap_text} XMR. The extra won't let you take more deposits; it only keeps you further from liquidation if the price drops.",
            fmt::xmr(covers, 4)
        )
    } else {
        String::new()
    };
    json!({ "text": text, "warning": warning, "backs": backs.to_string(), "cap": cap.to_string(), "covers": covers.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};

    const DUNE: &str = "33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c";
    const REED: &str = "42ba71c77bea2bee92a84110f60fd4b5dd8a7b804c668b8587b92ace831252f4";
    const NORTH: &str = "7651e4f57f6869dae92fde78f91136495509e5af7d8572bee19de81b2a7472ba";
    const APPLICANT: &str = "0ebf0451b85b7df378e8a549ec48882842459fdbcfa5b879c33223ed086abadc";

    fn ask(request: Value) -> Value {
        let f = fixture();
        view(&records_of(&f), &request, &env_of(&f)).unwrap()
    }

    #[test]
    fn a_waiting_vault_says_so_and_may_close_at_once() {
        let a = ask(json!({ "account": REED }));
        let v = &a["vaults"]["28"];
        assert_eq!((v["stage"].as_str(), v["tone"].as_str()), (Some("waiting"), Some("wait")));
        assert_eq!(v["line"], "Waiting for the curator's approval");
        assert_eq!(v["close"]["text"], "Withdraw and close");
        assert_eq!(v["close"]["reason"], "");
        let detail = v["close"]["detail"].as_str().unwrap();
        assert!(detail.contains("3,000 LGO") && detail.contains("no exit delay"), "{detail}");
    }

    #[test]
    fn a_proposed_approval_says_when_it_takes_effect() {
        // The fixture proposes dune's approval, due since a few minutes: anyone can execute it.
        let a = ask(json!({ "account": DUNE }));
        let v = &a["vaults"]["27"];
        assert_eq!(v["stage"], "due");
        assert!(v["line"].as_str().unwrap().starts_with("Approval proposed, due"), "{v}");
        // Not due yet: the timelock's end is named.
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["pending"]["26"]["executable_at"] = json!(1_797_242_400_000u64);
        let a = view(&records_of(&f), &json!({ "account": DUNE }), &env_of(&f)).unwrap();
        let v = &a["vaults"]["27"];
        assert_eq!(v["stage"], "proposed");
        assert_eq!(v["line"], "Approval proposed, takes effect at 2026-12-14 10:00 UTC");
        assert_eq!(v["close"]["reason"], "");
    }

    #[test]
    fn an_approved_vault_takes_deposits_and_does_not_close_at_once() {
        let a = ask(json!({ "account": NORTH }));
        let v = &a["vaults"]["4"];
        assert_eq!(
            (v["stage"].as_str(), v["line"].as_str(), v["tone"].as_str()),
            (Some("approved"), Some("Approved, taking deposits"), Some("ok"))
        );
        assert!(v["close"]["reason"].as_str().unwrap().starts_with("Only a vault still waiting"), "{v}");
        // A vault that wound down says that instead.
        let a = ask(json!({ "account": "73e29454bd930074942b1784b43dc4a57a669751871b38c92f2c7293e06a9720" }));
        let v = &a["vaults"]["12"];
        assert_eq!(v["line"], "");
        assert!(v["close"]["reason"].as_str().unwrap().contains("winding down"), "{v}");
    }

    #[test]
    fn an_account_without_a_vault_has_none() {
        let a = ask(json!({ "account": APPLICANT }));
        assert_eq!(a["vaults"], json!({}));
        assert_eq!(a["markets"]["1"]["vault"], Value::Null);
    }

    #[test]
    fn each_market_says_what_it_asks() {
        let a = ask(json!({ "account": APPLICANT }));
        let m = &a["markets"]["1"];
        assert_eq!(m["minimums"][0], json!({ "index": 0, "raw": "1000000000", "text": "1,000 USDL" }));
        assert_eq!(m["minimumsText"], "At least 1,000 USDL, or 10.00 LGO.");
        assert_eq!(m["line"], "");
        // The operator's own vault, and an approval of an account that has none.
        assert_eq!(ask(json!({ "account": NORTH }))["markets"]["1"]["line"], "You operate vault 4 here");
        assert!(ask(json!({ "account": "5b9c1f0e3d2a47868b6f0c9d1e2a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c" }))
            ["markets"]["6"]["line"]
            .as_str()
            .unwrap()
            .starts_with("Approved, up to "));
    }

    #[test]
    fn registering_below_the_minimum_says_the_minimum() {
        let ask = |amount: &str| {
            ask(json!({ "account": APPLICANT, "market": 1, "collateral": 0, "amount": amount }))["register"].clone()
        };
        let r = ask("999.99");
        assert_eq!((r["minimum"].as_str(), r["minimumText"].as_str()), (Some("1000000000"), Some("1,000 USDL")));
        assert_eq!(r["reason"], "Lock at least 1,000 USDL: the curator's minimum for USDL in market 1.");
        assert_eq!(ask("1,000")["reason"], "");
        assert_eq!(ask("1000.000001")["reason"], "");
        // Nothing typed, or not an amount: the view says that; this does not say the minimum.
        assert_eq!(ask("")["reason"], "");
        assert_eq!(ask("lots")["reason"], "");
    }

    /// The fee of `register_vault` at LEZ's floor.
    const FEE: &str = "24404024";

    #[test]
    fn a_vault_of_the_whole_balance_is_refused_for_its_fee() {
        // Market 1's collateral 1 is LGO, at least 10.
        let reason = |held: &str, amount: &str, fee: Value| {
            let request = json!({ "account": APPLICANT, "market": 1, "collateral": 1, "amount": amount, "held": held, "fee": fee });
            ask(request)["register"]["reason"].as_str().unwrap().to_owned()
        };
        let all = "1000000000000";
        assert_eq!(
            reason(all, "1000", json!(FEE)),
            "You hold 1,000 LGO; locking 1,000 LGO leaves too little for the fee (about 0.024 LGO). Lock at most \
             999.96 LGO, or add LGO to this account."
        );
        // What it says can be locked can.
        assert_eq!(reason(all, "999.96", json!(FEE)), "");
        assert!(reason(all, "999.97", json!(FEE)).starts_with("You hold 1,000 LGO; locking 999.97 LGO"));
        // More than is held is the view's to say, and nothing is said of a fee that was not read.
        assert_eq!(reason(all, "1001", json!(FEE)), "");
        assert_eq!(reason(all, "1000", Value::Null), "");
        // The minimum itself is out of reach, whatever is typed.
        for amount in ["", "5", "10"] {
            assert_eq!(
                reason("10000000000", amount, json!(FEE)),
                "This market asks at least 10 LGO; this account can lock at most 9.96 LGO: it holds 10 LGO, and the \
                 fee (about 0.024 LGO) comes out of it too. Add LGO to this account."
            );
        }
        // Another token's fee does not come out of the collateral.
        let usdl = json!({ "account": APPLICANT, "market": 1, "collateral": 0, "amount": "1000", "held": "1000000000", "fee": FEE });
        assert_eq!(ask(usdl)["register"]["reason"], "");
    }

    #[test]
    fn adding_lgo_keeps_the_fee() {
        // Vault 28's collateral is LGO, vault 4's is not.
        let add = |account: &str, vault: &str, request: Value| {
            let mut request = request;
            request["account"] = json!(account);
            ask(request)["vaults"][vault]["add"].clone()
        };
        let a = add(REED, "28", json!({ "held": "1000000000000", "fee": FEE }));
        assert_eq!(a["over"], "You hold 1,000 LGO; add at most 999.96 LGO, keeping about 0.024 LGO for the fee.");
        assert_eq!(a["most"], (1_000_000_000_000 - kept_for(FEE.parse().unwrap())).to_string());
        assert_eq!(add(REED, "28", json!({ "held": "1000000000000" })), Value::Null);
        assert_eq!(add(NORTH, "4", json!({ "held": "1000000000000", "fee": FEE })), Value::Null);
    }

    #[test]
    fn withdrawing_follows_the_programs_rules() {
        // `change` is made to the vault, before the program's clock is `later`.
        let withdraw = |account: &str, id: u64, change: &dyn Fn(&mut Value), later: u64| {
            let mut f = fixture();
            let list = f["calls"]["records"]["vault"].as_array_mut().unwrap();
            change(list.iter_mut().find(|v| v["id"] == id).unwrap());
            let mut env = env_of(&f);
            env.now += later;
            let a = view(&records_of(&f), &json!({ "account": account }), &env).unwrap();
            a["vaults"][id.to_string()]["withdraw"].clone()
        };
        let asis = |_: &mut Value| ();
        // It owes, or may come to owe, 415.7 XMR at 165.80 USDL, secured at 150%.
        let w = withdraw(NORTH, 4, &asis, 0);
        let need = (415_700u128 * 165_800_000 * 3 / 2).div_ceil(1000);
        assert_eq!((w["reason"].as_str(), w["most"].clone()), (Some(""), json!((120_400_000_000 - need).to_string())));
        assert!(w["over"].as_str().unwrap().starts_with("The secure ratio (150%) needs 103,385 USDL for"), "{w}");
        // Nothing may leave: said before an amount is typed.
        let w = withdraw(NORTH, 4, &|v| v["collateral"] = json!("1000"), 0);
        assert_eq!((w["most"].as_str(), &w["reason"]), (Some("0"), &w["over"]));
        let w = withdraw(NORTH, 4, &|v| v["open_challenges"] = json!(1), 0);
        assert_eq!(w["reason"], "A reported spend is open: justify it first.");
        // The price is judged only for a vault that owes.
        let day = 24 * 3_600_000;
        let old = withdraw(NORTH, 4, &asis, day);
        assert_eq!(old["most"], Value::Null);
        assert_eq!(
            old["reason"],
            "The price is 24 h 2 min old, and the market accepts 1 h at most. You can withdraw once a new one is posted."
        );
        let idle = withdraw(
            NORTH,
            4,
            &|v| (v["issued"], v["to_be_issued"], v["to_be_redeemed"]) = (json!(0), json!(0), json!(0)),
            day,
        );
        assert_eq!(
            (idle["most"].as_str(), idle["over"].as_str()),
            (Some("120400000000"), Some("The vault holds 120,400 USDL."))
        );
        // Not approved yet: the minimum (10 LGO) stays, unless it closes.
        let w = withdraw(REED, 28, &asis, day);
        assert_eq!((w["most"].as_str(), w["reason"].as_str()), (Some("2990000000000"), Some("")));
        assert_eq!(
            w["over"],
            "Until the curator approves you, at least 10.00 LGO must stay. To take it all, use Withdraw and close on \
             the Dashboard."
        );
        assert_eq!(withdraw(REED, 28, &|v| v["collateral"] = json!("10000000000"), 0)["most"], "0");
    }

    #[test]
    fn a_reserve_belongs_to_one_vault_until_it_is_finished() {
        let used = |status: Value| {
            let mut f = fixture();
            let list = f["calls"]["records"]["vault"].as_array_mut().unwrap();
            let v = list.iter_mut().find(|v| v["id"] == 4).unwrap();
            v["status"] = status;
            let address = v["reserve_address"].as_str().unwrap().to_owned();
            // Whoever asks: this account operates none.
            view(&records_of(&f), &json!({ "account": APPLICANT }), &env_of(&f)).unwrap()["reserves"][address].clone()
        };
        let why = "Vault 4 already uses this reserve. Select another account.";
        assert_eq!(used(json!("Active")), why);
        assert_eq!(used(json!({ "Liquidated": { "swept": false } })), why);
        assert_eq!(used(json!({ "Liquidated": { "swept": true } })), Value::Null);
        assert_eq!(used(json!("Closed")), Value::Null);
    }

    #[test]
    fn the_check_before_sending_agrees_with_the_form() {
        let fee = FEE.parse().unwrap();
        let funds = |collateral| vault_funds(APPLICANT, 1_000_000_000_000, collateral, fee);
        assert_eq!(funds(999_960_000_000), Ok(()));
        let short = funds(1_000_000_000_000).unwrap_err();
        assert_eq!(
            short.plain(),
            format!(
                "Not enough LGO. Account {} holds 1,000 LGO. Opening this vault locks 1,000 LGO and pays a fee of about \
                 0.024 LGO. Lock at most 999.96 LGO, or add LGO to the account. This transaction was not sent and cost nothing.",
                crate::account_short(APPLICANT)
            )
        );
        assert_eq!(short.view()["kind"], "funds");
    }

    #[test]
    fn a_vault_may_back_the_least_of_the_markets_cap_and_what_its_collateral_covers() {
        let limit = |market: u64, amount: &str, cap: Option<u64>| {
            let mut f = fixture();
            if let Some(cap) = cap {
                f["calls"]["records"]["market"][0]["params"]["max_per_operator"] = json!(cap);
            }
            let r = view(
                &records_of(&f),
                &json!({ "account": APPLICANT, "market": market, "collateral": 0, "amount": amount }),
                &env_of(&f),
            )
            .unwrap();
            r["register"]["limit"].clone()
        };
        // Nothing typed: the market's cap alone.
        let none = limit(1, "", Some(100_000_000_000_000));
        assert_eq!(none["text"], "This market lets one operator back at most 100 XMR.");
        assert_eq!((none["warning"].as_str(), none["backs"].clone()), (Some(""), Value::Null));
        // What 5,000 USDL covers, and a cap far above it: the collateral limits the vault, no warning.
        let low = limit(1, "5,000", None);
        let covers: u128 = low["covers"].as_str().unwrap().parse().unwrap();
        assert!(covers > 0 && covers < 1_000_000_000_000_000, "{low}");
        assert_eq!(low["backs"], low["covers"]);
        assert_eq!(low["warning"], "");
        let covers_text = fmt::xmr(covers, 4);
        assert_eq!(
            low["text"],
            format!(
                "Your vault can take up to {covers_text} XMR: the least of the market's limit per operator (1,000) and what your collateral covers ({covers_text})."
            )
        );
        // A cap below what it covers: the cap is the limit, and a soft warning says the rest only helps its safety.
        let cap = u64::try_from(covers / 2).unwrap();
        let high = limit(1, "5,000", Some(cap));
        assert_eq!(high["backs"], cap.to_string());
        assert_eq!(high["cap"], cap.to_string());
        assert_eq!(high["covers"], covers.to_string());
        let warning = high["warning"].as_str().unwrap();
        assert!(
            warning.starts_with(&format!(
                "Your collateral covers {covers_text} XMR but this market lets one operator back at most "
            )),
            "{warning}"
        );
        assert!(warning.ends_with("The extra won't let you take more deposits; it only keeps you further from liquidation if the price drops."));
        assert!(high["text"]
            .as_str()
            .unwrap()
            .starts_with(&format!("Your vault can take up to {} XMR: the least of", fmt::xmr(u128::from(cap), 4))));
        // Exactly the cap: no warning.
        assert_eq!(limit(1, "5,000", Some(u64::try_from(covers).unwrap()))["warning"], "");
        // Not an amount: the cap alone.
        assert_eq!(limit(1, "lots", None)["backs"], Value::Null);
    }

    #[test]
    fn an_operator_with_a_vault_there_registers_no_other() {
        let r = ask(json!({ "account": NORTH, "market": 1, "collateral": 0, "amount": "5000" }))["register"].clone();
        assert_eq!(r["reason"], "This account operates vault 4 in market 1: one vault for each operator in a market.");
        // In a market where it has none, it may.
        assert_eq!(
            ask(json!({ "account": NORTH, "market": 6, "collateral": 0, "amount": "5000" }))["register"]["reason"],
            ""
        );
    }

    #[test]
    fn a_question_about_nothing_is_answered_with_none() {
        assert_eq!(ask(json!({ "account": NORTH }))["register"], Value::Null);
        assert_eq!(ask(json!({ "account": NORTH, "market": 99, "collateral": 0 }))["register"], Value::Null);
        assert_eq!(ask(json!({ "account": NORTH, "market": 1, "collateral": 9 }))["register"], Value::Null);
        assert!(view(&records_of(&fixture()), &json!([1]), &env_of(&fixture())).is_err());
    }
}
