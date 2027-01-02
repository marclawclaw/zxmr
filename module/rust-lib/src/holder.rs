//! What a holder may do on the Use pages, known before a button is pressed: reserve a deposit, burn for XMR, and
//! take the collateral of an operator that did not deliver. Each `reason` is "" when nothing in the records stops
//! it, and mirrors the program's own checks (`request_deposit`, `request_redemption`, `check_deadline`).
//!
//! ```text
//! use_view(request, env)
//! request: { "mint"?: { "market": 1, "vault": 4, "amount": "2500000000000", "held"?: "1250000000", "fee"?: "2879136" },
//!            "burn"?: { "market": 1, "vault": 4, "amount": "1200000000000", "address"?: "4…", "held"?: "4750000000000" } }
//!   // `amount` in piconero; `held` what the account has of the vault's collateral, or of the market's zXMR (raw
//!   // units); `fee` what `spend_estimate` gives for `request_deposit`, for LGO collateral: it comes out of `held` too
//! answer:
//! { "liquidations": { … }, "settlements": { … },               // exits.rs
//!   "claims": { "deposits": { "15": { "reason": "…" } }, "redemptions": { "19": { "reason": "…" } } },
//!                                                              // the account's that wait for the operator
//!   "mint": null | { "vault": 4, "amount": "2500000000000", "reason": "" | "why not" },     // for what was asked
//!   "burn": null | { "vault": 4, "amount": "1200000000000", "address": "4…", "reason": "" | "why not" } }
//! ```

use monero_lightclient::{keys::Address, wide::mul_div};
use serde_json::{json, Map, Value};

use crate::curate::fmt;
use crate::curate::model::{Env, Market, Price, Records, Request, Vault};
use crate::curate::params::network_of;
use crate::spending::{lgo, needed_for};

/// The Use pages' answer for `request`, from `records`.
pub fn view(records: &Records, request: &Value, env: &Env) -> Result<Value, String> {
    if !request.is_object() && !request.is_null() {
        return Err("the request is not a JSON object".into());
    }
    let (mint, burn) = (&request["mint"], &request["burn"]);
    Ok(json!({
        "liquidations": crate::exits::liquidations(records, env),
        "settlements": crate::exits::settlements(records, env),
        "claims": {
            "deposits": claims(records, &records.deposits, "AwaitingKeyImage", env),
            "redemptions": claims(records, &records.redemptions, "Pending", env),
        },
        "mint": raw(mint, "amount").map(|amount| json!({
            "vault": mint["vault"], "amount": mint["amount"],
            "reason": check_mint(records, mint, amount, env).err().unwrap_or_default(),
        })),
        "burn": raw(burn, "amount").map(|amount| json!({
            "vault": burn["vault"], "amount": burn["amount"], "address": burn["address"],
            "reason": check_burn(records, burn, amount).err().unwrap_or_default(),
        })),
    }))
}

/// An amount as the view gives it: a decimal string.
fn raw(v: &Value, key: &str) -> Option<u128> {
    v[key].as_str().and_then(|s| s.parse().ok())
}

/// The vault asked about, and its market.
fn asked<'a>(records: &'a Records, request: &Value) -> Option<(&'a Market, &'a Vault)> {
    let v = records.vault(request["vault"].as_u64()?)?;
    Some((records.market(v.market)?, v))
}

/// XMR for reading, rounded down to four decimals so that what it says fits does (all of it, if that is nothing).
fn at_most(piconero: u128) -> String {
    const STEP: u128 = fmt::PICONERO / 10_000;
    if piconero < STEP {
        fmt::xmr_amount(piconero, 12)
    } else {
        fmt::xmr_amount(piconero / STEP * STEP, 4)
    }
}

/// The price of `market`'s collateral `index`, which the sentences call `what`, if the program would take it
/// (`None`: its feed was not read), or what it waits for.
fn fresh_price(market: &Market, index: usize, what: &str, env: &Env) -> Result<Option<Price>, String> {
    let Some(p) = env.price_of(market, index) else {
        if !env.feed_empty(market, index) {
            return Ok(None);
        }
        return Err(format!("{what} has no price yet, so no deposit can be quoted or taken."));
    };
    let (age, max) = (env.now.saturating_sub(p.updated_at), market.params.max_price_age);
    if age > max {
        return Err(format!(
            "Waiting for a new price of {}: the last one is {} old, and this market takes none older than {}.",
            what.replacen("This", "this", 1).replacen("The", "the", 1),
            fmt::duration(age),
            fmt::duration(max)
        ));
    }
    Ok(Some(p))
}

