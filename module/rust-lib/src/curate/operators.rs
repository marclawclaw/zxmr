//! The curator's list of a market's operators, grouped by where each stands, and what the curator may do
//! with each (`curate_view`'s `operatorList`).
//!
//! An operator registers a vault first, with its collateral locked; the curator then approves it, and the
//! approval waits out the market's timelock. So an operator is, in this order of its life:
//!
//! ```text
//! waiting     its vault is registered, collateral locked, and nothing approves its operator
//! proposed    an approval is on the timelock, not executable yet       (changes::State::Waiting)
//! ready       the timelock has passed, the approval can be executed     (changes::State::Due)
//! approved    the market holds its approval: its vault takes deposits up to the cap
//! leaving     approved or not, its vault winds down by the operator's notice   (Exit::Leaving)
//! removed     the curator removed it: its approval is gone, its vault winds down (Exit::Removed)
//! liquidated  its vault was liquidated (VaultStatus::Liquidated)
//! closed      its vault was closed and the collateral taken back (VaultStatus::Closed)
//! expired     an approval proposal passed its second timelock unexecuted and nothing else is left
//! ```
//!
//! The program has no "rejected" or "pending registration" state, and a proposal cannot be refused by the
//! operator; the curator's own `cancel_change` drops a proposal (an expired one too), `remove_operator`
//! removes at once, and `lower_cap` lowers a cap at once. An approval may be proposed before the operator
//! registers a vault (`execute` inserts it whatever the vaults are), so a row may have no vault yet.
//!
//! A proposal is executable from `executable_at` and until `executable_at + timelock`, both included
//! (`changes::pending`): before it, "proposed"; after it, "expired".
//!
//! Every sentence is for the page to show as it is; the page decides nothing. Each row lists only the actions
//! its operator can take now; what is not yet possible (an approval on the timelock) is said as the row's
//! status, with its time, and has no button.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::changes::{self, Pend, State};
use super::duties;
use super::fmt;
use super::health;
use super::model::{Change, Env, Market, Records, Status, Vault};
use super::waiting;
use crate::address;

/// Where an operator stands in a market.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Waiting,
    Proposed,
    Ready,
    Approved,
    Leaving,
    Removed,
    Liquidated,
    Closed,
    Expired,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Waiting => "waiting",
            Kind::Proposed => "proposed",
            Kind::Ready => "ready",
            Kind::Approved => "approved",
            Kind::Leaving => "leaving",
            Kind::Removed => "removed",
            Kind::Liquidated => "liquidated",
            Kind::Closed => "closed",
            Kind::Expired => "expired",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Waiting => "Waiting for approval",
            Kind::Proposed => "Approval proposed",
            Kind::Ready => "Ready to execute",
            Kind::Approved => "Approved",
            Kind::Leaving => "Leaving",
            Kind::Removed => "Removed",
            Kind::Liquidated => "Liquidated",
            Kind::Closed => "Closed",
            Kind::Expired => "Proposal expired",
        }
    }

    /// The group of the list it is in.
    pub fn group(self) -> &'static str {
        match self {
            Kind::Waiting => "waiting",
            Kind::Proposed => "proposed",
            Kind::Ready => "ready",
            Kind::Approved => "approved",
            Kind::Leaving | Kind::Removed | Kind::Liquidated | Kind::Closed | Kind::Expired => "ended",
        }
    }

    fn tone(self) -> &'static str {
        match self {
            Kind::Waiting | Kind::Proposed => "wait",
            Kind::Ready => "ok",
            Kind::Approved => "",
            Kind::Leaving | Kind::Removed => "wait",
            Kind::Liquidated => "bad",
            Kind::Closed | Kind::Expired => "info",
        }
    }
}

/// The groups, in the order the list shows them: key, title, what it holds (`{timelock}` is the market's).
const GROUPS: [(&str, &str, &str); 5] = [
    (
        "waiting",
        "Waiting for your approval",
        "These operators registered a vault and locked its collateral. A vault takes no deposit until you approve its operator.",
    ),
    (
        "proposed",
        "Approval proposed",
        "Waiting out the timelock ({timelock}). Once it has passed, the approval can be executed.",
    ),
    (
        "ready",
        "Ready to execute",
        "The timelock has passed. Nothing executes these by itself: press Execute on each before it expires, or it has to be proposed again.",
    ),
    ("approved", "Approved", "Their vaults take deposits, each up to its limit."),
    ("ended", "Leaving, removed, liquidated or expired", "Kept short: open one to see what can still be done."),
];

/// How many rows of the last group show before "Show all".
const ENDED_SHOWN: usize = 6;

const EMPTY: &str = "No operator has registered a vault in this market yet. Operators register from Operate; they appear here to approve.";
const EMPTY_HELP: &str =
    "You can also approve an account that has no vault yet: it then registers a vault when it wants to take deposits.";

/// What the list shows of one vault: what it owes, its ratio and what is due.
struct VaultInfo {
    next: health::Next,
    actions: duties::Actions,
    ratio: String,
    ratio_tone: &'static str,
    duties: String,
}

