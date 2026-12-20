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
//! holder (`use_view`'s `liquidations`, a vault with zXMR to redeem from):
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
pub fn payouts(m: &Market, v: &Vault, now: u64) -> Value {
    let Some((reason, at, capped, swept)) = liquidation(v) else {
        return json!({ "state": "none", "earliest": null, "latest": null, "text": "" });
    };
    let rules = v.rules(m);
    let earliest = at.saturating_add(rules.max_chain_lag).saturating_add(rules.payment_grace);
    let latest = earliest.saturating_add(rules.removal_notice);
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
    } else if now <= latest {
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
         liquidated for its deadline: anyone settles it, as soon as such a price is posted, so you cannot wait for a better one. \
         Once it is settled you keep your reserve's XMR and get the rest of the collateral back after the sweep.",
        fmt::duration(delay)
    );
    let settle_reason = match e.settling {
        None => "The operator has not announced the settlement yet.".to_owned(),
        Some(_) if !owes => "The vault owes nothing: there is nothing to settle.".to_owned(),
        Some(at) if now <= at.saturating_add(delay) => {
            format!("Needs a price observed after {}: not before then.", fmt::when_text(at.saturating_add(delay)))
        }
        Some(_) => String::new(),
    };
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
    next.push(
        "After the settlement, payouts to holders start when the reports window ends (two hours for the attestation to catch up plus the market's payment grace, longer if the attestation was behind). Until then do not move or spend the reserve: a spend reported in that time is slashed, whoever asks, unless it pays what the vault owes."
            .to_owned(),
    );
    json!({
        "kind": e.kind,
        "deadline": e.deadline,
        "announced": e.settling,
        "line": line,
        "tone": tone,
        "owes": owes,
        "announce": { "text": "Announce settlement", "detail": announce_detail, "reason": announce_reason },
        "settle": { "text": "Settle the vault", "detail": settle_detail, "reason": settle_reason },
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
        let p = payouts(m, v, env.now);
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

/// What a holder of a market's zXMR sees of the liquidated vaults it may redeem from: for each vault not
/// finished that still has zXMR issued, when payouts start and whether redeeming is open. A market's zXMR is
/// fungible: any holder may redeem against any of its liquidated vaults.
pub fn liquidations(records: &Records, env: &Env) -> Value {
    let mut out = serde_json::Map::new();
    for v in &records.vaults {
        let Some((reason, at, _, swept)) = liquidation(v) else { continue };
        if swept || v.issued == 0 {
            continue;
        }
        let Some(m) = records.market(v.market) else { continue };
        let p = payouts(m, v, env.now);
        let open = matches!(p["state"].as_str(), Some("open" | "now" | "may_start"));
        let reason_no = match p["state"].as_str() {
            Some("reports_open") => p["text"].as_str().unwrap_or_default().to_owned(),
            _ => String::new(),
        };
        out.insert(
            v.id.to_string(),
            json!({
                "vault": v.id,
                "market": v.market,
                "issued": v.issued.to_string(),
                "line": format!(
                    "Vault {} of market {} was liquidated {}: {}. It still holds {} zXMR of its holders'. Redeem at the vault's own rate: its collateral shared out, not at par.",
                    v.id, v.market, ago(at, env.now), reason_words(&reason), fmt::xmr(u128::from(v.issued), 4)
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
        let records = liquidated_fixture("Settled", true, at);
        let (m, v) = (records.market(records.vault(4).unwrap().market).unwrap(), records.vault(4).unwrap());
        let rules = v.rules(m);
        let earliest = at + rules.max_chain_lag + rules.payment_grace;
        let early = payouts(m, v, at + 1);
        assert_eq!(early["state"], "reports_open");
        assert_eq!(early["earliest"], earliest);
        assert!(early["text"].as_str().unwrap().starts_with("Payouts start after "), "{early}");
        let later = payouts(m, v, earliest + 1);
        assert_eq!(later["state"], "may_start");
        assert!(later["text"].as_str().unwrap().contains("unless the Monero attestation was behind"), "{later}");
        assert_eq!(payouts(m, v, earliest + rules.removal_notice + 1)["state"], "open");
        // A theft pays at once.
        let theft = liquidated_fixture("Theft", false, at);
        let (m, v) = (theft.market(theft.vault(4).unwrap().market).unwrap(), theft.vault(4).unwrap());
        assert_eq!(payouts(m, v, at)["state"], "now");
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
        assert!(e["settle"]["reason"].as_str().unwrap().starts_with("Needs a price observed after "), "{e}");
        let mut after = env.clone();
        after.now += settlement_delay_ms(&m) + 1;
        assert_eq!(exit(&m, &announced, &after)["settle"]["reason"], "");
        assert!(exit(&m, &announced, &after)["line"].as_str().unwrap().starts_with("Settlement announced "));
    }
}
