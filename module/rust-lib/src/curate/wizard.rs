//! The Open a market wizard's rules: each step's problems, what the draft
//! comes to in words (the feed's line, the stake at the feed's price, the
//! rules in a summary) and, once asked, the plan that opens the
//! market. Stateless: the view keeps the draft and sends it with each call.
//!
//! There is no exposure cap in the wizard: a market opens with none
//! (`exposure_cap: None` in the attestation's choice). The cap is a property of
//! the attestation's security, which other markets relying on it could use up,
//! so a curator does not set it for one market; it will be designed at the
//! attestation's level.
//!
//! Conversions at a feed's price are exact (`u128`, [`mul_div`]); the view's
//! doubles are gone. Where the wording rounds, it rounds half up on the exact
//! value, as `toFixed` does on a double's exact value, so the texts are the
//! ones the view always showed for ordinary amounts. They differ from the old
//! ones only by a last digit when a double had already lost it (an amount
//! above 2^53 base units), and below 0.000001 of a token, where the old text
//! switched to exponent notation (`1.23e-7`) and this writes the digits.

use std::collections::BTreeMap;

use monero_lightclient::wide::mul_div;
use serde_json::{json, Map, Value};

use super::attestations::{self, Att, Mode, Relayed};
use super::fmt;
use super::model::{Env, Records, TokenMeta};
use super::params;
use super::plans::{self, DraftCollateral, OpenDraft};

/// What a step of the wizard asks, in the order the wizard goes through them:
/// `(kind, params step id, extra)`. `kind`: "collaterals" (each collateral, its
/// feed, the stake's token and the attestation), "ratios" (each collateral's
/// ratios and least collateral) or "params" (a [`params::STEPS`] step, `id`);
/// `extra`: what else the step asks, "stake" (the first-loss stake).
pub const SEQUENCE: [(&str, &str, &str); 8] = [
    ("collaterals", "", ""),
    ("params", "fees", ""),
    ("ratios", "", ""),
    ("params", "bonds", "stake"),
    ("params", "penalties", ""),
    ("params", "amounts", ""),
    ("params", "periods", ""),
    ("params", "confirmations", ""),
];

const COLLATERALS: (&str, &str) = (
    "Collaterals",
    "You become the curator. Choose what the market takes as collateral, the feed that prices each collateral, and the attestation it trusts. Your entries are kept until you open the market or discard the draft.",
);
const RATIOS: (&str, &str) = (
    "Collateral ratios",
    "Each collateral's ratios and the least collateral of a vault, prefilled; they are fixed for a listing, the least collateral can be changed later, on the market timelock.",
);

/// The step's name, what it says of itself and its parameters (`items`).
fn step_def(i: usize, net: params::Net) -> Value {
    let (kind, id, extra) = SEQUENCE[i];
    let steps = params::steps_meta(net);
    let step = steps.iter().find(|s| s["id"] == id);
    let (name, intro) = match (kind, step) {
        ("collaterals", _) => (COLLATERALS.0, COLLATERALS.1),
        ("ratios", _) => (RATIOS.0, RATIOS.1),
        (_, Some(s)) => (s["name"].as_str().unwrap_or(""), s["intro"].as_str().unwrap_or("")),
        _ => ("", ""),
    };
    json!({
        "name": name,
        "intro": intro,
        "kind": kind,
        "extra": extra,
        "id": id,
        "items": step.map_or(json!([]), |s| s["items"].clone()),
    })
}

/// The steps' names.
pub fn step_names() -> Vec<&'static str> {
    SEQUENCE
        .iter()
        .map(|&(kind, id, _)| match (kind, id) {
            ("collaterals", _) => COLLATERALS.0,
            ("ratios", _) => RATIOS.0,
            _ => params::STEPS.iter().find(|s| s.id == id).map_or("", |s| s.name),
        })
        .collect()
}

/// The Monero networks an attestation is for.
pub const NETWORKS: [&str; 3] = ["Mainnet", "Stagenet", "Testnet"];
/// What a collateral's ratios start as, in percent.
pub const SECURE: &str = "150";
pub const LIQ: &str = "120";
/// What the least collateral of a vault starts as, in the token's own units
/// ("1,000" of whichever token): a starting point the curator is expected to
/// set for the token and its price.
pub const MIN: &str = "1000";

/// The wizard's constants, merged into `curate_meta`'s answer: `wizardSteps`,
/// `networks`, `wizardRatios` (`{ secure, liq, min }`, the texts a collateral row
/// starts with) and `wizardParams` (`{ key: text }`: every parameter as a
/// field starts with it, the market's defaults), `wizardStepDefs` (each step:
/// `{ name, intro, kind, extra, id, items }`, see [`SEQUENCE`]; `items` are the
/// parameters the step asks, as `curate_meta`'s `params` has them).
pub fn meta(net: params::Net) -> Value {
    json!({
        "wizardSteps": step_names(),
        "wizardStepDefs": (0..SEQUENCE.len()).map(|i| step_def(i, net)).collect::<Vec<_>>(),
        "networks": NETWORKS,
        "wizardRatios": { "secure": SECURE, "liq": LIQ, "min": MIN },
        "wizardParams": default_param_texts(net),
    })
}

/// Every parameter as a field starts with it: `MarketParams`' defaults, with
/// the values of `net` ([`params::defaults`]), a time in the unit of its value.
pub fn default_param_texts(net: params::Net) -> BTreeMap<String, String> {
    let d = params::defaults(net);
    params::groups().iter().flat_map(|(_, fs)| fs.iter()).map(|f| (f.key.to_owned(), params::input(f, &d))).collect()
}

// ── A token choice ──────────────────────────────────────────────────────

/// What a token choice amounts to: the choice (`kind` 0: LEZ's native token,
/// 1: a token of the token program), the address typed for the latter, and
/// what `token_info` answered for it (`info`, or `infoError`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenState {
    /// 64 hex digits, "" while there is none.
    pub id: String,
    /// The answer (`info`) is for this address.
    pub fresh: bool,
    /// The token is known to exist.
    pub loaded: bool,
    /// Why it cannot be used yet, "" if it can.
    pub problem: String,
    /// Its symbol and decimals as far as known.
    pub meta: Option<TokenMeta>,
    pub symbol: String,
    pub display: String,
}

/// `Z.tokenState`. `info` is `token_info`'s reply (or `Null`): `{ id, exists,
/// name, decimals, error }`.
pub fn token_state(kind: i64, address: &str, info: &Value, info_error: &str) -> TokenState {
    let native = kind == 0;
    let addr = address.trim();
    let typed_id = fmt::account_hex(addr);
    let addr_ok = fmt::is_account(&typed_id);
    let id = if native {
        fmt::NATIVE_TOKEN.to_owned()
    } else if addr_ok {
        typed_id
    } else {
        String::new()
    };
    let info_obj = info.is_object();
    let fresh = info_obj && !id.is_empty() && fmt::hex(info["id"].as_str().unwrap_or("")) == id;
    let exists = fresh && info["exists"] == Value::Bool(true);
    let loaded = native || exists;
    let mut problem = String::new();
    if !native {
        if addr.is_empty() {
            problem = "Enter the token's definition account.".into();
        } else if !addr_ok {
            problem = "A token is its definition account: an address of about 44 letters and digits (base58); 64 hexadecimal digits work too.".into();
        } else if !info_error.is_empty() {
            problem = info_error.to_owned();
        } else if fresh && !exists {
            problem = match info["error"].as_str().filter(|e| !e.is_empty()) {
                Some(e) => e.to_owned(),
                None => "That account is not a token definition.".into(),
            };
        }
    }
    let name = if loaded && !native { info["name"].as_str().unwrap_or("").to_owned() } else { String::new() };
    let meta = if native {
        Some(fmt::native_meta())
    } else if loaded {
        Some(TokenMeta {
            symbol: Some(name.clone()),
            decimals: info["decimals"].as_u64().and_then(|d| u32::try_from(d).ok()),
        })
    } else {
        None
    };
    let symbol = if native { "LGO".to_owned() } else { name };
    let display = if native {
        fmt::token_label(fmt::NATIVE_TOKEN, &BTreeMap::new())
    } else if !symbol.is_empty() {
        symbol.clone()
    } else if !id.is_empty() {
        format!("token {}", crate::address::account_short(&fmt::hex(&id)))
    } else {
        String::new()
    };
    TokenState { id, fresh, loaded, problem, meta, symbol, display }
}

impl TokenState {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "fresh": self.fresh, "loaded": self.loaded, "problem": self.problem,
            "meta": self.meta.as_ref().map(|m| json!({ "symbol": m.symbol, "decimals": m.decimals })),
            "symbol": self.symbol, "display": self.display,
        })
    }
}

// ── The draft ───────────────────────────────────────────────────────────

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

#[derive(Clone, Debug)]
struct Check {
    key: String,
    ok: bool,
    reason: String,
    code: String,
}

#[derive(Clone, Debug)]
struct Row {
    id: u64,
    kind: i64,
    address: String,
    info: Value,
    info_error: String,
    feed: String,
    check: Option<Check>,
    secure: String,
    liq: String,
    min: String,
}

#[derive(Clone, Debug)]
struct Draft {
    rows: Vec<Row>,
    stake_id: u64,
    /// The attestation as the draft holds it (`att`): which known one is picked, or what was typed.
    att: Att,
    /// How the section shows it (set from what is known: [`build`]).
    att_mode: Mode,
    /// The attestation as chosen: its program (hex), image id and Monero network; what was typed when
    /// that is what is chosen (and is not yet an address).
    program: String,
    image: String,
    network: String,
    params: BTreeMap<String, String>,
    stake: String,
}

