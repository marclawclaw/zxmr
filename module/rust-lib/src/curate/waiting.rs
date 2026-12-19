//! The vaults that wait for the curator's approval: an operator registers
//! first, with its collateral locked and its reserve and terms set, and the
//! curator approves it after. The vault takes no deposit until then.
//!
//! The curator's list (`curate_view`'s `waiting`) shows each, largest
//! collateral first, with the approval's state where one is proposed.

use monero_lightclient::wide::mul_div;
use serde_json::{json, Value};

use super::changes::{self, State};
use super::fmt;
use super::model::{Change, Env, Market, Vault};

/// What the vault's collateral is worth in XMR (piconero) at the market's
/// price; `None` without a price.
pub fn worth(v: &Vault, market: &Market, env: &Env) -> Option<u128> {
    let price = env.price_of(market, v.collateral_index)?.collateral_per_xmr;
    mul_div(v.collateral, fmt::PICONERO, price, false)
}

/// What the vault's collateral secures at the secure ratio and the market's
/// price: the most XMR (piconero) the vault could owe with it; `None` without
/// a price.
pub fn secured(v: &Vault, market: &Market, env: &Env) -> Option<u128> {
    let price = env.price_of(market, v.collateral_index)?.collateral_per_xmr;
    let ratio = u128::from(market.collaterals.get(v.collateral_index)?.spec.secure_ratio_bps);
    let num = v.collateral.checked_mul(fmt::PICONERO)?.checked_mul(10_000)?;
    num.checked_div(ratio.checked_mul(price)?)
}

/// The approval's words, from where the approval of the vault's operator is:
/// `(kind, text)`, the kind being `"none"` (nothing proposed), `"waiting"` (on
/// the timelock) or `"due"` (it takes effect when someone executes it).
pub fn approval_line(market: &Market, operator: &str, now: u64) -> (&'static str, String) {
    match changes::approval_proposal(market, operator, now) {
        None => ("none", "Waiting for the curator's approval".to_owned()),
        Some(p) if p.state == State::Due => {
            ("due", "Approval proposed, due: it takes effect once it is executed".to_owned())
        }
        Some(p) => ("waiting", format!("Approval proposed, takes effect at {}", fmt::when_text(p.executable_at))),
    }
}

/// The vault's reserve address as the records write it, or "".
pub fn reserve_text(v: &Vault) -> String {
    v.reserve_address.as_str().unwrap_or_default().to_owned()
}

/// "bond 5%, fee 0.3%".
pub fn terms_text(v: &Vault) -> String {
    format!(
        "Bond {} of each deposit, operator fee {}",
        fmt::bps(u64::from(v.terms.bond_bps)),
        fmt::bps(u64::from(v.terms.operator_fee_bps))
    )
}

/// The list of `curate_view`'s `waiting`: the market's vaults that wait for
/// approval, the largest collateral (by its value in XMR; a vault with no
/// price last) first, then the one registered first.
///
/// ```text
/// { "vault": 12, "operator": hex, "name": "north-1 · 7651…72ba",
///   "collateral": "10000000000", "collateralText": "10,000 USDL", "token": "USDL",
///   "worth": "33333333333333" | null,            // XMR, piconero
///   "worthText": "About 33.33 XMR at the price" | "No price yet: its worth is not known",
///   "reserve": "<address>", "terms": { "bondBps", "feeBps" }, "termsText": "Bond 5% of each deposit, operator fee 0.3%",
///   "suggestedCap": "22.2222" | "",              // XMR the collateral secures at the secure ratio
///   "capHint": "Its collateral secures up to 22.22 XMR at the secure ratio" | "",
///   "approval": "none" | "waiting" | "due", "approvalText": "Waiting for the curator's approval"
///                | "Approval proposed, takes effect at 2026-12-15 10:00 UTC" | "Approval proposed, due: …",
///   "change": null | 23,                         // the proposal's id
///   "executeReason": "" | "Not due yet: …" | "Nothing is proposed yet: …",   // "" when it can be executed now
///   "proposeReason": "" | "An approval is proposed already: it takes effect at …" }
/// ```
pub fn list(market: &Market, vaults: &[&Vault], env: &Env) -> Vec<Value> {
    let mut rows: Vec<(&Vault, Option<u128>)> =
        vaults.iter().filter(|v| v.is_waiting(market)).map(|v| (*v, worth(v, market, env))).collect();
    // Largest first; a vault whose worth is not known after those that are.
    rows.sort_by(|(a, wa), (b, wb)| wb.cmp(wa).then(b.collateral.cmp(&a.collateral)).then(a.id.cmp(&b.id)));
    rows.into_iter().map(|(v, w)| row(market, v, w, env)).collect()
}

