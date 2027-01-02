//! The curator's instructions: what each page's button sends, with what it
//! does and when, or why it cannot be sent yet.
//!
//! Each plan is a typed [`zxmr_core::Instruction`] built from exact integers
//! (piconero as `u64`, a stake as `u128`, accounts as 32 bytes), written as
//! `zxmr_module.submit` reads it. A refusal says why in words, and which field
//! to mark where there is one.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;
use zxmr_core::{
    monero::keys::Network, AttestationChoice, Change as CoreChange, CollateralSpec, Instruction, MarketParams,
    MAX_COLLATERALS, MAX_RATIO_BPS,
};

use super::changes::{self, State};
use super::duties::{vault_actions, Actions};
use super::fmt;
use super::model::{Env, Market, Records, TokenMeta, Vault};
use super::params;
use super::{refuse, refuse_field, Plan, Planned, Refusal, Section};
use crate::spending::{kept_for, lgo};

/// `action` is one of `param { key, text }`, `approve { operator }`,
/// `remove { operator }`, `add_stake { amount, held? }` (`held`: what the account holds of the stake's token, in
/// base units, when it was read),
/// `unstake { amount }`, `retire { index }`, `list { token, feed, secure,
/// liquidation, minimum }`, `minimum { index, amount }`, `feed { index, feed }`,
/// `cancel { id }`, `execute { id }`,
/// `flag { vault }`, `liquidate { vault }` or `liquidate_exited { vault }`.
/// Every argument is a string as typed; `index`, `id` and `vault` may also be
/// numbers.
pub fn build(records: &Records, action: &str, market: u64, args: &Value, env: &Env) -> Planned {
    let plan = build_plan(records, action, market, args, env)?;
    // A market holds at most [`zxmr_core::MAX_PENDING_CHANGES`] changes, and none expires: only executing or
    // cancelling one makes room. The program refuses the next with `TooManyChanges`: say so before it is signed.
    if plan.mode == "timelock" {
        if let Some(m) = records.market(market) {
            let full = changes::full_reason(m);
            if !full.is_empty() {
                return Err(refuse(full));
            }
        }
    }
    Ok(plan.signed(env))
}

fn build_plan(records: &Records, action: &str, market: u64, args: &Value, env: &Env) -> Planned {
    let Some(m) = records.market(market) else { return Err(refuse("No such market.")) };
    let text = |key: &str| arg_text(args, key);
    match action {
        "param" => param(m, &text("key"), &text("text"), env),
        "lower_max" => lower_max(m, &text("text")),
        "approve" => approve(m, &text("operator"), env),
        "remove" => {
            let op = operator_hex(&text("operator"));
            let vault = records.vault_of(m.id, &op);
            remove(m, &text("operator"), vault, env)
        }
        "add_stake" => add_stake(m, &text("amount"), text("held").parse().ok(), env),
        "unstake" => unstake(m, &text("amount"), env),
        "retire" => retire(m, arg_number(args, "index"), env),
        "list" => list(m, &text("token"), &text("feed"), &text("secure"), &text("liquidation"), &text("minimum"), env),
        "minimum" => minimum(m, arg_number(args, "index"), &text("amount"), env),
        "feed" => set_feed(m, arg_number(args, "index"), &text("feed"), env),
        "cancel" => cancel(m, arg_number(args, "id"), env),
        "execute" => execute(m, arg_number(args, "id"), env),
        "flag" | "liquidate" | "liquidate_exited" | "settle_exit" => {
            let v = arg_number(args, "vault").and_then(|id| records.vault(id)).filter(|v| v.market == m.id);
            let Some(v) = v else { return Err(refuse("No such vault in this market.")) };
            match action {
                "flag" => flag(v, m, env),
                "liquidate" => liquidate(v, m, env),
                "settle_exit" => settle_exit(v, m, env),
                _ => liquidate_exited(v, m, env),
            }
        }
        other => Err(refuse(format!("Unknown action: {other}."))),
    }
}

// ── Arguments ───────────────────────────────────────────────────────────

/// An argument as the text a person typed: a string, or a number as written.
fn arg_text(args: &Value, key: &str) -> String {
    match args.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// An argument that is a whole number, or a decimal string of one.
fn arg_number(args: &Value, key: &str) -> Option<u64> {
    match args.get(key)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// An account (an address, or hex) as bytes, or why not.
fn account(text: &str) -> Result<[u8; 32], Refusal> {
    crate::address::parse(text).map_err(|_| refuse(ACCOUNT_ERROR))
}

const ACCOUNT_ERROR: &str =
    "An account is an address of about 44 letters and digits (base58); 64 hexadecimal digits work too.";

/// An operator's account as a person types or pastes it: its base58 address (hexadecimal digits are taken
/// too), as bytes; or why not, in words that mark the "operator" field.
fn operator_account(text: &str) -> Result<[u8; 32], Refusal> {
    crate::address::parse(text).map_err(|_| {
        refuse_field(
            "operator",
            if text.trim().is_empty() {
                "Enter the operator's account address."
            } else {
                "That is not an account address: it is about 44 letters and digits, as the LEZ wallet shows it."
            },
        )
    })
}

/// The account `text` names as hexadecimal (what the records key by), or the text as it is when it names none.
fn operator_hex(text: &str) -> String {
    operator_account(text).map_or_else(|_| fmt::hex(text), hex::encode)
}

/// Text typed as an amount of a token (decimal, with the token's decimals if
/// the view knows them; else raw units) as units; `None` if it is not one, or
/// is above a `u128`.
pub fn parse_units(text: &str, meta: Option<&TokenMeta>) -> Option<u128> {
    let t: String = text.trim().chars().filter(|&c| c != ',').collect();
    fmt::parse_decimal(&t, meta.and_then(|m| m.decimals).unwrap_or(0))
}

/// Why an amount of a token is not one, in words: `known` begins it when the
/// token's decimals are known ("An amount of", "The stake is an amount of").
fn units_error(meta: Option<&TokenMeta>, known: &str, unknown: &str) -> String {
    match meta {
        Some(TokenMeta { decimals: Some(_), symbol }) => {
            let name = symbol.as_deref().filter(|s| !s.is_empty()).unwrap_or("the token");
            format!("{known} {name} above zero.")
        }
        _ => unknown.to_owned(),
    }
}

/// "at least 2,000 USDL", or "no minimum" for 0.
fn at_least(v: u128, meta: Option<&TokenMeta>) -> String {
    if v == 0 {
        "no minimum".to_owned()
    } else {
        format!("at least {}", fmt::units(v, meta))
    }
}

/// `text` with its first letter lower case, to follow a prefix.
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_lowercase().chain(chars).collect())
}

/// What a change on a market's timelock goes through, in words: it waits the
/// timelock, then can be executed at any time (it does not expire) until it is cancelled.
pub(crate) fn timelock_path(timelock: u64) -> String {
    let t = fmt::duration(timelock);
    format!("waits out the market's timelock ({t}), and can then be executed at any time until it is cancelled")
}

fn propose(market: &Market, change: CoreChange) -> Instruction {
    Instruction::Propose { market: market.id, change }
}

fn xmr4(piconero: u64) -> String {
    fmt::xmr(u128::from(piconero), 4)
}

// ── The market's parameters ─────────────────────────────────────────────

/// One parameter set to `text`. A rise of the stake minimum applies at once;
/// every other change is a `SetParams` proposal carrying all the parameters,
/// with this one changed.
fn param(m: &Market, key: &str, text: &str, env: &Env) -> Planned {
    let Some(f) = params::field(key) else { return Err(refuse("Not a parameter of the market.")) };
    // What is typed is read in the unit the field shows for the market's value now.
    let value = params::parse(f, text, &m.params).map_err(refuse)?;
    let current = params::get(&m.params, key);
    if value == current {
        return Err(refuse("That is the value now."));
    }
    let mut next = m.params.clone();
    params::set(&mut next, key, value).map_err(refuse)?;
    let network = params::network_of(&m.source.network).unwrap_or(Network::Mainnet);
    let regtest = env.network_name(&m.source.network) == "regtest";
    params::validate_on(&next, Some(&params::hint_of(&m.source)), network, regtest).map_err(refuse)?;
    let line = format!("{} from {} to {}", f.label, params::text(f, &m.params), params::text(f, &next));
    if key == "min_stake_bps" && value > current {
        let ix = Instruction::RaiseMinStake { market: m.id, min_stake_bps: next.min_stake_bps };
        return Ok(Plan::now(
            &ix,
            "Raise the stake minimum",
            line,
            vec![
                "Raising the minimum is a rise in your own commitment, so it needs no timelock. A market whose stake is below the new minimum takes no deposits until the stake is added to.".to_owned(),
                "A change of the parameters waiting on the timelock becomes out of date, so it cannot undo this: cancel it and propose it again if you still want it.".to_owned(),
            ],
        )
        .done(format!("the stake minimum is now {}", params::text(f, &next))));
    }
    let mut caveats = vec![];
    let others = changes::pending(m, env.now)
        .iter()
        .any(|c| matches!(c.change, super::model::Change::SetParams(_)) && c.state != State::Stale);
    if others {
        caveats.push("Another change of the parameters is waiting on the timelock. Each carries the whole set, and the first to execute makes the others out of date (the program refuses them). Cancel the other first if you want this one instead.".to_owned());
    }
    if key == "timelock" {
        caveats.push(format!(
            "This change itself waits out the timelock in force now, {}, and can then be executed at any time until it is cancelled.",
            fmt::duration(m.params.timelock)
        ));
    }
    if key == "min_stake_bps" {
        caveats
            .push("Lowering the stake minimum goes through the timelock; only raising it applies at once.".to_owned());
    }
    if key == "max_per_operator" && value < current {
        caveats.push("Lowering the cap this way waits out the timelock. \"Lower it now\" applies at once, since it only lowers risk.".to_owned());
    }
    let ix = propose(m, CoreChange::SetParams(next));
    Ok(Plan::timelock(&ix, m, env, &format!("Change {}", f.label.to_lowercase()), line, caveats))
}

/// Lower the market's cap per operator at once, to the amount typed (XMR). Raising it, or lowering it
/// on the timelock, is the parameter's own change.
fn lower_max(m: &Market, text: &str) -> Planned {
    let key = "max_per_operator";
    let f = params::field(key).expect("a parameter");
    let value = params::parse(f, text, &m.params).map_err(|e| refuse_field("value", e))?;
    let current = params::get(&m.params, key);
    if value >= current {
        return Err(refuse_field(
            "value",
            format!(
                "Not lower than now ({} XMR). Raising it, or lowering it the slow way, is a change of the parameter.",
                xmr4(m.params.max_per_operator)
            ),
        ));
    }
    let least = params::get(&m.params, "min_amount");
    if value < least {
        return Err(refuse_field(
            "value",
            format!("Under the market's least deposit ({} XMR): no vault could take one.", xmr4(m.params.min_amount)),
        ));
    }
    let mut next = m.params.clone();
    params::set(&mut next, key, value).map_err(refuse)?;
    let ix = Instruction::LowerMaxPerOperator { market: m.id, max_per_operator: next.max_per_operator };
    Ok(Plan::now(
        &ix,
        "Lower the most one operator may back",
        format!("{} from {} to {}", f.label, params::text(f, &m.params), params::text(f, &next)),
        vec![
            "Lowering the cap is a fall in risk, so it needs no timelock. A vault that owes more than the new cap keeps what it owes, but takes no deposit or handover until it owes less.".to_owned(),
            "A change of the parameters waiting on the timelock becomes out of date, so it cannot undo this: cancel it and propose it again if you still want it. Raising the cap again waits out the timelock.".to_owned(),
        ],
    )
    .done(format!("one operator may now back up to {} XMR", params::text(f, &next))))
}

// ── Operators ───────────────────────────────────────────────────────────

