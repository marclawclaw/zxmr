//! Leaving a market, settling, and what follows a liquidation: the words and the rules the Operate and
//! Use pages show, from the records the module last read.
//!
//! An operator that leaves ([`zxmr_core::Instruction::Leave`]) winds its vault down: holders redeem, it
//! hands its obligations over, or it **announces its settlement** (`AnnounceSettlement`, for good) and
//! **anyone settles it** (`SettleExit`) at a price observed more than [`zxmr_core::SETTLEMENT_DELAY_BLOCKS`]
//! blocks' time after the announcement. A liquidated vault pays nothing out until the **reports** that may
//! still be made against its reserve have ended (`liquidation.at + max_chain_lag + payment_grace`, and
//! later if the attestation was behind then, at most `removal_notice` more); the operator must not move
//! its reserve until then. Nothing here sends anything: each action is an instruction the page sends
//! on a click, with the reason it cannot, when it cannot.
//!
//! ```text
//! exit (an active vault that winds down), in `operate_view`'s `vaults`:
//!   { kind, deadline, announced: null | ms, line, tone, owes: bool,
//!     announce: { text, detail, reason }, settle: { text, detail, reason }, next: [text] }
//! liquidated (a vault the operator has, not swept), in `operate_view`'s `liquidated`:
//!   { market, reason, line, at, payouts: Payouts, warning, sweep: { text, detail, reason } }
//! holder (`use_view`'s `liquidations`, a vault with zXMR to redeem from; the rest of that answer is `holder.rs`):
//!   { vault, market, line, payouts: Payouts, redeem: { text, reason } }
//! Payouts: { state: "reports_open" | "may_start" | "open" | "now" | "swept", earliest, latest, text }
//! ```

use serde_json::{json, Value};

use crate::curate::fmt;
use crate::curate::model::{Env, Market, Records, Vault};

/// How much later than the announcement of a settlement the price it uses must have been observed:
/// [`zxmr_core::SETTLEMENT_DELAY_BLOCKS`] of the market's attestation source's blocks.
pub fn settlement_delay_ms(m: &Market) -> u64 {
    zxmr_core::SETTLEMENT_DELAY_BLOCKS.saturating_mul(m.source.block_time)
}

/// "3 h ago", for a time that has come (the clock of the records may run a little behind the chain's).
fn ago(at: u64, now: u64) -> String {
    format!("{} ago", fmt::duration(now.saturating_sub(at)))
}

fn tag(v: &Value) -> &str {
    match v {
        Value::String(s) => s,
        Value::Object(o) => o.keys().next().map_or("", String::as_str),
        _ => "",
    }
}