fn row(market: &Market, v: &Vault, worth: Option<u128>, env: &Env) -> Value {
    let meta = market.collaterals.get(v.collateral_index).and_then(|c| env.token_meta(&c.spec.token));
    let token = meta.as_ref().and_then(|m| m.symbol.clone()).unwrap_or_default();
    let (kind, line) = approval_line(market, &v.operator, env.now);
    let proposal = changes::approval_proposal(market, &v.operator, env.now);
    let change = proposal.as_ref().map(|p| p.id);
    let execute_reason = match &proposal {
        Some(p) if p.state == State::Waiting => {
            format!("Not due yet: it can be executed {}.", fmt::when_within(p.executable_at, env.now))
        }
        Some(_) => String::new(),
        None => "Nothing is proposed yet: propose the approval first.".to_owned(),
    };
    let propose_reason = match &proposal {
        Some(p) => format!(
            "An approval is proposed already{}. Cancel it first to propose another.",
            if p.state == State::Waiting {
                format!(": it takes effect at {}", fmt::when_text(p.executable_at))
            } else {
                String::new()
            }
        ),
        None => String::new(),
    };
    let proposed_cap = proposal.as_ref().and_then(|p| match p.change {
        Change::ApproveOperator { cap, .. } => Some(*cap),
        _ => None,
    });
    let approval_text = match proposed_cap {
        Some(cap) => format!("{line} (cap {} XMR)", fmt::xmr(u128::from(cap), 4)),
        None => line,
    };
    let secured = secured(v, market, env);
    let (suggested_cap, cap_hint) = match secured {
        Some(s) if s > 0 => (
            fmt::xmr(s, 4).replace(',', ""),
            format!("Its collateral secures up to {} XMR at the secure ratio.", fmt::xmr(s, 2)),
        ),
        _ => (String::new(), "No price yet for its collateral: how much it secures is not known.".to_owned()),
    };
    json!({
        "vault": v.id,
        "operator": v.operator,
        "name": env.name_of(&v.operator),
        "collateral": v.collateral.to_string(),
        "collateralText": fmt::units(v.collateral, meta.as_ref()),
        "token": token,
        "worth": worth.map(|w| w.to_string()),
        "worthText": match worth {
            Some(w) => format!("About {} XMR at the price", fmt::xmr(w, 2)),
            None => "No price yet: its worth is not known".to_owned(),
        },
        "reserve": reserve_text(v),
        "terms": { "bondBps": v.terms.bond_bps, "feeBps": v.terms.operator_fee_bps },
        "termsText": terms_text(v),
        "suggestedCap": suggested_cap,
        "capHint": cap_hint,
        "approval": kind,
        "approvalText": approval_text,
        "change": change,
        "executeReason": execute_reason,
        "proposeReason": propose_reason,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};

    const DUNE: &str = "33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c";
    const REED: &str = "42ba71c77bea2bee92a84110f60fd4b5dd8a7b804c668b8587b92ace831252f4";

    fn rows(f: &Value) -> Vec<Value> {
        let (r, env) = (records_of(f), env_of(f));
        list(r.market(1).unwrap(), &r.vaults_of(1), &env)
    }

    #[test]
    fn the_list_has_the_vaults_without_an_approval_largest_collateral_first() {
        let f = fixture();
        let rows = rows(&f);
        // 10,000 USDL is about 60 XMR; 3,000 LGO about 7: the larger is first.
        assert_eq!(rows.iter().map(|r| r["vault"].as_u64().unwrap()).collect::<Vec<_>>(), [27, 28]);
        let first = &rows[0];
        assert_eq!(first["operator"], DUNE);
        assert_eq!(first["name"], "dune · 33b9…d46c");
        assert_eq!(first["collateralText"], "10,000 USDL");
        assert_eq!(first["token"], "USDL");
        assert_eq!(
            first["worthText"],
            "About 60.3136 XMR at the price".replace("60.3136", &fmt::xmr(60_313_630_000_000, 2))
        );
        assert_eq!(first["termsText"], "Bond 5% of each deposit, operator fee 0.25%");
        assert_eq!(first["reserve"].as_str().unwrap().len(), 95);
        assert_eq!(rows[1]["collateralText"], "3,000 LGO");
        // The approved operators' vaults are not on it.
        assert!(rows.iter().all(|r| r["vault"] != 4));
    }

    #[test]
    fn a_vault_with_no_price_comes_last_and_says_so() {
        let mut f = fixture();
        // Drop the native collateral's price: its vault's worth is not known, whatever its size.
        f["calls"]["oracle_status"]["feeds"][1]["price"] = Value::Null;
        f["calls"]["records"]["vault"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == 28).unwrap()
            ["collateral"] = json!("900000000000000");
        let (r, mut env) = (records_of(&f), env_of(&f));
        env.oracle.as_mut().unwrap().feeds.retain(|x| x.quote != fmt::NATIVE_TOKEN);
        let m = r.market(1).unwrap();
        let rows = list(m, &r.vaults_of(1), &env);
        let last = rows.last().unwrap();
        assert_eq!(last["vault"], 28);
        assert_eq!(last["worth"], Value::Null);
        assert_eq!(last["worthText"], "No price yet: its worth is not known");
        assert_eq!(last["suggestedCap"], "");
    }

    #[test]
    fn the_approval_is_shown_where_it_is_proposed() {
        let mut f = fixture();
        let rows0 = rows(&f);
        let dune = &rows0[0];
        // Proposed and due since a few minutes: it takes effect when executed.
        assert_eq!((dune["approval"].as_str(), dune["change"].as_u64()), (Some("due"), Some(26)));
        assert!(dune["approvalText"].as_str().unwrap().starts_with("Approval proposed, due"), "{dune}");
        assert_eq!(dune["executeReason"], "");
        assert!(dune["proposeReason"].as_str().unwrap().starts_with("An approval is proposed already"));
        // Not due: it names the time.
        f["calls"]["records"]["market"][0]["pending"]["26"]["executable_at"] = json!(1_797_242_400_000u64);
        let rows1 = rows(&f);
        let dune = &rows1[0];
        assert_eq!(dune["approval"], "waiting");
        assert_eq!(
            dune["approvalText"],
            "Approval proposed, takes effect at 2026-12-14 10:00 UTC (cap 150 XMR)"
                .replace("150 XMR", &format!("{} XMR", fmt::xmr(150_000_000_000_000, 4)))
        );
        assert!(dune["executeReason"].as_str().unwrap().starts_with("Not due yet"), "{dune}");
        // The other has none yet.
        let reed = &rows1[1];
        assert_eq!(reed["operator"], REED);
        assert_eq!(reed["approval"], "none");
        assert_eq!(reed["approvalText"], "Waiting for the curator's approval");
        assert_eq!((reed["change"].clone(), reed["proposeReason"].clone()), (Value::Null, json!("")));
        assert_eq!(reed["executeReason"], "Nothing is proposed yet: propose the approval first.");
        // Suggested cap: what the collateral secures at the secure ratio.
        assert!(reed["capHint"].as_str().unwrap().starts_with("Its collateral secures up to "));
    }

    #[test]
    fn an_expired_proposal_is_not_shown() {
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["pending"]["26"]["executable_at"] = json!(1_796_000_000_000u64);
        let rows = rows(&f);
        assert_eq!(rows[0]["approval"], "none");
        assert_eq!(rows[0]["change"], Value::Null);
    }

    #[test]
    fn approving_the_operator_takes_the_vault_off_the_list() {
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["approvals"][DUNE] = json!({ "cap": 100_000_000_000_000u64 });
        assert_eq!(rows(&f).iter().map(|r| r["vault"].as_u64().unwrap()).collect::<Vec<_>>(), [28]);
    }

    #[test]
    fn a_vault_that_winds_down_or_closed_is_not_waiting() {
        let mut f = fixture();
        let params = f["calls"]["records"]["market"][0]["params"].clone();
        for v in f["calls"]["records"]["vault"].as_array_mut().unwrap() {
            if v["id"] == 28 {
                v["status"] = json!("Closed");
            }
            if v["id"] == 27 {
                v["exit"] = json!({ "kind": "Leaving", "deadline": 1_800_000_000_000u64, "params": params });
            }
        }
        assert!(rows(&f).is_empty());
    }
}