impl Draft {
    fn from_json(d: &Value) -> Draft {
        let rows = d["rows"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| Row {
                        id: r["id"].as_u64().unwrap_or(0),
                        kind: match &r["kind"] {
                            Value::Number(n) => n.as_i64().unwrap_or(1),
                            Value::String(s) => s.trim().parse().unwrap_or(1),
                            _ => 1,
                        },
                        address: text_of(&r["address"]),
                        info: r["info"].clone(),
                        info_error: text_of(&r["infoError"]),
                        feed: text_of(&r["feed"]),
                        check: r["check"].is_object().then(|| Check {
                            key: text_of(&r["check"]["key"]),
                            ok: r["check"]["ok"] == Value::Bool(true),
                            reason: text_of(&r["check"]["reason"]),
                            code: text_of(&r["check"]["code"]),
                        }),
                        secure: text_of(&r["secure"]),
                        liq: text_of(&r["liq"]),
                        min: text_of(&r["min"]),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let params = d["params"]
            .as_object()
            .map(|o| o.iter().map(|(k, v)| (k.clone(), text_of(v))).collect())
            .unwrap_or_default();
        Draft {
            rows,
            stake_id: d["stakeId"].as_u64().unwrap_or(0),
            att: Att::from_json(&d["att"]),
            att_mode: Mode::Paste,
            program: text_of(&d["att"]["program"]),
            image: text_of(&d["att"]["image"]),
            network: text_of(&d["att"]["network"]),
            params,
            stake: text_of(&d["stake"]),
        }
    }

    fn tokens(&self) -> Vec<TokenState> {
        self.rows.iter().map(|r| token_state(r.kind, &r.address, &r.info, &r.info_error)).collect()
    }

    /// The index of the row the stake is held in.
    fn stake_row(&self) -> usize {
        self.rows.iter().position(|r| r.id == self.stake_id).unwrap_or(0)
    }
}

/// The key a feed's check is for: it is stale once the feed or the token
/// changes.
fn check_key(row: &Row, ts: &TokenState) -> String {
    format!("{}|{}", fmt::account_hex(&row.feed), fmt::token_arg(&ts.id))
}

/// A problem: `field` names what to mark, `short` is what the button's reason
/// lists ("price feed for collateral 2"), `message` what the field says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub field: String,
    pub short: String,
    pub message: String,
}

impl Problem {
    fn new(field: impl Into<String>, short: impl Into<String>, message: impl Into<String>) -> Problem {
        Problem { field: field.into(), short: short.into(), message: message.into() }
    }

    fn to_json(&self) -> Value {
        json!({ "field": self.field, "short": self.short, "message": self.message })
    }
}

/// "Needed before going on: a; b." for a step's problems, or "".
pub fn reason(problems: &[Problem]) -> String {
    if problems.is_empty() {
        return String::new();
    }
    format!("Needed before going on: {}.", problems.iter().map(|p| p.short.as_str()).collect::<Vec<_>>().join("; "))
}

/// The env with the tokens of the draft's collaterals named: what the draft
/// knows of them goes over what the view knows.
fn merged_env(ts: &[TokenState], env: &Env) -> Env {
    let mut e = env.clone();
    for t in ts {
        if let (false, Some(m)) = (t.id.is_empty(), &t.meta) {
            e.meta.insert(t.id.clone(), m.clone());
        }
    }
    e
}

fn is_hex64(v: &str) -> bool {
    fmt::is_account(&fmt::account_hex(v))
}

// ── Step 1: the collaterals and the attestation ─────────────────────────

fn step1(d: &Draft, ts: &[TokenState], env: &Env) -> Vec<Problem> {
    let mut out = vec![];
    let mut seen: Vec<(String, usize)> = vec![];
    for (i, (r, t)) in d.rows.iter().zip(ts).enumerate() {
        let n = i + 1;
        let tok = format!("token{}", r.id);
        if !t.problem.is_empty() {
            let what = if r.address.trim().is_empty() { "token" } else { "a valid token" };
            out.push(Problem::new(tok, format!("{what} for collateral {n}"), t.problem.clone()));
        } else if !t.loaded {
            out.push(Problem::new(
                tok,
                format!("details of the token for collateral {n}"),
                "Load the token's details: a market lists a token that exists.",
            ));
        } else if let Some((_, first)) = seen.iter().find(|(id, _)| *id == t.id) {
            out.push(Problem::new(
                tok,
                format!("a different token for collateral {n}"),
                format!("A token is listed once: {} is collateral {first}.", t.display),
            ));
        } else {
            seen.push((t.id.clone(), n));
        }
        let feed_field = format!("feed{}", r.id);
        let feed = fmt::account_hex(&r.feed);
        if feed.is_empty() {
            out.push(Problem::new(
                feed_field,
                format!("price feed for collateral {n}"),
                "Choose the feed that prices XMR in this token.",
            ));
            continue;
        }
        let Some(f) = env.feed_at(&feed, None) else {
            out.push(Problem::new(
                feed_field,
                format!("a price feed of the program for collateral {n}"),
                "That account is not a feed of the price-feed program.",
            ));
            continue;
        };
        if !t.id.is_empty() && f.quote != t.id {
            out.push(Problem::new(
                feed_field,
                format!("a price feed in the token of collateral {n}"),
                format!("That feed prices XMR in {}, not in {}.", env.token_label(&f.quote), t.display),
            ));
            continue;
        }
        if t.id.is_empty() {
            continue;
        }
        let key = check_key(r, t);
        match r.check.as_ref().filter(|c| c.key == key) {
            None => out.push(Problem::new(
                feed_field,
                format!("the check of the price feed for collateral {n}"),
                "Checking that feed…",
            )),
            Some(c) if !c.ok => {
                let why = [c.reason.as_str(), c.code.as_str()].into_iter().find(|s| !s.is_empty());
                out.push(Problem::new(
                    feed_field,
                    format!("a usable price feed for collateral {n}"),
                    why.unwrap_or("The feed cannot price this token."),
                ));
            }
            Some(_) => {}
        }
    }
    out.extend(att_problem(d));
    out
}

/// What keeps the attestation from being the market's: nothing chosen, or one that lacks what the
/// market records. In the paste fields each is marked on its own field; for a known one, under the list.
fn att_problem(d: &Draft) -> Option<Problem> {
    let pasted = d.att_mode == Mode::Paste;
    let field = |own: &'static str| if pasted { own } else { "attPick" };
    if d.program.is_empty() && !pasted {
        return Some(Problem::new(
            "attPick",
            "the attestation the market trusts",
            "Choose the attestation the market trusts: it names it for life.",
        ));
    }
    if !is_hex64(&d.program) {
        return Some(Problem::new(
            "attProgram",
            "attestation address",
            "An attestation's address is about 44 letters and digits (base58); 64 hexadecimal digits work too.",
        ));
    }
    if !is_hex64(&d.image) {
        let message = if pasted {
            "The attestation's image id is 64 hexadecimal digits."
        } else {
            "Its image id is not known yet: your node has not read the program. Choose another attestation, or use another one and give its image id."
        };
        return Some(Problem::new(field("attImage"), "attestation image id", message));
    }
    if !NETWORKS.contains(&d.network.trim()) {
        let message = if pasted {
            "The Monero address format is Mainnet, Stagenet or Testnet (a regtest chain uses Mainnet's)."
        } else {
            "Its Monero address format is not known yet. Use another attestation and give it."
        };
        return Some(Problem::new(field("attNetwork"), "Monero address format", message));
    }
    None
}

/// What a row's feed check is wanted for: the feed names the row's token, and
/// no check for this feed and token is held yet. `{ key, feed, token }`.
fn check_wanted(r: &Row, t: &TokenState, env: &Env) -> Option<Value> {
    let feed = fmt::account_hex(&r.feed);
    if feed.is_empty() || t.id.is_empty() {
        return None;
    }
    let f = env.feed_at(&feed, None)?;
    if f.quote != t.id {
        return None;
    }
    let key = check_key(r, t);
    if r.check.as_ref().is_some_and(|c| c.key == key) {
        return None;
    }
    Some(json!({ "key": key, "feed": feed, "token": fmt::token_arg(&t.id) }))
}

// ── The ratios step ─────────────────────────────────────────────────────

fn ratio_problems(d: &Draft, ts: &[TokenState]) -> Vec<Problem> {
    let mut out = vec![];
    for (i, r) in d.rows.iter().enumerate() {
        let n = i + 1;
        let secure = fmt::parse_bps(&r.secure, 1_000_000);
        let liq = fmt::parse_bps(&r.liq, 1_000_000);
        if secure.is_none() {
            out.push(Problem::new(
                format!("secure{}", r.id),
                format!("secure ratio of collateral {n}"),
                "Not a percentage (for example 150).",
            ));
        }
        if liq.is_none() {
            out.push(Problem::new(
                format!("liq{}", r.id),
                format!("liquidation ratio of collateral {n}"),
                "Not a percentage (for example 120).",
            ));
        }
        if let (Some(s), Some(l)) = (secure, liq) {
            if s < l {
                out.push(Problem::new(
                    format!("secure{}", r.id),
                    format!("secure ratio of collateral {n} at least its liquidation ratio"),
                    "The secure ratio is at least the liquidation ratio.",
                ));
            }
        }
        let meta = ts.get(i).and_then(|t| t.meta.as_ref());
        if let Err(message) = plans::parse_minimum(&r.min, meta) {
            out.push(Problem::new(format!("min{}", r.id), format!("least collateral of collateral {n}"), message));
        }
    }
    out
}

// ── The parameters' steps ───────────────────────────────────────────────

/// The problems of every parameter, by the step (index in [`params::STEPS`])
/// that asks it: what is typed that is no value, or, once every one is, what
/// the program refuses of the whole (shown where the last of the parameters it
/// is about is asked, so the others have been seen by then).
fn param_problems(d: &Draft, env: &Env) -> Vec<Vec<Problem>> {
    let mut out: Vec<Vec<Problem>> = params::STEPS.iter().map(|_| vec![]).collect();
    let at = |key: &str| params::STEPS.iter().position(|s| s.keys.contains(&key));
    // What is typed is read in the unit the form showed: the network's defaults'.
    let shown = params::defaults(env.net());
    let mut p = shown.clone();
    let mut clean = true;
    for f in params::fields() {
        let text = d.params.get(f.key).map_or("", String::as_str);
        let read = params::parse(f, text, &shown).and_then(|v| params::set(&mut p, f.key, v));
        if let (Err(message), Some(i)) = (read, at(f.key)) {
            clean = false;
            out[i].push(Problem::new(format!("p_{}", f.key), f.label.to_lowercase(), message));
        }
    }
    if clean {
        if let Err((keys, message)) = params::validate_keyed(
            &p,
            env.source.as_ref(),
            zxmr_core::monero::keys::Network::Mainnet,
            env.net() == params::Net::Regtest,
        ) {
            let last = keys.iter().filter_map(|k| at(k)).max().unwrap_or(params::STEPS.len() - 1);
            out[last].push(Problem::new("params", "parameters the program accepts", message));
        }
    }
    out
}

// ── The stake ───────────────────────────────────────────────────────────

/// Text typed as an amount of a token (decimal, with the token's decimals if
/// the wizard knows them; else raw units), in units; `None` if it is not one,
/// or is above a `u128`.
pub fn parse_units(text: &str, meta: Option<&TokenMeta>) -> Option<u128> {
    let t: String = text.trim().chars().filter(|&c| c != ',').collect();
    fmt::parse_decimal(&t, meta.and_then(|m| m.decimals).unwrap_or(0))
}

fn stake_problems(d: &Draft, token: &str, meta: Option<&TokenMeta>, held: Option<u128>, env: &Env) -> Vec<Problem> {
    let mut out = vec![];
    let stake = parse_units(&d.stake, meta).filter(|s| *s > 0);
    if let Some(short) = stake.and_then(|s| plans::short_of(token, s, held, env)) {
        out.push(Problem::new("stake", "a stake the account can pay", short));
    }
    if stake.is_none() {
        let message = match meta.filter(|m| m.decimals.is_some()) {
            Some(m) => {
                format!(
                    "The stake is an amount of {} above zero.",
                    m.symbol.as_deref().filter(|s| !s.is_empty()).unwrap_or("the token")
                )
            }
            None => "The stake is a whole number of units above zero.".to_owned(),
        };
        out.push(Problem::new("stake", "stake", message));
    }
    out
}

/// Each step's problems, in the order of [`SEQUENCE`].
fn step_problems(
    d: &Draft,
    ts: &[TokenState],
    env: &Env,
    stake_meta: Option<&TokenMeta>,
    held: Option<u128>,
) -> Vec<Vec<Problem>> {
    let stake_token = ts.get(d.stake_row()).map_or("", |t| t.id.as_str());
    let mut by_param = param_problems(d, env);
    SEQUENCE
        .iter()
        .map(|&(kind, id, extra)| {
            let mut out = match kind {
                "collaterals" => step1(d, ts, env),
                "ratios" => ratio_problems(d, ts),
                _ => params::STEPS
                    .iter()
                    .position(|s| s.id == id)
                    .map(|i| std::mem::take(&mut by_param[i]))
                    .unwrap_or_default(),
            };
            if extra == "stake" {
                out.extend(stake_problems(d, stake_token, stake_meta, held, env));
            }
            out
        })
        .collect()
}

// ── What a feed is, and conversions at its price ────────────────────────

/// What a collateral's feed is, for reading: its pair, short address, price
/// and age. "" for an account that is no feed.
fn feed_line(env: &Env, account: &str) -> String {
    let Some(f) = env.feed_at(account, None) else { return String::new() };
    let price = match f.price {
        None => "no price yet".to_owned(),
        Some(p) => format!(
            "{} base units per XMR{}",
            fmt::group(&p.to_string()),
            f.timestamp.map(|t| format!(", {} old", fmt::duration(env.now.saturating_sub(t)))).unwrap_or_default()
        ),
    };
    format!(
        "{} · {price}{}",
        feed_label(env, f),
        if f.state == "stale" { " (stale: deposits wait for a new price)" } else { "" }
    )
}

/// A feed's pair and short address: "XMR / USDL · c8bc…5413".
fn feed_label(env: &Env, f: &super::model::Feed) -> String {
    format!("XMR / {} · {}", env.token_label(&f.quote), crate::address::account_short(&fmt::hex(&f.account)))
}

/// What the feed box of a row lists, `{ none, options: [{ account, label }] }`:
/// the feeds that price XMR in its token, then the feed chosen if it is none
/// of them (another token's, or no feed of the program); `none` is true when
/// the token is chosen and no feed prices XMR in it.
fn feed_options(r: &Row, t: &TokenState, env: &Env) -> Value {
    let mut options: Vec<Value> = if t.id.is_empty() {
        vec![]
    } else {
        env.feeds_for(&t.id).iter().map(|f| json!({ "account": f.account, "label": feed_label(env, f) })).collect()
    };
    let none = !t.id.is_empty() && options.is_empty();
    let chosen = fmt::account_hex(&r.feed);
    if !chosen.is_empty() && !options.iter().any(|o| o["account"] == chosen.as_str()) {
        let label =
            env.feed_at(&chosen, None).map_or_else(|| crate::address::account_short(&chosen), |f| feed_label(env, f));
        options.push(json!({ "account": chosen, "label": label }));
    }
    json!({ "none": none, "options": options })
}

/// The price of 1 XMR in the feed's quote token's base units, or none with no
/// price.
fn feed_price(env: &Env, account: &str) -> Option<u128> {
    env.feed_at(account, None).and_then(|f| f.price).filter(|p| *p > 0)
}

/// `num / 10^digits`... as `num * 10^d / den` rounded half up, exactly.
fn scaled(num: u128, den: u128, d: u32) -> Option<u128> {
    let q = mul_div(num, 10u128.checked_pow(d)?.checked_mul(2)?, den, false)?;
    Some(q.div_ceil(2))
}

/// An integer with `d` decimals: "12.5000" with trailing zeros cut, the whole
/// part grouped.
fn grouped_fixed(q: u128, d: u32) -> String {
    let p = 10u128.pow(d);
    let (whole, frac) = (q / p, q % p);
    let frac = if d == 0 { String::new() } else { format!("{frac:0>width$}", width = d as usize) };
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        fmt::count(whole)
    } else {
        format!("{}.{frac}", fmt::count(whole))
    }
}