fn time(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

/// What the liquidation record of `v` says, if it is liquidated: `(reason, at, capped, swept)`.
fn liquidation(v: &Vault) -> Option<(String, u64, bool, bool)> {
    let crate::curate::model::Status::Liquidated(l) = &v.status else { return None };
    Some((
        tag(&l["reason"]).to_owned(),
        time(&l["at"]).unwrap_or(0),
        !l["cap_per_xmr"].is_null(),
        l["swept"].as_bool().unwrap_or(false),
    ))
}

/// When payouts of a liquidated vault start, and in words. The reports window is `at + max_chain_lag +
/// payment_grace` (`earliest`): payouts may start after it, and if the attestation was behind when it ended,
/// the program holds them until `payment_grace` after it caught up, at most `removal_notice` more (`latest`).
/// Whether it was is known when `env` has the market's attestation (`may_start` otherwise).
pub fn payouts(m: &Market, v: &Vault, env: &Env) -> Value {
    let now = env.now;
    let Some((reason, at, capped, swept)) = liquidation(v) else {
        return json!({ "state": "none", "earliest": null, "latest": null, "text": "" });
    };
    // The periods frozen when the vault was liquidated (`Liquidation.reports`), not the market's now: a change
    // of them since does not move the time. A record that has none (before the program froze them) falls back
    // to the vault's rules.
    let rules = v.rules(m);
    let frozen = match &v.status {
        crate::curate::model::Status::Liquidated(l) => l["reports"].clone(),
        _ => Value::Null,
    };
    let period = |key: &str, rule: u64| time(&frozen[key]).unwrap_or(rule);
    let (lag, grace, notice) = (
        period("max_chain_lag", rules.max_chain_lag),
        period("payment_grace", rules.payment_grace),
        period("removal_notice", rules.removal_notice),
    );
    let earliest = at.saturating_add(lag).saturating_add(grace);
    let latest = earliest.saturating_add(notice);
    // When the reports end and whether that still waits for the attestation, as the program tells
    // (`Bridge::reports_end`): it was behind at `earliest` while its tip was more than `lag` older.
    let behind = |tip: u64| tip.saturating_add(lag) < earliest;
    let known = env.clock_of(m).map(|c| {
        if behind(c.tip) {
            return (latest, true);
        }
        let resumed =
            c.stalls.stalls.iter().filter(|&&(at, stalled)| stalled > lag && behind(at.saturating_sub(stalled)));
        let end = resumed.map(|&(at, _)| at.saturating_add(grace)).max();
        (end.map_or(earliest, |e| e.clamp(earliest, latest)), false)
    });
    let (state, text) = if swept {
        ("swept", "The vault is finished: everything it owed was paid.".to_owned())
    } else if !capped {
        ("now", format!("This vault was liquidated for {}: payouts are open now.", reason_words(&reason)))
    } else if v.open_challenges > 0 {
        (
            "reports_open",
            "A report against the vault's reserve is being settled: payouts wait for it, and for the reports window to end.".to_owned(),
        )
    } else if now <= earliest {
        (
            "reports_open",
            format!(
                "Payouts start after {} ({}). Until then anyone may still report a spend of the vault's reserve, and a theft changes the rate.",
                fmt::when_text(earliest),
                fmt::relative(earliest, now)
            ),
        )
    } else if let Some((end, catching_up)) = known.filter(|&(end, _)| now <= end) {
        let text = if catching_up {
            format!(
                "Payouts wait until the Monero attestation catches up with {}, then {} more; they start {} at the latest.",
                fmt::when_text(earliest - lag),
                fmt::duration(grace),
                fmt::when_within(latest, now)
            )
        } else {
            format!(
                "Payouts start after {} ({}): the Monero attestation had fallen behind.",
                fmt::when_text(end),
                fmt::relative(end, now)
            )
        };
        ("reports_open", text)
    } else if now <= latest && known.is_none() {
        (
            "may_start",
            format!(
                "The reports window ended {}. Payouts start now, unless the Monero attestation was behind when it ended: then they wait until it has caught up, and at the latest until {}.",
                fmt::relative(earliest, now),
                fmt::when_text(latest)
            ),
        )
    } else {
        ("open", "Payouts are open.".to_owned())
    };
    json!({ "state": state, "earliest": earliest, "latest": latest, "text": text })
}

/// A liquidation's reason in a few words.
pub fn reason_words(reason: &str) -> &'static str {
    match reason {
        "Settled" => "a settlement its operator announced",
        "Expired" => "missing its exit deadline",
        "Undercollateralized" => "falling below its liquidation ratio",
        "Theft" => "a spend of its reserve that was not justified",
        "UnregisteredHandover" => "a handover paid to its reserve whose key image was never registered",
        _ => "a reason this app does not know",
    }
}