/// Approve an operator that is not approved yet: yes or no. What its vault may owe is the market's cap per
/// operator, the same for each.
fn approve(m: &Market, operator: &str, env: &Env) -> Planned {
    let operator_id = operator_account(operator)?;
    let op = hex::encode(operator_id);
    if m.approvals.contains_key(&op) {
        return Err(refuse(format!("{} is approved already.", env.name_of(&op))));
    }
    let mut caveats = vec![
        "Approving the operator does not open its vault: the operator registers one itself, with its own reserve and collateral. If it has registered already, its vault takes deposits as soon as the approval executes.".to_owned(),
        format!(
            "Every approved operator may back up to {} XMR in this market: that is the market's \"Most one operator may back\", changed on the timelock like the other parameters. To stop an operator later, remove it.",
            xmr4(m.params.max_per_operator)
        ),
    ];
    for c in changes::pending(m, env.now) {
        if let super::model::Change::ApproveOperator { operator: o } = c.change {
            if fmt::hex(o) == op {
                caveats.push("An approval of this operator is already waiting on the timelock.".to_owned());
            }
        }
    }
    let ix = propose(m, CoreChange::ApproveOperator { operator: operator_id });
    Ok(Plan::timelock(&ix, m, env, "Approve an operator", format!("Approve {}", env.name_of(&op)), caveats))
}

/// How many approvals of `op` wait on the timelock (the program drops them all when the operator is removed).
fn waiting_approvals(m: &Market, op: &str, now: u64) -> usize {
    changes::pending(m, now)
        .iter()
        .filter(|c| match &c.change {
            super::model::Change::ApproveOperator { operator } => fmt::hex(operator) == op,
            _ => false,
        })
        .count()
}

/// Remove an operator at once; `vault` is its vault, if any (an active one
/// winds down).
fn remove(m: &Market, operator: &str, vault: Option<&Vault>, env: &Env) -> Planned {
    let op = operator_hex(operator);
    let approved = m.approvals.contains_key(&op);
    if !approved && vault.is_none() {
        return Err(refuse("That operator is not approved and has no vault."));
    }
    let operator_id = operator_account(&op)?;
    let mut caveats = vec!["Its approval is deleted. Approving it again waits out the timelock.".to_owned()];
    let waiting = waiting_approvals(m, &op, env.now);
    if waiting > 0 {
        caveats.push(format!(
            "{} of its approvals waiting on the timelock {} dropped too.",
            waiting,
            if waiting == 1 { "is" } else { "are" }
        ));
    }
    if let Some(v) = vault.filter(|v| v.is_active()) {
        if v.exit.is_some() {
            caveats.push("Its vault is winding down already and keeps its deadline.".to_owned());
        } else {
            let deadline = env.now.saturating_add(m.params.removal_notice);
            caveats.push(format!(
                "Its vault stops taking deposits at once and must owe nothing by about {} (the removal notice of {}). If it still owes zXMR then, anyone may liquidate it, and holders are paid the removal penalty of {} on top of the default penalty.",
                fmt::when_text(deadline),
                fmt::duration(m.params.removal_notice),
                fmt::bps(u64::from(m.params.removal_penalty_bps))
            ));
        }
        caveats.push("Removal never takes XMR from the operator's reserve: it only winds the vault down.".to_owned());
    }
    let ix = Instruction::RemoveOperator { market: m.id, operator: operator_id };
    Ok(Plan::now(&ix, "Remove an operator", format!("Remove {} from the market", env.name_of(&op)), caveats)
        .done(format!("{} is removed from the market", env.name_of(&op))))
}

// ── The first-loss stake ────────────────────────────────────────────────

/// Why an account that holds `held` of `token` cannot lock `amount` of it, or none (also while `held` was not read).
/// LEZ's fee (`env.fee`) comes out of the same LGO.
pub fn short_of(token: &str, amount: u128, held: Option<u128>, env: &Env) -> Option<String> {
    let held = held?;
    let fee = env.fee.filter(|_| fmt::hex(token) == fmt::NATIVE_TOKEN).unwrap_or(0);
    if amount <= held.saturating_sub(kept_for(fee)) {
        return None;
    }
    let holds = match held {
        0 => format!("You hold no {}", env.token_label(token)),
        _ => format!("You hold {}", fmt::units(held, env.token_meta(token).as_ref())),
    };
    Some(if amount > held {
        format!("{holds}: lock less, or fund the curator's account.")
    } else {
        format!(
            "{holds}, and the fee (about {}) comes out of it too: lock less, or fund the curator's account.",
            lgo(fee, 2)
        )
    })
}

/// Add to the first-loss stake, at once (anyone may; the curator's account
/// here), in the stake token's units.
fn add_stake(m: &Market, text: &str, held: Option<u128>, env: &Env) -> Planned {
    let meta = env.stake_meta(m);
    let Some(amount) = parse_units(text, meta.as_ref()).filter(|&a| a > 0) else {
        return Err(refuse(units_error(meta.as_ref(), "An amount of", "A whole number of units above zero.")));
    };
    let token = m.collaterals.get(m.stake_index).map_or("", |c| c.spec.token.as_str());
    if let Some(short) = short_of(token, amount, held, env) {
        return Err(refuse_field("amount", short));
    }
    let ix = Instruction::AddStake { market: m.id, amount };
    Ok(Plan::now(
        &ix,
        "Add to the first-loss stake",
        format!("Lock {} from your account into the market's stake", fmt::units(amount, meta.as_ref())),
        vec!["Only you can take stake out again, and only on the timelock, never below the minimum while the market has supply.".to_owned()],
    )
    .done(format!("{} is locked in the market's stake", fmt::units(amount, meta.as_ref()))))
}

/// Withdraw stake, on the timelock.
fn unstake(m: &Market, text: &str, env: &Env) -> Planned {
    let meta = env.stake_meta(m);
    let Some(amount) = parse_units(text, meta.as_ref()).filter(|&a| a > 0) else {
        return Err(refuse(units_error(meta.as_ref(), "An amount of", "A whole number of units above zero.")));
    };
    if amount > m.stake {
        return Err(refuse(format!("More than the stake ({}).", fmt::units(m.stake, meta.as_ref()))));
    }
    let ix = propose(m, CoreChange::Unstake { amount });
    Ok(Plan::timelock(
        &ix,
        m,
        env,
        "Withdraw first-loss stake",
        format!("Withdraw {} of the stake", fmt::units(amount, meta.as_ref())),
        vec!["When it executes, the program checks that what is left still covers the minimum for the market's supply at the price then; otherwise it is refused.".to_owned()],
    ))
}

// ── Collaterals ─────────────────────────────────────────────────────────

/// Stop accepting a collateral token, at once.
fn retire(m: &Market, index: Option<u64>, env: &Env) -> Planned {
    let found = index.and_then(|i| usize::try_from(i).ok()).and_then(|i| m.collaterals.get(i).map(|c| (i, c)));
    let Some((i, c)) = found else { return Err(refuse("No such collateral.")) };
    if c.retired {
        return Err(refuse("Already retired."));
    }
    if i == m.stake_index {
        return Err(refuse("The stake's token cannot be retired."));
    }
    let Ok(index) = u16::try_from(i) else { return Err(refuse("No such collateral.")) };
    let ix = Instruction::RetireCollateral { market: m.id, index };
    Ok(Plan::now(
        &ix,
        "Retire a collateral token",
        format!("Retire {}", env.token_label(&c.spec.token)),
        vec![
            "Its vaults take no more deposits, and no new vault may post it. Nothing sets a deadline for the vaults already on it: to wind them down, remove their operators.".to_owned(),
            "Retiring is also the first step of changing a listing's ratios: list the token again with the new ratios (on the timelock), before which the listing it replaces must be retired.".to_owned(),
        ],
    )
    .done(format!("{} is retired", env.token_label(&c.spec.token))))
}

/// The feed a collateral listing names: `feed_text` (an account) must be a
/// feed of the price-feed program that prices XMR in `token`, compared by id
/// (`env.oracle` is `oracle_status`'s answer). `(feed, feed_program)` in hex,
/// or why not; `who` begins the error.
pub fn feed_choice(feed_text: &str, token: &str, env: &Env, who: &str) -> Result<(String, String), Refusal> {
    let feed = fmt::account_hex(feed_text);
    let no = |why: String| refuse_field("feed", format!("{who}{why}"));
    if !fmt::is_account(&feed) {
        return Err(no(
            "the price feed is an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."
                .to_owned(),
        ));
    }
    let Some(f) = env.feed_at(&feed, None) else {
        return Err(no(
            "that account is not a feed of the price-feed program (Relay · Oracle lists them, and creates one)."
                .to_owned(),
        ));
    };
    if f.base_is_xmr == Some(false) {
        return Err(no("that feed does not price XMR.".to_owned()));
    }
    if f.quote != fmt::token_id(token) {
        return Err(no(format!(
            "that feed prices XMR in {}, not in {}.",
            env.token_label(&f.quote),
            env.token_label(token)
        )));
    }
    Ok((feed, fmt::hex(&f.program)))
}

/// A collateral's ratios as basis points, or why not.
fn ratios(secure: &str, liquidation: &str) -> Result<(u32, u32), Refusal> {
    let parse = |t: &str| fmt::parse_bps(t, u64::from(MAX_RATIO_BPS)).and_then(|b| u32::try_from(b).ok());
    let (s, l) = (parse(secure), parse(liquidation));
    let (Some(s), Some(l)) = (s, l) else {
        return Err(refuse_field(
            if s.is_none() { "secure" } else { "liquidation" },
            "Ratios are percentages (for example 150).",
        ));
    };
    if s < l {
        return Err(refuse_field("secure", "The secure ratio is at least the liquidation ratio."));
    }
    Ok((s, l))
}

/// List a collateral token, on the timelock.
fn list(
    m: &Market,
    token_text: &str,
    feed_text: &str,
    secure: &str,
    liquidation: &str,
    minimum: &str,
    env: &Env,
) -> Planned {
    let token = fmt::token_id(token_text);
    if !fmt::is_account(&token) {
        return Err(refuse_field("token", "The token is native or an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."));
    }
    let (feed, feed_program) = feed_choice(feed_text, &token, env, "")?;
    let (secure_bps, liquidation_bps) = ratios(secure, liquidation)?;
    let meta = env.token_meta(&token);
    let min_collateral = parse_minimum(minimum, meta.as_ref()).map_err(|e| refuse_field("minimum", e))?;
    if m.collaterals.len() >= MAX_COLLATERALS {
        return Err(refuse(format!("A market lists at most {MAX_COLLATERALS} tokens.")));
    }
    if m.collaterals.iter().any(|c| !c.retired && fmt::hex(&c.spec.token) == token) {
        return Err(refuse(format!(
            "{} is listed already. To change its ratios, retire that listing first.",
            env.token_label(&token)
        )));
    }
    let spec = CollateralSpec {
        token: account(&token)?,
        feed: account(&feed)?,
        feed_program: account(&feed_program)?,
        secure_ratio_bps: secure_bps,
        liquidation_ratio_bps: liquidation_bps,
        min_collateral,
    };
    let ix = propose(m, CoreChange::ListCollateral(spec));
    Ok(Plan::timelock(
        &ix,
        m,
        env,
        "List a collateral token",
        format!(
            "List {}: secure at {}, liquidated below {}, a vault registers with {}, priced by {}",
            env.token_label(&token),
            fmt::bps(u64::from(secure_bps)),
            fmt::bps(u64::from(liquidation_bps)),
            at_least(min_collateral, meta.as_ref()),
            crate::address::account_short(&fmt::hex(&feed))
        ),
        vec![
            "The program checks again when it executes: the token must not be listed (unretired) by then.".to_owned(),
            "It has no price until its feed holds one; vaults cannot take deposits on it before.".to_owned(),
        ],
    ))
}

