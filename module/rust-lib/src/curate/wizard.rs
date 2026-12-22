//! The Open a market wizard's rules: each step's problems, what the draft
//! comes to in words (the feed's line, the stake and the cap at the feed's
//! price, the rules in a summary) and, once asked, the plan that opens the
//! market. Stateless: the view keeps the draft and sends it with each call.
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

/// The steps' names.
pub const STEPS: [&str; 3] = ["Collaterals", "Rates and fees", "Stake and cap"];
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
/// field starts with it, the market's defaults).
pub fn meta(test: bool) -> Value {
    json!({
        "wizardSteps": STEPS,
        "networks": NETWORKS,
        "wizardRatios": { "secure": SECURE, "liq": LIQ, "min": MIN },
        "wizardParams": default_param_texts(test),
    })
}

/// Every parameter as a field starts with it: `MarketParams`' defaults, with
/// the short timelock where `test` ([`params::defaults`]).
pub fn default_param_texts(test: bool) -> BTreeMap<String, String> {
    let d = params::defaults(test);
    params::groups()
        .iter()
        .flat_map(|(_, fs)| fs.iter())
        .map(|f| (f.key.to_owned(), params::input(f, &d, test)))
        .collect()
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
    let addr_ok = fmt::is_account(&fmt::hex(addr));
    let id = if native {
        fmt::NATIVE_TOKEN.to_owned()
    } else if addr_ok {
        fmt::hex(addr)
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
            problem = "A token is its definition account: 64 hexadecimal digits.".into();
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
        format!("token {}", fmt::short(&id, 4))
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
    cap: String,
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
            cap: text_of(&d["cap"]),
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
    format!("{}|{}", fmt::hex(&row.feed), fmt::token_arg(&ts.id))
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
    fmt::is_account(&fmt::hex(v))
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
        let feed = fmt::hex(&r.feed);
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
    let feed = fmt::hex(&r.feed);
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

// ── Step 2: the ratios and the parameters ───────────────────────────────

fn step2(d: &Draft, ts: &[TokenState], env: &Env) -> Vec<Problem> {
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
    let mut p = params::defaults(env.is_test());
    let mut clean = true;
    for (_, fields) in params::groups() {
        for f in *fields {
            let text = d.params.get(f.key).map_or("", String::as_str);
            let read = params::parse(f, text, env.is_test()).and_then(|v| params::set(&mut p, f.key, v));
            if let Err(message) = read {
                clean = false;
                out.push(Problem::new(format!("p_{}", f.key), f.label.to_lowercase(), message));
            }
        }
    }
    if clean {
        if let Err(message) = params::validate(&p, env.source.as_ref()) {
            out.push(Problem::new("params", "parameters the program accepts", message));
        }
    }
    out
}

// ── Step 3: the stake and the cap ───────────────────────────────────────

/// Text typed as an amount of a token (decimal, with the token's decimals if
/// the wizard knows them; else raw units), in units; `None` if it is not one,
/// or is above a `u128`.
pub fn parse_units(text: &str, meta: Option<&TokenMeta>) -> Option<u128> {
    let t: String = text.trim().chars().filter(|&c| c != ',').collect();
    fmt::parse_decimal(&t, meta.and_then(|m| m.decimals).unwrap_or(0))
}

fn step3(d: &Draft, meta: Option<&TokenMeta>) -> Vec<Problem> {
    let mut out = vec![];
    if parse_units(&d.stake, meta).is_none_or(|s| s == 0) {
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
    let cap = d.cap.trim();
    if !cap.is_empty() && fmt::parse_xmr(cap).is_none() {
        out.push(Problem::new(
            "cap",
            "attestation exposure cap",
            "An amount of XMR (up to 12 decimals), or empty for none.",
        ));
    }
    out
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
            f.age_ms.map(|a| format!(", {} old", fmt::duration(a))).unwrap_or_default()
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
    format!("XMR / {} · {}", env.token_label(&f.quote), fmt::short(&f.account, 4))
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
    let chosen = fmt::hex(&r.feed);
    if !chosen.is_empty() && !options.iter().any(|o| o["account"] == chosen.as_str()) {
        let label = env.feed_at(&chosen, None).map_or_else(|| fmt::short(&chosen, 6), |f| feed_label(env, f));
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

/// Base units of a token, `num / den`, for reading: in its units if the
/// wizard knows its decimals (3 significant digits below 1, 2 decimals from
/// 1, none from 1,000), else as base units. "" if it does not fit.
fn approx_units(num: u128, den: u128, meta: Option<&TokenMeta>) -> String {
    let Some(decimals) = meta.and_then(|m| m.decimals) else {
        return match scaled(num, den, 0) {
            Some(q) => format!("{} base units", fmt::count(q)),
            None => String::new(),
        };
    };
    let sym =
        meta.and_then(|m| m.symbol.as_deref()).filter(|s| !s.is_empty()).map(|s| format!(" {s}")).unwrap_or_default();
    // x = num / unit, in the token's units.
    let Some(unit) = 10u128.checked_pow(decimals).and_then(|u| den.checked_mul(u)) else { return String::new() };
    let ge = |k: u128| unit.checked_mul(k).is_none_or(|t| num >= t);
    let body = if ge(1000) {
        scaled(num, unit, 0).map(|q| grouped_fixed(q, 0))
    } else if ge(1) {
        scaled(num, unit, 2).map(|q| grouped_fixed(q, 2))
    } else if num == 0 {
        Some("0".to_owned())
    } else {
        // Three significant digits: the first digit is at the j-th decimal.
        let j = (1..=30u32)
            .find(|j| 10u128.checked_pow(*j).and_then(|p| num.checked_mul(p)).is_none_or(|t| t >= unit))
            .unwrap_or(30);
        scaled(num, unit, j + 2).map(|q| grouped_fixed(q, j + 2))
    };
    match body {
        Some(b) => format!("{b}{sym}"),
        None => String::new(),
    }
}

// ── The answer ──────────────────────────────────────────────────────────

fn min_stake_bps(d: &Draft) -> u128 {
    params::field("min_stake_bps")
        .and_then(|f| params::parse(f, d.params.get("min_stake_bps").map_or("", String::as_str), false).ok())
        .unwrap_or(0)
}

/// The text of a parameter's value, as it reads on a page.
fn value_text(f: &params::Field, v: u128) -> Option<String> {
    let mut p = params::defaults(false);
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
/// words: the delay, the time a change then has to be executed, and that it
/// expires after that. "" while the draft's timelock is not a time.
fn timelock_note(d: &Draft, test: bool) -> String {
    let typed = d.params.get("timelock").map_or("", String::as_str);
    let Some(ms) = params::field("timelock").and_then(|f| params::parse(f, typed, test).ok()) else {
        return String::new();
    };
    let t = fmt::duration(u64::try_from(ms).unwrap_or(u64::MAX));
    format!(
        "A later change to these rules waits out the timelock ({t}), can then be executed for {t} more, and expires, unexecuted, after that."
    )
}

/// The rules of step 2 in words: each collateral's ratios, then each group
/// of parameters.
fn rules_summary(d: &Draft, ts: &[TokenState], test: bool) -> Vec<String> {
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
    for (group, fields) in params::groups() {
        let parts: Vec<String> = fields
            .iter()
            .map(|f| {
                let typed = d.params.get(f.key).map_or("", String::as_str);
                let shown = params::parse(f, typed, test)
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
fn rules_groups(d: &Draft, ts: &[TokenState], test: bool) -> Vec<Value> {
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
    for (group, fields) in params::groups() {
        let rows: Vec<Value> = fields
            .iter()
            .map(|f| {
                let typed = d.params.get(f.key).map_or("", String::as_str);
                let shown = params::parse(f, typed, test)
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
        cap: d.cap.clone(),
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
///              "params": { "<key>": "<text>" }, "stake": "", "cap": "" },
///   "balance": null | "<raw units>",   // what the account holds of the stake token, if read
///   "relayed": null | { "program", "image", "network", "check": <programCheck> | null,
///                       "source": { "max_fork_depth", "retention", "block_time" } | null },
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
///   "capPiconero": "" | "200000000000",   // the exposure cap, as attestation_choice takes it
///   "checkWanted": { "<row id>": { "key", "feed", "token" } },  // rows whose feed must be
///                    // checked now (feed_check(feed, token) -> the row's `check` with this key)
///   "stakeSymbol": "LGO" | "the stake token",
///   "stakeAsXmr": "" | "About 1 XMR at the feed's price." | "No price yet on the stake token's feed: …",
///   "capAsStake": "" | "About 824 LGO at the feed's price." | "No price yet …",
///   "stakeCovers": "" | "At the minimum stake of 10% of the supply, it covers up to 10 XMR of zXMR.",
///   "suggestedStake": "" | "Suggested: about 8,240 LGO covers the minimum stake of 10% for the whole exposure cap.",
///   "stakeBalanceText": "" | "Your balance: 0.00004 LGO." [+ " That is more than you hold."],
///   "stakeOverBalance": false,
///   "timelockNote": "" | "A later change to these rules waits out the timelock (10 min), can then be executed for 10 min more, and expires, unexecuted, after that.",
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
    let problems = [step1(&d, &ts, &env), step2(&d, &ts, &env), step3(&d, stake_meta.as_ref())];

    let stake_price = feed_price(&env, &d.rows[d.stake_row()].feed);
    let stake = parse_units(&d.stake, stake_meta.as_ref()).filter(|s| *s > 0);
    let cap_pico = Some(d.cap.trim()).filter(|c| !c.is_empty()).and_then(fmt::parse_xmr);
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
    let cap_as_stake = match (cap_pico, stake_price) {
        (None, _) => String::new(),
        (Some(_), None) => format!("No price yet on the stake token's feed: it cannot be shown in {stake_symbol}."),
        (Some(c), Some(p)) => match u128::from(c).checked_mul(p) {
            Some(num) => at_price(approx_units(num, fmt::PICONERO, stake_meta.as_ref())),
            None => String::new(),
        },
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
    let suggested_stake = match (cap_pico, stake_price) {
        (Some(c), Some(p)) if bps > 0 => {
            // stake = cap (in XMR) * price * bps / 10000.
            let num = u128::from(c).checked_mul(p).and_then(|x| x.checked_mul(bps));
            match num {
                Some(num) => {
                    let u = approx_units(num, fmt::PICONERO * 10_000, stake_meta.as_ref());
                    if u.is_empty() {
                        u
                    } else {
                        format!(
                            "Suggested: about {u} covers the minimum stake of {} for the whole exposure cap.",
                            fmt::bps(u64::try_from(bps).unwrap_or(u64::MAX))
                        )
                    }
                }
                None => String::new(),
            }
        }
        _ => String::new(),
    };

    let balance = request["balance"]
        .as_str()
        .and_then(|b| b.trim().parse::<u128>().ok())
        .or_else(|| request["balance"].as_u64().map(u128::from));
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
        "capPiconero": cap_pico.map(|c| c.to_string()).unwrap_or_default(),
        "checkWanted": wanted,
        "stakeSymbol": stake_symbol,
        "stakeAsXmr": stake_as_xmr,
        "capAsStake": cap_as_stake,
        "stakeCovers": stake_covers,
        "suggestedStake": suggested_stake,
        "stakeBalanceText": balance_text,
        "stakeOverBalance": over,
        "timelockNote": timelock_note(&d, env.is_test()),
        "rulesSummary": rules_summary(&d, &ts, env.is_test()),
        "rulesGroups": rules_groups(&d, &ts, env.is_test()),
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
            "params": {}, "stake": "", "cap": "" }))
    }

    fn meta_of(symbol: &str, decimals: u32) -> TokenMeta {
        TokenMeta { symbol: Some(symbol.into()), decimals: Some(decimals) }
    }

    #[test]
    fn the_wizard_constants() {
        // `meta` reads the parameters (another file); the rest is fixed.
        assert_eq!(STEPS, ["Collaterals", "Rates and fees", "Stake and cap"]);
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
            "A token is its definition account: 64 hexadecimal digits."
        );
        let waiting = token_state(1, USDL, &Value::Null, "");
        assert!(waiting.problem.is_empty() && !waiting.loaded && waiting.id == USDL);
        assert_eq!(waiting.display, format!("token {}…{}", &USDL[..4], &USDL[60..]));
        let info = json!({ "id": USDL.to_uppercase(), "exists": true, "name": "USDL", "decimals": 6 });
        let loaded = token_state(1, USDL, &info, "");
        assert!(loaded.loaded && loaded.fresh);
        assert_eq!(loaded.meta, Some(meta_of("USDL", 6)));
        assert_eq!(loaded.display, "USDL");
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

    #[test]
    fn step_three_the_stake_and_the_cap() {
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
        d.cap = "lots".into();
        assert_eq!(reason(&step3(&d, Some(&lgo))), "Needed before going on: stake; attestation exposure cap.");
        d.stake = "50".into();
        d.cap = "2".into();
        assert!(step3(&d, Some(&lgo)).is_empty());
        d.cap = "  ".into();
        assert!(step3(&d, Some(&lgo)).is_empty(), "no cap is none");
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
        assert!(line.starts_with("XMR / LGO (native) · 462d…d572 · 412,000,000,000 base units per XMR"), "{line}");
        assert!(line.contains(" old"), "{line}");
        assert_eq!(feed_price(&e, NATIVE_FEED), Some(412_000_000_000));
        assert_eq!(feed_price(&e, USDL_FEED), Some(165_800_000));
        assert_eq!(feed_price(&e, "nope"), None);
        // A feed with no price yet.
        let mut f = fixture();
        f["calls"]["oracle_status"]["feeds"][1]["price"] = Value::Null;
        f["calls"]["oracle_status"]["feeds"][1]["ageMs"] = Value::Null;
        f["calls"]["oracle_status"]["feeds"][1]["state"] = "stale".into();
        let e = env_of(&f);
        assert_eq!(feed_price(&e, NATIVE_FEED), None);
        assert_eq!(
            feed_line(&e, NATIVE_FEED),
            "XMR / LGO (native) · 462d…d572 · no price yet (stale: deposits wait for a new price)"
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
        assert_eq!(opts.last().unwrap()["label"], "ababab…ababab");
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
        let a = build(&request(vec![row(1, NATIVE_FEED)], "1", ""), &e, &Records::default()).unwrap();
        assert!(a["feedOptions"]["1"]["options"].as_array().unwrap().iter().any(|o| o["account"] == NATIVE_FEED));
        assert_eq!(a["capPiconero"], "");
        let a = build(&request(vec![row(1, NATIVE_FEED)], "1", "2"), &e, &Records::default()).unwrap();
        assert_eq!(a["capPiconero"], "2000000000000");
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

    #[test]
    fn a_token_at_a_price_reads_in_its_units() {
        let lgo = fmt::native_meta();
        // 2 XMR at 412 LGO per XMR.
        assert_eq!(approx_units(2 * 412_000_000_000, 1, Some(&lgo)), "824 LGO");
        assert_eq!(approx_units(2_500_000_000, 1, Some(&lgo)), "2.5 LGO");
        assert_eq!(approx_units(2_000_000_000, 1, Some(&lgo)), "2 LGO");
        assert_eq!(approx_units(1_234_567_890_000, 1, Some(&lgo)), "1,235 LGO");
        assert_eq!(approx_units(999_999_999_999, 1, Some(&lgo)), "1,000 LGO");
        assert_eq!(approx_units(123_456_789, 1, Some(&lgo)), "0.123 LGO");
        assert_eq!(approx_units(500_000_000, 1, Some(&lgo)), "0.5 LGO");
        assert_eq!(approx_units(5_000, 1, Some(&lgo)), "0.000005 LGO");
        assert_eq!(approx_units(999_600_000, 1, Some(&lgo)), "1 LGO");
        assert_eq!(approx_units(0, 1, Some(&lgo)), "0 LGO");
        // No decimals known: base units, rounded.
        assert_eq!(approx_units(331_600_000, 1, None), "331,600,000 base units");
        assert_eq!(approx_units(5, 2, None), "3 base units");
        let nodec = TokenMeta { symbol: Some("USDL".into()), decimals: None };
        assert_eq!(approx_units(165_800_000, 1, Some(&nodec)), "165,800,000 base units");
        // No symbol.
        assert_eq!(approx_units(2_000_000, 1, Some(&TokenMeta { symbol: None, decimals: Some(6) })), "2");
        // A ratio: 2 XMR (2e12 piconero) at 165.8 USDL per XMR (price in base units).
        assert_eq!(
            approx_units(2_000_000_000_000 * 165_800_000, fmt::PICONERO, Some(&meta_of("USDL", 6))),
            "331.6 USDL"
        );
    }

    // The tests below call the whole answer, which reads the parameters (params.rs).

    fn request(rows: Vec<Value>, stake: &str, cap: &str) -> Value {
        let stake_id = rows[0]["id"].clone();
        let texts = default_param_texts(false);
        json!({ "draft": { "rows": rows, "stakeId": stake_id,
                           "att": { "program": "aa".repeat(32), "image": "bb".repeat(32), "network": "Mainnet" },
                           "params": texts, "stake": stake, "cap": cap },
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
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412", "2");
        let a = build(&req, &e, &Records::default()).unwrap();
        for s in a["steps"].as_array().unwrap() {
            assert_eq!(s["problems"], json!([]), "{s}");
            assert_eq!(s["reason"], "");
        }
        assert_eq!(a["stakeSymbol"], "LGO");
        assert_eq!(a["stakeAsXmr"], "About 1 XMR at the feed's price.");
        assert_eq!(a["capAsStake"], "About 824 LGO at the feed's price.");
        assert_eq!(
            a["suggestedStake"],
            "Suggested: about 82.4 LGO covers the minimum stake of 10% for the whole exposure cap."
        );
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

    #[test]
    fn the_reasons_before_going_on() {
        let e = env();
        let req = request(vec![row(1, "")], "", "lots");
        let a = build(&req, &e, &Records::default()).unwrap();
        assert_eq!(a["steps"][0]["reason"], "Needed before going on: price feed for collateral 1.");
        assert_eq!(a["steps"][1]["problems"], json!([]));
        assert_eq!(a["steps"][2]["reason"], "Needed before going on: stake; attestation exposure cap.");
        assert_eq!(a["stakeAsXmr"], "");
        // A secure ratio under the liquidation ratio, a timelock that is no time.
        let mut req = request(vec![row(1, "")], "", "");
        req["draft"]["rows"][0]["secure"] = "100".into();
        req["draft"]["params"]["timelock"] = "soon".into();
        let a = build(&req, &e, &Records::default()).unwrap();
        let reason = a["steps"][1]["reason"].as_str().unwrap();
        assert!(reason.contains("secure ratio of collateral 1 at least its liquidation ratio"), "{reason}");
        assert!(reason.contains("timelock"), "{reason}");
        assert_eq!(a["steps"][1]["problems"][0]["message"], "The secure ratio is at least the liquidation ratio.");
    }

    #[test]
    fn two_collaterals_and_the_stake_in_the_second() {
        let e = env();
        let second = json!({ "id": 2, "kind": 1, "address": USDL,
            "info": { "id": USDL, "exists": true, "name": "USDL", "decimals": null },
            "infoError": "", "feed": USDL_FEED,
            "check": { "key": format!("{USDL_FEED}|{USDL}"), "ok": true }, "secure": "150", "liq": "120", "min": "1000" });
        let mut req = request(vec![checked(NATIVE_FEED, "native"), second], "165800000", "2");
        req["draft"]["stakeId"] = 2.into();
        let a = build(&req, &e, &Records::default()).unwrap();
        for s in a["steps"].as_array().unwrap() {
            assert_eq!(s["problems"], json!([]), "{s}");
        }
        // USDL with no decimals: base units. 165.8 USDL's worth is 1 XMR.
        assert_eq!(a["stakeSymbol"], "USDL");
        assert_eq!(a["stakeAsXmr"], "About 1 XMR at the feed's price.");
        assert!(a["stakeCovers"].as_str().unwrap().contains("it covers up to 10 XMR"), "{}", a["stakeCovers"]);
        assert_eq!(a["capAsStake"], "About 331,600,000 base units at the feed's price.");
        assert_eq!(a["tokens"]["2"]["display"], "USDL");
    }

    #[test]
    fn no_price_on_the_stake_feed() {
        let mut f = fixture();
        f["calls"]["oracle_status"]["feeds"][1]["price"] = Value::Null;
        let e = env_of(&f);
        let req = request(vec![checked(NATIVE_FEED, "native")], "412", "2");
        let a = build(&req, &e, &Records::default()).unwrap();
        assert_eq!(a["stakeAsXmr"], "No price yet on the stake token's feed: it cannot be shown in XMR.");
        assert_eq!(a["capAsStake"], "No price yet on the stake token's feed: it cannot be shown in LGO.");
        assert_eq!(a["stakeCovers"], "");
        assert_eq!(a["suggestedStake"], "");
    }

    #[test]
    fn the_plan_is_asked_for_once_every_step_is_clear() {
        let e = env();
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412", "2");
        req["plan"] = true.into();
        // No attestation choice yet: no plan.
        assert_eq!(build(&req, &e, &Records::default()).unwrap()["plan"], Value::Null);
        req["choice"] = json!({ "program": "aa".repeat(32), "config": "cc".repeat(32), "image_id": "bb".repeat(32), "exposure_cap": 2_000_000_000_000u64 });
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
        let texts = default_param_texts(e.is_test());
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412", "2");
        req["draft"]["params"] = json!(texts);
        req["plan"] = true.into();
        req["choice"] = json!({ "program": "aa".repeat(32), "config": "cc".repeat(32), "image_id": "bb".repeat(32), "exposure_cap": 2_000_000_000_000u64 });
        let a = build(&req, &e, &Records::default()).unwrap();
        let instruction: Value = serde_json::from_str(a["plan"]["instruction"].as_str().expect("a plan")).unwrap();
        (json!(texts["timelock"]), a, instruction)
    }

    #[test]
    fn a_market_on_a_test_network_starts_with_a_timelock_of_ten_minutes() {
        for network in ["regtest", "stagenet", "testnet"] {
            let (typed, a, ix) = timelock_on(network);
            assert_eq!(typed, "10", "{network}");
            assert_eq!(ix["params"]["timelock"], 600_000, "{network}");
            assert_eq!(a["problems"], Value::Null);
            let summary =
                a["rulesSummary"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join(" ");
            assert!(summary.contains("Timelock 10 min"), "{network}: {summary}");
            assert_eq!(
                a["timelockNote"],
                "A later change to these rules waits out the timelock (10 min), can then be executed for 10 min more, and expires, unexecuted, after that.",
                "{network}"
            );
            // The open plan says what the approvals wait, and that they expire.
            let caveats = a["plan"]["caveats"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ");
            assert!(caveats.contains("an approval waits out the market's timelock (10 min), can then be executed for 10 min more, and expires, unexecuted, after that"), "{caveats}");
        }
    }

    #[test]
    fn mainnet_and_an_unnamed_network_keep_seventy_two_hours() {
        for network in ["mainnet", "Mainnet", ""] {
            let (typed, a, ix) = timelock_on(network);
            assert_eq!(typed, "3", "{network:?}");
            assert_eq!(ix["params"]["timelock"], 259_200_000, "{network:?}");
            assert!(a["timelockNote"].as_str().unwrap().contains("timelock (3 days)"), "{network:?}");
        }
        // The program's own defaults are what they were.
        assert_eq!(zxmr_core::MarketParams::with_defaults(1000).timelock, 259_200_000);
    }

    #[test]
    fn a_timelock_that_is_no_time_has_no_note() {
        let e = env();
        let mut req = request(vec![row(1, "")], "", "");
        req["draft"]["params"]["timelock"] = "soon".into();
        assert_eq!(build(&req, &e, &Records::default()).unwrap()["timelockNote"], "");
    }

    // The attestation section: what exists, and what the draft comes to.

    fn att_request(att: Value, relayed: Value) -> Value {
        let mut req = request(vec![checked(NATIVE_FEED, "native")], "412", "2");
        req["draft"]["att"] = att;
        req["relayed"] = relayed;
        req
    }

    fn demo_records() -> Records {
        Records::from_json(&fixture()["calls"]["records"]).unwrap()
    }

    fn relayed_json(program: &str) -> Value {
        json!({ "program": program, "image": "", "network": "", "check": null,
                "source": { "max_fork_depth": 60, "retention": 1, "block_time": 1 } })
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
        assert!(!a["steps"][1]["problems"].as_array().unwrap().is_empty());
        assert!(b["steps"][1]["problems"].as_array().unwrap().is_empty());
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