/// An amount of XMR, `num / den`, with enough digits to read: "12.5 XMR",
/// "0.000123 XMR". "" if it does not fit.
fn approx_xmr(num: u128, den: u128) -> String {
    let at_least = |k: u128| den.checked_mul(k).is_none_or(|t| num >= t);
    let d: u32 = if den.checked_mul(100).is_some_and(|t| num >= t) {
        2
    } else if at_least(1) {
        4
    } else {
        8
    };
    match scaled(num, den, d) {
        Some(q) => format!("{} XMR", grouped_fixed(q, d)),
        None => String::new(),
    }
}

// ── The answer ──────────────────────────────────────────────────────────

fn min_stake_bps(d: &Draft) -> u128 {
    params::field("min_stake_bps")
        .and_then(|f| {
            params::parse(
                f,
                d.params.get("min_stake_bps").map_or("", String::as_str),
                &params::defaults(params::Net::Mainnet),
            )
            .ok()
        })
        .unwrap_or(0)
}

/// The text of a parameter's value, as it reads on a page.
fn value_text(f: &params::Field, v: u128) -> Option<String> {
    let mut p = params::defaults(params::Net::Mainnet);
    params::set(&mut p, f.key, v).ok()?;
    Some(params::text(f, &p))
}

/// What a collateral row's minimum comes to in words ("1,000 USDL"), or as typed.
fn minimum_text(r: &Row, t: &TokenState) -> String {
    match plans::parse_minimum(&r.min, t.meta.as_ref()) {
        Ok(v) => fmt::minimum(v, t.meta.as_ref()),
        Err(_) => r.min.trim().to_owned(),
    }
}

/// What waiting out the timelock comes to for the market the draft opens, in
/// words: the delay, after which a change may be executed whenever (it does not expire).
/// "" while the draft's timelock is not a time.
fn timelock_note(d: &Draft, net: params::Net) -> String {
    let typed = d.params.get("timelock").map_or("", String::as_str);
    let Some(ms) = params::field("timelock").and_then(|f| params::parse(f, typed, &params::defaults(net)).ok()) else {
        return String::new();
    };
    let t = fmt::duration(u64::try_from(ms).unwrap_or(u64::MAX));
    format!(
        "A later change to these rules waits out the timelock ({t}), and can then be executed at any time until it is cancelled."
    )
}

/// The rules of step 2 in words: each collateral's ratios, then each group
/// of parameters.
fn rules_summary(d: &Draft, ts: &[TokenState], net: params::Net) -> Vec<String> {
    let mut out: Vec<String> = d
        .rows
        .iter()
        .zip(ts)
        .enumerate()
        .map(|(i, (r, t))| {
            format!(
                "Collateral {} ({}): secure at {}%, liquidated below {}%, a vault registers with at least {}",
                i + 1,
                if t.display.is_empty() { "no token yet" } else { &t.display },
                r.secure,
                r.liq,
                minimum_text(r, t)
            )
        })
        .collect();
    let base = params::defaults(net);
    for (group, fields) in params::groups() {
        let parts: Vec<String> = fields
            .iter()
            .map(|f| {
                let typed = d.params.get(f.key).map_or("", String::as_str);
                let shown = params::parse(f, typed, &base)
                    .ok()
                    .and_then(|v| value_text(f, v))
                    .unwrap_or_else(|| typed.to_owned());
                format!("{} {shown}", f.label)
            })
            .collect();
        out.push(format!("{group}: {}", parts.join(", ")));
    }
    out
}