/// The least collateral a vault registers with, typed in the token's units
/// (`0` asks for none), or why not.
pub fn parse_minimum(text: &str, meta: Option<&TokenMeta>) -> Result<u128, String> {
    let named = meta
        .filter(|m| m.decimals.is_some())
        .map(|m| m.symbol.as_deref().filter(|s| !s.is_empty()).unwrap_or("the token").to_owned());
    if text.trim().is_empty() {
        return Err(match named {
            Some(n) => format!("Give the least collateral a vault registers with: an amount of {n} (0 for none)."),
            None => "Give the least collateral a vault registers with, in the token's smallest units (0 for none)."
                .to_owned(),
        });
    }
    parse_units(text, meta).ok_or_else(|| match named {
        Some(n) => format!("An amount of {n} (0 for none)."),
        None => "A whole number of the token's smallest units (0 for none).".to_owned(),
    })
}

/// Change the least collateral a vault registers with, on the timelock.
fn minimum(m: &Market, index: Option<u64>, text: &str, env: &Env) -> Planned {
    let found = index.and_then(|i| usize::try_from(i).ok()).and_then(|i| m.collaterals.get(i).map(|c| (i, c)));
    let Some((i, c)) = found else { return Err(refuse("No such collateral.")) };
    let meta = env.token_meta(&c.spec.token);
    let amount = parse_minimum(text, meta.as_ref()).map_err(|e| refuse_field("amount", e))?;
    if amount == c.spec.min_collateral {
        return Err(refuse_field("amount", "That is the minimum now."));
    }
    let Ok(index) = u16::try_from(i) else { return Err(refuse("No such collateral.")) };
    let ix = propose(m, CoreChange::SetMinCollateral { index, amount });
    Ok(Plan::timelock(
        &ix,
        m,
        env,
        "Change the least collateral of a vault",
        format!(
            "A vault registers with {} (now {})",
            at_least(amount, meta.as_ref()),
            fmt::minimum(c.spec.min_collateral, meta.as_ref())
        ),
        vec![
            "Vaults registered already keep what they posted. The new minimum holds for the next registrations, and for an operator that is not approved yet and withdraws part of its collateral (it may still close its vault and take all of it).".to_owned(),
        ],
    ))
}

/// Point a listed token at another price feed, on the timelock.
fn set_feed(m: &Market, index: Option<u64>, feed_text: &str, env: &Env) -> Planned {
    let found = index.and_then(|i| usize::try_from(i).ok()).and_then(|i| m.collaterals.get(i).map(|c| (i, c)));
    let Some((i, c)) = found else { return Err(refuse("No such collateral.")) };
    let (feed, feed_program) = feed_choice(feed_text, &c.spec.token, env, "")?;
    if feed == c.spec.feed && feed_program == c.spec.feed_program {
        return Err(refuse("That is its feed now."));
    }
    let Ok(index) = u16::try_from(i) else { return Err(refuse("No such collateral.")) };
    let ix = propose(m, CoreChange::SetFeed { index, feed: account(&feed)?, feed_program: account(&feed_program)? });
    Ok(Plan::timelock(
        &ix,
        m,
        env,
        "Change a price feed",
        format!(
            "Point {} at the feed {} (now {})",
            env.token_label(&c.spec.token),
            crate::address::account_short(&fmt::hex(&feed)),
            crate::address::account_short(&fmt::hex(&c.spec.feed))
        ),
        vec!["The last price is not kept: the bridge reads the new feed's price at every use, so deposits wait while it holds none or an old one.".to_owned()],
    ))
}

// ── Changes on the timelock ─────────────────────────────────────────────

/// Drop a proposal.
fn cancel(m: &Market, id: Option<u64>, env: &Env) -> Planned {
    let Some(c) = id.and_then(|id| changes::pending(m, env.now).into_iter().find(|p| p.id == id)) else {
        return Err(refuse("No such change."));
    };
    let ix = Instruction::CancelChange { market: m.id, change: c.id };
    Ok(Plan::now(
        &ix,
        "Cancel a change",
        format!("Cancel change #{}: {}", c.id, changes::change_line(m, &c, env)),
        vec![],
    )
    .done(format!("change #{} is cancelled", c.id)))
}

/// Apply a due proposal (anyone may; here, the curator's account).
fn execute(m: &Market, id: Option<u64>, env: &Env) -> Planned {
    let Some(c) = id.and_then(|id| changes::pending(m, env.now).into_iter().find(|p| p.id == id)) else {
        return Err(refuse("No such change."));
    };
    let why = super::view::execute_reason(m, &c, env);
    if !why.is_empty() {
        return Err(refuse(why));
    }
    let mut caveats = vec![];
    match c.kind() {
        "Unstake" => caveats.push("The program pays the amount out of the escrow to your account if the stake still covers the minimum, and refuses otherwise.".to_owned()),
        "ListCollateral" => caveats.push("Refused if the token is listed and not retired by now.".to_owned()),
        _ => {}
    }
    let ix = Instruction::Execute { market: m.id, change: c.id };
    Ok(Plan::now(
        &ix,
        "Execute a change",
        format!("Execute change #{}: {}", c.id, changes::change_line(m, &c, env)),
        caveats,
    )
    .done(format!("change #{} is executed", c.id)))
}

// ── Vault duties ────────────────────────────────────────────────────────

fn vault_title(v: &Vault, env: &Env) -> String {
    format!("{}, vault {}", env.name_of(&v.operator), v.id)
}

/// A duty on a vault, if it is open now; else why not.
fn duty(
    v: &Vault,
    m: &Market,
    env: &Env,
    which: fn(&Actions) -> &String,
    ix: Instruction,
    (title, verb, past): (&str, &str, &str),
    caveats: Vec<String>,
) -> Planned {
    let actions = vault_actions(v, m, env);
    let why = which(&actions);
    if !why.is_empty() {
        return Err(refuse(why.clone()));
    }
    Ok(Plan::now(&ix, title, format!("{verb} {}", vault_title(v, env)), caveats)
        .done(format!("{} is {past}", vault_title(v, env))))
}

fn flag(v: &Vault, m: &Market, env: &Env) -> Planned {
    duty(
        v,
        m,
        env,
        |a| &a.flag,
        Instruction::FlagUndercollateralized { vault: v.id },
        ("Flag an under-collateralised vault", "Flag", "flagged"),
        vec![
            format!(
                "A flag lets anyone liquidate the vault from {} after it until twice that, if a price set since still shows the breach.",
                fmt::duration(m.params.liquidation_delay)
            ),
            "Meanwhile the operator may add collateral; once the vault is healthy again the flag clears. A lapsed flag is set again.".to_owned(),
        ],
    )
}

fn liquidate(v: &Vault, m: &Market, env: &Env) -> Planned {
    duty(
        v,
        m,
        env,
        |a| &a.liquidate,
        Instruction::LiquidateUndercollateralized { vault: v.id },
        ("Liquidate an under-collateralised vault", "Liquidate", "liquidated"),
        vec![
            format!(
                "What it owes is settled at the pro-rata rate, at most the price plus the default penalty of {}; the operator gets the rest.",
                fmt::bps(u64::from(m.params.penalty_bps))
            ),
            "If the collateral is worth less than what it owes, the first-loss stake makes up the difference, up to this vault's share of it.".to_owned(),
        ],
    )
}

/// Settle a vault whose operator announced its settlement, as the curator's account (`"as":"curator"`: anyone may
/// settle it, and `submit` signs it as the role named).
fn settle_exit(v: &Vault, m: &Market, env: &Env) -> Planned {
    let mut plan = duty(
        v,
        m,
        env,
        |a| &a.settle_exit,
        Instruction::SettleExit { vault: v.id },
        ("Settle a vault", "Settle", "settled"),
        vec![
            "No penalty: what the vault owes is paid in collateral at the price at that moment, and its operator keeps the XMR in its reserve.".to_owned(),
            "Anyone may do it once a price posted after the announcement plus the delay exists: waiting lets the operator pick the price, so it is a curator's duty in practice.".to_owned(),
            "It costs a LEZ fee, paid from your account.".to_owned(),
        ],
    )?;
    let mut json: Value = serde_json::from_str(&plan.instruction).expect("an instruction is JSON");
    json["as"] = Value::from("curator");
    plan.instruction = json.to_string();
    plan.pretty = serde_json::to_string_pretty(&json).expect("JSON");
    Ok(plan)
}

fn liquidate_exited(v: &Vault, m: &Market, env: &Env) -> Planned {
    duty(
        v,
        m,
        env,
        |a| &a.liquidate_exited,
        Instruction::LiquidateExited { vault: v.id },
        ("Liquidate a leaving vault", "Liquidate the exited", "liquidated"),
        vec![
            format!(
                "It is settled as an under-collateralised vault is, with the removal penalty of {} on top of the default penalty, under the rules frozen when it started to wind down.",
                fmt::bps(u64::from(v.rules(m).removal_penalty_bps))
            ),
            "The program refuses it while the market's attestation is behind, and while a paid handover is past its key image deadline.".to_owned(),
        ],
    )
}

// ── Opening a market ────────────────────────────────────────────────────

/// One collateral of a draft, with the texts as typed.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DraftCollateral {
    /// `native` or an account (hex).
    pub token: String,
    pub feed: String,
    /// Secure ratio, a percentage ("150").
    pub secure: String,
    /// Liquidation ratio, a percentage ("120").
    pub liq: String,
    /// The least collateral a vault registers with, in the token's units as
    /// typed ("1,000"; "0" for none).
    pub min: String,
}

/// The Open a market form, with the texts as typed.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct OpenDraft {
    /// The attestation program's account (hex).
    pub program: String,
    /// The attestation's image id (hex).
    pub image: String,
    /// `Mainnet`, `Stagenet` or `Testnet`.
    pub network: String,
    /// The collateral the stake is held in, 1-based; empty is 1.
    pub stake_in: String,
    /// The stake, in that token's units.
    pub stake: String,
    pub collaterals: Vec<DraftCollateral>,
    /// Each parameter's text, by key.
    pub params: BTreeMap<String, String>,
}

/// A draft that reads: everything but the attestation's config, which only
/// the attestation can say.
#[derive(Clone, Debug)]
pub struct Opening {
    pub program: [u8; 32],
    pub image_id: [u8; 32],
    pub network: Network,
    /// The network as the pages name it.
    pub network_name: String,
    pub params: MarketParams,
    pub collaterals: Vec<CollateralSpec>,
    /// 0-based.
    pub stake_index: usize,
    pub stake: u128,
    pub stake_meta: Option<TokenMeta>,
}