/// Where settling the announced vault `v` stands now: `(reason, price, from)`. `reason` is "" when anyone can settle
/// it now. The program needs a price **observed after** the announcement plus [`settlement_delay_ms`] and not older than
/// the vault's frozen `max_price_age`, so the earliest possible moment (`from`) is not enough: a price posted after it
/// has to exist. `price` says the price there is now, and whether the vault would settle at it.
pub fn settle_state(m: &Market, v: &Vault, env: &Env) -> (String, String, Option<u64>) {
    let Some(announced) = v.exit.as_ref().and_then(|e| e.settling) else {
        return (
            if v.exit.is_some() {
                "The operator has not announced the settlement yet."
            } else {
                "The vault is not winding down: there is no settlement."
            }
            .to_owned(),
            String::new(),
            None,
        );
    };
    let from = announced.saturating_add(settlement_delay_ms(m));
    let now = env.now;
    let meta = m.collaterals.get(v.collateral_index).and_then(|c| env.token_meta(&c.spec.token));
    let price = env.price_of(m, v.collateral_index);
    let price_text = match &price {
        None => "No price has been posted for its collateral.".to_owned(),
        Some(p) => format!(
            "The price now is {} per XMR, posted {}.",
            fmt::units(p.collateral_per_xmr, meta.as_ref()),
            fmt::relative(p.updated_at, now)
        ),
    };
    let reason = if v.liable() == 0 {
        "The vault owes nothing now: there is nothing to settle.".to_owned()
    } else if !v.is_active() {
        "The vault is already settled or liquidated.".to_owned()
    } else if v.handover_due.is_some_and(|due| now > due) {
        "A handover to this vault is overdue, so it can't be settled: first its operator registers the handover's key \
         image, or the vault is slashed for it."
            .to_owned()
    } else if price.is_none() {
        "No price has been posted for its collateral: one has to be posted, after the time below, before it can be settled."
            .to_owned()
    } else if price.is_some_and(|p| p.updated_at <= from) {
        format!(
            "Not yet: settling needs a price posted after {} ({} after the announcement), and the one there was posted before. Anyone can settle it once the feed has a newer price.",
            fmt::when_text(from),
            fmt::duration(settlement_delay_ms(m))
        )
    } else if price.is_some_and(|p| now.saturating_sub(p.updated_at) > v.rules(m).max_price_age) {
        format!(
            "The price is older than the {} the vault accepts: it can be settled once the feed has a new one.",
            fmt::duration(v.rules(m).max_price_age)
        )
    } else {
        String::new()
    };
    (reason, price_text, Some(from))
}

/// The exit of the active vault `v` (leaving or removed), or null.
pub fn exit(m: &Market, v: &Vault, env: &Env) -> Value {
    let Some(e) = &v.exit else { return Value::Null };
    let owes = v.liable() > 0;
    let delay = settlement_delay_ms(m);
    let now = env.now;
    let kind_words = if e.kind == "Removed" { "removed by the curator" } else { "leaving" };
    let (line, tone) = match e.settling {
        Some(at) => {
            let from = at.saturating_add(delay);
            (
                format!(
                    "Settlement announced {}. Anyone can settle the vault once a price observed after {} is posted.",
                    fmt::relative(at, now),
                    fmt::when_text(from)
                ),
                "wait",
            )
        }
        None if now < e.deadline => (
            format!(
                "Winding down ({kind_words}): it must owe nothing by {}, or anyone may liquidate it with a penalty.",
                fmt::when_within(e.deadline, now)
            ),
            "wait",
        ),
        None => (
            "Winding down, and its deadline has passed: anyone may liquidate it with a penalty (unless you announce its settlement first).".to_owned(),
            "bad",
        ),
    };
    let announce_reason = if e.settling.is_some() {
        "The settlement is announced: it cannot be taken back or repeated."
    } else if !owes {
        "The vault owes nothing: close it from here once nothing is pending."
    } else {
        ""
    };
    let announce_detail = format!(
        "You say now that this vault settles what it owes in collateral, with no penalty, at a price observed more than {} after this. \
         It cannot be taken back. Until it is settled the vault works as before and holders may redeem, but it can no longer be \
         liquidated for its deadline. Anyone may settle it at the first price that counts (one observed after that time), so you \
         cannot count on waiting for a better one: it is settled at that price if anybody settles it first. \
         Once it is settled you keep your reserve's XMR and get the rest of the collateral back after the sweep.",
        fmt::duration(delay)
    );
    let (settle_reason, settle_price, _) = settle_state(m, v, env);
    let settle_detail = "Settles the vault: what it owes is paid to the holders in collateral at the current price, with no penalty. \
        Anyone may do it once the announced time has passed. If the market's price feed has no price observed after it yet, \
        the program refuses until it does. Afterwards payouts start when the reports window ends (the vault shows when)."
        .to_owned();
    let mut next = Vec::new();
    match e.settling {
        None => {
            next.push(format!(
                "Holders may keep redeeming from the vault until {}; hand its obligations over, or announce its settlement.",
                fmt::when_text(e.deadline)
            ));
            next.push("If it still owes something at its deadline, anyone may liquidate it with a penalty.".to_owned());
        }
        Some(at) => {
            next.push(format!(
                "A price observed after {} lets anyone settle the vault, with no penalty.",
                fmt::when_text(at.saturating_add(delay))
            ));
        }
    }
    let rules = v.rules(m);
    next.push(format!(
        "After the settlement, payouts to holders start when the reports window ends: {} after it ({} for the attestation to catch up plus the vault's payment grace of {}), later if the attestation was behind. Until then do not move or spend the reserve: a spend reported in that time is slashed, whoever asks, unless it pays what the vault owes.",
        fmt::duration(rules.max_chain_lag.saturating_add(rules.payment_grace)),
        fmt::duration(rules.max_chain_lag),
        fmt::duration(rules.payment_grace)
    ));
    json!({
        "kind": e.kind,
        "deadline": e.deadline,
        "announced": e.settling,
        "line": line,
        "tone": tone,
        "owes": owes,
        "announce": { "text": "Announce settlement", "detail": announce_detail, "reason": announce_reason },
        "settle": { "text": "Settle the vault", "detail": settle_detail, "reason": settle_reason, "price": settle_price },
        "next": next,
    })
}