fn vault_info(records: &Records, v: &Vault, market: &Market, env: &Env) -> VaultInfo {
    let price = env.price_of(market, v.collateral_index);
    let ratio_tone = match market.collaterals.get(v.collateral_index) {
        Some(c) if v.below(c.spec.liquidation_ratio_bps, price.as_ref()) => "bad",
        Some(c) if v.below(c.spec.secure_ratio_bps, price.as_ref()) => "wait",
        _ => "",
    };
    let pend = records.redemptions.iter().filter(|r| r.vault == v.id && r.tag() == "Pending").count();
    let duties = if let Some(exit) = &v.exit {
        format!("Leaving, {} of notice left", fmt::duration(exit.deadline.saturating_sub(env.now)))
    } else if pend == 1 {
        "1 redemption pending".to_owned()
    } else if pend > 1 {
        format!("{pend} redemptions pending")
    } else if v.open_challenges > 0 {
        format!("{} spends challenged", v.open_challenges)
    } else {
        "All on time".to_owned()
    };
    VaultInfo {
        next: health::next_action(v, market, env),
        actions: duties::vault_actions(v, market, env),
        ratio: v.ratio(price.as_ref()).text(),
        ratio_tone,
        duties,
    }
}

/// What approving an operator sends as its cap, and how a row says it. Until the program's approval has no cap
/// of its own, the curator types none: it is what the vault's collateral covers at the secure ratio, in XMR
/// without a group separator, or the cap of the proposal that expired. `None` without either (no price).
struct Cover {
    cap: String,
    /// "Its collateral covers up to 8.89 XMR".
    text: String,
}

fn approval_cap(vault: Option<&Vault>, market: &Market, env: &Env, earlier: Option<u64>) -> Option<Cover> {
    if let Some(s) = vault.and_then(|v| waiting::secured(v, market, env)).filter(|s| *s > 0) {
        return Some(Cover {
            cap: fmt::xmr(s, 4).replace(',', ""),
            text: format!("Its collateral covers up to {} XMR", fmt::xmr(s, 2)),
        });
    }
    earlier.map(|c| Cover {
        cap: fmt::xmr(u128::from(c), 12).replace(',', ""),
        text: format!("It was proposed with a limit of {} XMR", fmt::xmr(u128::from(c), 4)),
    })
}

/// "in 7 min" for a time ahead, rounded up to the second so that a time not yet come never reads "in 0 s".
fn ahead(when: u64, now: u64) -> String {
    if when <= now {
        return fmt::relative(when, now);
    }
    format!("in {}", fmt::duration((when - now).div_ceil(1000) * 1000))
}

/// The most an approved operator's vault may owe, as a row says it: what its collateral covers at the secure
/// ratio, held to the approval's cap. When the program's approval has no cap of its own, this is what the
/// collateral covers, held to the market's own limit; this is the one place to change then.
fn effective_limit(vault: Option<&Vault>, approved_cap: u64, market: &Market, env: &Env) -> u64 {
    let covers = vault.and_then(|v| waiting::secured(v, market, env)).and_then(|c| u64::try_from(c).ok());
    covers.map_or(approved_cap, |c| c.min(approved_cap))
}

/// The list: `{ groups: [{ key, title, help, compact, shown, count, rows }], count, empty, emptyHelp }`, every
/// group listed (a page hides one with no rows), then a row as [`row`] describes it.
pub fn build(records: &Records, market: &Market, env: &Env) -> Value {
    let vaults = records.vaults_of(market.id);
    let list = changes::pending(market, env.now);

    let mut operators: BTreeSet<String> = market.approvals.keys().map(|k| fmt::hex(k)).collect();
    operators.extend(vaults.iter().map(|v| v.operator.clone()));
    for p in &list {
        if let Change::ApproveOperator { operator, .. } = p.change {
            operators.insert(fmt::hex(operator));
        }
    }

    let mut rows: Vec<(Kind, (i128, i128, i128), Value)> = vec![];
    for op in &operators {
        let mine: Vec<&Vault> = vaults.iter().copied().filter(|v| &v.operator == op).collect();
        let approves =
            |p: &&Pend| matches!(p.change, Change::ApproveOperator { operator, .. } if fmt::hex(operator) == *op);
        let live = list.iter().filter(|p| p.state != State::Expired).find(approves);
        let expired = list.iter().rfind(|p| p.state == State::Expired && approves(p));
        if let Some(r) = row(records, market, env, op, &mine, live, expired) {
            rows.push(r);
        }
    }

    let timelock = fmt::duration(market.params.timelock);
    let mut groups = vec![];
    let mut count = 0;
    for (key, title, help) in GROUPS {
        let mut mine: Vec<&(Kind, (i128, i128, i128), Value)> = rows.iter().filter(|r| r.0.group() == key).collect();
        mine.sort_by_key(|r| r.1);
        count += mine.len();
        groups.push(json!({
            "key": key,
            "title": title,
            "help": help.replace("{timelock}", &timelock),
            "compact": key == "ended",
            "shown": if key == "ended" { json!(ENDED_SHOWN) } else { Value::Null },
            "count": mine.len(),
            "rows": mine.iter().map(|r| r.2.clone()).collect::<Vec<_>>(),
        }));
    }
    json!({ "groups": groups, "count": count, "empty": EMPTY, "emptyHelp": EMPTY_HELP })
}