/// What a draft comes to, or the first thing that is wrong with it, in the
/// order the form asks: the attestation, the collaterals, the stake, the
/// parameters.
pub fn check(d: &OpenDraft, env: &Env) -> Result<Opening, Refusal> {
    let program = fmt::account_hex(&d.program);
    let image = fmt::hex(&d.image);
    if !fmt::is_account(&program) {
        return Err(refuse("The attestation program is an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."));
    }
    if !fmt::is_account(&image) {
        return Err(refuse("The attestation's image id is 64 hexadecimal digits."));
    }
    let network_name = d.network.trim().to_owned();
    let Some(network) = params::network_of(&network_name) else {
        return Err(refuse("The Monero network is Mainnet, Stagenet or Testnet."));
    };
    if d.collaterals.len() > MAX_COLLATERALS {
        return Err(refuse(format!("A market lists at most {MAX_COLLATERALS} tokens.")));
    }
    let mut specs: Vec<CollateralSpec> = vec![];
    for (i, c) in d.collaterals.iter().enumerate() {
        let n = i + 1;
        let token = fmt::token_id(&c.token);
        if token.is_empty() && n > 1 {
            continue;
        }
        if !fmt::is_account(&token) {
            return Err(refuse(format!("Collateral {n}: the token is native or an address of about 44 letters and digits (base58); 64 hexadecimal digits work too.")));
        }
        let (feed, feed_program) = feed_choice(&c.feed, &token, env, &format!("Collateral {n}: "))?;
        let (secure, liquidation) = match (
            fmt::parse_bps(&c.secure, u64::from(MAX_RATIO_BPS)),
            fmt::parse_bps(&c.liq, u64::from(MAX_RATIO_BPS)),
        ) {
            (Some(s), Some(l)) => (s, l),
            _ => return Err(refuse(format!("Collateral {n}: ratios are percentages (for example 150)."))),
        };
        if secure < liquidation {
            return Err(refuse(format!("Collateral {n}: the secure ratio is at least the liquidation ratio.")));
        }
        let min_collateral = parse_minimum(&c.min, env.token_meta(&token).as_ref())
            .map_err(|e| refuse(format!("Collateral {n}: {}", lower_first(&e))))?;
        let token = account(&token)?;
        if specs.iter().any(|s| s.token == token) {
            return Err(refuse("A token is listed once."));
        }
        specs.push(CollateralSpec {
            token,
            feed: account(&feed)?,
            feed_program: account(&feed_program)?,
            secure_ratio_bps: u32::try_from(secure).map_err(|_| refuse("Ratios are percentages (for example 150)."))?,
            liquidation_ratio_bps: u32::try_from(liquidation)
                .map_err(|_| refuse("Ratios are percentages (for example 150)."))?,
            min_collateral,
        });
    }
    let stake_in = match d.stake_in.trim() {
        "" => "1",
        t => t,
    };
    let stake_index = match stake_in.parse::<usize>() {
        Ok(n) if n >= 1 && n <= specs.len() => n - 1,
        _ => {
            let range = if specs.len() > 1 { format!(" to {}", specs.len()) } else { String::new() };
            return Err(refuse(format!("The stake is held in collateral 1{range}.")));
        }
    };
    let stake_meta = env.token_meta(&hex::encode(specs[stake_index].token));
    let Some(stake) = parse_units(&d.stake, stake_meta.as_ref()).filter(|&s| s > 0) else {
        return Err(refuse(units_error(
            stake_meta.as_ref(),
            "The stake is an amount of",
            "The stake is a whole number of units above zero.",
        )));
    };
    // What is typed is read in the unit the form showed: the network's defaults'.
    let shown = params::defaults(env.net());
    let mut market_params = shown.clone();
    for f in params::fields() {
        let text = d.params.get(f.key).map_or("", String::as_str);
        let value = params::parse(f, text, &shown).map_err(|e| refuse(format!("{}: {e}", f.label)))?;
        params::set(&mut market_params, f.key, value).map_err(|e| refuse(format!("{}: {e}", f.label)))?;
    }
    let regtest = env.network_name(&network_name) == "regtest";
    params::validate_on(&market_params, env.source.as_ref(), network, regtest).map_err(refuse)?;
    Ok(Opening {
        program: account(&program)?,
        image_id: account(&image)?,
        network,
        network_name,
        params: market_params,
        collaterals: specs,
        stake_index,
        stake,
        stake_meta,
    })
}

/// The attestation as `zxmr_module.attestation_choice` answers it: `{ program,
/// config, image_id, exposure_cap }` (hex; the cap `null`, a decimal string or
/// a number).
fn choice_of(choice: &Value) -> Result<AttestationChoice, Refusal> {
    let unread = || refuse("The attestation has not been read yet: its config is needed to open the market.");
    // `attestation_choice` answers the ids as serde gives `[u8; 32]`: lists
    // of 32 numbers. Hex text is taken too.
    let hash = |key: &str| -> Result<[u8; 32], Refusal> {
        let bad = || refuse(format!("The attestation's {key} is 64 hexadecimal digits."));
        match choice.get(key) {
            Some(Value::String(text)) => account(text).map_err(|_| bad()),
            Some(Value::Array(bytes)) => {
                let bytes: Vec<u8> = bytes
                    .iter()
                    .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                    .collect::<Option<_>>()
                    .ok_or_else(bad)?;
                bytes.try_into().map_err(|_| bad())
            }
            _ => Err(unread()),
        }
    };
    if !choice.is_object() {
        return Err(unread());
    }
    let exposure_cap = match choice.get("exposure_cap") {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => {
            Some(n.as_u64().map(u128::from).ok_or_else(|| refuse("The exposure cap is an amount of XMR."))?)
        }
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => Some(s.trim().parse().map_err(|_| refuse("The exposure cap is an amount of XMR."))?),
        Some(_) => return Err(refuse("The exposure cap is an amount of XMR.")),
    };
    Ok(AttestationChoice {
        program: hash("program")?,
        config: hash("config")?,
        image_id: hash("image_id")?,
        exposure_cap,
    })
}