/// The operator's liquidated vaults that are not finished: what happened, when payouts start, and what the
/// operator must not do.
pub fn liquidated(records: &Records, account: &str, env: &Env) -> Value {
    let mut out = serde_json::Map::new();
    for v in records.vaults.iter().filter(|v| v.operator == account) {
        let Some((reason, at, capped, swept)) = liquidation(v) else { continue };
        if swept {
            continue;
        }
        let Some(m) = records.market(v.market) else { continue };
        let p = payouts(m, v, env);
        let owed = v.obligations() + u128::from(v.to_be_received);
        let sweep_reason = if owed > 0 {
            format!(
                "Holders are still owed {} zXMR: the vault is finished, and the rest of your collateral comes back to you, once everyone is paid.",
                fmt::xmr(owed, 4)
            )
        } else if matches!(p["state"].as_str(), Some("reports_open")) {
            "Not before payouts start: the reports window is still open.".to_owned()
        } else {
            String::new()
        };
        let warning = if capped && matches!(p["state"].as_str(), Some("reports_open" | "may_start")) {
            format!(
                "Do not move or spend the reserve before {}: a spend reported until then is slashed, even after the settlement, unless it pays what the vault owes.",
                fmt::when_text(p["latest"].as_u64().unwrap_or(0))
            )
        } else {
            String::new()
        };
        out.insert(
            v.id.to_string(),
            json!({
                "market": v.market,
                "reason": reason,
                "line": format!("Liquidated {}: {}.", ago(at, env.now), reason_words(&reason)),
                "at": at,
                "payouts": p,
                "warning": warning,
                "sweep": {
                    "text": "Finish the vault",
                    "detail": "Finishes the vault once everything it owed is paid: its reserve's spend key is freed, and the rest of its collateral comes back to you (after a theft it goes to the reporter). You can then open a new vault in the market.",
                    "reason": sweep_reason,
                },
            }),
        );
    }
    Value::Object(out)
}

/// The vaults whose operator announced a settlement and that nobody has settled yet, as a holder of the market's zXMR
/// sees them (Use): what settling does, the price it would settle at now, when it becomes possible, the fee, and that
/// waiting lets the operator pick. Anyone may settle; the holder signs as its own account.
pub fn settlements(records: &Records, env: &Env) -> Value {
    let mut out = serde_json::Map::new();
    for v in records.vaults.iter().filter(|v| v.is_active() && v.exit.as_ref().is_some_and(|e| e.settling.is_some())) {
        let Some(m) = records.market(v.market) else { continue };
        if v.liable() == 0 {
            continue;
        }
        let (reason, price, from) = settle_state(m, v, env);
        let announced = v.exit.as_ref().and_then(|e| e.settling).unwrap_or(0);
        let owes = fmt::xmr(v.liable(), 4);
        let detail = format!(
            "This settles vault {} of market {} now, for everyone: the {} XMR of zXMR it owes is paid to its holders in collateral, \
             at the price at that moment, with no penalty, and its operator keeps the XMR in its reserve. {} Payouts start when the \
             time in which a theft from the reserve can be reported has ended; the vault then shows when. It costs a LEZ fee, paid from \
             your account. You may wait: the operator can then post a price that suits it, and that is the price the vault settles at. \
             The program asks for a price posted after the announcement plus {}, so that the operator cannot wait for a price it likes; \
             it also lets any holder settle it as soon as one exists.",
            v.id,
            v.market,
            owes,
            price,
            fmt::duration(settlement_delay_ms(m))
        );
        out.insert(
            v.id.to_string(),
            json!({
                "vault": v.id,
                "market": v.market,
                "operator": v.operator,
                "announced": announced,
                "from": from,
                "line": format!(
                    "The operator of vault {} (market {}) announced {} that it settles what it owes ({} XMR) at a later price.",
                    v.id, v.market, ago(announced, env.now), owes
                ),
                "price": price,
                "settle": { "text": format!("Settle vault {}", v.id), "detail": detail, "reason": reason },
            }),
        );
    }
    Value::Object(out)
}