/// The rules of step 2 as groups to lay out as a table: each collateral's
/// ratios, then each group of parameters, as `{ title, rows: [ { label, value } ] }`.
fn rules_groups(d: &Draft, ts: &[TokenState], net: params::Net) -> Vec<Value> {
    let row = |label: &str, value: String| json!({ "label": label, "value": value });
    let mut out: Vec<Value> = d
        .rows
        .iter()
        .zip(ts)
        .enumerate()
        .map(|(i, (r, t))| {
            json!({
                "title": format!(
                    "Collateral {} · {}",
                    i + 1,
                    if t.display.is_empty() { "no token yet" } else { &t.display }
                ),
                "rows": [
                    row("Secure at", format!("{}%", r.secure)),
                    row("Liquidated below", format!("{}%", r.liq)),
                    row("Least collateral of a vault", minimum_text(r, t)),
                ],
            })
        })
        .collect();
    let base = params::defaults(net);
    for (group, fields) in params::groups() {
        let rows: Vec<Value> = fields
            .iter()
            .map(|f| {
                let typed = d.params.get(f.key).map_or("", String::as_str);
                let shown = params::parse(f, typed, &base)
                    .ok()
                    .and_then(|v| value_text(f, v))
                    .unwrap_or_else(|| typed.to_owned());
                row(f.label, shown)
            })
            .collect();
        out.push(json!({ "title": group, "rows": rows }));
    }
    out
}

/// The draft as the plan builder reads it (`wizardValues`).
fn open_draft(d: &Draft, ts: &[TokenState]) -> OpenDraft {
    OpenDraft {
        program: d.program.clone(),
        image: d.image.clone(),
        network: d.network.clone(),
        stake_in: (d.stake_row() + 1).to_string(),
        stake: d.stake.clone(),
        collaterals: d
            .rows
            .iter()
            .zip(ts)
            .map(|(r, t)| DraftCollateral {
                token: t.id.clone(),
                feed: r.feed.clone(),
                secure: r.secure.clone(),
                liq: r.liq.clone(),
                min: r.min.clone(),
            })
            .collect(),
        params: d.params.clone(),
    }
}