/// Whether the vault can take a deposit of `amount` now, in the order the program checks it; `Err`: why not.
fn check_mint(records: &Records, request: &Value, amount: u128, env: &Env) -> Result<(), String> {
    let (m, v) = asked(records, request)
        .filter(|(_, v)| v.is_active() && v.accepting_deposits && v.exit.is_none())
        .ok_or("This operator can't take deposits now. Choose another.")?;
    let (p, min) = (&m.params, u128::from(m.params.min_amount));
    let fees = v.terms.operator_fee_bps.saturating_add(p.curator_fee_bps);
    if fees > v.terms.bond_bps || v.terms.bond_bps > p.max_bond_bps {
        return Err("This operator's terms are outside what the market allows now. Choose another.".into());
    }
    if amount < min {
        return Err(format!("The smallest deposit is {}.", fmt::xmr_amount(min, 12)));
    }
    if m.approval_of(&v.operator).is_none() {
        return Err("The curator has not approved this operator, so it can't take deposits. Choose another.".into());
    }
    let c = m.collaterals.get(v.collateral_index).ok_or("This operator's collateral is not known.")?;
    if c.retired {
        return Err("The curator retired this operator's collateral, so it can't take deposits. Choose another.".into());
    }
    // Without the price nothing below can be told: LEZ decides.
    let Some(price) = fresh_price(m, v.collateral_index, "This collateral", env)? else { return Ok(()) };
    let price = price.collateral_per_xmr;

    // What the vault may owe in all: the market's cap, and what its collateral secures (the program's
    // `required_collateral`, backwards).
    let committed = v.obligations() + u128::from(v.to_be_received);
    let ratio = u128::from(c.spec.secure_ratio_bps).saturating_mul(price);
    let secured = mul_div(v.collateral, fmt::PICONERO * 10_000, ratio, false).unwrap_or(u128::MAX);
    let free = secured.min(u128::from(p.max_per_operator)).saturating_sub(committed);
    if amount > free {
        return Err(if free < min {
            "This vault has no capacity left. Choose another operator.".into()
        } else {
            format!("This vault can take {} more at most. Enter less, or choose another operator.", at_most(free))
        });
    }
    let room = market_room(records, m, env)?;
    if amount > room {
        return Err(if room < min {
            "This market is at its limit. Pick another market.".into()
        } else {
            format!(
                "This market is near its limit: it can take {} more at most. Enter less, or pick another market.",
                at_most(room)
            )
        });
    }

    let worth = mul_div(amount, price, fmt::PICONERO, true);
    let bond = worth.and_then(|w| mul_div(w, u128::from(v.terms.bond_bps), 10_000, true));
    let (Some(bond), Some(held)) = (bond, raw(request, "held")) else { return Ok(()) };
    let meta = env.token_meta(&c.spec.token);
    let (bond_text, held_text) = (fmt::units(bond, meta.as_ref()), fmt::units(held, meta.as_ref()));
    if bond > held {
        return Err(format!("Your bond is {bond_text}, but this account holds {held_text}. Add funds or enter less."));
    }
    match raw(request, "fee").filter(|_| c.spec.token == fmt::NATIVE_TOKEN) {
        Some(fee) if bond > held.saturating_sub(needed_for(fee)) => Err(format!(
            "Your bond of {bond_text} leaves too little of this account's {held_text} for the fee (about {}). Add LGO or enter less.",
            lgo(fee, 2)
        )),
        _ => Ok(()),
    }
}