/// What a holder of a market's zXMR sees of the liquidated vaults it may redeem from: for each vault not
/// finished that still has zXMR issued, when payouts start and whether redeeming is open. A market's zXMR is
/// fungible: any holder may redeem against any of its liquidated vaults. What a vault set aside for a handover
/// that another accepted cannot be redeemed (`Bridge::redeem_liquidated`): `redeemable` leaves it out.
pub fn liquidations(records: &Records, env: &Env) -> Value {
    let mut out = serde_json::Map::new();
    for v in &records.vaults {
        let Some((reason, at, _, swept)) = liquidation(v) else { continue };
        if swept || v.issued == 0 {
            continue;
        }
        let Some(m) = records.market(v.market) else { continue };
        let p = payouts(m, v, env);
        let redeemable = v.issued.saturating_sub(v.handing_over);
        let reason_no = match p["state"].as_str() {
            Some("reports_open") => p["text"].as_str().unwrap_or_default().to_owned(),
            _ if redeemable == 0 => {
                "All of this vault's zXMR is set aside for handovers to other vaults: nothing can be redeemed from it until one is cancelled.".to_owned()
            }
            _ => String::new(),
        };
        let open = matches!(p["state"].as_str(), Some("open" | "now" | "may_start")) && redeemable > 0;
        let aside = if redeemable < v.issued {
            format!(
                " {} of it is set aside for handovers to other vaults, so {} can be redeemed now.",
                fmt::xmr(u128::from(v.issued - redeemable), 4),
                fmt::xmr(u128::from(redeemable), 4)
            )
        } else {
            String::new()
        };
        out.insert(
            v.id.to_string(),
            json!({
                "vault": v.id,
                "market": v.market,
                "issued": v.issued.to_string(),
                "redeemable": redeemable.to_string(),
                "line": format!(
                    "Vault {} of market {} was liquidated {}: {}. It still holds {} zXMR of its holders'.{} Redeem at the vault's own rate: its collateral shared out, not at par.",
                    v.id, v.market, ago(at, env.now), reason_words(&reason), fmt::xmr(u128::from(v.issued), 4), aside
                ),
                "payouts": p,
                "redeem": {
                    "text": "Redeem from this vault",
                    "reason": reason_no,
                    "open": open,
                },
            }),
        );
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};

    fn liquidated_fixture(reason: &str, capped: bool, at: u64) -> Records {
        let mut f = fixture();
        let v = f["calls"]["records"]["vault"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == 4).unwrap();
        v["status"] = json!({ "Liquidated": {
            "reason": reason, "at": at, "collateral": "100", "obligations": "100",
            "cap_per_xmr": if capped { json!("5") } else { Value::Null },
            "stake_drawn": "0", "stake_left": "0", "reporter": null, "swept": false, "stake_pending": false } });
        records_of(&f)
    }

    #[test]
    fn payouts_wait_for_the_reports_window_then_may_start_then_are_open() {
        let f = fixture();
        let env = env_of(&f);
        let at = env.now;
        let at_time = |now| Env { now, ..env.clone() };
        let records = liquidated_fixture("Settled", true, at);
        let (m, v) = (records.market(records.vault(4).unwrap().market).unwrap(), records.vault(4).unwrap());
        let rules = v.rules(m);
        let earliest = at + rules.max_chain_lag + rules.payment_grace;
        let early = payouts(m, v, &at_time(at + 1));
        assert_eq!(early["state"], "reports_open");
        assert_eq!(early["earliest"], earliest);
        assert!(early["text"].as_str().unwrap().starts_with("Payouts start after "), "{early}");
        let later = payouts(m, v, &at_time(earliest + 1));
        assert_eq!(later["state"], "may_start");
        assert!(later["text"].as_str().unwrap().contains("unless the Monero attestation was behind"), "{later}");
        assert_eq!(payouts(m, v, &at_time(earliest + rules.removal_notice + 1))["state"], "open");
        // The periods frozen when it was liquidated are the ones that count, not the market's now.
        let mut frozen = liquidated_fixture("Settled", true, at);
        let hour = 3_600_000u64;
        let vault = frozen.vaults.iter_mut().find(|v| v.id == 4).unwrap();
        let crate::curate::model::Status::Liquidated(l) = &mut vault.status else { panic!("liquidated") };
        l["reports"] = json!({ "max_chain_lag": (7 * hour).to_string(), "payment_grace": hour.to_string(), "removal_notice": hour.to_string() });
        let (m, v) = (frozen.market(frozen.vault(4).unwrap().market).unwrap(), frozen.vault(4).unwrap());
        let p = payouts(m, v, &at_time(at + 1));
        assert_eq!((p["earliest"].as_u64(), p["latest"].as_u64()), (Some(at + 8 * hour), Some(at + 9 * hour)), "{p}");
        // A theft pays at once, whatever report is still open.
        let mut theft = liquidated_fixture("Theft", false, at);
        theft.vaults.iter_mut().find(|v| v.id == 4).unwrap().open_challenges = 1;
        let (m, v) = (theft.market(theft.vault(4).unwrap().market).unwrap(), theft.vault(4).unwrap());
        assert_eq!(payouts(m, v, &env)["state"], "now");
    }

    /// The attestation of the fixture's markets, its tip at `tip` and what it caught up from.
    fn read_by(env: &Env, now: u64, tip: u64, stalls: &[(u64, u64)]) -> Env {
        let program = records_of(&fixture()).market(1).unwrap().source.program.clone();
        let clock = json!({ "program": program, "tip": tip, "stalls": { "advanced_at": now, "stalls": stalls } });
        Env { now, attestation: serde_json::from_value(clock).unwrap(), ..env.clone() }
    }

    #[test]
    fn payouts_wait_for_an_attestation_that_was_behind_when_the_reports_window_ended() {
        let env = env_of(&fixture());
        let at = env.now;
        let records = liquidated_fixture("Settled", true, at);
        let (m, v) = (records.market(1).unwrap(), records.vault(4).unwrap());
        let rules = v.rules(m);
        let (lag, grace) = (rules.max_chain_lag, rules.payment_grace);
        let end = at + lag + grace;
        let now = end + 1;
        // Up to date then: open, with no "unless".
        assert_eq!(payouts(m, v, &read_by(&env, now, now - lag, &[]))["state"], "open");
        // Still behind: nothing is paid, at the latest until the removal notice has passed.
        let behind = payouts(m, v, &read_by(&env, now, at - 1, &[]));
        assert_eq!(behind["state"], "reports_open");
        assert!(
            behind["text"].as_str().unwrap().starts_with("Payouts wait until the Monero attestation catches up"),
            "{behind}"
        );
        assert_eq!(payouts(m, v, &read_by(&env, end + rules.removal_notice + 1, at - 1, &[]))["state"], "open");
        // Caught up a minute later: a payment grace from then.
        let (caught, later) = (end + 60_000, end + 120_000);
        let resumed = payouts(m, v, &read_by(&env, later, later, &[(caught, caught - (at - 1))]));
        assert_eq!(resumed["state"], "reports_open");
        assert!(resumed["text"].as_str().unwrap().contains(&fmt::when_text(caught + grace)), "{resumed}");
        assert_eq!(
            payouts(m, v, &read_by(&env, caught + grace + 1, caught + grace, &[(caught, caught - (at - 1))]))["state"],
            "open"
        );
    }

    #[test]
    fn a_vault_with_an_overdue_handover_is_slashed_before_it_is_settled() {
        let mut f = fixture();
        let env = env_of(&f);
        let vault = f["calls"]["records"]["vault"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == 12).unwrap();
        vault["exit"]["settling"] = (env.now - 365 * 86_400_000).into();
        let reason = |f: &Value, now| {
            settlements(&records_of(f), &Env { now, ..env.clone() })["12"]["settle"]["reason"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        f["calls"]["records"]["handover"] = json!([{ "id": 40, "from": 4, "amount": 1, "bond": "1", "status": { "Paid": { "to": 12, "deadline": env.now } } }]);
        assert_eq!(reason(&f, env.now), "");
        assert!(reason(&f, env.now + 1).starts_with("A handover to this vault is overdue"));
        f["calls"]["records"]["handover"][0]["status"]["Paid"]["to"] = 4.into();
        assert_eq!(reason(&f, env.now + 1), "");
    }

    #[test]
    fn the_operator_is_told_not_to_move_the_reserve_until_reports_end_and_a_holder_when_it_may_redeem() {
        let f = fixture();
        let env = env_of(&f);
        let records = liquidated_fixture("Settled", true, env.now);
        let operator = records.vault(4).unwrap().operator.clone();
        let mine = liquidated(&records, &operator, &env);
        let v = &mine["4"];
        assert!(v["warning"].as_str().unwrap().starts_with("Do not move or spend the reserve before "), "{v}");
        assert_eq!(v["payouts"]["state"], "reports_open");
        assert_eq!(v["line"], "Liquidated 0 s ago: a settlement its operator announced.");
        assert!(v["sweep"]["reason"].as_str().unwrap().contains("still owed"), "{v}");
        // A holder: redeeming is greyed with the time payouts start.
        let held = liquidations(&records, &env);
        let h = &held["4"];
        assert_eq!(h["redeem"]["open"], false);
        assert!(h["redeem"]["reason"].as_str().unwrap().starts_with("Payouts start after "), "{h}");
        // Once the window is over it is open.
        let mut later = env.clone();
        later.now += 365 * 24 * 3600 * 1000;
        assert_eq!(liquidations(&records, &later)["4"]["redeem"]["open"], true);
        assert_eq!(liquidated(&records, &operator, &later)["4"]["warning"], "");
    }

    #[test]
    fn a_holder_is_told_what_a_liquidated_vault_set_aside_for_handovers() {
        let f = fixture();
        let mut env = env_of(&f);
        let mut records = liquidated_fixture("Settled", true, env.now);
        env.now += 365 * 24 * 3600 * 1000;
        let set = |records: &mut Records, handing_over| {
            let v = records.vaults.iter_mut().find(|v| v.id == 4).unwrap();
            (v.issued, v.handing_over) = (5_000_000_000_000, handing_over);
        };
        // Nothing set aside: all of it, and no word of handovers.
        set(&mut records, 0);
        let h = &liquidations(&records, &env)["4"];
        assert_eq!(
            (h["redeemable"].as_str(), h["redeem"]["open"].as_bool()),
            (Some("5000000000000"), Some(true)),
            "{h}"
        );
        assert!(!h["line"].as_str().unwrap().contains("set aside"), "{h}");
        // Some of it: the rest can be redeemed.
        set(&mut records, 2_000_000_000_000);
        let h = &liquidations(&records, &env)["4"];
        assert_eq!(
            (h["redeemable"].as_str(), h["redeem"]["open"].as_bool()),
            (Some("3000000000000"), Some(true)),
            "{h}"
        );
        let line = h["line"].as_str().unwrap();
        assert!(
            line.contains(" 2 of it is set aside for handovers to other vaults, so 3 can be redeemed now."),
            "{line}"
        );
        // All of it: redeeming is greyed, with why.
        set(&mut records, 5_000_000_000_000);
        let h = &liquidations(&records, &env)["4"];
        assert_eq!((h["redeemable"].as_str(), h["redeem"]["open"].as_bool()), (Some("0"), Some(false)), "{h}");
        assert!(h["redeem"]["reason"].as_str().unwrap().starts_with("All of this vault's zXMR is set aside"), "{h}");
    }

    #[test]
    fn an_exiting_vault_offers_the_announcement_then_the_settlement_after_the_delay() {
        let f = fixture();
        let env = env_of(&f);
        let mut records = records_of(&f);
        let id = 12; // the fixture's leaving vault
        let v = records.vaults.iter_mut().find(|v| v.id == id).unwrap();
        assert!(v.exit.is_some(), "the fixture's vault {id} leaves");
        let m = records.market(records.vault(id).unwrap().market).unwrap().clone();
        let v = records.vault(id).unwrap().clone();
        let e = exit(&m, &v, &env);
        assert_eq!(e["announce"]["reason"], "");
        assert_eq!(e["settle"]["reason"], "The operator has not announced the settlement yet.");
        assert!(e["announce"]["detail"].as_str().unwrap().contains("cannot be taken back"), "{e}");
        // It does not promise a better price: anyone settles at the first that counts, if anybody does.
        let detail = e["announce"]["detail"].as_str().unwrap();
        assert!(
            detail.contains("first price that counts") && !detail.contains("so you cannot wait for a better one"),
            "{detail}"
        );
        // The window after a settlement is the vault's own, in words, not a fixed one.
        let rules = v.rules(&m);
        let window = e["next"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|n| n.as_str())
            .find(|n| n.contains("reports window"))
            .unwrap();
        assert!(
            window.contains(&format!("{} after it", fmt::duration(rules.max_chain_lag + rules.payment_grace)))
                && window.contains(&format!("payment grace of {}", fmt::duration(rules.payment_grace)))
                && !window.contains("two hours"),
            "{window}"
        );
        assert!(e["next"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().contains("do not move or spend the reserve")));
        // Announced: it cannot be again, and it is settled once a price after the delay can exist.
        let mut announced = v.clone();
        announced.exit.as_mut().unwrap().settling = Some(env.now);
        let e = exit(&m, &announced, &env);
        assert_eq!(e["announce"]["reason"], "The settlement is announced: it cannot be taken back or repeated.");
        assert!(
            e["settle"]["reason"].as_str().unwrap().starts_with("Not yet: settling needs a price posted after "),
            "{e}"
        );
        // Time alone is not enough: the price there is must have been posted after the delay too.
        let mut after = env.clone();
        after.now += settlement_delay_ms(&m) + 1;
        assert!(exit(&m, &announced, &after)["settle"]["reason"].as_str().unwrap().starts_with("Not yet"));
        let feed = after.oracle.as_mut().unwrap().feeds.iter_mut().find(|f| f.price.is_some()).unwrap();
        feed.timestamp = Some(after.now);
        let reason = exit(&m, &announced, &after)["settle"]["reason"].clone();
        assert_eq!(reason, "", "{reason}");
        // A handover paid to it past its deadline comes first: settling would pre-empt the slash.
        let overdue = |deadline: u64| {
            let mut f = fixture();
            f["calls"]["records"]["handover"] = json!([{ "id": 31, "from": 4, "amount": 1, "bond": "1", "status": { "Paid": { "to": id, "deadline": deadline } } }]);
            let mut v = records_of(&f).vault(id).unwrap().clone();
            v.exit = announced.exit.clone();
            exit(&m, &v, &after)["settle"]["reason"].as_str().unwrap().to_owned()
        };
        assert!(overdue(after.now - 1).starts_with("A handover to this vault is overdue, so it can't be settled"));
        assert_eq!(overdue(after.now), "");
        // What a holder sees: the same state, in Use, with the price it would settle at.
        let mut recs = records.clone();
        recs.vaults.iter_mut().find(|v| v.id == id).unwrap().exit.as_mut().unwrap().settling = Some(env.now);
        let held = settlements(&recs, &after);
        assert_eq!(held[id.to_string()]["settle"]["reason"], "");
        assert!(held[id.to_string()]["price"].as_str().unwrap().starts_with("The price now is "), "{held}");
        let detail = held[id.to_string()]["settle"]["detail"].as_str().unwrap();
        assert!(
            detail.contains("LEZ fee") && detail.contains("the operator can then post a price that suits it"),
            "{detail}"
        );
        assert!(settlements(&recs, &env)[id.to_string()]["settle"]["reason"].as_str().unwrap().starts_with("Not yet"));
        // A vault not announced is not offered.
        assert!(settlements(&records, &after).as_object().unwrap().is_empty());
        assert!(exit(&m, &announced, &after)["line"].as_str().unwrap().starts_with("Settlement announced "));
    }
}