/// `curate_wizard`: a draft's problems step by step, what it comes to in
/// words and, once asked, the plan that opens the market. Stateless.
///
/// Request (every text as typed):
///
/// ```text
/// { "draft": { "rows": [ { "id": 1, "kind": 0 (native) | 1 (a token), "address": "",
///                          "info": null | token_info's reply, "infoError": "",
///                          "feed": "<account>",
///                          "check": null | { "key", "ok", "reason", "code" },  // feed_check's answer
///                          "secure": "150", "liq": "120",
///                          "min": "1000" } ],  // the least collateral of a vault, in the token's units
///              "stakeId": 1,                       // the row that holds the stake
///              "att": { "pick", "other", "program", "image", "network" },  // the attestation: `pick` the key
///                       // of a known one (`attestations.known`), or `other` and the program (base58 or 64 hex
///                       // digits), image id and Monero network typed; nothing is chosen for the person unless
///                       // exactly one is known
///              "params": { "<key>": "<text>" }, "stake": "" },
///   "balance": null | "<raw units>",   // what the account holds of the stake token, if read
///   "relayed": null | { "program", "image", "network", "check": <programCheck> | null,
///                       "source": { "max_fork_depth", "retention", "block_time", "challenge_window"? } | null },
///                       // the attestation this node's relayer pushes headers to (monero_attestation_module's config)
///   "choice": null | <attestation_choice's answer>,
///   "plan": false | true }
/// ```
///
/// `env` is as the other calls take it (`now, names, meta, oracle`); `request.relayed.source` is what the attestation lets the parameters be, when the one chosen is the relayed one;
/// the tokens of the draft's collaterals are named over `env.meta`. (A
/// `checkKey` on a row is not read: the key is computed here, see
/// `checkWanted`.)
///
/// Response:
///
/// ```text
/// { "steps": [ { "problems": [ { "field": "feed1", "short": "price feed for collateral 1",
///                                "message": "Choose the feed that prices XMR in this token." } ],
///                "reason": "Needed before going on: price feed for collateral 1." | "" } ],  // x3
///   "tokens": { "<row id>": { id, fresh, loaded, problem, meta: { symbol, decimals } | null,
///                             symbol, display } },     // Z.tokenState of each row
///   "feedLines": { "<row id>": "XMR / LGO (native) · c8bc…5413 · 412,000,000,000 base units per XMR, 2 min old" | "" },
///   "feedOptions": { "<row id>": { "none": false, "options": [ { "account", "label": "XMR / USDL · c8bc…5413" } ] } },
///                    // what the row's feed box lists: the feeds of XMR in its token, and the feed chosen if it
///                    // is none of them; `none`: the token is chosen and no feed prices XMR in it
///   "attestations": { "mode": "paste" | "one" | "pick", "known": [ { key, program, address (base58), short, image,
///                       imageShort, network, relayed, relayedText, markets, usedBy, build, buildText } ],
///                     "selected": key | "", "back", "pasted": base58 of what was typed, "effective": null |
///                     { program (hex), address, short, image, network, relayed } },  // curate/attestations.rs
///   "checkWanted": { "<row id>": { "key", "feed", "token" } },  // rows whose feed must be
///                    // checked now (feed_check(feed, token) -> the row's `check` with this key)
///   "stakeSymbol": "LGO" | "the stake token",
///   "stakeAsXmr": "" | "About 1 XMR at the feed's price." | "No price yet on the stake token's feed: …",
///   "stakeCovers": "" | "At the minimum stake of 10% of the supply, it covers up to 10 XMR of zXMR.",
///   "stakeBalanceText": "" | "Your balance: 0.00004 LGO." [+ " That is more than you hold."],
///   "stakeOverBalance": false,
///   "timelockNote": "" | "A later change to these rules waits out the timelock (10 min), and can then be executed at any time until it is cancelled.",
///   "rulesSummary": [ "Collateral 1 (LGO (native)): secure at 150%, liquidated below 120%",
///                     "Fees and bonds: Curator fee 0%, …" ],
///   "rulesGroups": [ { "title": "Collateral 1 · LGO (native)",
///                      "rows": [ { "label": "Secure at", "value": "150%" }, … ] },
///                    { "title": "Fees and bonds", "rows": [ { "label": "Curator fee", "value": "0%" }, … ] } ],
///   "plan": null | <the Plan, or { error, field? }, of plans::open_market> }
/// ```
///
/// `plan` is given only when `request.plan` is true, `choice` is given and the
/// three steps have no problems.
pub fn build(request: &Value, env: &Env, records: &Records) -> Result<Value, String> {
    let mut d = Draft::from_json(&request["draft"]);
    if d.rows.is_empty() {
        return Err("the draft lists no collateral".into());
    }
    let ts = d.tokens();
    let mut env = merged_env(&ts, env);
    // The attestations that exist (the markets' and the one this node relays for), and the one the draft names.
    let relayed = Relayed::from_json(&request["relayed"]);
    let section = attestations::resolve(&d.att, attestations::known(records, relayed.as_ref()), relayed.as_ref());
    d.att_mode = section.mode;
    let chosen = section.effective.clone().unwrap_or_default();
    (d.program, d.image, d.network) = (chosen.program, chosen.image, chosen.network);
    // What the attestation lets the parameters be is known of the one this node reads.
    if let (Some(r), true) = (&relayed, chosen.relayed) {
        env.source = r.source;
    }
    let stake_meta = ts.get(d.stake_row()).and_then(|t| t.meta.clone());
    let balance = request["balance"]
        .as_str()
        .and_then(|b| b.trim().parse::<u128>().ok())
        .or_else(|| request["balance"].as_u64().map(u128::from));
    let problems = step_problems(&d, &ts, &env, stake_meta.as_ref(), balance);

    let stake_price = feed_price(&env, &d.rows[d.stake_row()].feed);
    let stake = parse_units(&d.stake, stake_meta.as_ref()).filter(|s| *s > 0);
    let symbol = stake_meta.as_ref().and_then(|m| m.symbol.clone()).filter(|s| !s.is_empty());
    let stake_symbol = symbol.clone().unwrap_or_else(|| "the stake token".to_owned());
    let bps = min_stake_bps(&d);
    let at_price =
        |what: String| if what.is_empty() { String::new() } else { format!("About {what} at the feed's price.") };

    let stake_as_xmr = match (stake, stake_price) {
        (None, _) => String::new(),
        (Some(_), None) => "No price yet on the stake token's feed: it cannot be shown in XMR.".to_owned(),
        (Some(s), Some(p)) => at_price(approx_xmr(s, p)),
    };
    let stake_covers = match (stake, stake_price) {
        (Some(s), Some(p)) if bps > 0 => {
            // XMR = stake / price * 10000 / bps.
            match (s.checked_mul(10_000), p.checked_mul(bps)) {
                (Some(num), Some(den)) => {
                    let x = approx_xmr(num, den);
                    if x.is_empty() {
                        x
                    } else {
                        format!(
                            "At the minimum stake of {} of the supply, it covers up to {x} of zXMR.",
                            fmt::bps(u64::try_from(bps).unwrap_or(u64::MAX))
                        )
                    }
                }
                _ => String::new(),
            }
        }
        _ => String::new(),
    };
    let over = matches!((balance, stake), (Some(b), Some(s)) if s > b);
    let balance_meta = stake_meta
        .clone()
        .or_else(|| ts.get(d.stake_row()).filter(|t| !t.id.is_empty()).and_then(|t| env.token_meta(&t.id)));
    let balance_text = match balance {
        None => String::new(),
        Some(b) => {
            let line = format!("Your balance: {}.", fmt::units(b, balance_meta.as_ref()));
            if over {
                format!("{line} That is more than you hold.")
            } else {
                line
            }
        }
    };

    let mut tokens = Map::new();
    let mut feed_lines = Map::new();
    let mut feed_opts = Map::new();
    let mut wanted = Map::new();
    for (r, t) in d.rows.iter().zip(&ts) {
        tokens.insert(r.id.to_string(), t.to_json());
        feed_lines.insert(r.id.to_string(), json!(feed_line(&env, &r.feed)));
        feed_opts.insert(r.id.to_string(), feed_options(r, t, &env));
        if let Some(w) = check_wanted(r, t, &env) {
            wanted.insert(r.id.to_string(), w);
        }
    }

    let choice = &request["choice"];
    let plan = if request["plan"] == Value::Bool(true) && !choice.is_null() && problems.iter().all(Vec::is_empty) {
        let planned = plans::open_market(&open_draft(&d, &ts), &env, choice);
        Some(match planned {
            Ok(p) => serde_json::to_value(p).map_err(|e| e.to_string())?,
            Err(r) => serde_json::to_value(r).map_err(|e| e.to_string())?,
        })
    } else {
        None
    };

    Ok(json!({
        "steps": problems.iter().map(|p| json!({
            "problems": p.iter().map(Problem::to_json).collect::<Vec<_>>(),
            "reason": reason(p),
        })).collect::<Vec<_>>(),
        "tokens": tokens,
        "feedLines": feed_lines,
        "feedOptions": feed_opts,
        "attestations": section.to_json(&d.att),
        "checkWanted": wanted,
        "stakeSymbol": stake_symbol,
        "stakeAsXmr": stake_as_xmr,
        "stakeCovers": stake_covers,
        "stakeBalanceText": balance_text,
        "stakeOverBalance": over,
        "timelockNote": timelock_note(&d, env.net()),
        "rulesSummary": rules_summary(&d, &ts, env.net()),
        "rulesGroups": rules_groups(&d, &ts, env.net()),
        "plan": plan,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../../ui/tests/fixtures/demo.json");
    const NATIVE_FEED: &str = "462d81de9ea1e15b479b8b7de09238b2232332492a50213efecf456f5daad572";
    const USDL: &str = "fc5d9b3ae8d9074cd4a182f4b5ece4d766044fe0f43a2b5adfbbc3e8eb8fbb1a";
    const USDL_FEED: &str = "461154709828277a4bf2f4101350f6367b084e7fda71638ef9baefc46c22c0ef";

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).unwrap()
    }

    fn env_of(f: &Value) -> Env {
        let e = json!({ "now": f["now"], "names": f["extras"]["names"], "meta": f["extras"]["tokens"],
                        "oracle": f["calls"]["oracle_status"] });
        Env::from_json(&e.to_string()).unwrap()
    }

    fn env() -> Env {
        env_of(&fixture())
    }

    fn row(id: u64, feed: &str) -> Value {
        json!({ "id": id, "kind": 0, "address": "", "info": null, "infoError": "", "feed": feed,
                "check": null, "secure": "150", "liq": "120", "min": "1000" })
    }

    fn draft_of(rows: Vec<Value>) -> Draft {
        let stake_id = rows[0]["id"].clone();
        Draft::from_json(&json!({ "rows": rows, "stakeId": stake_id,
            "att": { "program": "aa".repeat(32), "image": "bb".repeat(32), "network": "Mainnet" },
            "params": {}, "stake": "" }))
    }

    fn meta_of(symbol: &str, decimals: u32) -> TokenMeta {
        TokenMeta { symbol: Some(symbol.into()), decimals: Some(decimals) }
    }

    #[test]
    fn the_wizard_constants() {
        // `meta` reads the parameters (another file); the rest is fixed.
        assert_eq!(
            step_names(),
            [
                "Collaterals",
                "Rates and fees",
                "Collateral ratios",
                "Bonds and stake",
                "Penalties",
                "Amounts (XMR)",
                "Time periods",
                "Monero confirmations"
            ]
        );
        assert_eq!(NETWORKS, ["Mainnet", "Stagenet", "Testnet"]);
        assert_eq!((SECURE, LIQ), ("150", "120"));
    }

    #[test]
    fn token_state_of_a_choice() {
        let native = token_state(0, "", &Value::Null, "");
        assert_eq!(native.id, fmt::NATIVE_TOKEN);
        assert!(native.loaded && native.problem.is_empty());
        assert_eq!(native.display, "LGO (native)");
        assert_eq!(native.meta, Some(fmt::native_meta()));
        assert_eq!(native.symbol, "LGO");
        // A token: nothing typed, a bad address, an address not yet answered, loaded, unknown.
        assert_eq!(token_state(1, "", &Value::Null, "").problem, "Enter the token's definition account.");
        assert_eq!(
            token_state(1, "abc", &Value::Null, "").problem,
            "A token is its definition account: an address of about 44 letters and digits (base58); 64 hexadecimal digits work too."
        );
        let waiting = token_state(1, USDL, &Value::Null, "");
        assert!(waiting.problem.is_empty() && !waiting.loaded && waiting.id == USDL);
        assert_eq!(waiting.display, "token Hz8XVj…3dHT");
        let info = json!({ "id": USDL.to_uppercase(), "exists": true, "name": "USDL", "decimals": 6 });
        let loaded = token_state(1, USDL, &info, "");
        assert!(loaded.loaded && loaded.fresh);
        assert_eq!(loaded.meta, Some(meta_of("USDL", 6)));
        assert_eq!(loaded.display, "USDL");
        // The address as the LEZ App shows it names the same token as its hex.
        let b58 = crate::address::encode(&hex::decode(USDL).unwrap().try_into().unwrap());
        let typed = token_state(1, &b58, &info, "");
        assert!(typed.loaded && typed.fresh && typed.id == USDL && typed.problem.is_empty(), "{typed:?}");
        // An answer for another address is not this one's.
        let other = token_state(1, &"ab".repeat(32), &info, "");
        assert!(!other.fresh && !other.loaded && other.problem.is_empty());
        let missing = json!({ "id": USDL, "exists": false });
        assert_eq!(token_state(1, USDL, &missing, "").problem, "That account is not a token definition.");
        let why = json!({ "id": USDL, "exists": false, "error": "no such account" });
        assert_eq!(token_state(1, USDL, &why, "").problem, "no such account");
        assert_eq!(token_state(1, USDL, &Value::Null, "node down").problem, "node down");
        // No decimals known.
        let nodec = json!({ "id": USDL, "exists": true, "name": "USDL", "decimals": null });
        assert_eq!(
            token_state(1, USDL, &nodec, "").meta,
            Some(TokenMeta { symbol: Some("USDL".into()), decimals: None })
        );
        assert_eq!(token_state(1, USDL, &nodec, "").to_json()["meta"]["decimals"], Value::Null);
    }

    #[test]
    fn step_one_names_what_is_missing() {
        let e = env();
        let d = draft_of(vec![row(1, "")]);
        let ts = d.tokens();
        let p = step1(&d, &ts, &e);
        assert_eq!(reason(&p), "Needed before going on: price feed for collateral 1.");
        assert_eq!(p[0].field, "feed1");
        assert_eq!(p[0].message, "Choose the feed that prices XMR in this token.");
        // An account that is no feed.
        let d = draft_of(vec![row(1, &"cd".repeat(32))]);
        assert_eq!(step1(&d, &d.tokens(), &e)[0].message, "That account is not a feed of the price-feed program.");
        // A feed of another token: named.
        let d = draft_of(vec![row(1, USDL_FEED)]);
        let p = step1(&d, &d.tokens(), &e);
        assert_eq!(p[0].short, "a price feed in the token of collateral 1");
        assert_eq!(p[0].message, "That feed prices XMR in USDL, not in LGO (native).");
        // The native feed: its check is waited for, then read.
        let mut r = row(1, NATIVE_FEED);
        let d = draft_of(vec![r.clone()]);
        let p = step1(&d, &d.tokens(), &e);
        assert_eq!(p[0].message, "Checking that feed…");
        let key = format!("{NATIVE_FEED}|native");
        assert_eq!(check_wanted(&d.rows[0], &d.tokens()[0], &e).unwrap()["key"], key);
        r["check"] = json!({ "key": key, "ok": true, "reason": "", "code": "" });
        let d = draft_of(vec![r.clone()]);
        assert!(step1(&d, &d.tokens(), &e).is_empty());
        assert!(check_wanted(&d.rows[0], &d.tokens()[0], &e).is_none());
        // A check for another feed does not count; a refused one says why.
        r["check"] = json!({ "key": "other", "ok": true });
        let d = draft_of(vec![r.clone()]);
        assert_eq!(step1(&d, &d.tokens(), &e)[0].message, "Checking that feed…");
        r["check"] = json!({ "key": key, "ok": false, "reason": "", "code": "stale" });
        let d = draft_of(vec![r.clone()]);
        assert_eq!(step1(&d, &d.tokens(), &e)[0].message, "stale");
        r["check"] = json!({ "key": key, "ok": false });
        let d = draft_of(vec![r]);
        assert_eq!(step1(&d, &d.tokens(), &e)[0].message, "The feed cannot price this token.");
    }

    #[test]
    fn step_one_a_second_collateral_and_the_attestation() {
        let e = env();
        let mut good = row(1, NATIVE_FEED);
        good["check"] = json!({ "key": format!("{NATIVE_FEED}|native"), "ok": true });
        // A second collateral that is the same token.
        let mut d = draft_of(vec![good.clone(), row(2, NATIVE_FEED)]);
        let p = step1(&d, &d.tokens(), &e);
        assert_eq!(p[0].short, "a different token for collateral 2");
        assert_eq!(p[0].message, "A token is listed once: LGO (native) is collateral 1.");
        // A token with no address typed.
        let mut second = row(2, "");
        second["kind"] = 1.into();
        d = draft_of(vec![good.clone(), second]);
        let p = step1(&d, &d.tokens(), &e);
        assert_eq!(reason(&p), "Needed before going on: token for collateral 2; price feed for collateral 2.");
        // The attestation: program, image, network, in that order.
        let mut v = json!({ "rows": [good], "stakeId": 1, "att": { "program": "", "image": "", "network": "" } });
        let d = Draft::from_json(&v);
        assert_eq!(step1(&d, &d.tokens(), &e)[0].field, "attProgram");
        v["att"]["program"] = "AA".repeat(32).into();
        let d = Draft::from_json(&v);
        assert_eq!(step1(&d, &d.tokens(), &e)[0].field, "attImage");
        v["att"]["image"] = format!("0x{}", "bb".repeat(32)).into();
        let d = Draft::from_json(&v);
        assert_eq!(step1(&d, &d.tokens(), &e)[0].field, "attNetwork");
        v["att"]["network"] = " Stagenet ".into();
        let d = Draft::from_json(&v);
        assert!(step1(&d, &d.tokens(), &e).is_empty());
    }

    fn step3(d: &Draft, meta: Option<&TokenMeta>) -> Vec<Problem> {
        stake_problems(d, "", meta, None, &Env::default())
    }

    #[test]
    fn the_stake() {
        let mut d = draft_of(vec![row(1, "")]);
        let lgo = fmt::native_meta();
        let p = step3(&d, Some(&lgo));
        assert_eq!(reason(&p), "Needed before going on: stake.");
        assert_eq!(p[0].message, "The stake is an amount of LGO above zero.");
        // No decimals known: raw units.
        assert_eq!(step3(&d, None)[0].message, "The stake is a whole number of units above zero.");
        let nodec = TokenMeta { symbol: Some("USDL".into()), decimals: None };
        assert_eq!(step3(&d, Some(&nodec))[0].message, "The stake is a whole number of units above zero.");
        d.stake = "0".into();
        assert_eq!(reason(&step3(&d, Some(&lgo))), "Needed before going on: stake.");
        d.stake = "50".into();
        assert!(step3(&d, Some(&lgo)).is_empty());
        // More decimals than the token has.
        d.stake = "0.0000000001".into();
        assert_eq!(step3(&d, Some(&lgo)).len(), 1);
        assert_eq!(parse_units("1,250.5", Some(&meta_of("X", 6))), Some(1_250_500_000));
        assert_eq!(parse_units("5", None), Some(5));
        assert_eq!(parse_units("", None), None);
    }

    #[test]
    fn the_line_of_a_feed() {
        let e = env();
        assert_eq!(feed_line(&e, "nope"), "");
        let line = feed_line(&e, NATIVE_FEED);
        assert!(line.starts_with("XMR / LGO (native) · 5iwnaC…KJYy · 412,000,000,000 base units per XMR"), "{line}");
        assert!(line.contains(" old"), "{line}");
        // The age is as of the question, not of the read of the feeds.
        let mut later = env_of(&fixture());
        later.now += 3 * 3_600_000;
        assert!(feed_line(&later, NATIVE_FEED).contains(", 3 h 2 min old"), "{}", feed_line(&later, NATIVE_FEED));
        assert_eq!(feed_price(&e, NATIVE_FEED), Some(412_000_000_000));
        assert_eq!(feed_price(&e, USDL_FEED), Some(165_800_000));
        assert_eq!(feed_price(&e, "nope"), None);
        // A feed with no price yet.
        let mut f = fixture();
        f["calls"]["oracle_status"]["feeds"][1]["price"] = Value::Null;
        f["calls"]["oracle_status"]["feeds"][1]["timestamp"] = Value::Null;
        f["calls"]["oracle_status"]["feeds"][1]["state"] = "stale".into();
        let e = env_of(&f);
        assert_eq!(feed_price(&e, NATIVE_FEED), None);
        assert_eq!(
            feed_line(&e, NATIVE_FEED),
            "XMR / LGO (native) · 5iwnaC…KJYy · no price yet (stale: deposits wait for a new price)"
        );
    }

    #[test]
    fn a_feed_box_lists_the_feeds_of_the_token() {
        let e = env();
        let d = draft_of(vec![row(1, "")]);
        let (r, t) = (&d.rows[0], &d.tokens()[0]);
        let fo = feed_options(r, t, &e);
        assert_eq!(fo["none"], false);
        let opts = fo["options"].as_array().unwrap().clone();
        assert!(!opts.is_empty());
        assert!(opts.iter().all(|o| o["label"].as_str().unwrap().starts_with("XMR / LGO (native) · ")));
        assert!(opts.iter().any(|o| o["account"] == NATIVE_FEED));
        // A feed of another token that is chosen is listed too, labelled as it is.
        let d = draft_of(vec![row(1, USDL_FEED)]);
        let opts = feed_options(&d.rows[0], &d.tokens()[0], &e)["options"].as_array().unwrap().clone();
        assert_eq!(opts.last().unwrap()["account"], USDL_FEED);
        assert!(opts.last().unwrap()["label"].as_str().unwrap().starts_with("XMR / "), "{opts:?}");
        // An account that is no feed: its short id.
        let d = draft_of(vec![row(1, &"ab".repeat(32))]);
        let opts = feed_options(&d.rows[0], &d.tokens()[0], &e)["options"].as_array().unwrap().clone();
        assert_eq!(opts.last().unwrap()["label"], "CZ8YUV…ky9t");
        // A token no feed prices (and none chosen): `none`.
        let mut other = row(1, "");
        other["kind"] = 1.into();
        other["address"] = "ab".repeat(32).into();
        let d = draft_of(vec![other]);
        let fo = feed_options(&d.rows[0], &d.tokens()[0], &e);
        assert_eq!((fo["none"].clone(), fo["options"].clone()), (true.into(), json!([])));
        // No token yet: not `none`.
        let mut blank = row(1, "");
        blank["kind"] = 1.into();
        let d = draft_of(vec![blank]);
        assert_eq!(feed_options(&d.rows[0], &d.tokens()[0], &e)["none"], false);
        // Through the answer, by row id.
        let a = build(&request(vec![row(1, NATIVE_FEED)], "1"), &e, &Records::default()).unwrap();
        assert!(a["feedOptions"]["1"]["options"].as_array().unwrap().iter().any(|o| o["account"] == NATIVE_FEED));
    }

    #[test]
    fn xmr_at_a_price_reads_with_enough_digits() {
        // 412 LGO at 412 LGO per XMR is 1 XMR.
        assert_eq!(approx_xmr(412_000_000_000, 412_000_000_000), "1 XMR");
        assert_eq!(approx_xmr(165_800_000, 165_800_000), "1 XMR");
        assert_eq!(approx_xmr(5, 2), "2.5 XMR");
        assert_eq!(approx_xmr(1_250_000, 100_000), "12.5 XMR");
        assert_eq!(approx_xmr(1_234_567, 10_000), "123.46 XMR");
        assert_eq!(approx_xmr(1_234_567_890, 1_000_000), "1,234.57 XMR");
        assert_eq!(approx_xmr(12_346, 10_000), "1.2346 XMR");
        assert_eq!(approx_xmr(123, 1_000_000), "0.000123 XMR");
        assert_eq!(approx_xmr(1, 3), "0.33333333 XMR");
        assert_eq!(approx_xmr(0, 5), "0 XMR");
        // Up to 100 it has four decimals, from 100 two.
        assert_eq!(approx_xmr(99_999, 1000), "99.999 XMR");
        assert_eq!(approx_xmr(100_000, 1000), "100 XMR");
        assert_eq!(approx_xmr(100_005, 1000), "100.01 XMR");
        // Amounts past 2^53 stay exact.
        assert_eq!(approx_xmr(9_007_199_254_740_993_000_000, 1_000_000), "9,007,199,254,740,993 XMR");
        assert_eq!(approx_xmr(1, 0), "");
    }

    // The tests below call the whole answer, which reads the parameters (params.rs).

    fn request(rows: Vec<Value>, stake: &str) -> Value {
        let stake_id = rows[0]["id"].clone();
        let texts = default_param_texts(params::Net::Mainnet);
        json!({ "draft": { "rows": rows, "stakeId": stake_id,
                           "att": { "program": "aa".repeat(32), "image": "bb".repeat(32), "network": "Mainnet" },
                           "params": texts, "stake": stake },
                "balance": null, "choice": null, "plan": false })
    }

    fn checked(feed: &str, key_token: &str) -> Value {
        let mut r = row(1, feed);
        r["check"] = json!({ "key": format!("{feed}|{key_token}"), "ok": true, "reason": "", "code": "" });
        r
    }

    #[test]
    fn the_whole_answer_for_the_native_collateral() {
        let e = env();
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412");
        let a = build(&req, &e, &Records::default()).unwrap();
        for s in a["steps"].as_array().unwrap() {
            assert_eq!(s["problems"], json!([]), "{s}");
            assert_eq!(s["reason"], "");
        }
        assert_eq!(a["stakeSymbol"], "LGO");
        assert_eq!(a["stakeAsXmr"], "About 1 XMR at the feed's price.");
        assert_eq!(a["stakeCovers"], "At the minimum stake of 10% of the supply, it covers up to 10 XMR of zXMR.");
        assert!(a["feedLines"]["1"].as_str().unwrap().contains("412,000,000,000 base units per XMR"));
        assert_eq!(a["checkWanted"], json!({}));
        assert!(a["rulesSummary"][0]
            .as_str()
            .unwrap()
            .starts_with("Collateral 1 (LGO (native)): secure at 150%, liquidated below 120%"));
        assert_eq!(a["rulesGroups"][0]["title"], "Collateral 1 · LGO (native)");
        assert_eq!(a["rulesGroups"][0]["rows"][0], json!({ "label": "Secure at", "value": "150%" }));
        assert_eq!(a["rulesGroups"][0]["rows"][1], json!({ "label": "Liquidated below", "value": "120%" }));
        assert_eq!(a["rulesGroups"][1]["title"], "Fees and bonds");
        assert_eq!(a["rulesGroups"][1]["rows"][0], json!({ "label": "Curator fee", "value": "0%" }));
        assert_eq!(a["rulesGroups"].as_array().unwrap().len(), a["rulesSummary"].as_array().unwrap().len());
        assert_eq!(a["plan"], Value::Null);
        // The balance of the account.
        req["balance"] = "40000".into();
        let a = build(&req, &e, &Records::default()).unwrap();
        assert_eq!(a["stakeBalanceText"], "Your balance: 0.00004 LGO. That is more than you hold.");
        assert_eq!(a["stakeOverBalance"], true);
        req["balance"] = "500000000000".into();
        let a = build(&req, &e, &Records::default()).unwrap();
        assert_eq!(a["stakeBalanceText"], "Your balance: 500.00 LGO.");
        assert_eq!(a["stakeOverBalance"], false);
    }

    /// The market's token is made before the market opens: a stake the account cannot pay stops the form first.
    #[test]
    fn a_stake_above_the_balance_does_not_go_on() {
        let e = env();
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "50");
        req["plan"] = true.into();
        req["choice"] = json!({ "program": "aa".repeat(32), "config": "cc".repeat(32), "image_id": "bb".repeat(32), "exposure_cap": null });
        let mut answer = |balance: &str, fee: Option<u128>| {
            req["balance"] = balance.into();
            build(&req, &Env { fee, ..e.clone() }, &Records::default()).unwrap()
        };
        let stake = |a: &Value| a["steps"][3].clone();
        // 50 LGO are staked; the two fees come out of the same LGO.
        let fee = Some(27_000_000);
        let enough = answer("50040500000", fee);
        assert_eq!(stake(&enough)["problems"], json!([]));
        assert!(enough["plan"]["instruction"].is_string());
        for (balance, fee, message) in [
            ("49000000000", None, "You hold 49.00 LGO: lock less, or fund the curator's account."),
            ("0", fee, "You hold no LGO (native): lock less, or fund the curator's account."),
            (
                "50040499999",
                fee,
                "You hold 50.04 LGO, and the fee (about 0.027 LGO) comes out of it too: lock less, or fund the curator's account.",
            ),
        ] {
            let a = answer(balance, fee);
            assert_eq!(stake(&a)["problems"][0]["message"], message);
            assert_eq!(stake(&a)["reason"], "Needed before going on: a stake the account can pay.");
            assert_eq!(a["plan"], Value::Null, "nothing to send");
        }
        // A balance that was not read stops nothing.
        req["balance"] = Value::Null;
        assert_eq!(stake(&build(&req, &e, &Records::default()).unwrap())["problems"], json!([]));
    }

    #[test]
    fn the_reasons_before_going_on() {
        let e = env();
        let req = request(vec![row(1, "")], "");
        let a = build(&req, &e, &Records::default()).unwrap();
        let steps = a["steps"].as_array().unwrap();
        assert_eq!(steps.len(), SEQUENCE.len());
        assert_eq!(a["steps"][0]["reason"], "Needed before going on: price feed for collateral 1.");
        // The stake is asked with the bonds.
        assert_eq!(a["steps"][3]["reason"], "Needed before going on: stake.");
        for (i, s) in steps.iter().enumerate() {
            if ![0, 3].contains(&i) {
                assert_eq!(s["problems"], json!([]), "step {i}");
            }
        }
        assert_eq!(a["stakeAsXmr"], "");
        // A secure ratio under the liquidation ratio (the ratios' step), a timelock that is no time (the periods').
        let mut req = request(vec![row(1, "")], "");
        req["draft"]["rows"][0]["secure"] = "100".into();
        req["draft"]["params"]["timelock"] = "soon".into();
        let a = build(&req, &e, &Records::default()).unwrap();
        let reason = a["steps"][2]["reason"].as_str().unwrap();
        assert!(reason.contains("secure ratio of collateral 1 at least its liquidation ratio"), "{reason}");
        assert_eq!(a["steps"][2]["problems"][0]["message"], "The secure ratio is at least the liquidation ratio.");
        assert!(a["steps"][6]["reason"].as_str().unwrap().contains("market timelock"), "{}", a["steps"][6]["reason"]);
        assert_eq!(a["steps"][6]["problems"][0]["field"], "p_timelock");
    }

    #[test]
    fn what_the_program_refuses_of_the_whole_is_said_where_the_last_of_its_parameters_is_asked() {
        let e = env();
        let problems = |edit: &dyn Fn(&mut Value)| {
            let mut req = request(vec![checked(NATIVE_FEED, "native")], "412");
            edit(&mut req["draft"]["params"]);
            let a = build(&req, &e, &Records::default()).unwrap();
            a["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| {
                    s["problems"].as_array().unwrap().iter().map(|p| p["field"].as_str().unwrap().to_owned()).collect()
                })
                .collect::<Vec<Vec<String>>>()
        };
        // The curator fee (step 1) over the highest bond (step 3): refused with the bonds.
        let p = problems(&|p| p["curator_fee_bps"] = "20".into());
        assert_eq!(p[1], Vec::<String>::new());
        assert_eq!(p[3], ["params"]);
        // A reporter reward over 100%: with the penalties.
        let p = problems(&|p| p["reporter_reward_bps"] = "150".into());
        assert_eq!(p[4], ["params"]);
        // No smallest amount: with the amounts.
        let p = problems(&|p| p["min_amount"] = "0".into());
        assert_eq!(p[5], ["params"]);
        // A redemption count of zero: with the periods.
        let p = problems(&|p| p["redemptions_per_period"] = "0".into());
        assert_eq!(p[6], ["params"]);
        // A field that is no value: its own step, and the whole is not judged yet.
        let p = problems(&|p| p["min_confirmations"] = "many".into());
        assert_eq!(p[7], ["p_min_confirmations"]);
        // Every step is clear with the defaults.
        assert!(problems(&|_| {}).iter().all(Vec::is_empty));
    }

    #[test]
    fn the_steps_and_what_each_asks() {
        // Every step of the sequence is named, and a parameters' step is one of params' own.
        assert_eq!(step_names().len(), SEQUENCE.len());
        for &(kind, id, extra) in &SEQUENCE {
            match kind {
                "params" => assert!(params::STEPS.iter().any(|s| s.id == id), "{id}"),
                "collaterals" | "ratios" => assert_eq!((id, extra), ("", "")),
                other => panic!("a kind the page does not know: {other}"),
            }
            assert!(["", "stake"].contains(&extra));
        }
        // Each parameters' step is asked once, in the order params says, and the stake once.
        let asked: Vec<&str> = SEQUENCE.iter().filter(|s| s.0 == "params").map(|s| s.1).collect();
        assert_eq!(asked, params::STEPS.iter().map(|s| s.id).collect::<Vec<_>>());
        assert_eq!(SEQUENCE.iter().filter(|s| s.2 == "stake").count(), 1);
        // The stake is asked with the bonds. No step asks the attestation's exposure cap: a market opens with none.
        assert!(SEQUENCE.contains(&("params", "bonds", "stake")));
        assert!(SEQUENCE.iter().all(|s| s.2 != "cap"));
        assert!(m_has_no_cap(&meta(params::Net::Mainnet)));
        // The page is given them, each with its parameters and links.
        let m = meta(params::Net::Mainnet);
        let defs = m["wizardStepDefs"].as_array().unwrap();
        assert_eq!(defs.len(), SEQUENCE.len());
        assert_eq!(m["wizardSteps"], json!(step_names()));
        let keys = |i: usize| -> Vec<String> {
            defs[i]["items"].as_array().unwrap().iter().map(|f| f["key"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!(keys(1), ["curator_fee_bps"]);
        assert_eq!(keys(3), ["max_bond_bps", "handover_bond_bps", "min_stake_bps"]);
        assert_eq!(keys(5), ["min_amount", "max_per_operator", "max_spend_fee"]);
        assert_eq!(keys(7), ["min_confirmations"]);
        assert_eq!((defs[0]["kind"].as_str(), defs[2]["kind"].as_str()), (Some("collaterals"), Some("ratios")));
        assert_eq!(defs[3]["extra"], "stake");
        assert_eq!(defs[5]["extra"], "");
    }

    /// Nothing the wizard is given speaks of an exposure cap.
    fn m_has_no_cap(m: &Value) -> bool {
        !m.to_string().to_lowercase().contains("exposure")
    }

    #[test]
    fn two_collaterals_and_the_stake_in_the_second() {
        let e = env();
        let second = json!({ "id": 2, "kind": 1, "address": USDL,
            "info": { "id": USDL, "exists": true, "name": "USDL", "decimals": null },
            "infoError": "", "feed": USDL_FEED,
            "check": { "key": format!("{USDL_FEED}|{USDL}"), "ok": true }, "secure": "150", "liq": "120", "min": "1000" });
        let mut req = request(vec![checked(NATIVE_FEED, "native"), second], "165800000");
        req["draft"]["stakeId"] = 2.into();
        let a = build(&req, &e, &Records::default()).unwrap();
        for s in a["steps"].as_array().unwrap() {
            assert_eq!(s["problems"], json!([]), "{s}");
        }
        // USDL with no decimals: base units. 165.8 USDL's worth is 1 XMR.
        assert_eq!(a["stakeSymbol"], "USDL");
        assert_eq!(a["stakeAsXmr"], "About 1 XMR at the feed's price.");
        assert!(a["stakeCovers"].as_str().unwrap().contains("it covers up to 10 XMR"), "{}", a["stakeCovers"]);
        assert_eq!(a["tokens"]["2"]["display"], "USDL");
    }

    #[test]
    fn no_price_on_the_stake_feed() {
        let mut f = fixture();
        f["calls"]["oracle_status"]["feeds"][1]["price"] = Value::Null;
        let e = env_of(&f);
        let req = request(vec![checked(NATIVE_FEED, "native")], "412");
        let a = build(&req, &e, &Records::default()).unwrap();
        assert_eq!(a["stakeAsXmr"], "No price yet on the stake token's feed: it cannot be shown in XMR.");
        assert_eq!(a["stakeCovers"], "");
    }

    #[test]
    fn the_plan_is_asked_for_once_every_step_is_clear() {
        let e = env();
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412");
        req["plan"] = true.into();
        // No attestation choice yet: no plan.
        assert_eq!(build(&req, &e, &Records::default()).unwrap()["plan"], Value::Null);
        req["choice"] = json!({ "program": "aa".repeat(32), "config": "cc".repeat(32), "image_id": "bb".repeat(32), "exposure_cap": null });
        let a = build(&req, &e, &Records::default()).unwrap();
        assert_eq!(a["plan"]["title"], "Open a market");
        assert_eq!(a["plan"]["createToken"], true);
        // A step with a problem: no plan.
        req["draft"]["stake"] = "".into();
        assert_eq!(build(&req, &e, &Records::default()).unwrap()["plan"], Value::Null);
    }

    /// The wizard on `network`: the texts the form starts with, the answer for
    /// them, and the SetParams the plan sends.
    fn timelock_on(network: &str) -> (Value, Value, Value) {
        let mut e = env();
        e.network = network.to_owned();
        let texts = default_param_texts(e.net());
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412");
        req["draft"]["params"] = json!(texts);
        req["plan"] = true.into();
        req["choice"] = json!({ "program": "aa".repeat(32), "config": "cc".repeat(32), "image_id": "bb".repeat(32), "exposure_cap": null });
        let a = build(&req, &e, &Records::default()).unwrap();
        let instruction: Value = serde_json::from_str(a["plan"]["instruction"].as_str().expect("a plan")).unwrap();
        (json!(texts["timelock"]), a, instruction)
    }

    #[test]
    fn a_market_on_a_test_network_starts_with_the_timelock_of_the_table() {
        // docs/timing.md: 10 minutes on regtest, 3 hours on a test network.
        for (network, typed_want, ms, shown) in [
            ("regtest", "10", 600_000, "10 min"),
            ("stagenet", "3", 10_800_000, "3 h"),
            ("testnet", "3", 10_800_000, "3 h"),
        ] {
            let (typed, a, ix) = timelock_on(network);
            assert_eq!(typed, typed_want, "{network}");
            assert_eq!(ix["params"]["timelock"], ms, "{network}");
            assert_eq!(a["problems"], Value::Null);
            let summary =
                a["rulesSummary"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join(" ");
            assert!(summary.contains(&format!("Market timelock {shown}")), "{network}: {summary}");
            assert_eq!(
                a["timelockNote"],
                format!("A later change to these rules waits out the timelock ({shown}), and can then be executed at any time until it is cancelled."),
                "{network}"
            );
            // The open plan says what the approvals wait, and that they then stay until executed or cancelled.
            let caveats = a["plan"]["caveats"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ");
            assert!(caveats.contains(&format!("an approval waits out the market's timelock ({shown}), and can then be executed at any time until it is cancelled")), "{caveats}");
            assert!(!caveats.contains("expire"), "{caveats}");
        }
    }

    #[test]
    fn a_market_opens_with_its_networks_starting_values() {
        for (network, net) in [
            ("regtest", params::Net::Regtest),
            ("testnet", params::Net::Test),
            ("stagenet", params::Net::Test),
            ("mainnet", params::Net::Mainnet),
        ] {
            let (_, a, ix) = timelock_on(network);
            assert_eq!(a["problems"], Value::Null, "{network}");
            // What the form starts with is read in the unit it shows, and is what the market opens with.
            let want = serde_json::to_value(params::defaults(net)).unwrap();
            assert_eq!(ix["params"], want, "{network}");
        }
        // A regtest form shows "10" with "minutes": the periods summary reads it back as 10 minutes.
        let mut e = env();
        e.network = "regtest".to_owned();
        let mut req = request(vec![row(1, "")], "");
        req["draft"]["params"] = json!(default_param_texts(e.net()));
        let a = build(&req, &e, &Records::default()).unwrap();
        let summary = a["rulesSummary"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>();
        let periods = summary.iter().find(|l| l.starts_with("Periods:")).unwrap();
        assert!(periods.contains("Time to pay a deposit 10 min, Payment grace 24 min"), "{periods}");
    }

    #[test]
    fn mainnet_and_an_unnamed_network_keep_ten_days() {
        for network in ["mainnet", "Mainnet", ""] {
            let (typed, a, ix) = timelock_on(network);
            assert_eq!(typed, "10", "{network:?}");
            assert_eq!(ix["params"]["timelock"], 864_000_000, "{network:?}");
            assert!(a["timelockNote"].as_str().unwrap().contains("timelock (10 days)"), "{network:?}");
        }
        // The program's own defaults are the mainnet column.
        assert_eq!(zxmr_core::MarketParams::with_defaults(1000).timelock, 864_000_000);
    }

    #[test]
    fn a_timelock_that_is_no_time_has_no_note() {
        let e = env();
        let mut req = request(vec![row(1, "")], "");
        req["draft"]["params"]["timelock"] = "soon".into();
        assert_eq!(build(&req, &e, &Records::default()).unwrap()["timelockNote"], "");
    }

    // The attestation section: what exists, and what the draft comes to.

    fn att_request(att: Value, relayed: Value) -> Value {
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412");
        req["draft"]["att"] = att;
        req["relayed"] = relayed;
        req
    }

    fn demo_records() -> Records {
        Records::from_json(&fixture()["calls"]["records"]).unwrap()
    }

    fn relayed_json(program: &str) -> Value {
        json!({ "program": program, "image": "", "network": "", "check": null,
                "source": { "max_fork_depth": 120, "retention": 1, "block_time": 1 } })
    }

    #[test]
    fn the_only_known_attestation_is_the_choice_with_nothing_picked() {
        let e = env();
        let a = build(&att_request(json!({}), Value::Null), &e, &demo_records()).unwrap();
        let att = &a["attestations"];
        assert_eq!(att["mode"], "one");
        assert_eq!(att["known"].as_array().unwrap().len(), 1);
        assert_eq!(att["selected"], att["known"][0]["key"]);
        assert_eq!(att["effective"]["image"], att["known"][0]["image"]);
        assert!(a["steps"][0]["problems"].as_array().unwrap().is_empty());
        assert_eq!(att["known"][0]["usedBy"], "Named by markets 1, 5, 6 and 8.");
    }

    #[test]
    fn several_known_attestations_leave_the_choice_to_the_person() {
        let e = env();
        let mut recs = demo_records();
        recs.markets[1].source.program = "ee".repeat(32);
        let a = build(&att_request(json!({}), Value::Null), &e, &recs).unwrap();
        assert_eq!(a["attestations"]["mode"], "pick");
        assert_eq!(a["attestations"]["selected"], "");
        let p = &a["steps"][0]["problems"][0];
        assert_eq!(p["field"], "attPick");
        assert_eq!(a["steps"][0]["reason"], "Needed before going on: the attestation the market trusts.");
        let key = a["attestations"]["known"][1]["key"].clone();
        let a = build(&att_request(json!({ "pick": key }), Value::Null), &e, &recs).unwrap();
        assert_eq!(a["attestations"]["effective"]["program"], "ee".repeat(32));
        assert!(a["steps"][0]["problems"].as_array().unwrap().is_empty());
    }

    #[test]
    fn with_none_known_the_attestation_is_pasted_as_base58_or_hex() {
        let e = env();
        let none = Records::default();
        let empty = att_request(json!({ "program": "", "image": "", "network": "" }), Value::Null);
        let a = build(&empty, &e, &none).unwrap();
        assert_eq!(a["attestations"]["mode"], "paste");
        assert_eq!(a["steps"][0]["problems"][0]["field"], "attProgram");
        let id: [u8; 32] = [0xaa; 32];
        let b58 = crate::address::encode(&id);
        let typed = json!({ "program": b58, "image": "bb".repeat(32), "network": "Mainnet" });
        let a = build(&att_request(typed, Value::Null), &e, &none).unwrap();
        assert!(a["steps"][0]["problems"].as_array().unwrap().is_empty());
        assert_eq!(a["attestations"]["effective"]["program"], "aa".repeat(32));
        assert_eq!(a["attestations"]["pasted"], b58);
        // Pasting on top of a known one: the fields are what counts.
        let typed = json!({ "other": true, "program": "ab".repeat(32), "image": "", "network": "Mainnet" });
        let a = build(&att_request(typed, Value::Null), &e, &demo_records()).unwrap();
        assert_eq!(a["attestations"]["mode"], "paste");
        assert_eq!(a["attestations"]["back"], true);
        assert_eq!(a["steps"][0]["problems"][0]["field"], "attImage");
    }

    #[test]
    fn what_the_attestation_lets_the_parameters_be_is_known_of_the_relayed_one_only() {
        let e = env();
        let recs = demo_records();
        let program = recs.markets[0].source.program.clone();
        let relayed = relayed_json(&program);
        let a = build(&att_request(json!({}), relayed.clone()), &e, &recs).unwrap();
        assert_eq!(a["attestations"]["known"].as_array().unwrap().len(), 1);
        assert_eq!(a["attestations"]["effective"]["relayed"], true);
        // Another attestation chosen: this node's facts are not its.
        let other = att_request(
            json!({ "other": true, "program": "ee".repeat(32), "image": "bb".repeat(32), "network": "Mainnet" }),
            relayed,
        );
        let b = build(&other, &e, &recs).unwrap();
        assert_eq!(b["attestations"]["effective"]["relayed"], false);
        // The relayed one's tiny retention makes the parameters unacceptable; the other's are not checked against it.
        assert!(!a["steps"][6]["problems"].as_array().unwrap().is_empty());
        assert!(b["steps"][6]["problems"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_known_attestation_without_an_image_id_is_marked_under_the_list() {
        let e = env();
        let a = build(&att_request(json!({}), relayed_json(&"cd".repeat(32))), &e, &Records::default()).unwrap();
        assert_eq!(a["attestations"]["mode"], "one");
        let p = &a["steps"][0]["problems"][0];
        assert_eq!(p["field"], "attPick");
        assert!(p["message"].as_str().unwrap().starts_with("Its image id is not known yet"));
    }
}