/// How much more zXMR `m` may issue: what its first-loss stake covers (`check_stake`), within what its attestation
/// may back over every market on it (`check_exposure`). `Err` while the stake's price is not fresh.
fn market_room(records: &Records, m: &Market, env: &Env) -> Result<u128, String> {
    let mut room = u128::MAX;
    if m.params.min_stake_bps > 0 {
        let token = m.collaterals.get(m.stake_index).map_or_else(String::new, |c| env.token_label(&c.spec.token));
        if let Some(price) = fresh_price(m, m.stake_index, &format!("The market's stake ({token})"), env)? {
            let worth = mul_div(m.stake, fmt::PICONERO, price.collateral_per_xmr, false).unwrap_or(u128::MAX);
            let covers = mul_div(worth, 10_000, u128::from(m.params.min_stake_bps), false).unwrap_or(u128::MAX);
            room = covers.saturating_sub(m.supply);
        }
    }
    if let Some(cap) = m.source.exposure_cap {
        let backed = records.markets.iter().filter(|o| o.source.program == m.source.program).map(|o| o.supply).sum();
        room = room.min(cap.saturating_sub(backed));
    }
    Ok(room)
}

/// Whether `amount` can be redeemed from the vault, as the program checks it; `Err`: why not.
fn check_burn(records: &Records, request: &Value, amount: u128) -> Result<(), String> {
    let (m, v) = asked(records, request)
        .filter(|(_, v)| v.is_active())
        .ok_or("This operator can't redeem now. Choose another.")?;
    let (available, min) = (u128::from(v.issued.saturating_sub(v.handing_over)), u128::from(v.rules(m).min_amount));
    if let Some(held) = raw(request, "held").filter(|&held| amount > held) {
        return Err(format!("You hold {} zXMR, less than that.", fmt::xmr(held, 6)));
    }
    if amount > available {
        return Err(format!("This operator can redeem {} at most. Enter less, or choose another.", at_most(available)));
    }
    if amount < min && amount != available {
        return Err(if available < min {
            format!(
                "This operator can only redeem all it has left, {}. Enter that, or choose another.",
                fmt::xmr_amount(available, 12)
            )
        } else {
            format!("The smallest redemption is {}.", fmt::xmr_amount(min, 12))
        });
    }
    let parse = |m: &Market, a: &str| Address::parse(network_of(&m.source.network)?, a).ok();
    let Some(address) = request["address"].as_str() else { return Ok(()) };
    let to = parse(m, address).ok_or("That Monero address can't be paid. Check it.")?;
    let reserves = records.vaults.iter().filter(|v| !v.is_finished());
    let mut reserves = reserves.filter_map(|v| parse(records.market(v.market)?, v.reserve_address.as_str()?));
    if reserves.any(|reserve| reserve.spend == to.spend) {
        return Err("That is a vault's reserve address: a redemption can't be paid there. Enter your own.".into());
    }
    Ok(())
}

/// The account's `requests` in the state `waiting` (for the operator), each with why its collateral cannot be taken
/// yet (`claim_deposit_default`, `claim_redemption_default`).
fn claims(records: &Records, requests: &[Request], waiting: &str, env: &Env) -> Value {
    let mut out = Map::new();
    for r in requests.iter().filter(|r| r.user == env.account && r.tag() == waiting) {
        let Some(v) = records.vault(r.vault) else { continue };
        let (Some(m), Some(deadline)) = (records.market(v.market), r.body()["deadline"].as_u64()) else { continue };
        let reason = if v.is_active() {
            undelivered(m, v, deadline, env).or_else(|| {
                // The program values the debt at the vault's price, even an old one, but it needs one.
                env.feed_empty(m, v.collateral_index)
                    .then(|| "Waiting for a first price of the vault's collateral, to value what is owed.".to_owned())
            })
        } else {
            // Liquidated: paid at its rate once payouts are open, whatever the deadline was.
            let p = crate::exits::payouts(m, v, env);
            (p["state"] == "reports_open").then(|| p["text"].as_str().unwrap_or_default().to_owned())
        };
        out.insert(r.id.to_string(), json!({ "reason": reason.unwrap_or_default() }));
    }
    Value::Object(out)
}