/// The draft as an `OpenMarket`. `choice` is the attestation as
/// `zxmr_module.attestation_choice` gives it (it reads the config hash from
/// the attestation's state): the instruction cannot be written before it is
/// known, and says so.
pub fn open_market(d: &OpenDraft, env: &Env, choice: &Value) -> Planned {
    let o = check(d, env)?;
    let attestation = choice_of(choice)?;
    let labels: Vec<String> = o.collaterals.iter().map(|c| env.token_label(&hex::encode(c.token))).collect();
    // The network the person knows (an app set to regtest says regtest), not
    // the address format the attestation records.
    let network = env.network_name(&o.network_name);
    let summary = format!(
        "Open a market on {network} in {}, staking {}, curated by you",
        labels.join(" and "),
        fmt::units(o.stake, o.stake_meta.as_ref())
    );
    let path = timelock_path(o.params.timelock);
    let image_note = "The image id is as its deployer published it: no program can check it, so check it yourself.";
    // The wizard opens markets with no cap, so this says something only of a choice that carries one.
    let cap_text = attestation.exposure_cap.map(|c| {
        format!(
            "The exposure cap is {} XMR: the most zXMR the market may have out.",
            u64::try_from(c).map_or_else(|_| c.to_string(), xmr4)
        )
    });
    let mut caveats = vec![
        format!("The attestation is fixed for the market's life. {image_note}"),
        "The market's zXMR token is created first, in a transaction of its own (for the id the market takes, with a fresh account of your wallet as its first holding); then the market opens. If the token is made and the market is not, the token waits: sending again reuses it.".to_owned(),
        format!(
            "The market takes no deposits until each collateral's price feed holds a fresh price and an approved operator has opened a vault. You approve operators on the Operators page; an approval {path}."
        ),
    ];
    let mut fixed = vec![format!("The attestation the market trusts, for its whole life. {image_note}")];
    fixed.extend(cap_text);
    let mut sections = vec![
        Section::steps(
            "What happens",
            vec![
                "Your node creates the market's zXMR token, in a transaction of its own. The token is named for the id the market will take, and its first holding is a fresh account of your wallet. If the market does not open after that, the token waits: sending again reuses it.".to_owned(),
                "Your node then sends the instruction that opens the market.".to_owned(),
            ],
        ),
        Section::list("What is fixed for good", fixed),
        Section::steps(
            "What comes next",
            vec![
                "Each collateral's price feed holds a fresh price.".to_owned(),
                format!("You approve an operator, on the Operators page; the approval {path}."),
                "The approved operator opens a vault.".to_owned(),
            ],
        )
        .led("The market takes no deposits until all of this is done."),
    ];
    if env.source.is_none() {
        let note = "The attestation's fork bound and retention are not known here, so the parameters could not be checked against them: the program checks them.";
        caveats.push(note.to_owned());
        sections.push(Section::list("Not checked here", vec![note.to_owned()]));
    }
    let ix = Instruction::OpenMarket {
        attestation,
        network: o.network,
        params: o.params,
        collaterals: o.collaterals,
        stake_index: u16::try_from(o.stake_index).map_err(|_| refuse("No such collateral."))?,
        stake: o.stake,
    };
    let mut plan = Plan::now(&ix, "Open a market", summary, caveats).done("the market is open");
    plan.outcome_with_id = "market {id} is open".to_owned();
    plan.effect =
        "Takes effect at once, when the transaction is on LEZ; you are its curator, with the next id.".to_owned();
    plan.create_token = true;
    // The notes of this plan, grouped; its signer last.
    let mut signed = plan.signed(env);
    let who = signed.sections.pop();
    signed.sections = sections;
    signed.sections.extend(who);
    Ok(signed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};
    use crate::curate::model::SourceHint;

    const NORTH: &str = "7651e4f57f6869dae92fde78f91136495509e5af7d8572bee19de81b2a7472ba";
    const USDL_FEED: &str = "461154709828277a4bf2f4101350f6367b084e7fda71638ef9baefc46c22c0ef";
    const NATIVE_FEED: &str = "462d81de9ea1e15b479b8b7de09238b2232332492a50213efecf456f5daad572";
    const OTHER_NATIVE_FEED: &str = "9e1a2586cdd87cd6f970fc4262c4bbc49165811788825fbc1ba3366bfde45413";
    const USDL: &str = "fc5d9b3ae8d9074cd4a182f4b5ece4d766044fe0f43a2b5adfbbc3e8eb8fbb1a";
    const SECOND_USDL: &str = "fc5d9b3ab639df65368e4107d0570fd7ef61e188861a3110ea55cd11c36ebf3d";
    const SECOND_USDL_FEED: &str = "458eeb1f";

    fn acct(h: &str) -> [u8; 32] {
        hex::decode(h).unwrap().try_into().unwrap()
    }

    fn plan_in(f: &Value, env: &Env, action: &str, args: Value) -> Planned {
        build(&records_of(f), action, 1, &args, env)
    }

    fn plan(action: &str, args: Value) -> Planned {
        let f = fixture();
        plan_in(&f, &env_of(&f), action, args)
    }

    fn ok(action: &str, args: Value) -> Plan {
        plan(action, args).unwrap_or_else(|r| panic!("{action} refused: {}", r.error))
    }

    fn err(action: &str, args: Value) -> String {
        plan(action, args).unwrap_err().error
    }

    /// The instruction a plan sends, read back as the program reads it.
    fn ix(p: &Plan) -> Instruction {
        crate::instruction_from_json(&p.instruction, Network::Mainnet).expect("the instruction reads back")
    }

    /// The feed of the fixture that starts with `prefix`, whole.
    fn feed_starting(f: &Value, prefix: &str) -> Value {
        let feeds = f["calls"]["oracle_status"]["feeds"].as_array().unwrap();
        feeds.iter().find(|x| x["account"].as_str().unwrap().starts_with(prefix)).unwrap().clone()
    }

    /// Vault `id`, to edit in the fixture.
    fn vault_mut(f: &mut Value, id: u64) -> &mut Value {
        f["calls"]["records"]["vault"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == id).unwrap()
    }

    fn market_params() -> MarketParams {
        let r = records_of(&fixture());
        r.market(1).unwrap().params.clone()
    }

    #[test]
    fn a_param_is_a_proposal_of_every_parameter() {
        let p = ok("param", json!({ "key": "curator_fee_bps", "text": "0.2" }));
        assert_eq!(p.mode, "timelock");
        let mut next = market_params();
        next.curator_fee_bps = 20;
        assert_eq!(ix(&p), Instruction::Propose { market: 1, change: CoreChange::SetParams(next) });
        let v: Value = serde_json::from_str(&p.instruction).unwrap();
        assert_eq!(v["op"], "propose");
        assert_eq!(v["market"], 1);
        assert_eq!(v["change"]["SetParams"]["curator_fee_bps"], 20);
        assert_eq!(v["change"]["SetParams"]["timelock"], 259_200_000);
        assert_eq!(p.title, "Change curator fee");
        assert_eq!(p.summary, "Curator fee from 0.1% to 0.2%");
        // When it is due, in the clock's own time; nothing of an expiry.
        assert!(p.effect.contains("timelock of 3 days"));
        assert!(p.effect.contains("2026-12-15 10:00 UTC"));
        assert!(!p.effect.contains("expire"), "{}", p.effect);
        // Another SetParams is pending: said, since the first to execute makes the other out of date.
        assert!(p.caveats.iter().any(|c| c.starts_with("Another change of the parameters is waiting")));
        assert!(!p.create_token);
    }

    #[test]
    fn a_param_without_another_change_waiting_says_nothing_of_one() {
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["pending"]["22"] = Value::Null;
        f["calls"]["records"]["market"][0]["pending"].as_object_mut().unwrap().remove("22");
        let p = plan_in(&f, &env_of(&f), "param", json!({ "key": "timelock", "text": "4" })).unwrap();
        assert_eq!(
            p.caveats,
            ["This change itself waits out the timelock in force now, 3 days, and can then be executed at any time until it is cancelled."]
        );
        // The new timelock does not shorten this proposal's own wait.
        assert!(p.effect.contains("timelock of 3 days"));
    }

    #[test]
    fn param_amounts_keep_every_digit() {
        let p = ok("param", json!({ "key": "min_amount", "text": "0.002" }));
        assert!(p.instruction.contains("\"min_amount\":2000000000"), "{}", p.instruction);
        // Above 2^53: not rounded.
        let q = ok("param", json!({ "key": "max_spend_fee", "text": "18000.000000000001" }));
        assert!(q.instruction.contains("\"max_spend_fee\":18000000000000001"), "{}", q.instruction);
        let Instruction::Propose { change: CoreChange::SetParams(next), .. } = ix(&q) else { panic!() };
        assert_eq!(next.max_spend_fee, 18_000_000_000_000_001);
        assert_eq!(q.summary, "Highest Monero fee on a spend from 0.01 XMR to 18,000 XMR");
        // The largest amount a u64 holds.
        let top = ok("param", json!({ "key": "max_spend_fee", "text": "18446744.073709551615" }));
        let Instruction::Propose { change: CoreChange::SetParams(next), .. } = ix(&top) else { panic!() };
        assert_eq!(next.max_spend_fee, u64::MAX);
        assert_eq!(
            err("param", json!({ "key": "max_spend_fee", "text": "18446744.073709551616" })),
            "Not an amount of XMR (up to 12 decimals)."
        );
    }

    #[test]
    fn the_stake_minimum_goes_up_now_and_down_on_the_timelock() {
        let up = ok("param", json!({ "key": "min_stake_bps", "text": "12" }));
        assert_eq!(up.mode, "now");
        assert_eq!(up.instruction, r#"{"op":"raise_min_stake","market":1,"min_stake_bps":1200}"#);
        assert_eq!(up.title, "Raise the stake minimum");
        assert_eq!(up.summary, "Stake minimum from 10% to 12%");
        assert_eq!(up.effect, super::super::EFFECT_NOW);
        assert_eq!(up.caveats.len(), 2);
        let down = ok("param", json!({ "key": "min_stake_bps", "text": "8" }));
        assert_eq!(down.mode, "timelock");
        let Instruction::Propose { change: CoreChange::SetParams(next), .. } = ix(&down) else { panic!() };
        assert_eq!(next.min_stake_bps, 800);
        assert!(down.caveats.iter().any(|c| c.starts_with("Lowering the stake minimum goes through the timelock")));
    }

    #[test]
    fn the_cap_per_operator_may_be_lowered_now() {
        let now = ok("lower_max", json!({ "text": "500" }));
        assert_eq!(now.mode, "now");
        assert_eq!(now.instruction, r#"{"op":"lower_max_per_operator","market":1,"max_per_operator":500000000000000}"#);
        assert_eq!(now.title, "Lower the most one operator may back");
        assert_eq!(now.summary, "Most one operator may back from 1,000 XMR to 500 XMR");
        assert_eq!(now.effect, super::super::EFFECT_NOW);
        assert!(matches!(
            ix(&now),
            Instruction::LowerMaxPerOperator { market: 1, max_per_operator: 500_000_000_000_000 }
        ));
        // The least it may be is the least deposit.
        assert!(ok("lower_max", json!({ "text": "0.001" })).instruction.contains(r#""max_per_operator":1000000000"#));
        // Not a rise, not the same, not under the least deposit, not an amount: each says why, on the field.
        let refused = |text: &str| plan("lower_max", json!({ "text": text })).unwrap_err();
        assert!(refused("1000").error.starts_with("Not lower than now (1,000 XMR)."));
        assert!(refused("2000").error.starts_with("Not lower than now"));
        assert_eq!(refused("0.0009").error, "Under the market's least deposit (0.001 XMR): no vault could take one.");
        assert_eq!(refused("0.0009").field.as_deref(), Some("value"));
        assert_eq!(refused("x").error, "Not an amount of XMR (up to 12 decimals).");
        // A lowering the slow way says there is the quick one.
        let slow = ok("param", json!({ "key": "max_per_operator", "text": "500" }));
        assert_eq!(slow.mode, "timelock");
        assert!(slow.caveats.iter().any(|c| c.contains("Lower it now")));
        // A rise has no such note.
        let up = ok("param", json!({ "key": "max_per_operator", "text": "2000" }));
        assert!(!up.caveats.iter().any(|c| c.contains("Lower it now")));
    }

    #[test]
    fn a_param_is_refused_in_words() {
        let param = |key: &str, text: &str| err("param", json!({ "key": key, "text": text }));
        assert_eq!(param("curator_fee_bps", "0.1"), "That is the value now.");
        assert_eq!(param("curator_fee_bps", "abc"), "Not a percentage (up to 2 decimals, for example 0.25).");
        // Both fees come out of the bond: the program refuses a fee above it.
        assert!(param("curator_fee_bps", "11").contains("at most the highest bond"));
        assert!(param("reporter_reward_bps", "101").contains("100%"));
        assert!(param("min_confirmations", "60").contains("fork bound"));
        assert!(param("removal_notice", "100000").contains("outlasts"));
        assert!(param("redemptions_per_period", "0").contains("at least one"));
        assert_eq!(param("timelock", "2.5.1"), "Not a number of days.");
        assert_eq!(param("nope", "1"), "Not a parameter of the market.");
        assert_eq!(param("min_amount", "0"), "The smallest amount is at least 1 piconero.");
        assert_eq!(param("redemptions_per_period", "99999999999"), "Too large.");
    }

    #[test]
    fn an_unknown_action_or_market_is_refused() {
        let f = fixture();
        let (r, env) = (records_of(&f), env_of(&f));
        assert_eq!(build(&r, "nope", 1, &json!({}), &env).unwrap_err().error, "Unknown action: nope.");
        assert_eq!(build(&r, "param", 99, &json!({}), &env).unwrap_err().error, "No such market.");
        let refusal = build(&r, "flag", 1, &json!({ "vault": 99 }), &env).unwrap_err();
        assert_eq!(refusal.error, "No such vault in this market.");
        // A vault of another market is not this market's to act on.
        let other = r.vaults.iter().find(|v| v.market != 1).unwrap().id;
        assert_eq!(
            build(&r, "liquidate", 1, &json!({ "vault": other }), &env).unwrap_err().error,
            "No such vault in this market."
        );
    }

    #[test]
    fn executing_and_cancelling_a_change() {
        let f = fixture();
        let env = env_of(&f);
        let p = ok("execute", json!({ "id": 24 }));
        assert_eq!(p.instruction, r#"{"op":"execute","market":1,"change":24}"#);
        assert_eq!(p.mode, "now");
        assert!(p.summary.starts_with("Execute change #24: Point LGO (native) at the price feed BeAYLy…FJ6E"));
        assert_eq!(
            err("execute", json!({ "id": 23 })),
            "Not due yet: it can be executed in 2 days (2026-12-14 10:00 UTC)."
        );
        // Ids may be written as text.
        assert_eq!(ok("execute", json!({ "id": "24" })).instruction, p.instruction);
        // A change does not expire: long after it is due, it is still executed (and may be cancelled).
        let mut late = env.clone();
        late.now = f["now"].as_u64().unwrap() + 4000 * 259_200_000;
        assert_eq!(plan_in(&f, &late, "execute", json!({ "id": 24 })).unwrap().instruction, p.instruction);
        // One that carries the parameters as they were is out of date: refused, and cancelled instead.
        let mut stale = fixture();
        stale["calls"]["records"]["market"][0]["params_version"] = 3.into();
        let r = plan_in(&stale, &env_of(&stale), "execute", json!({ "id": 22 })).unwrap_err();
        assert!(r.error.starts_with("Out of date: "), "{}", r.error);
        assert!(plan_in(&stale, &env_of(&stale), "cancel", json!({ "id": 22 })).is_ok());
        let c = ok("cancel", json!({ "id": 23 }));
        assert_eq!(c.instruction, r#"{"op":"cancel_change","market":1,"change":23}"#);
        assert_eq!(c.summary, "Cancel change #23: Approve quarry-2 · zZeMcY…vYio");
        // A change due long ago may be cancelled.
        assert!(plan_in(&f, &late, "cancel", json!({ "id": 24 })).is_ok());
        assert_eq!(err("cancel", json!({ "id": 99 })), "No such change.");
        assert_eq!(err("cancel", json!({})), "No such change.");
        // What executing an unstake or a listing warns of.
        assert!(ok("execute", json!({ "id": 24 })).caveats.is_empty());
        let mut g = fixture();
        g["calls"]["records"]["market"][0]["pending"]["25"]["executable_at"] = 1_797_069_000_000u64.into();
        let p = plan_in(&g, &env_of(&g), "execute", json!({ "id": 25 })).unwrap();
        assert_eq!(p.caveats.len(), 1);
        assert!(p.caveats[0].starts_with("The program pays the amount out of the escrow"));
    }

    #[test]
    fn approving_an_operator_is_yes_or_no() {
        let acct_hex = "ab".repeat(32);
        // The market's cap per operator, not an amount typed for the operator, bounds the vault.
        let a = ok("approve", json!({ "operator": acct_hex }));
        assert_eq!(a.mode, "timelock");
        assert_eq!(
            a.instruction,
            format!(r#"{{"op":"propose","market":1,"change":{{"ApproveOperator":{{"operator":"{acct_hex}"}}}}}}"#)
        );
        assert_eq!(
            ix(&a),
            Instruction::Propose { market: 1, change: CoreChange::ApproveOperator { operator: acct(&acct_hex) } }
        );
        let base58 = crate::address::account_address(&acct_hex);
        assert_eq!(a.summary, format!("Approve {}", crate::address::account_short(&acct_hex)));
        // The account may be typed as its base58 address, as the wallet shows it: the same instruction.
        let b = ok("approve", json!({ "operator": base58 }));
        assert_eq!(b.instruction, a.instruction);
        // Not an address: said in words that mark the field, with no hexadecimal in them.
        let bad = plan("approve", json!({ "operator": "abc" })).unwrap_err();
        assert_eq!(bad.field.as_deref(), Some("operator"));
        assert!(bad.error.starts_with("That is not an account address"), "{}", bad.error);
        assert!(!bad.error.to_lowercase().contains("hexadecimal"), "{}", bad.error);
        assert_eq!(err("approve", json!({ "operator": "" })), "Enter the operator's account address.");
        // A typed amount is not read.
        assert_eq!(ok("approve", json!({ "operator": acct_hex })).instruction, a.instruction);
        assert!(a.caveats.iter().any(|c| c.contains("may back up to ") && c.contains("Most one operator may back")));
        assert!(err("approve", json!({ "operator": NORTH })).contains("is approved already"));
        // An approval already waiting is said.
        let quarry = "0ebf0451b85b7df378e8a549ec48882842459fdbcfa5b879c33223ed086abadc";
        let waiting = ok("approve", json!({ "operator": quarry }));
        assert!(waiting
            .caveats
            .iter()
            .any(|c| c == "An approval of this operator is already waiting on the timelock."));
        // There is no per-operator cap to change: the market's is a parameter, on the timelock.
        assert_eq!(err("cap", json!({ "operator": NORTH, "cap": "100" })), "Unknown action: cap.");
    }

    #[test]
    fn removing_an_operator_says_its_waiting_approvals_are_dropped() {
        // Operator "0ebf…" has an approval waiting (change 23).
        let applicant = "0ebf0451b85b7df378e8a549ec48882842459fdbcfa5b879c33223ed086abadc";
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["approvals"].as_array_mut().unwrap().push(json!(applicant));
        let env = env_of(&f);
        let removed = plan_in(&f, &env, "remove", json!({ "operator": applicant })).unwrap();
        assert!(removed.caveats.join(" ").contains("1 of its approvals waiting on the timelock is dropped too."));
    }

    #[test]
    fn a_market_with_sixteen_changes_waiting_refuses_a_proposal_in_words() {
        let mut f = fixture();
        let pending = f["calls"]["records"]["market"][0]["pending"].as_object_mut().unwrap();
        let mut id = 100;
        while pending.len() < 16 {
            pending.insert(
                id.to_string(),
                json!({ "change": { "SetMinCollateral": { "index": 0, "amount": "5" } },
                                                   "executable_at": 1_797_242_400_000u64 }),
            );
            id += 1;
        }
        let env = env_of(&f);
        let full = "16 changes are waiting on the timelock, the most a market may have. Execute or cancel one first.";
        let e = plan_in(&f, &env, "param", json!({ "key": "curator_fee_bps", "text": "0.3" })).unwrap_err().error;
        assert_eq!(e, full);
        // The pages grey out what proposes for it; what applies at once is still possible.
        let view = crate::curate::view(&records_of(&f), 1, &env).unwrap();
        assert_eq!(view["proposeReason"], full);
        assert!(plan_in(&f, &env, "param", json!({ "key": "min_stake_bps", "text": "12" })).is_ok());
        assert_eq!(crate::curate::view(&records_of(&fixture()), 1, &env).unwrap()["proposeReason"], "");
    }

    #[test]
    fn removing_an_operator_says_what_happens() {
        let f = fixture();
        let r = records_of(&f);
        let operator = r.vault(4).unwrap().operator.clone();
        let p = ok("remove", json!({ "operator": operator }));
        assert_eq!(p.mode, "now");
        assert_eq!(ix(&p), Instruction::RemoveOperator { market: 1, operator: acct(&operator) });
        let text = p.caveats.join(" ");
        assert!(text.contains("removal notice of 4 days"), "{text}");
        assert!(text.contains("2026-12-16 10:00 UTC"), "{text}");
        assert!(text.contains("removal penalty of 5%"), "{text}");
        assert!(text.contains("Removal never takes XMR from the operator's reserve"));
        assert_eq!(
            err("remove", json!({ "operator": "ee".repeat(32) })),
            "That operator is not approved and has no vault."
        );
        // A vault that is winding down already keeps its deadline.
        let leaving = r.vault(12).unwrap().operator.clone();
        let q = ok("remove", json!({ "operator": leaving }));
        assert!(q.caveats.iter().any(|c| c == "Its vault is winding down already and keeps its deadline."));
        // An approved operator with no vault has no vault to say of.
        let none =
            ok("remove", json!({ "operator": "0bc26e0941de568a4e56061688bbad799ffe3d6e53437a071c2436aac119230d" }));
        assert!(none.caveats.len() <= 3);
    }

    #[test]
    fn adding_and_withdrawing_stake_in_the_stake_tokens_units() {
        // USDL has 6 decimals in the fixture.
        let add = ok("add_stake", json!({ "amount": "1250.5" }));
        assert_eq!(add.instruction, r#"{"op":"add_stake","market":1,"amount":"1250500000"}"#);
        assert_eq!(ix(&add), Instruction::AddStake { market: 1, amount: 1_250_500_000 });
        assert_eq!(add.mode, "now");
        assert_eq!(add.summary, "Lock 1,251 USDL from your account into the market's stake");
        assert_eq!(err("add_stake", json!({ "amount": "1.0000001" })), "An amount of USDL above zero.");
        assert_eq!(err("add_stake", json!({ "amount": "0" })), "An amount of USDL above zero.");
        assert_eq!(err("add_stake", json!({ "amount": "" })), "An amount of USDL above zero.");
        // Not above what the account holds, when that was read; another token's balance does not pay the LEZ fee.
        let f = fixture();
        let mut env = env_of(&f);
        env.fee = Some(27_000_000);
        let held = |amount: &str, held: &str| {
            plan_in(&f, &env, "add_stake", json!({ "amount": amount, "held": held })).map_err(|e| e.error)
        };
        assert!(held("1250", "1250000000").is_ok());
        assert_eq!(
            held("1251", "1250000000").unwrap_err(),
            "You hold 1,250 USDL: lock less, or fund the curator's account."
        );
        assert_eq!(held("1", "0").unwrap_err(), "You hold no USDL: lock less, or fund the curator's account.");
        let un = ok("unstake", json!({ "amount": "100" }));
        assert_eq!(un.mode, "timelock");
        assert_eq!(ix(&un), Instruction::Propose { market: 1, change: CoreChange::Unstake { amount: 100_000_000 } });
        assert_eq!(un.summary, "Withdraw 100.00 USDL of the stake");
        assert!(err("unstake", json!({ "amount": "999999999" })).starts_with("More than the stake ("));
        assert_eq!(err("unstake", json!({ "amount": "40000.000001" })), "More than the stake (40,000 USDL).");
        // Exactly the stake is allowed.
        assert!(plan("unstake", json!({ "amount": "40000" })).is_ok());
    }

    #[test]
    fn stake_amounts_above_2_pow_53_stay_exact() {
        let add = ok("add_stake", json!({ "amount": "9007199254.740993" }));
        assert_eq!(add.instruction, r#"{"op":"add_stake","market":1,"amount":"9007199254740993"}"#);
        // A u128's largest value, as USDL's 6 decimals write it.
        let top = ok("add_stake", json!({ "amount": "340,282,366,920,938,463,463,374,607,431,768.211455" }));
        assert_eq!(
            top.instruction,
            r#"{"op":"add_stake","market":1,"amount":"340282366920938463463374607431768211455"}"#
        );
        assert_eq!(ix(&top), Instruction::AddStake { market: 1, amount: u128::MAX });
        assert_eq!(
            err("add_stake", json!({ "amount": "340282366920938463463374607431768.211456" })),
            "An amount of USDL above zero."
        );
    }

    #[test]
    fn retiring_a_collateral() {
        assert_eq!(err("retire", json!({ "index": 0 })), "The stake's token cannot be retired.");
        let p = ok("retire", json!({ "index": 1 }));
        assert_eq!(p.instruction, r#"{"op":"retire_collateral","market":1,"index":1}"#);
        assert_eq!(p.summary, "Retire LGO (native)");
        assert_eq!(ok("retire", json!({ "index": "1" })).instruction, p.instruction);
        assert_eq!(err("retire", json!({ "index": 7 })), "No such collateral.");
        assert_eq!(err("retire", json!({})), "No such collateral.");
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["collaterals"][1]["retired"] = true.into();
        assert_eq!(plan_in(&f, &env_of(&f), "retire", json!({ "index": 1 })).unwrap_err().error, "Already retired.");
    }

    #[test]
    fn listing_a_collateral_names_a_feed_that_prices_xmr_in_it() {
        let f = fixture();
        // XMR in a second token that is also called USDL.
        let fake = feed_starting(&f, SECOND_USDL_FEED);
        let feed = fake["account"].as_str().unwrap();
        let program = fake["program"].as_str().unwrap();
        let l = ok(
            "list",
            json!({ "token": SECOND_USDL, "feed": feed, "secure": "160", "liquidation": "125", "minimum": "2,000" }),
        );
        assert_eq!(l.mode, "timelock");
        assert_eq!(
            ix(&l),
            Instruction::Propose {
                market: 1,
                change: CoreChange::ListCollateral(CollateralSpec {
                    token: acct(SECOND_USDL),
                    feed: acct(feed),
                    feed_program: acct(program),
                    secure_ratio_bps: 16_000,
                    liquidation_ratio_bps: 12_500,
                    min_collateral: 2_000_000_000,
                })
            }
        );
        let v: Value = serde_json::from_str(&l.instruction).unwrap();
        let spec = &v["change"]["ListCollateral"];
        for (k, want) in [
            ("token", json!(SECOND_USDL)),
            ("feed", json!(feed)),
            ("feed_program", json!(program)),
            ("secure_ratio_bps", json!(16000)),
            ("liquidation_ratio_bps", json!(12500)),
        ] {
            assert_eq!(spec[k], want, "{k}");
        }
        assert_eq!(
            l.summary,
            format!(
                "List USDL: secure at 160%, liquidated below 125%, a vault registers with at least 2,000 USDL, priced by {}",
                crate::address::account_short(feed)
            )
        );
        assert_eq!(l.caveats.len(), 2);
        // A feed of another token.
        let wrong =
            plan("list", json!({ "token": USDL, "feed": feed, "secure": "160", "liquidation": "125", "minimum": "1" }))
                .unwrap_err();
        assert!(wrong.error.contains("prices XMR in"), "{}", wrong.error);
        assert_eq!(wrong.field.as_deref(), Some("feed"));
        let listed = err(
            "list",
            json!({ "token": USDL, "feed": USDL_FEED, "secure": "160", "liquidation": "125", "minimum": "2,000" }),
        );
        assert!(listed.contains("is listed already"), "{listed}");
        let low = plan("list", json!({ "token": SECOND_USDL, "feed": feed, "secure": "110", "liquidation": "125" }))
            .unwrap_err();
        assert_eq!(low.error, "The secure ratio is at least the liquidation ratio.");
        assert_eq!(low.field.as_deref(), Some("secure"));
        let bad = plan("list", json!({ "token": SECOND_USDL, "feed": feed, "secure": "160", "liquidation": "x" }))
            .unwrap_err();
        assert_eq!(
            (bad.error.as_str(), bad.field.as_deref()),
            ("Ratios are percentages (for example 150).", Some("liquidation"))
        );
        let bad = plan("list", json!({ "token": SECOND_USDL, "feed": feed, "secure": "x", "liquidation": "125" }))
            .unwrap_err();
        assert_eq!(bad.field.as_deref(), Some("secure"));
        let token = plan(
            "list",
            json!({ "token": "abc", "feed": feed, "secure": "160", "liquidation": "125", "minimum": "1" }),
        )
        .unwrap_err();
        assert_eq!(
            (token.error.as_str(), token.field.as_deref()),
            ("The token is native or an address of about 44 letters and digits (base58); 64 hexadecimal digits work too.", Some("token"))
        );
        // The native token is a word, not 64 zeros.
        let native = plan(
            "list",
            json!({ "token": "native", "feed": feed, "secure": "160", "liquidation": "125", "minimum": "1" }),
        )
        .unwrap_err();
        assert!(native.error.contains("prices XMR in USDL, not in LGO (native)"), "{}", native.error);
        // Retired, a token may be listed again with its new ratios.
        let mut g = fixture();
        g["calls"]["records"]["market"][0]["collaterals"][1]["retired"] = true.into();
        let again = plan_in(
            &g,
            &env_of(&g),
            "list",
            json!({ "token": "native", "feed": OTHER_NATIVE_FEED, "secure": "200", "liquidation": "140", "minimum": "1" }),
        );
        assert!(again.is_ok(), "{:?}", again.err());
        // Not a feed of the program, or not hex at all.
        let nofeed = plan(
            "list",
            json!({ "token": SECOND_USDL, "feed": "22".repeat(32), "secure": "160", "liquidation": "125", "minimum": "1" }),
        )
        .unwrap_err();
        assert!(nofeed.error.contains("not a feed of the price-feed program"));
        assert_eq!(
            err(
                "list",
                json!({ "token": SECOND_USDL, "feed": "abc", "secure": "160", "liquidation": "125", "minimum": "1" })
            ),
            "the price feed is an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."
        );
    }

    #[test]
    fn a_market_lists_at_most_16_tokens() {
        let mut f = fixture();
        let template = f["calls"]["records"]["market"][0]["collaterals"][1].clone();
        let list = f["calls"]["records"]["market"][0]["collaterals"].as_array_mut().unwrap();
        while list.len() < 16 {
            list.push(template.clone());
        }
        let fake = feed_starting(&f, SECOND_USDL_FEED);
        let r = plan_in(
            &f,
            &env_of(&f),
            "list",
            json!({ "token": SECOND_USDL, "feed": fake["account"], "secure": "160", "liquidation": "125", "minimum": "0" }),
        );
        assert_eq!(r.unwrap_err().error, "A market lists at most 16 tokens.");
    }

    #[test]
    fn pointing_a_token_at_another_feed() {
        let f = fixture();
        let other = feed_starting(&f, "9e1a");
        let p = ok("feed", json!({ "index": 1, "feed": OTHER_NATIVE_FEED }));
        assert_eq!(
            ix(&p),
            Instruction::Propose {
                market: 1,
                change: CoreChange::SetFeed {
                    index: 1,
                    feed: acct(OTHER_NATIVE_FEED),
                    feed_program: acct(other["program"].as_str().unwrap())
                }
            }
        );
        assert_eq!(p.summary, "Point LGO (native) at the feed BeAYLy…FJ6E (now 5iwnaC…KJYy)");
        // The feed as an address (base58) is the same feed.
        let as_address = ok("feed", json!({ "index": 1, "feed": crate::address::of_hex(OTHER_NATIVE_FEED).unwrap() }));
        assert_eq!(ix(&as_address), ix(&p));
        assert_eq!(err("feed", json!({ "index": 1, "feed": NATIVE_FEED })), "That is its feed now.");
        // Not a feed of the program, or one that prices another token.
        assert!(err("feed", json!({ "index": 1, "feed": "22".repeat(32) }))
            .contains("not a feed of the price-feed program"));
        assert!(err("feed", json!({ "index": 1, "feed": USDL_FEED })).contains("prices XMR in"));
        assert_eq!(
            err("feed", json!({ "index": 1, "feed": "abc" })),
            "the price feed is an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."
        );
        assert_eq!(err("feed", json!({ "index": 9, "feed": NATIVE_FEED })), "No such collateral.");
    }

    #[test]
    fn changing_the_least_collateral_of_a_vault() {
        let p = ok("minimum", json!({ "index": 0, "amount": "2,000" }));
        assert_eq!(p.mode, "timelock");
        assert_eq!(
            ix(&p),
            Instruction::Propose {
                market: 1,
                change: CoreChange::SetMinCollateral { index: 0, amount: 2_000_000_000 }
            }
        );
        assert_eq!(p.summary, "A vault registers with at least 2,000 USDL (now 1,000 USDL)");
        // 0 is no minimum, and is a value.
        let none = ok("minimum", json!({ "index": 1, "amount": "0" }));
        assert_eq!(none.summary, "A vault registers with no minimum (now 10.00 LGO)");
        assert_eq!(err("minimum", json!({ "index": 0, "amount": "1000" })), "That is the minimum now.");
        assert_eq!(
            err("minimum", json!({ "index": 0, "amount": "" })),
            "Give the least collateral a vault registers with: an amount of USDL (0 for none)."
        );
        assert_eq!(err("minimum", json!({ "index": 0, "amount": "lots" })), "An amount of USDL (0 for none).");
        assert_eq!(err("minimum", json!({ "index": 9, "amount": "1" })), "No such collateral.");
        // Read back from the program's own JSON, as the change on the timelock.
        let v: Value = serde_json::from_str(&p.instruction).unwrap();
        assert_eq!(v["change"]["SetMinCollateral"], json!({ "index": 0, "amount": "2000000000" }));
    }

    #[test]
    fn a_registration_minimum_is_asked_for_when_listing() {
        let feed = feed_starting(&fixture(), SECOND_USDL_FEED)["account"].as_str().unwrap().to_owned();
        let e = err("list", json!({ "token": SECOND_USDL, "feed": feed, "secure": "160", "liquidation": "125" }));
        assert!(e.starts_with("Give the least collateral a vault registers with"), "{e}");
        let e = err(
            "list",
            json!({ "token": SECOND_USDL, "feed": feed, "secure": "160", "liquidation": "125", "minimum": "x" }),
        );
        assert!(e.starts_with("An amount of"), "{e}");
    }

    #[test]
    fn a_duty_that_is_not_open_is_refused_with_its_reason() {
        let now = 1_797_069_600_000u64;
        // A healthy vault: not under-collateralised, so neither flag nor liquidation.
        let why = err("flag", json!({ "vault": 4 }));
        assert!(why.starts_with("Not under-collateralised: its ratio is 176%"), "{why}");
        assert!(err("liquidate", json!({ "vault": "4" })).starts_with("Not flagged yet: flag it first."));
        assert_eq!(
            err("liquidate_exited", json!({ "vault": 4 })),
            "The vault is not leaving or removed: it has no exit deadline."
        );
        // Below its ratio: flag it, then liquidate when the delay has run.
        let mut f = fixture();
        vault_mut(&mut f, 4)["collateral"] = "70000000000".into();
        let env = env_of(&f);
        let p = plan_in(&f, &env, "flag", json!({ "vault": 4 })).unwrap();
        assert_eq!(p.instruction, r#"{"op":"flag_undercollateralized","vault":4}"#);
        assert_eq!(ix(&p), Instruction::FlagUndercollateralized { vault: 4 });
        assert_eq!(p.mode, "now");
        assert_eq!(p.title, "Flag an under-collateralised vault");
        assert_eq!(p.summary, "Flag north-1 · 8xsY6Y…u1Bf, vault 4");
        assert!(p.caveats[0].starts_with("A flag lets anyone liquidate the vault from 1 h after it until twice that"));
        assert!(plan_in(&f, &env, "liquidate", json!({ "vault": 4 }))
            .unwrap_err()
            .error
            .starts_with("Not flagged yet"));
        vault_mut(&mut f, 4)["flagged_at"] = (now - 90 * 60_000).into();
        let p = plan_in(&f, &env, "liquidate", json!({ "vault": 4 })).unwrap();
        assert_eq!(ix(&p), Instruction::LiquidateUndercollateralized { vault: 4 });
        assert_eq!(p.title, "Liquidate an under-collateralised vault");
        assert_eq!(p.summary, "Liquidate north-1 · 8xsY6Y…u1Bf, vault 4");
        assert!(p.caveats[0].contains("the default penalty of 10%"));
        // A price an old as it is stale is the reason, as vault_actions words it.
        let mut stale = env.clone();
        stale.now = now + 11 * 3_600_000;
        let why = plan_in(&f, &stale, "flag", json!({ "vault": 4 })).unwrap_err().error;
        assert!(why.starts_with("The price of USDL is") && why.contains("flagging waits for a new price"), "{why}");
        // A leaving vault, past its deadline.
        let mut late = env.clone();
        late.now = now + 10 * 86_400_000;
        late.oracle.as_mut().unwrap().feeds.iter_mut().for_each(|f| f.timestamp = Some(late.now));
        let g = fixture();
        let p = plan_in(&g, &late, "liquidate_exited", json!({ "vault": 12 })).unwrap();
        assert_eq!(ix(&p), Instruction::LiquidateExited { vault: 12 });
        assert_eq!(p.title, "Liquidate a leaving vault");
        assert!(p.summary.starts_with("Liquidate the exited "));
        assert!(p.caveats[0].contains("removal penalty of 5% on top of the default penalty"));
        // Settling an announced vault is sent as the curator's account ("as"), which `submit` reads.
        let mut h = fixture();
        vault_mut(&mut h, 12)["exit"]["settling"] = (now - 86_400_000).into();
        let p = plan_in(&h, &late, "settle_exit", json!({ "vault": 12 })).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&p.instruction).unwrap();
        assert_eq!(sent, json!({ "op": "settle_exit", "vault": 12, "as": "curator" }));
        assert_eq!(p.title, "Settle a vault");
        assert!(p.caveats.iter().any(|c| c.contains("LEZ fee")));
        // (no price since the announcement)
        late.oracle.as_mut().unwrap().feeds.iter_mut().for_each(|f| f.timestamp = Some(now - 86_400_000));
        let early = plan_in(&h, &late, "settle_exit", json!({ "vault": 12 })).unwrap_err().error;
        assert!(early.starts_with("Not yet") || early.contains("older"), "{early}");
        assert!(plan_in(&fixture(), &late, "settle_exit", json!({ "vault": 12 })).is_err());
    }

    fn draft() -> OpenDraft {
        let mut texts = BTreeMap::new();
        for f in params::fields() {
            texts.insert(f.key.to_owned(), params::input(f, &params::defaults(params::Net::Mainnet)));
        }
        OpenDraft {
            program: "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2".to_owned(),
            image: "b29814cf5792e684cd75d6a7fce7a67a11887e312f87ca2ac2496d81f365ff72".to_owned(),
            network: "Mainnet".to_owned(),
            stake_in: "1".to_owned(),
            stake: "1,000".to_owned(),
            collaterals: vec![
                DraftCollateral {
                    token: USDL.to_owned(),
                    feed: USDL_FEED.to_owned(),
                    secure: "150".into(),
                    liq: "120".into(),
                    min: "1,000".into(),
                },
                DraftCollateral {
                    token: "native".to_owned(),
                    feed: NATIVE_FEED.to_owned(),
                    secure: "175".into(),
                    liq: "130".into(),
                    min: "1".into(),
                },
            ],
            params: texts,
        }
    }

    fn choice() -> Value {
        json!({
            "program": "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2",
            "config": "e5f86ec0079e30c286d18535ee03ef0af9fa455db4c6b7474a4806ef616e55dc",
            "image_id": "b29814cf5792e684cd75d6a7fce7a67a11887e312f87ca2ac2496d81f365ff72",
            "exposure_cap": null
        })
    }

    fn open(d: &OpenDraft) -> Planned {
        open_market(d, &env_of(&fixture()), &choice())
    }

    #[test]
    fn a_market_opens_from_the_draft() {
        let f = fixture();
        let p = open(&draft()).unwrap();
        assert_eq!(p.mode, "now");
        assert_eq!(p.title, "Open a market");
        assert!(p.create_token);
        assert_eq!(
            p.effect,
            "Takes effect at once, when the transaction is on LEZ; you are its curator, with the next id."
        );
        assert_eq!(p.summary, "Open a market on Mainnet in USDL and LGO (native), staking 1,000 USDL, curated by you");
        assert_eq!(
            ix(&p),
            Instruction::OpenMarket {
                attestation: AttestationChoice {
                    program: acct("813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2"),
                    config: acct("e5f86ec0079e30c286d18535ee03ef0af9fa455db4c6b7474a4806ef616e55dc"),
                    image_id: acct("b29814cf5792e684cd75d6a7fce7a67a11887e312f87ca2ac2496d81f365ff72"),
                    exposure_cap: None,
                },
                network: Network::Mainnet,
                params: MarketParams::with_defaults(1000),
                collaterals: vec![
                    CollateralSpec {
                        token: acct(USDL),
                        feed: acct(USDL_FEED),
                        feed_program: acct(f["calls"]["oracle_status"]["program"].as_str().unwrap()),
                        secure_ratio_bps: 15_000,
                        liquidation_ratio_bps: 12_000,
                        min_collateral: 1_000_000_000,
                    },
                    CollateralSpec {
                        token: [0; 32],
                        feed: acct(NATIVE_FEED),
                        feed_program: acct(f["calls"]["oracle_status"]["program"].as_str().unwrap()),
                        secure_ratio_bps: 17_500,
                        liquidation_ratio_bps: 13_000,
                        min_collateral: 1_000_000_000,
                    },
                ],
                stake_index: 0,
                stake: 1_000_000_000,
            }
        );
        // The stake stays a decimal string, whatever its size.
        let v: Value = serde_json::from_str(&p.instruction).unwrap();
        assert_eq!(v["op"], "open_market");
        assert_eq!(v["stake"], "1000000000");
        assert_eq!(v["network"], "Mainnet");
        // Without the attestation's bounds, the program checks them: said.
        assert_eq!(p.caveats.len(), 4);
        assert!(p.caveats[2].ends_with("an approval waits out the market's timelock (10 days), and can then be executed at any time until it is cancelled."), "{}", p.caveats[2]);
        assert!(p.caveats[3].starts_with("The attestation's fork bound and retention are not known here"));
    }

    #[test]
    fn the_review_of_a_market_is_in_sections_with_who_signs() {
        let f = fixture();
        let mut env = env_of(&f);
        env.account = "ab".repeat(32);
        let p = open_market(&draft(), &env, &choice()).unwrap();
        let titles: Vec<&str> = p.sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(&titles[..3], ["What happens", "What is fixed for good", "What comes next"]);
        assert_eq!(*titles.last().unwrap(), "Who signs");
        let what = &p.sections[0];
        assert!(what.numbered && what.items.len() == 2, "{:?}", what.items);
        let signs = p.sections.last().unwrap();
        assert!(!signs.numbered);
        assert_eq!(
            signs.items,
            vec![format!(
                "Your node sends both transactions, signed by your account ({}).",
                crate::address::account_short(&env.account)
            )]
        );
        assert_eq!(p.outcome, "the market is open");
        assert_eq!(p.outcome_with_id, "market {id} is open");
        // The sections go to the page as they are, the numbering with them.
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["sections"][0]["title"], "What happens");
        assert_eq!(v["sections"][0]["numbered"], true);
        assert_eq!(v["outcomeWithId"], "market {id} is open");
    }

    #[test]
    fn a_regtest_app_says_regtest_of_a_market_in_mainnets_format() {
        let f = fixture();
        let mut env = env_of(&f);
        assert_eq!(env.network_name("Mainnet"), "Mainnet");
        env.network = "regtest".to_owned();
        assert_eq!(env.network_name("Mainnet"), "regtest");
        assert_eq!(env.network_name("Stagenet"), "Stagenet");
        let p = open_market(&draft(), &env, &choice()).unwrap();
        assert!(p.summary.starts_with("Open a market on regtest in "), "{}", p.summary);
        assert!(!p.summary.contains("Mainnet"));
        // The instruction still carries the format the program reads.
        let v: Value = serde_json::from_str(&p.instruction).unwrap();
        assert_eq!(v["network"], "Mainnet");
    }

    #[test]
    fn a_market_opens_with_the_attestations_bounds_known() {
        let f = fixture();
        let mut env = env_of(&f);
        env.source =
            Some(SourceHint { max_fork_depth: 120, retention: 20_000, block_time: 120_000, challenge_window: None });
        let p = open_market(&draft(), &env, &choice()).unwrap();
        assert_eq!(p.caveats.len(), 3);
        // A parameter the bounds refuse.
        let mut d = draft();
        d.params.insert("min_confirmations".to_owned(), "120".to_owned());
        assert!(open_market(&d, &env, &choice()).unwrap_err().error.contains("fork bound"));
        assert!(open_market(&d, &env_of(&f), &choice()).is_ok());
    }

    #[test]
    fn a_market_opens_with_a_cap_and_a_stake_in_the_second_collateral() {
        let mut d = draft();
        d.stake_in = "2".to_owned();
        d.stake = "2.5".to_owned();
        let mut c = choice();
        c["exposure_cap"] = json!("18446744073709551615");
        let p = open_market(&d, &env_of(&fixture()), &c).unwrap();
        let Instruction::OpenMarket { attestation, stake_index, stake, .. } = ix(&p) else { panic!() };
        assert_eq!(attestation.exposure_cap, Some(u128::from(u64::MAX)));
        // The native token has 9 decimals.
        assert_eq!((stake_index, stake), (1, 2_500_000_000));
        assert!(
            p.summary.ends_with("staking 2.50 LGO (native), curated by you") || p.summary.contains("staking 2.50 LGO"),
            "{}",
            p.summary
        );
        // A number is as good as a string.
        c["exposure_cap"] = json!(5);
        let Instruction::OpenMarket { attestation, .. } = ix(&open_market(&d, &env_of(&fixture()), &c).unwrap()) else {
            panic!()
        };
        assert_eq!(attestation.exposure_cap, Some(5));
    }

    #[test]
    fn a_draft_that_does_not_read_says_why() {
        let env = env_of(&fixture());
        let e = |edit: &dyn Fn(&mut OpenDraft)| {
            let mut d = draft();
            edit(&mut d);
            open_market(&d, &env, &choice()).unwrap_err()
        };
        assert_eq!(
            e(&|d| d.program = "abc".into()).error,
            "The attestation program is an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."
        );
        assert_eq!(e(&|d| d.image = "abc".into()).error, "The attestation's image id is 64 hexadecimal digits.");
        assert_eq!(e(&|d| d.network = "Regtest".into()).error, "The Monero network is Mainnet, Stagenet or Testnet.");
        assert_eq!(
            e(&|d| d.collaterals[0].token = "".into()).error,
            "Collateral 1: the token is native or an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."
        );
        let r = e(&|d| d.collaterals[1].feed = "22".repeat(32));
        assert!(
            r.error.starts_with("Collateral 2: that account is not a feed of the price-feed program"),
            "{}",
            r.error
        );
        assert_eq!(r.field.as_deref(), Some("feed"));
        let r = e(&|d| d.collaterals[0].feed = NATIVE_FEED.into());
        assert!(r.error.starts_with("Collateral 1: that feed prices XMR in LGO (native), not in USDL."), "{}", r.error);
        assert_eq!(
            e(&|d| d.collaterals[0].secure = "x".into()).error,
            "Collateral 1: ratios are percentages (for example 150)."
        );
        assert_eq!(
            e(&|d| d.collaterals[1].secure = "100".into()).error,
            "Collateral 2: the secure ratio is at least the liquidation ratio."
        );
        assert_eq!(
            e(&|d| {
                d.collaterals[1] = d.collaterals[0].clone();
            })
            .error,
            "A token is listed once."
        );
        assert_eq!(e(&|d| d.stake_in = "3".into()).error, "The stake is held in collateral 1 to 2.");
        assert_eq!(e(&|d| d.stake_in = "0".into()).error, "The stake is held in collateral 1 to 2.");
        assert_eq!(e(&|d| d.stake_in = "x".into()).error, "The stake is held in collateral 1 to 2.");
        assert_eq!(e(&|d| d.stake = "0".into()).error, "The stake is an amount of USDL above zero.");
        assert_eq!(e(&|d| d.stake = "1.0000001".into()).error, "The stake is an amount of USDL above zero.");
        assert_eq!(
            e(&|d| {
                d.params.insert("curator_fee_bps".into(), "x".into());
            })
            .error,
            "Curator fee: Not a percentage (up to 2 decimals, for example 0.25)."
        );
        assert_eq!(
            e(&|d| {
                d.params.remove("timelock");
            })
            .error,
            "Market timelock: Not a number of days."
        );
        let fee = e(&|d| {
            d.params.insert("curator_fee_bps".into(), "11".into());
        });
        assert!(fee.error.contains("at most the highest bond"), "{}", fee.error);
        // With only one collateral the range is "1".
        let r = e(&|d| {
            d.collaterals.truncate(1);
            d.stake_in = "2".into();
        });
        assert_eq!(r.error, "The stake is held in collateral 1.");
    }

    #[test]
    fn an_empty_collateral_row_after_the_first_is_skipped() {
        let mut d = draft();
        d.collaterals.insert(1, DraftCollateral::default());
        let p = open(&d).unwrap();
        let Instruction::OpenMarket { collaterals, .. } = ix(&p) else { panic!() };
        assert_eq!(collaterals.len(), 2);
        // Row numbers in errors are the form's.
        d.collaterals[2].secure = "x".into();
        assert_eq!(open(&d).unwrap_err().error, "Collateral 3: ratios are percentages (for example 150).");
    }

    #[test]
    fn a_market_is_not_opened_before_the_attestation_is_read() {
        let d = draft();
        let env = env_of(&fixture());
        for c in [Value::Null, json!({}), json!({ "program": "ab".repeat(32) })] {
            assert_eq!(
                open_market(&d, &env, &c).unwrap_err().error,
                "The attestation has not been read yet: its config is needed to open the market."
            );
        }
        // As `attestation_choice` answers it: the ids as lists of numbers.
        let real = serde_json::to_value(zxmr_core::AttestationChoice {
            program: [0xab; 32],
            config: [0xcd; 32],
            image_id: [0xef; 32],
            exposure_cap: Some(100_000_000_000_000),
        })
        .unwrap();
        assert!(real["config"].is_array());
        let a = choice_of(&real).unwrap();
        assert_eq!(
            (a.program, a.config, a.image_id, a.exposure_cap),
            ([0xab; 32], [0xcd; 32], [0xef; 32], Some(100_000_000_000_000))
        );
        // The draft's own problems come first, and `check` needs no attestation.
        assert!(check(&d, &env).is_ok());
        let mut bad = draft();
        bad.network = String::new();
        assert_eq!(
            open_market(&bad, &env, &Value::Null).unwrap_err().error,
            "The Monero network is Mainnet, Stagenet or Testnet."
        );
        let mut c = choice();
        c["exposure_cap"] = json!("lots");
        assert_eq!(open_market(&d, &env, &c).unwrap_err().error, "The exposure cap is an amount of XMR.");
    }

    #[test]
    fn a_draft_reads_from_json() {
        let d: OpenDraft = serde_json::from_value(json!({
            "program": "ab", "network": "Testnet", "stake": "5",
            "collaterals": [{ "token": "native", "feed": "cd", "secure": "150", "liq": "120" }],
            "params": { "timelock": "3" }
        }))
        .unwrap();
        assert_eq!(d.network, "Testnet");
        assert_eq!(d.collaterals[0].liq, "120");
        assert_eq!(d.params["timelock"], "3");
        assert_eq!(d.stake_in, "");
    }

    #[test]
    fn a_time_is_changed_in_the_unit_of_the_markets_value() {
        let f = fixture();
        let mut env = env_of(&f);
        let change = |f: &Value, env: &Env, key: &str, text: &str| {
            let p = plan_in(f, env, "param", json!({ "key": key, "text": text })).unwrap();
            let v: Value = serde_json::from_str(&p.instruction).unwrap();
            v["change"]["SetParams"][key].clone()
        };
        // The fixture's market has 3 days: the field is in days, on any network.
        assert_eq!(change(&f, &env, "timelock", "4"), 4 * 86_400_000);
        assert_eq!(
            plan_in(&f, &env, "param", json!({ "key": "timelock", "text": "x" })).unwrap_err().error,
            "Not a number of days."
        );
        for network in ["regtest", "testnet", "stagenet"] {
            env.network = network.to_owned();
            assert_eq!(change(&f, &env, "timelock", "4"), 4 * 86_400_000, "{network}");
        }
        // A market whose timelock is 10 minutes: the field is in minutes, and so is what is typed.
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["params"]["timelock"] = json!(600_000);
        // (a timelock must cover a redemption and its justification, which must cover the evidence)
        f["calls"]["records"]["market"][0]["params"]["min_confirmations"] = json!(1);
        f["calls"]["records"]["market"][0]["params"]["max_chain_lag"] = json!(0);
        f["calls"]["records"]["market"][0]["params"]["redemption_period"] = json!(300_000);
        f["calls"]["records"]["market"][0]["params"]["justification_period"] = json!(300_000);
        f["calls"]["records"]["market"][0]["pending"].as_object_mut().unwrap().remove("22");
        assert_eq!(change(&f, &env, "timelock", "30"), 30 * 60_000);
        assert_eq!(
            plan_in(&f, &env, "param", json!({ "key": "timelock", "text": "x" })).unwrap_err().error,
            "Not a number of minutes."
        );
        // An hour and more, in hours: 3 reads as 3 hours.
        f["calls"]["records"]["market"][0]["params"]["max_price_age"] = json!(1_800_000);
        assert_eq!(change(&f, &env, "max_price_age", "45"), 45 * 60_000);
        f["calls"]["records"]["market"][0]["params"]["max_price_age"] = json!(7_200_000);
        assert_eq!(change(&f, &env, "max_price_age", "3"), 3 * 3_600_000);
    }

    #[test]
    fn what_the_timelock_comes_to_is_said_without_an_expiry() {
        assert_eq!(
            timelock_path(600_000),
            "waits out the market's timelock (10 min), and can then be executed at any time until it is cancelled"
        );
        assert_eq!(
            timelock_path(259_200_000),
            "waits out the market's timelock (3 days), and can then be executed at any time until it is cancelled"
        );
    }
}