/// One operator's row, with the order it takes in its group (smaller first), or `None` when it has nothing
/// to show (no vault, no approval and no proposal: an operator the list cannot have found).
///
/// ```text
/// { "key": hex, "operator": hex,                 // the account: what the instructions name, never shown
///   "name": "dune" | "Account 3eHk", "known": true, "address": base58, "short": "7VDm7Y…oain",
///   "status": "waiting" | "proposed" | "ready" | "approved" | "leaving" | "removed" | "liquidated" | "closed" | "expired",
///   "statusLabel": "Approval proposed", "statusText": "Approval proposed · executable in 7 min · expires in 3 days 7 min",
///   "tone": "wait" | "ok" | "bad" | "info" | "",
///   "vault": 27 | null, "summary": "Vault 27 · 10,000 USDL collateral · Limit 150 XMR",
///   "change": 26 | null,                         // the approval on the timelock
///   "help": "…", "facts": [{ "label", "value", "copy"?: full }],
///   // only what it can do now, each one button with nothing to type; at most one is primary:
///   "actions": [{ "key", "label", "primary", "title", "intro", "action": curate_plan's, "args": {…} }] }
/// ```
fn row(
    records: &Records,
    market: &Market,
    env: &Env,
    op: &str,
    mine: &[&Vault],
    live: Option<&Pend>,
    expired: Option<&Pend>,
) -> Option<(Kind, (i128, i128, i128), Value)> {
    let now = env.now;
    let active = mine.iter().copied().rev().find(|v| v.is_active());
    let last = active.or_else(|| mine.iter().copied().next_back());
    let approval = market.approval_of(op);

    let kind = match (active, approval, live) {
        (Some(v), _, _) if v.exit.as_ref().is_some_and(|e| e.kind == "Removed") => Kind::Removed,
        (Some(v), _, _) if v.exit.is_some() => Kind::Leaving,
        (_, Some(_), _) => Kind::Approved,
        (_, None, Some(p)) if p.state == State::Due => Kind::Ready,
        (_, None, Some(_)) => Kind::Proposed,
        (Some(_), None, None) => Kind::Waiting,
        (None, None, None) => match last.map(|v| &v.status) {
            Some(Status::Liquidated(_)) => Kind::Liquidated,
            Some(_) => Kind::Closed,
            None if expired.is_some() => Kind::Expired,
            None => return None,
        },
    };

    let name = env.display_name(op);
    let proposed_cap = |p: &Pend| match p.change {
        Change::ApproveOperator { cap, .. } => Some(*cap),
        _ => None,
    };
    let cap_xmr = |cap: u64| format!("{} XMR", fmt::xmr(u128::from(cap), 4));
    let meta =
        last.and_then(|v| market.collaterals.get(v.collateral_index)).and_then(|c| env.token_meta(&c.spec.token));
    let info = active.map(|v| vault_info(records, v, market, env));

    // ── Its time on the timelock, in words ──
    let timing = |p: &Pend| match p.state {
        State::Waiting => format!("executable {} · expires {}", ahead(p.executable_at, now), ahead(p.expires_at, now)),
        State::Due => format!("executable now · expires {}", ahead(p.expires_at, now)),
        State::Expired => format!("expired {}", fmt::relative(p.expires_at, now)),
    };

    // ── The status line ──
    let mut status_text = match kind {
        Kind::Waiting => match expired {
            Some(p) => format!("Waiting for approval · the last proposal {}", timing(p)),
            None => "Waiting for approval".to_owned(),
        },
        Kind::Proposed | Kind::Ready => {
            let p = live.expect("a proposed row has its proposal");
            format!("{} · {}", if kind == Kind::Ready { "Ready to execute" } else { "Approval proposed" }, timing(p))
        }
        Kind::Approved => match (live, &info) {
            (Some(p), _) => {
                format!("Approved · limit change to {} proposed: {}", cap_xmr(proposed_cap(p).unwrap_or(0)), timing(p))
            }
            (None, Some(i)) if i.next.tone == "bad" || i.next.tone == "wait" => format!("Approved · {}", i.next.text),
            (None, None) if last.is_some() => {
                format!("Approved · its last vault is {}", last.map_or("", |v| v.status.name()).to_lowercase())
            }
            (None, None) => "Approved · no vault yet: it registers one itself".to_owned(),
            _ => "Approved".to_owned(),
        },
        Kind::Leaving | Kind::Removed => {
            let e = active.and_then(|v| v.exit.as_ref()).expect("a winding row has its exit");
            let left = if e.deadline > now {
                format!("{} of notice left", fmt::duration(e.deadline - now))
            } else {
                "its deadline has passed".to_owned()
            };
            format!("{}: {left}", kind.label())
        }
        Kind::Liquidated => "Its vault was liquidated".to_owned(),
        Kind::Closed => "Its vault is closed".to_owned(),
        Kind::Expired => format!(
            "The proposal {}: it can no longer be executed",
            timing(expired.expect("an expired row has its proposal"))
        ),
    };
    if kind == Kind::Waiting && live.is_none() && expired.is_none() {
        status_text = "Waiting for your approval".to_owned();
    }
    if kind == Kind::Waiting && approval_cap(active, market, env, None).is_none() {
        status_text.push_str(
            " · no price yet for its collateral: how much it covers is not known, so it cannot be approved yet",
        );
    }
    let tone = match (kind, &info) {
        (Kind::Approved, Some(i)) if i.ratio_tone == "bad" || i.next.tone == "bad" => "bad",
        (Kind::Approved, Some(i)) if i.ratio_tone == "wait" || i.next.tone == "wait" => "wait",
        (Kind::Approved, None) if live.is_some() => "wait",
        _ => kind.tone(),
    };

    // ── What a row says of its vault ──
    let collateral = last.map(|v| fmt::units(v.collateral, meta.as_ref()));
    let mut parts: Vec<String> = vec![match last {
        Some(v) => format!("Vault {}", v.id),
        None => "No vault yet".to_owned(),
    }];
    if let (Some(v), Some(c)) = (last, &collateral) {
        if v.is_active() {
            parts.push(format!("{c} collateral"));
        }
    }
    match (approval, live) {
        (Some(a), _) => parts.push(format!("Limit {}", cap_xmr(effective_limit(active, a.cap, market, env)))),
        (None, Some(p)) => parts.push(format!("Proposed limit {}", cap_xmr(proposed_cap(p).unwrap_or(0)))),
        _ => {}
    }
    if let (Some(_), Some(v)) = (approval, active) {
        parts.push(format!("Owes {} XMR", fmt::xmr(v.owed(), 2)));
    }
    if let (Kind::Waiting | Kind::Expired, Some(c)) =
        (kind, approval_cap(active, market, env, expired.and_then(proposed_cap)))
    {
        parts.push(c.text);
    }

    // ── The facts and the help of its panel ──
    let address = address::account_address(op);
    let mut facts: Vec<Value> = vec![json!({ "label": "Account", "value": address, "copy": address })];
    if let Some(v) = last {
        facts.push(json!({ "label": "Vault", "value": format!("{} ({})", v.id, v.status.name().to_lowercase()) }));
        if v.is_active() {
            let worth = waiting::worth(v, market, env).map_or_else(
                || "no price yet: its worth is not known".to_owned(),
                |w| format!("about {} XMR at the price", fmt::xmr(w, 2)),
            );
            facts.push(json!({ "label": "Collateral", "value": format!("{} · {worth}", fmt::units(v.collateral, meta.as_ref())) }));
            let reserve = waiting::reserve_text(v);
            if !reserve.is_empty() {
                facts.push(json!({ "label": "Reserve", "value": fmt::short(&reserve, 8), "copy": reserve }));
            }
            facts.push(json!({ "label": "Deposit terms", "value": waiting::terms_text(v) }));
        }
    }
    if let Some(a) = approval {
        let limit = effective_limit(active, a.cap, market, env);
        facts.push(json!({ "label": "Limit", "value": format!("{} (what its collateral covers, up to what the market allows)", cap_xmr(limit)) }));
    }
    if let Some(v) = active.filter(|_| approval.is_some() || kind == Kind::Leaving) {
        facts.push(json!({ "label": "Owes", "value": format!("{} XMR", fmt::xmr(v.owed(), 4)) }));
    }
    if let Some(i) = &info {
        facts.push(json!({ "label": "Ratio", "value": i.ratio }));
        facts.push(json!({ "label": "Duties", "value": i.duties }));
        if i.next.text != "Nothing due" {
            facts.push(json!({ "label": "Next duty", "value": i.next.text }));
        }
    }
    if let Some(e) = active.and_then(|v| v.exit.as_ref()) {
        facts.push(json!({ "label": "Deadline", "value": fmt::when_within(e.deadline, now) }));
    }
    for (what, p) in [("Proposal", live), ("Last proposal", expired.filter(|_| live.is_none()))] {
        if let Some(p) = p {
            facts.push(json!({ "label": what, "value": format!("change #{}, limit {}", p.id, cap_xmr(proposed_cap(p).unwrap_or(0))) }));
            facts.push(json!({ "label": "Executable from", "value": fmt::when_within(p.executable_at, now) }));
            facts.push(json!({ "label": "Expires", "value": fmt::when_within(p.expires_at, now) }));
        }
    }

    let timelock = fmt::duration(market.params.timelock);
    let help = match kind {
        Kind::Waiting => format!("It registered a vault and locked its collateral. The vault takes no deposit until you approve it. Approving waits out the market's timelock ({timelock}); the operator may still close its vault and take its collateral back until then."),
        Kind::Proposed => {
            let p = live.expect("a proposed row has its proposal");
            format!("You proposed this approval. It waits out the timelock ({timelock}). Nothing executes it by itself: come back and press Execute from {}, and before {}. An approval that expires has to be proposed again. You may cancel it until then.", fmt::when_text(p.executable_at), fmt::when_text(p.expires_at))
        }
        Kind::Ready => "The timelock has passed. Nothing executes the approval by itself: press Execute before it expires (below), then the vault takes deposits up to the limit. If it expires, propose the approval again.".to_owned(),
        Kind::Approved => "Its vault takes deposits up to its limit. Lowering the limit, and removing the operator, apply at once.".to_owned(),
        Kind::Leaving => "The operator announced it is leaving: its vault takes no new deposits and must owe nothing by its deadline, or it is liquidated.".to_owned(),
        Kind::Removed => "You removed this operator: its approval is gone, its vault takes no new deposits and must owe nothing by its deadline, or it is liquidated.".to_owned(),
        Kind::Liquidated => "Its vault was liquidated: nothing is left to do for it. To take deposits again it needs a new approval.".to_owned(),
        Kind::Closed => "The operator closed its vault and took its collateral back. It may register another; that vault then waits here for your approval.".to_owned(),
        Kind::Expired => "An approval proposed for it was not executed before it expired. Propose it again to approve it.".to_owned(),
    };

    // What approving it would send, for a row that is approved from here.
    let covers = match kind {
        Kind::Waiting | Kind::Expired => approval_cap(active, market, env, expired.and_then(proposed_cap)),
        _ => None,
    };

    // ── Its actions: only those it can take now ──
    let mut actions: Vec<Value> = vec![];
    let act = |key: &str, label: &str, title: String, intro: String, action: &str, args: Value| {
        json!({ "key": key, "label": label, "primary": false, "title": title, "intro": intro,
                "action": action, "args": args })
    };
    let operator_arg = json!({ "operator": op });

    // Approving an operator whose vault waits (or whose proposal expired): one button, no input; the cap is
    // [`approval_cap`]'s. Nothing is offered while there is none.
    if matches!(kind, Kind::Waiting | Kind::Expired) {
        if let Some(c) = &covers {
            let mut args = operator_arg.clone();
            args["cap"] = json!(c.cap);
            actions.push(act(
                "approve",
                if kind == Kind::Waiting { "Approve" } else { "Approve again" },
                format!("Approve {name}"),
                format!("The approval waits out the market's timelock ({timelock}); then you press Execute (anyone may, nothing does it by itself), and the vault takes deposits up to the limit. If you do not before it expires, it is proposed again. {}", c.text),
                "approve",
                args,
            ));
        }
    }
    // Its proposal on the timelock: execute it once it can be, or cancel it.
    let (execute_label, cancel_label, what) = if approval.is_some() {
        ("Execute the limit change", "Cancel the limit change", "limit change")
    } else {
        ("Execute the approval", "Cancel the proposal", "approval")
    };
    if let Some(p) = live {
        if p.state == State::Due {
            actions.push(act(
                "execute",
                execute_label,
                format!("Execute the {what} of {name}"),
                format!("Anyone may execute it, until {}. Nothing does it by itself: after that it has to be proposed again.", fmt::when_text(p.expires_at)),
                "execute",
                json!({ "id": p.id }),
            ));
        }
        actions.push(act(
            "cancel",
            cancel_label,
            format!("Cancel the {what} of {name}"),
            "It is dropped and never takes effect. You may propose it again.".to_owned(),
            "cancel",
            json!({ "id": p.id }),
        ));
    }
    // Removing applies at once. (No limit is changed from here: an approval is yes or no.)
    if matches!(kind, Kind::Approved | Kind::Leaving) {
        actions.push(act(
            "remove",
            "Remove",
            format!("Remove {name}"),
            "Removing applies at once: its approval goes and its vault winds down. It never takes XMR from the operator's reserve.".to_owned(),
            "remove",
            operator_arg.clone(),
        ));
    }
    // The vault's duties, those the rules allow now: anyone may do them, and your node does when they are due.
    if let (Some(v), Some(i)) = (active, &info) {
        let a = &i.actions;
        let mut duty = |key: &str, label: &str, reason: &str, what: &str| {
            if reason.is_empty() {
                actions.push(act(
                    key,
                    label,
                    format!("{what} {name}, vault {}", v.id),
                    String::new(),
                    key,
                    json!({ "vault": v.id }),
                ));
            }
        };
        duty("flag", "Flag", &a.flag, "Flag");
        duty("liquidate", "Liquidate", &a.liquidate, "Liquidate");
        if v.exit.is_some() {
            duty("liquidate_exited", "Liquidate at exit", &a.liquidate_exited, "Liquidate at its exit deadline:");
            duty("settle_exit", "Settle", &a.settle_exit, "Settle");
        }
    }
    // One primary action, the same everywhere: the first of these the row has.
    if let Some(a) = ["approve", "execute", "flag", "liquidate", "liquidate_exited", "settle_exit"]
        .into_iter()
        .find_map(|k| actions.iter().position(|a| a["key"] == k))
    {
        actions[a]["primary"] = json!(true);
    }

    let sort = match kind {
        Kind::Waiting => {
            let worth = last.and_then(|v| waiting::worth(v, market, env));
            let big = |x: u128| i128::try_from(x).unwrap_or(i128::MAX);
            (
                worth.map_or(i128::MAX, |w| -big(w)),
                -last.map_or(0, |v| big(v.collateral)),
                last.map_or(0, |v| i128::from(v.id)),
            )
        }
        Kind::Proposed | Kind::Ready => {
            let p = live.expect("proposal");
            (i128::from(p.executable_at), i128::from(p.id), 0)
        }
        Kind::Approved => (-approval.map_or(0, |a| i128::from(a.cap)), last.map_or(0, |v| i128::from(v.id)), 0),
        // Still winding down first, the soonest deadline first; then what ended, the newest vault first.
        Kind::Leaving | Kind::Removed => {
            (0, active.and_then(|v| v.exit.as_ref()).map_or(0, |e| i128::from(e.deadline)), 0)
        }
        Kind::Liquidated | Kind::Closed | Kind::Expired => {
            (1, -last.map_or(0, |v| i128::from(v.id)), -expired.map_or(0, |p| i128::from(p.executable_at)))
        }
    };

    let known = env.knows(op);
    Some((
        kind,
        sort,
        json!({
            "key": op,
            "operator": op,
            "name": name,
            "known": known,
            "address": address,
            "short": address::account_short(op),
            "status": kind.key(),
            "statusLabel": kind.label(),
            "statusText": status_text,
            "tone": tone,
            "vault": last.map(|v| v.id),
            "summary": parts.join(" · "),
            "change": live.map(|p| p.id),
            "help": help,
            "facts": facts,
            "actions": actions,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};

    const DUNE: &str = "33b926d26a226e8b7198984715c47fb4479a288d6516acc72359bdd28650d46c";
    const REED: &str = "42ba71c77bea2bee92a84110f60fd4b5dd8a7b804c668b8587b92ace831252f4";
    const QUARRY: &str = "0ebf0451b85b7df378e8a549ec48882842459fdbcfa5b879c33223ed086abadc";
    const NORTH: &str = "7651e4f57f6869dae92fde78f91136495509e5af7d8572bee19de81b2a7472ba";
    const MESA: &str = "73e29454bd930074942b1784b43dc4a57a669751871b38c92f2c7293e06a9720";
    const NOW: u64 = 1_797_069_600_000;

    fn list_of(f: &Value) -> Value {
        let (r, env) = (records_of(f), env_of(f));
        build(&r, r.market(1).unwrap(), &env)
    }

    fn group<'a>(l: &'a Value, key: &str) -> &'a Vec<Value> {
        l["groups"].as_array().unwrap().iter().find(|g| g["key"] == key).unwrap()["rows"].as_array().unwrap()
    }

    fn ops(rows: &[Value]) -> Vec<&str> {
        rows.iter().map(|r| r["operator"].as_str().unwrap()).collect()
    }

    fn row_of<'a>(l: &'a Value, op: &str) -> &'a Value {
        l["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["rows"].as_array().unwrap())
            .find(|r| r["operator"] == op)
            .unwrap_or_else(|| panic!("no row for {op}"))
    }

    fn action<'a>(row: &'a Value, key: &str) -> &'a Value {
        row["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["key"] == key)
            .unwrap_or_else(|| panic!("no {key} in {row}"))
    }

    fn keys(row: &Value) -> Vec<&str> {
        row["actions"].as_array().unwrap().iter().map(|a| a["key"].as_str().unwrap()).collect()
    }

    fn primaries(row: &Value) -> Vec<&str> {
        row["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["primary"] == true)
            .map(|a| a["key"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn the_groups_of_the_demo_market() {
        let l = list_of(&fixture());
        let titles: Vec<&str> = l["groups"].as_array().unwrap().iter().map(|g| g["title"].as_str().unwrap()).collect();
        assert_eq!(
            titles,
            [
                "Waiting for your approval",
                "Approval proposed",
                "Ready to execute",
                "Approved",
                "Leaving, removed, liquidated or expired"
            ]
        );
        // reed registered a vault and nothing proposes its approval; dune's is executable (change 26);
        // quarry-2's, for an account with no vault yet, waits out the timelock (change 23).
        assert_eq!(ops(group(&l, "waiting")), [REED]);
        assert_eq!(ops(group(&l, "ready")), [DUNE]);
        assert_eq!(ops(group(&l, "proposed")), [QUARRY]);
        // Five are approved; mesa is leaving, so it is in the last group, not here.
        assert_eq!(group(&l, "approved").len(), 4);
        assert!(ops(group(&l, "approved")).contains(&NORTH));
        assert!(!ops(group(&l, "approved")).contains(&MESA));
        assert_eq!(ops(group(&l, "ended")), [MESA]);
        assert_eq!(l["count"], 8);
        assert_eq!(row_of(&l, MESA)["status"], "leaving");
    }

    #[test]
    fn a_row_says_who_where_and_when() {
        let l = list_of(&fixture());
        let dune = row_of(&l, DUNE);
        assert_eq!((dune["name"].as_str(), dune["known"].as_bool()), (Some("dune"), Some(true)));
        assert_eq!(dune["short"], address::account_short(DUNE));
        assert_eq!(dune["address"], address::account_address(DUNE));
        assert_eq!(dune["vault"], 27);
        assert_eq!(dune["change"], 26);
        assert_eq!(dune["status"], "ready");
        // Executable since 10 min; it expires a timelock (3 days) after that.
        assert_eq!(dune["statusText"], "Ready to execute · executable now · expires in 2 days 23 h");
        assert_eq!(dune["summary"], "Vault 27 · 10,000 USDL collateral · Proposed limit 150 XMR");
        // An account with no vault yet: the change is executable in 2 days (the fixture: 2026-12-14 10:00).
        let quarry = row_of(&l, QUARRY);
        assert_eq!(quarry["vault"], Value::Null);
        assert_eq!(quarry["statusText"], "Approval proposed · executable in 2 days · expires in 5 days");
        assert_eq!(quarry["summary"], "No vault yet · Proposed limit 200 XMR");
        let reed = row_of(&l, REED);
        assert_eq!(reed["statusText"], "Waiting for your approval");
        assert!(reed["summary"]
            .as_str()
            .unwrap()
            .starts_with("Vault 28 · 3,000 LGO collateral · Its collateral covers up to "));
        // No hexadecimal in what a person reads: not the account, not its short form.
        for r in l["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap()) {
            let all = serde_json::to_string(&json!([
                r["name"],
                r["short"],
                r["statusText"],
                r["summary"],
                r["help"],
                r["facts"]
            ]))
            .unwrap();
            assert!(!all.contains(&r["operator"].as_str().unwrap()[..8]), "{all}");
            assert!(!all.contains("hexadecimal"), "{all}");
        }
    }

    #[test]
    fn an_account_with_no_name_is_account_and_four_characters() {
        let mut f = fixture();
        f["extras"]["names"].as_object_mut().unwrap().remove(REED);
        let l = list_of(&f);
        let reed = row_of(&l, REED);
        let address = address::account_address(REED);
        assert_eq!(reed["name"], format!("Account {}", &address[..4]));
        assert_eq!(reed["known"], false);
    }

    #[test]
    fn a_waiting_operator_is_approved_with_one_button_and_no_input() {
        let mut f = fixture();
        // Nothing proposes dune's approval now: both vaults wait; 10,000 USDL is worth more than 3,000 LGO.
        f["calls"]["records"]["market"][0]["pending"].as_object_mut().unwrap().remove("26");
        let l = list_of(&f);
        assert_eq!(ops(group(&l, "waiting")), [DUNE, REED]);
        let dune = row_of(&l, DUNE);
        // Only the step it is at: approving. Executing is not listed, however greyed.
        assert_eq!(keys(dune), ["approve"]);
        assert_eq!(primaries(dune), ["approve"]);
        let approve = action(dune, "approve");
        assert_eq!(approve["action"], "approve");
        assert!(approve.get("field").is_none(), "nothing is typed");
        // The cap it sends is what its collateral covers, said in the row.
        let cap = approve["args"]["cap"].as_str().unwrap();
        assert!(cap.parse::<f64>().unwrap() > 0.0 && !cap.contains(','), "{cap}");
        assert_eq!(approve["args"]["operator"], DUNE);
        let text = dune["summary"].as_str().unwrap();
        assert!(text.contains("Its collateral covers up to "), "{text}");
        assert!(approve["intro"].as_str().unwrap().contains("Its collateral covers up to "));
        assert!(!dune["facts"].to_string().contains(&DUNE[..8]));
    }

    #[test]
    fn a_waiting_vault_with_no_price_cannot_be_approved_yet_and_says_so() {
        let mut f = fixture();
        f["calls"]["oracle_status"]["feeds"][1]["price"] = Value::Null;
        let r = records_of(&f);
        let mut env = env_of(&f);
        env.oracle.as_mut().unwrap().feeds.retain(|x| x.quote != fmt::NATIVE_TOKEN);
        let l = build(&r, r.market(1).unwrap(), &env);
        let reed = row_of(&l, REED);
        assert!(keys(reed).is_empty());
        assert!(reed["statusText"].as_str().unwrap().contains("no price yet for its collateral"));
    }

    #[test]
    fn a_proposed_approval_shows_when_and_offers_only_cancel() {
        let l = list_of(&fixture());
        let quarry = row_of(&l, QUARRY);
        // Executing is not possible yet: the row says when, with no button for it.
        assert_eq!(keys(quarry), ["cancel"]);
        assert!(primaries(quarry).is_empty());
        assert_eq!(action(quarry, "cancel")["action"], "cancel");
        assert_eq!(action(quarry, "cancel")["args"], json!({ "id": 23 }));
        let facts = quarry["facts"].to_string();
        assert!(facts.contains("Executable from") && facts.contains("Expires"), "{facts}");
        assert!(facts.contains("2026-12-14 10:00 UTC"), "{facts}");
    }

    #[test]
    fn a_ready_approval_is_executed_first() {
        let l = list_of(&fixture());
        let dune = row_of(&l, DUNE);
        assert_eq!(keys(dune), ["execute", "cancel"]);
        assert_eq!(primaries(dune), ["execute"]);
        assert_eq!(action(dune, "execute")["args"], json!({ "id": 26 }));
    }

    /// The edges of the timelock: executable from `executable_at`, and until `executable_at + timelock`.
    #[test]
    fn the_timelock_edges() {
        let timelock = 259_200_000u64;
        let at = |pending_at: u64, now: u64| {
            let mut f = fixture();
            f["calls"]["records"]["market"][0]["pending"]["26"]["executable_at"] = pending_at.into();
            f["now"] = now.into();
            list_of(&f)
        };
        let status = |l: &Value| row_of(l, DUNE)["status"].as_str().unwrap().to_owned();
        let executable = 1_800_000_000_000u64;
        // One millisecond before: proposed; it cannot be executed, and no button says so.
        let l = at(executable, executable - 1);
        assert_eq!(status(&l), "proposed");
        assert_eq!(keys(row_of(&l, DUNE)), ["cancel"]);
        assert!(row_of(&l, DUNE)["statusText"].as_str().unwrap().contains("executable in 1 s"));
        // At it, and a moment after: ready.
        for now in [executable, executable + 1] {
            let l = at(executable, now);
            assert_eq!(status(&l), "ready", "{now}");
            assert_eq!(keys(row_of(&l, DUNE)), ["execute", "cancel"]);
        }
        // At the last moment it can be executed: still ready, and it says it expires now.
        let l = at(executable, executable + timelock);
        assert_eq!(status(&l), "ready");
        assert!(row_of(&l, DUNE)["statusText"].as_str().unwrap().ends_with("expires in 0 s"));
        assert_eq!(keys(row_of(&l, DUNE)), ["execute", "cancel"]);
        // One millisecond later: expired. Nothing can execute it; its vault waits for a new approval.
        let l = at(executable, executable + timelock + 1);
        let dune = row_of(&l, DUNE);
        assert_eq!(dune["status"], "waiting");
        assert_eq!(dune["change"], Value::Null);
        assert!(dune["statusText"]
            .as_str()
            .unwrap()
            .starts_with("Waiting for approval · the last proposal expired 0 s ago"));
        assert_eq!(keys(dune), ["approve"]);
    }

    #[test]
    fn a_proposal_that_expired_for_an_account_with_no_vault_is_in_the_last_group() {
        let mut f = fixture();
        f["now"] = (1_797_242_400_000u64 + 259_200_000 + 60_000).into();
        let l = list_of(&f);
        let quarry = row_of(&l, QUARRY);
        assert_eq!(quarry["status"], "expired");
        assert!(ops(group(&l, "ended")).contains(&QUARRY));
        assert!(quarry["statusText"].as_str().unwrap().starts_with("The proposal expired 1 min ago"));
        // Approving it again is offered, with the cap it had, as text.
        assert_eq!(keys(quarry), ["approve"]);
        assert_eq!(action(quarry, "approve")["args"]["cap"], "200");
        assert!(quarry["summary"].as_str().unwrap().ends_with("It was proposed with a limit of 200 XMR"));
    }

    #[test]
    fn an_approved_operator_is_removed_and_a_duty_shows_only_when_due() {
        let l = list_of(&fixture());
        let north = row_of(&l, NORTH);
        assert_eq!(north["status"], "approved");
        assert_eq!(north["summary"], "Vault 4 · 120,400 USDL collateral · Limit 484.1174 XMR · Owes 412.2 XMR");
        // Nothing is wrong with it: no duty is listed (none is possible), and none is primary.
        assert_eq!(keys(north), ["remove"]);
        assert!(primaries(north).is_empty());
        assert_eq!(action(north, "remove")["action"], "remove");
        // There is no action to change a limit: it is shown, as text.
        assert!(!keys(north).contains(&"limit"));
        assert!(north["facts"].to_string().contains("176%"));
        assert_eq!(north["tone"], "");
    }

    #[test]
    fn an_approved_operator_below_its_ratio_is_flagged_first() {
        let mut f = fixture();
        f["calls"]["records"]["vault"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == 4).unwrap()
            ["collateral"] = "70000000000".into();
        let l = list_of(&f);
        let north = row_of(&l, NORTH);
        assert_eq!(north["tone"], "bad");
        assert!(north["statusText"].as_str().unwrap().starts_with("Approved · Flag under-collateralised · due now"));
        assert_eq!(keys(north), ["remove", "flag"]);
        assert_eq!(primaries(north), ["flag"]);
    }

    #[test]
    fn a_limit_change_on_the_timelock_is_said_on_the_approved_row() {
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["pending"]["29"] = json!({
            "change": { "ApproveOperator": { "operator": NORTH, "cap": 700_000_000_000_000u64 } },
            "executable_at": NOW + 7 * 60_000
        });
        let l = list_of(&f);
        let north = row_of(&l, NORTH);
        assert_eq!(north["status"], "approved");
        assert!(north["statusText"]
            .as_str()
            .unwrap()
            .starts_with("Approved · limit change to 700 XMR proposed: executable in 7 min"));
        // Not executable yet: only its cancelling is offered.
        assert_eq!(keys(north), ["cancel", "remove"]);
        assert_eq!(action(north, "cancel")["label"], "Cancel the limit change");
    }

    #[test]
    fn a_leaving_operator_winds_down_and_only_what_is_possible_is_offered() {
        let l = list_of(&fixture());
        let mesa = row_of(&l, MESA);
        assert_eq!(mesa["status"], "leaving");
        assert!(mesa["statusText"].as_str().unwrap().starts_with("Leaving: 9 days"), "{}", mesa["statusText"]);
        assert_eq!(keys(mesa), ["remove"]);
    }

    #[test]
    fn a_removed_operator_has_nothing_to_remove_or_limit() {
        let mut f = fixture();
        let m = &mut f["calls"]["records"]["market"][0];
        m["approvals"].as_object_mut().unwrap().remove(MESA);
        for v in f["calls"]["records"]["vault"].as_array_mut().unwrap() {
            if v["id"] == 12 {
                v["exit"]["kind"] = "Removed".into();
            }
        }
        let l = list_of(&f);
        let mesa = row_of(&l, MESA);
        assert_eq!(mesa["status"], "removed");
        assert!(mesa["statusText"].as_str().unwrap().starts_with("Removed: 9 days"));
        assert!(keys(mesa).is_empty());
    }

    #[test]
    fn a_closed_or_liquidated_vault_has_a_status_and_no_button() {
        let mut f = fixture();
        let m = &mut f["calls"]["records"]["market"][0];
        m["pending"].as_object_mut().unwrap().remove("26");
        for v in f["calls"]["records"]["vault"].as_array_mut().unwrap() {
            if v["id"] == 27 {
                v["status"] = "Closed".into();
            }
            if v["id"] == 28 {
                v["status"] = json!({ "Liquidated": { "at": NOW } });
            }
        }
        let l = list_of(&f);
        let (dune, reed) = (row_of(&l, DUNE), row_of(&l, REED));
        assert_eq!((dune["status"].as_str(), reed["status"].as_str()), (Some("closed"), Some("liquidated")));
        assert!(keys(dune).is_empty() && keys(reed).is_empty());
        assert_eq!(dune["statusText"], "Its vault is closed");
        assert_eq!(reed["tone"], "bad");
        // The newest vault first.
        assert_eq!(&ops(group(&l, "ended"))[1..], [REED, DUNE]);
        assert!(group(&l, "waiting").is_empty());
    }

    #[test]
    fn every_row_has_at_most_one_primary_and_the_same_action_looks_the_same() {
        let mut f = fixture();
        f["calls"]["records"]["market"][0]["pending"].as_object_mut().unwrap().remove("26");
        let l = list_of(&f);
        for r in l["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap()) {
            assert!(primaries(r).len() <= 1, "{r}");
            assert!(
                r["actions"].as_array().unwrap().iter().all(|a| a.get("reason").is_none()),
                "no greyed action in a row"
            );
        }
        assert_eq!(primaries(row_of(&l, DUNE)), ["approve"]);
        assert_eq!(primaries(row_of(&l, REED)), ["approve"]);
    }

    #[test]
    fn a_market_with_no_operators_is_empty() {
        let mut f = fixture();
        let m = &mut f["calls"]["records"]["market"][0];
        m["approvals"] = json!({});
        m["pending"] = json!({});
        f["calls"]["records"]["vault"].as_array_mut().unwrap().retain(|v| v["market"] != 1);
        let l = list_of(&f);
        assert_eq!(l["count"], 0);
        assert_eq!(
            l["empty"],
            "No operator has registered a vault in this market yet. Operators register from Operate; they appear here to approve."
        );
        assert!(l["groups"].as_array().unwrap().iter().all(|g| g["count"] == 0));
    }

    #[test]
    fn only_the_last_group_is_compact_and_limited() {
        let l = list_of(&fixture());
        let g = l["groups"].as_array().unwrap();
        assert_eq!(
            g.iter().map(|g| g["compact"].as_bool().unwrap()).collect::<Vec<_>>(),
            [false, false, false, false, true]
        );
        assert_eq!(g[4]["shown"], 6);
        assert_eq!(g[0]["shown"], Value::Null);
    }
}