/// Why the operator of `v` is not in default yet: its `deadline`, put off while the attestation is behind (nobody
/// could show that it delivered) and for the payment grace after it caught up (the program's `check_deadline`).
fn undelivered(m: &Market, v: &Vault, deadline: u64, env: &Env) -> Option<String> {
    let (rules, clock, now) = (v.rules(m), env.clock_of(m), env.now);
    let behind = clock.map_or(0, |c| now.saturating_sub(c.tip));
    if now > deadline && behind > rules.max_chain_lag {
        return Some(format!(
            "Waiting for the Monero attestation to catch up: it is {} behind, and this market allows {}. Until then nobody can prove that the operator delivered.",
            fmt::duration(behind),
            fmt::duration(rules.max_chain_lag)
        ));
    }
    let extended =
        clock.map_or(0, |c| c.stalls.caught_up_since(rules.max_chain_lag).saturating_add(rules.payment_grace));
    let until = deadline.max(extended);
    let why =
        if until > deadline { ": it got more time because the Monero attestation had fallen behind." } else { "." };
    (now <= until).then(|| {
        format!(
            "Available after {} ({}) if the operator hasn't delivered{why}",
            fmt::when_text(until),
            fmt::relative(until, now)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};

    const ADDRESS: &str =
        "44AFFq5kSiGBoZ4NMDwYtN18obc8AemS33DBLWs3H7otXft3XjrpDtQGv7SqSsaBYBb98uNbr2VBBEt7f2wfn3RVGQBEP3A";
    const XMR: u64 = 1_000_000_000_000;

    /// Where the fixture has the record `id` of `kind`.
    fn index(f: &Value, kind: &str, id: u64) -> usize {
        f["calls"]["records"][kind].as_array().unwrap().iter().position(|r| r["id"] == id).unwrap()
    }

    fn mint(f: &Value, vault: u64, amount: u64, held: Option<u64>, fee: Option<u64>) -> String {
        let text = |v: Option<u64>| v.map(|v| v.to_string());
        let request =
            json!({ "mint": { "vault": vault, "amount": amount.to_string(), "held": text(held), "fee": text(fee) } });
        view(&records_of(f), &request, &env_of(f)).unwrap()["mint"]["reason"].as_str().unwrap().to_owned()
    }

    fn burn(f: &Value, amount: u64, held: Option<u64>, address: &str) -> String {
        let request = json!({ "burn": { "vault": 4, "amount": amount.to_string(), "address": address,
                                        "held": held.map(|v| v.to_string()) } });
        view(&records_of(f), &request, &env_of(f)).unwrap()["burn"]["reason"].as_str().unwrap().to_owned()
    }

    #[test]
    fn a_deposit_says_what_the_program_would_refuse_it_for() {
        let amount = XMR * 5 / 2;
        assert_eq!(mint(&fixture(), 4, amount, Some(1_250_000_000), None), "");
        let market = |key: &str, v: Value| {
            let mut f = fixture();
            let at = index(&f, "market", 1);
            match key.split_once('.') {
                Some((a, b)) => f["calls"]["records"]["market"][at][a][b] = v,
                None => f["calls"]["records"]["market"][at][key] = v,
            }
            f
        };
        let vault = |key: &str, v: Value| {
            let mut f = fixture();
            let at = index(&f, "vault", 4);
            f["calls"]["records"]["vault"][at][key] = v;
            f
        };
        let retired = {
            let mut f = fixture();
            let at = index(&f, "market", 1);
            f["calls"]["records"]["market"][at]["collaterals"][0]["retired"] = true.into();
            f
        };
        let price = |key: &str, v: Value| {
            let mut f = fixture();
            f["calls"]["oracle_status"]["feeds"][0][key] = v;
            f
        };
        let closed = "This operator can't take deposits now. Choose another.";
        let limit = "This market is at its limit. Pick another market.";
        for (f, said) in [
            (vault("accepting_deposits", false.into()), closed),
            (
                vault("exit", fixture()["calls"]["records"]["vault"][index(&fixture(), "vault", 12)]["exit"].clone()),
                closed,
            ),
            (vault("status", "Closed".into()), closed),
            (
                market("params.curator_fee_bps", 600.into()),
                "This operator's terms are outside what the market allows now. Choose another.",
            ),
            (
                market("params.max_bond_bps", 400.into()),
                "This operator's terms are outside what the market allows now. Choose another.",
            ),
            (market("params.min_amount", (3 * XMR).into()), "The smallest deposit is 3 XMR."),
            (
                market("approvals", json!([])),
                "The curator has not approved this operator, so it can't take deposits. Choose another.",
            ),
            (retired, "The curator retired this operator's collateral, so it can't take deposits. Choose another."),
            (price("price", Value::Null), "This collateral has no price yet, so no deposit can be quoted or taken."),
            (
                price("timestamp", (fixture()["now"].as_u64().unwrap() - 7_200_000).into()),
                "Waiting for a new price of this collateral: the last one is 2 h old, and this market takes none older than 1 h.",
            ),
            (
                market("params.max_per_operator", (416 * XMR).into()),
                "This vault can take 0.3 XMR more at most. Enter less, or choose another operator.",
            ),
            (vault("collateral", "100000000000".into()), "This vault has no capacity left. Choose another operator."),
            (market("stake", "1000000".into()), limit),
            (market("source.exposure_cap", "1000000000000000".into()), limit),
            // Every market on this attestation has issued 1,960.9 XMR.
            (
                market("source.exposure_cap", "1961900000000000".into()),
                "This market is near its limit: it can take 1 XMR more at most. Enter less, or pick another market.",
            ),
        ] {
            assert_eq!(mint(&f, 4, amount, None, None), said);
        }
        // Feeds that were not read say nothing of the price.
        let mut unread = fixture();
        unread["calls"]["oracle_status"]["feeds"] = json!([]);
        assert_eq!(mint(&unread, 4, amount, None, None), "");
    }

    #[test]
    fn what_a_vault_can_take_is_exact() {
        let f = fixture();
        let said = mint(&f, 4, 1_000_000 * XMR, None, None);
        let free: f64 = said.split(' ').nth(4).unwrap().parse().unwrap();
        // 120,400 USDL at 165.8 per XMR and 150% back 484.117 XMR; 415.7 are committed.
        assert!((free - 68.41).abs() < 0.01, "{said}");
        let piconero = fmt::parse_xmr(said.split(' ').nth(4).unwrap()).unwrap();
        assert_eq!(mint(&f, 4, piconero, None, None), "");
        assert_ne!(mint(&f, 4, piconero + XMR / 10_000, None, None), "");
    }

    #[test]
    fn a_bond_must_fit_the_balance_and_with_lgo_the_fee_too() {
        let f = fixture();
        // 2.5 XMR at 165.8, 5%: 20.725 USDL.
        assert_eq!(mint(&f, 4, XMR * 5 / 2, Some(20_725_000), None), "");
        assert_eq!(
            mint(&f, 4, XMR * 5 / 2, Some(20_000_000), None),
            "Your bond is 20.73 USDL, but this account holds 20.00 USDL. Add funds or enter less."
        );
        // Vault 10 takes LGO, which pays the fee as well.
        let bond = |held, fee| mint(&f, 10, XMR, Some(held), fee);
        let short = bond(0, None);
        assert!(short.ends_with("but this account holds 0.00 LGO. Add funds or enter less."), "{short}");
        let exact = (1..).map(|n| n * 100_000_000).find(|&held| bond(held, None).is_empty()).unwrap();
        assert!(
            bond(exact, Some(1_000_000_000)).contains("leaves too little of this account's"),
            "{}",
            bond(exact, Some(1_000_000_000))
        );
        assert_eq!(bond(exact + 1_500_000_000, Some(1_000_000_000)), "");
    }

    #[test]
    fn a_redemption_says_what_the_program_would_refuse_it_for() {
        let f = fixture();
        assert_eq!(burn(&f, XMR, Some(4 * XMR), ADDRESS), "");
        assert_eq!(burn(&f, 5 * XMR, Some(4 * XMR), ADDRESS), "You hold 4 zXMR, less than that.");
        assert_eq!(
            burn(&f, 411 * XMR, None, ADDRESS),
            "This operator can redeem 410.2 XMR at most. Enter less, or choose another."
        );
        assert_eq!(burn(&f, 1, None, ADDRESS), "The smallest redemption is 0.001 XMR.");
        // All that is left may be less than the minimum.
        let mut last = fixture();
        let at = index(&last, "vault", 4);
        last["calls"]["records"]["vault"][at]["issued"] = 500_000_000u64.into();
        assert_eq!(burn(&last, 500_000_000, None, ADDRESS), "");
        assert_eq!(
            burn(&last, 400_000_000, None, ADDRESS),
            "This operator can only redeem all it has left, 0.0005 XMR. Enter that, or choose another."
        );
        assert!(
            burn(&f, XMR, None, &ADDRESS.replace("44AFF", "44AFG")).starts_with("That Monero address can't be paid.")
        );
        // Any vault's reserve, in another market too.
        let mut reserved = fixture();
        let other = index(&reserved, "vault", 2);
        reserved["calls"]["records"]["vault"][other]["reserve_address"] = ADDRESS.into();
        assert_eq!(
            burn(&reserved, XMR, None, ADDRESS),
            "That is a vault's reserve address: a redemption can't be paid there. Enter your own."
        );
        last["calls"]["records"]["vault"][at]["status"] = "Closed".into();
        assert_eq!(burn(&last, XMR, None, ADDRESS), "This operator can't redeem now. Choose another.");
    }

    /// Redemption 19 (vault 4) at `after` its deadline, with the attestation's tip and stalls.
    fn claim(after: i64, attestation: Option<(u64, Vec<(u64, u64)>)>, liquidated: bool) -> String {
        claim_in(fixture(), after, attestation, liquidated)
    }

    fn claim_in(mut f: Value, after: i64, attestation: Option<(u64, Vec<(u64, u64)>)>, liquidated: bool) -> String {
        let r = f["calls"]["records"]["redemption"][index(&f, "redemption", 19)].clone();
        let now = r["status"]["Pending"]["deadline"].as_u64().unwrap().saturating_add_signed(after);
        let program = f["calls"]["records"]["market"][index(&f, "market", 1)]["source"]["program"].clone();
        if liquidated {
            let at = index(&f, "vault", 4);
            f["calls"]["records"]["vault"][at]["status"] =
                json!({ "Liquidated": { "reason": "Settled", "at": now - 1, "cap_per_xmr": "5", "swept": false } });
        }
        let mut env = env_of(&f);
        (env.now, env.account) = (now, fmt::hex(r["user"].as_str().unwrap()));
        env.attestation = attestation.map(|(behind, stalls)| {
            let stalls: Vec<(u64, u64)> = stalls.into_iter().map(|(ago, stalled)| (now - ago, stalled)).collect();
            serde_json::from_value(
                json!({ "program": program, "tip": now - behind, "stalls": { "advanced_at": now, "stalls": stalls } }),
            )
            .unwrap()
        });
        let said = view(&records_of(&f), &Value::Null, &env).unwrap();
        assert!(said["claims"]["redemptions"].get("21").is_none(), "another account's");
        said["claims"]["redemptions"]["19"]["reason"].as_str().unwrap().to_owned()
    }

    #[test]
    fn an_operators_collateral_is_taken_only_once_it_is_in_default() {
        const HOUR: u64 = 3_600_000;
        let before = claim(-(HOUR as i64), None, false);
        assert!(
            before.starts_with("Available after ") && before.ends_with("(in 1 h) if the operator hasn't delivered."),
            "{before}"
        );
        assert_eq!(claim(1, None, false), "");
        assert_eq!(claim(1, Some((HOUR, vec![])), false), "");
        // The market allows a lag of 2 h, and gives 6 h after the attestation caught up.
        assert!(claim(1, Some((3 * HOUR, vec![])), false).starts_with(
            "Waiting for the Monero attestation to catch up: it is 3 h behind, and this market allows 2 h."
        ));
        let resumed = claim(1, Some((0, vec![(HOUR, 3 * HOUR)])), false);
        assert!(resumed.contains("(in 5 h) if the operator hasn't delivered: it got more time"), "{resumed}");
        assert_eq!(claim(1, Some((0, vec![(HOUR, 2 * HOUR)])), false), "");
        assert_eq!(claim(1, Some((0, vec![(7 * HOUR, 3 * HOUR)])), false), "");
        // What is owed is valued at the last price, however old; a feed without one has nothing to value it at.
        let mut f = fixture();
        f["calls"]["oracle_status"]["feeds"][0]["price"] = Value::Null;
        assert!(claim_in(f.clone(), 1, None, false).starts_with("Waiting for a first price"));
        f["calls"]["oracle_status"]["feeds"] = json!([]);
        assert_eq!(claim_in(f, 1, None, false), "");
        // A liquidated vault pays once its payouts are open, whatever the deadline.
        assert!(claim(-(HOUR as i64), None, true).starts_with("Payouts start after "));
    }
}
