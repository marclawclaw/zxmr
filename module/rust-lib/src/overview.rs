//! The whole bridge at a glance, for the Overview page: what was minted, burned and is in circulation, the
//! collateral against what the vaults owe, the operators that came and went, and how the deposits and
//! redemptions ended, over every market, vault and operator. It reads the records and the feeds and nothing
//! of an account, so it is the same for everyone.
//!
//! What was minted is the sum of the minted deposits' credits, what circulates the sum of what the vaults
//! issued (a handover moves it from one vault to another, so the sum holds). What was burned is the rest: a
//! redemption burns its amount when it is requested, whatever becomes of it, and what no redemption burned
//! was burned against a liquidated vault (`RedeemLiquidated`), which leaves no record. The records are read one
//! by one while the chain moves, so a mint and its vault may disagree for one read: only a liquidated vault
//! makes the difference a burn.
//!
//! **Time.** Every request takes its id from one counter, so the ids order them, but LEZ keeps no date for a
//! mint, a burn, or a vault's opening or closing. Nothing here makes one up: the history is in the order of
//! the requests, and says so.
//!
//! Collateral tokens differ, so what they are worth is said in XMR, at each market's own feed.
//!
//! ```text
//! Amount: { amount: "<base units>", text: "4.75 zXMR" }      Plotted: Amount + { at: 0..1 of the axis }
//! Axis:   [ { at: 0..1, text: "2,000" } ]                    tone: "" | "wait" | "bad"
//! { "empty": "" or why there is nothing to show,
//!   "tiles": [ { key, label, value, caption } ],
//!   "supply": { minted, redeemed, liquidated, burned, circulating: Amount, line, note, empty,
//!               points: [ { id: 14 | null, kind: "mint" | "burn" | "liquidated", text,
//!                           minted, burned, circulating: Plotted } ], axis },      // running totals after it
//!   "collateral": { value, owed, stake: Amount (piconero), ratio: "154%" | "—",
//!                   tokens: [ { token, name, amount, text, value, vaults } ], notes: [text] },
//!   "vaults": [ { vault, market, operator, name, state: "" (it operates) or in words, stateTone,
//!                 ratio, ratioLine, ratioTone, collateral: Amount, value: Plotted | null, owed: Plotted,
//!                 detail, price } ],      // the ones not finished
//!   "vaultAxis": Axis,
//!   "operators": { joined, line, states: [ Part ],
//!                  came: [ { vault, market, operator, name, text } ], cameNote,    // newest vault first
//!                  went: [ { vault, market, operator, name, text, tone, at: ms | null } ], wentNote },
//!   "deposits", "redemptions": { count, line, outcomes: [ Part + { amount: Amount } ] },
//!   Part: { key, text, count, share: 0..1, tone }
//!   "markets": [ { market, minted, burned, circulating, value: Amount, vaults, ratio } ] }
//! ```

use std::collections::BTreeMap;

use monero_lightclient::wide::mul_div;
use serde_json::{json, Value};

use crate::curate::fmt::{self, PICONERO};
use crate::curate::health::big;
use crate::curate::model::{Env, Market, Price, Ratio, Records, Request, Status, Vault};

/// What the Overview page shows. Every sentence and every number on it is made here.
pub fn view(records: &Records, env: &Env) -> Value {
    let total = Supply::of(records, |_| true);
    let live: Vec<Backing> =
        records.vaults.iter().filter(|v| !v.is_finished()).map(|v| Backing::of(v, records, env)).collect();
    let held = Held::of(&live);
    let operators = operators(records, env);
    // A liquidated vault pays its holders in collateral and its reserve is its operator's (or a thief's): what
    // is still recorded in it backs nothing.
    let operating: Vec<&Vault> = records.vaults.iter().filter(|v| v.is_active()).collect();
    let reserves: u128 = operating.iter().map(|v| u128::from(v.held)).sum();
    let burned_by = match total.liquidated() {
        0 => counted(total.redemptions, "redemption", "redemptions"),
        _ => "For XMR or for collateral".to_owned(),
    };
    let mut answer = json!({
        "empty": if records.markets.is_empty() {
            "No market has been opened yet: nothing is minted, held or owed."
        } else {
            ""
        },
        "tiles": [
            tile("minted", "Minted", coins(total.minted, "zXMR"), counted(total.mints, "deposit", "deposits")),
            tile("burned", "Burned", coins(total.burned(), "zXMR"), burned_by),
            tile("circulating", "In circulation", coins(total.circulating, "zXMR"), counted(records.markets.len(), "market", "markets")),
            tile("collateral", "Collateral", held.value_text(), held.caption()),
            tile("reserves", "XMR in reserves", coins(reserves, "XMR"), counted(operating.len(), "operating vault", "operating vaults")),
            tile("operators", "Operators", format!("{} active", operators.active), format!("{} in all", fmt::count(operators.joined as u128))),
        ],
        "supply": supply(records, &total),
        "collateral": collateral(records, &live, &held, env),
        "operators": operators.json,
        "deposits": deposits(records),
        "redemptions": redemptions(records),
        "markets": records.markets.iter().map(|m| market(m, records, &live)).collect::<Vec<_>>(),
    });
    let (rows, axis) = vaults(live, env);
    answer["vaults"] = rows;
    answer["vaultAxis"] = axis;
    answer
}

fn tile(key: &str, label: &str, value: String, caption: String) -> Value {
    json!({ "key": key, "label": label, "value": value, "caption": caption })
}

// ── Words and numbers ───────────────────────────────────────────────────

/// "1 vault", "12 vaults".
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", fmt::count(n as u128), if n == 1 { one } else { many })
}

/// Piconero for reading: four decimals, or every digit of an amount smaller than they show.
fn coins(v: u128, unit: &str) -> String {
    let digits = if v < PICONERO / 10_000 { fmt::DECIMALS as u32 } else { 4 };
    format!("{} {unit}", fmt::xmr(v, digits))
}

/// What collateral is worth, which is no more exact than its price: two decimals, from 1 XMR up.
fn worth(v: u128) -> String {
    if v < PICONERO {
        coins(v, "XMR")
    } else {
        fmt::xmr_amount(v, 2)
    }
}

fn amount(v: u128, text: String) -> Value {
    json!({ "amount": v.to_string(), "text": text })
}

/// An amount with its place on an axis that ends at `top`.
fn plotted(v: u128, text: String, top: u128) -> Value {
    json!({ "amount": v.to_string(), "text": text, "at": part(v, top) })
}

/// `v` over `whole`, from 0 to 1: where a mark is drawn, never a number that is read.
fn part(v: u128, whole: u128) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (v as f64 / whole as f64).min(1.0)
    }
}

/// An axis from 0 that holds `most` piconero: where it ends, and its ticks, at most six, a round step (1, 2
/// or 5 times a power of ten) apart. From 10,000 XMR up they read 5K, 10K.
fn axis(most: u128) -> (u128, Value) {
    let step =
        (0..=37).flat_map(|e| [1, 2, 5].map(|m| m * 10u128.pow(e))).find(|step| step * 5 >= most).unwrap_or(most);
    let top = step * most.div_ceil(step).max(1);
    let text = |v: u128| match top / PICONERO {
        _ if v == 0 => "0".to_owned(),
        10_000_000.. => format!("{}M", fmt::xmr(v / 1_000_000, 2)),
        10_000.. => format!("{}K", fmt::xmr(v / 1_000, 2)),
        _ => fmt::xmr(v, fmt::DECIMALS as u32),
    };
    let ticks: Vec<Value> = if most == 0 {
        vec![json!({ "at": 0.0, "text": "0" })]
    } else {
        (0..=top / step).map(|i| json!({ "at": part(i * step, top), "text": text(i * step) })).collect()
    };
    (top, ticks.into())
}

// ── zXMR ────────────────────────────────────────────────────────────────

/// What a deposit minted, if it did.
fn minted(d: &Request) -> Option<u128> {
    (d.tag() == "Minted").then(|| big(&d.body()["credit"]))
}

fn burned(r: &Request) -> u128 {
    u128::from(r.amount.unwrap_or(0))
}

/// The zXMR of the bridge, or of one market.
#[derive(Default)]
struct Supply {
    minted: u128,
    mints: usize,
    /// Burned by redemptions.
    redeemed: u128,
    redemptions: usize,
    circulating: u128,
    /// Whether any of its vaults was liquidated: without one, only a redemption burns.
    any_liquidated: bool,
}

impl Supply {
    /// Over the markets `wanted` picks.
    fn of(records: &Records, wanted: impl Fn(u64) -> bool) -> Supply {
        let ours = |vault: u64| records.vault(vault).is_some_and(|v| wanted(v.market));
        let mut s = Supply::default();
        for credit in records.deposits.iter().filter(|d| ours(d.vault)).filter_map(minted) {
            s.minted += credit;
            s.mints += 1;
        }
        for r in records.redemptions.iter().filter(|r| ours(r.vault)) {
            s.redeemed += burned(r);
            s.redemptions += 1;
        }
        for v in records.vaults.iter().filter(|v| wanted(v.market)) {
            s.circulating += u128::from(v.issued);
            s.any_liquidated |= matches!(v.status, Status::Liquidated(_));
        }
        s
    }

    fn burned(&self) -> u128 {
        self.redeemed + self.liquidated()
    }

    /// Burned against liquidated vaults: what is gone that no redemption burned.
    fn liquidated(&self) -> u128 {
        if self.any_liquidated {
            self.minted.saturating_sub(self.circulating).saturating_sub(self.redeemed)
        } else {
            0
        }
    }
}

/// Under the history: a mint stands where its deposit was requested, and burns against liquidated vaults last.
const NOTE: &str = "In the order they were requested, oldest first: LEZ keeps no date for a mint or a burn. \
                    So only the latest totals are exact.";

/// The totals, and the running ones after each mint and burn, in the order of their requests.
fn supply(records: &Records, total: &Supply) -> Value {
    let mut steps: Vec<(Option<u64>, &str, u128, String)> = vec![];
    for d in &records.deposits {
        if let Some(credit) = minted(d) {
            steps.push((Some(d.id), "mint", credit, format!("Deposit {} minted {}", d.id, coins(credit, "zXMR"))));
        }
    }
    for r in &records.redemptions {
        let text = format!("Redemption {} burned {}", r.id, coins(burned(r), "zXMR"));
        steps.push((Some(r.id), "burn", burned(r), text));
    }
    steps.sort_by_key(|(id, ..)| *id);
    if total.liquidated() > 0 {
        let text = format!(
            "{} burned against liquidated or settled vaults, at times LEZ keeps no record of",
            coins(total.liquidated(), "zXMR")
        );
        steps.push((None, "liquidated", total.liquidated(), text));
    }
    let (top, ticks) = axis(total.minted);
    let (mut up, mut down) = (0u128, 0u128);
    let points: Vec<Value> = steps
        .into_iter()
        .map(|(id, kind, change, text)| {
            if kind == "mint" {
                up += change;
            } else {
                down += change;
            }
            let at = |v: u128| plotted(v, coins(v, "zXMR"), top);
            json!({ "id": id, "kind": kind, "text": text,
                    "minted": at(up), "burned": at(down), "circulating": at(up.saturating_sub(down)) })
        })
        .collect();
    let line = match (total.redeemed, total.liquidated()) {
        (0, 0) => "None has been burned.".to_owned(),
        (r, 0) => format!("Redemptions burned {}.", coins(r, "zXMR")),
        (0, l) => format!("Holders burned {} against liquidated or settled vaults.", coins(l, "zXMR")),
        (r, l) => {
            format!(
                "Redemptions burned {}, and holders burned {} against liquidated or settled vaults.",
                coins(r, "zXMR"),
                coins(l, "zXMR")
            )
        }
    };
    let zxmr = |v: u128| amount(v, coins(v, "zXMR"));
    json!({
        "minted": zxmr(total.minted), "redeemed": zxmr(total.redeemed), "liquidated": zxmr(total.liquidated()),
        "burned": zxmr(total.burned()), "circulating": zxmr(total.circulating),
        "line": line,
        "note": NOTE,
        "empty": if points.is_empty() { "Nothing has been minted yet." } else { "" },
        "points": points, "axis": ticks,
    })
}

// ── Collateral ──────────────────────────────────────────────────────────

/// `units` of a token in piconero, at `price`.
fn in_xmr(units: u128, price: Option<Price>) -> Option<u128> {
    mul_div(units, PICONERO, price?.collateral_per_xmr, false)
}

/// A vault that is not finished, with what its collateral is worth.
struct Backing<'a> {
    vault: &'a Vault,
    market: Option<&'a Market>,
    price: Option<Price>,
    /// In piconero; none with no price.
    value: Option<u128>,
}

impl<'a> Backing<'a> {
    fn of(vault: &'a Vault, records: &'a Records, env: &Env) -> Backing<'a> {
        let market = records.market(vault.market);
        let price = market.and_then(|m| env.price_of(m, vault.collateral_index));
        Backing { vault, market, price, value: in_xmr(vault.collateral, price) }
    }

    fn token(&self) -> Option<&'a str> {
        self.market?.collaterals.get(self.vault.collateral_index).map(|c| c.spec.token.as_str())
    }

    fn collateral_text(&self, env: &Env) -> String {
        fmt::units(self.vault.collateral, self.token().and_then(|t| env.token_meta(t)).as_ref())
    }

    /// Whether its price is older than its market accepts.
    fn stale(&self, env: &Env) -> bool {
        self.market.zip(self.price).is_some_and(|(m, p)| env.now.saturating_sub(p.updated_at) > m.params.max_price_age)
    }
}

/// What a group of vaults holds and owes.
#[derive(Default)]
struct Held {
    /// The collateral that has a price, in piconero, and what the vaults that hold it owe.
    value: u128,
    against: u128,
    /// What all of them owe. Not [`Vault::liable`], which a vault's own ratio counts: that adds a handover its
    /// receiver accepted, which the vault it comes from still owes, so a sum would count it twice.
    owed: u128,
    priced: usize,
    unpriced: usize,
}

impl Held {
    fn of<'a>(vaults: impl IntoIterator<Item = &'a Backing<'a>>) -> Held {
        let mut h = Held::default();
        for b in vaults {
            h.owed += b.vault.owed();
            match b.value {
                Some(v) => {
                    h.value = h.value.saturating_add(v);
                    h.against += b.vault.owed();
                    h.priced += 1;
                }
                None => h.unpriced += 1,
            }
        }
        h
    }

    /// As a vault's own ([`Vault::ratio`]): whole percent, half up.
    fn ratio(&self) -> Ratio {
        match self.against {
            _ if self.priced == 0 => Ratio::NoPrice,
            0 => Ratio::Infinite,
            owed => Ratio::Percent(mul_div(self.value, 200, owed, false).map_or(u128::MAX, |q| q.div_ceil(2))),
        }
    }

    fn value_text(&self) -> String {
        if self.priced == 0 && self.unpriced > 0 {
            "No price".to_owned()
        } else {
            worth(self.value)
        }
    }

    fn caption(&self) -> String {
        match self.ratio() {
            Ratio::Percent(_) => format!("{} of what is owed", self.ratio().text()),
            _ if self.owed == 0 => "Nothing is owed".to_owned(),
            _ => "No price to value it".to_owned(),
        }
    }
}

fn collateral(records: &Records, live: &[Backing], held: &Held, env: &Env) -> Value {
    let mut tokens: BTreeMap<&str, Vec<&Backing>> = BTreeMap::new();
    for b in live {
        tokens.entry(b.token().unwrap_or_default()).or_default().push(b);
    }
    let tokens: Vec<Value> = tokens
        .into_iter()
        .map(|(token, vaults)| {
            let units = vaults.iter().fold(0u128, |sum, b| sum.saturating_add(b.vault.collateral));
            let held = Held::of(vaults.iter().copied());
            json!({ "token": token, "name": env.token_label(token), "amount": units.to_string(),
                    "text": fmt::units(units, env.token_meta(token).as_ref()), "value": held.value_text(), "vaults": vaults.len() })
        })
        .collect();

    let stakes: Vec<Option<u128>> = records
        .markets
        .iter()
        .filter(|m| m.stake > 0)
        .map(|m| in_xmr(m.stake, env.price_of(m, m.stake_index)))
        .collect();
    let stake = stakes.iter().flatten().fold(0u128, |sum, v| sum.saturating_add(*v));

    let mut notes = vec![];
    if held.unpriced > 0 {
        notes.push(format!(
            "{} collateral with no price: the value and the ratio leave it out.",
            counted(held.unpriced, "vault has", "vaults have")
        ));
    }
    let stale = live.iter().filter(|b| b.stale(env)).count();
    if stale > 0 {
        notes.push(format!(
            "{} valued at a price older than the market accepts.",
            counted(stale, "vault is", "vaults are")
        ));
    }
    let unpriced = stakes.iter().filter(|s| s.is_none()).count();
    if unpriced > 0 {
        notes.push(format!(
            "{} no price: the first-loss stake leaves it out.",
            counted(unpriced, "market's stake has", "markets' stakes have")
        ));
    }
    json!({
        "value": amount(held.value, held.value_text()), "owed": amount(held.owed, coins(held.owed, "XMR")),
        "stake": amount(stake, worth(stake)), "ratio": held.ratio().text(), "tokens": tokens, "notes": notes,
    })
}

/// A row for each vault that is not finished, those that operate first, the ones that owe most before the
/// others, and the axis their collateral and what they owe share.
fn vaults(mut live: Vec<Backing>, env: &Env) -> (Value, Value) {
    live.sort_by_key(|b| (!b.vault.is_active(), std::cmp::Reverse(b.vault.liable()), b.vault.id));
    let most = live.iter().map(|b| b.vault.liable().max(b.value.unwrap_or(0))).max().unwrap_or(0);
    let (top, ticks) = axis(most);
    let row = |b: &Backing| {
        let v = b.vault;
        // A vault that operates needs no word for it.
        let (state, state_tone) = match Standing::of(v, b.market) {
            Standing::Active => ("", ""),
            // Its rate is fixed; it is listed until its holders have claimed and it is swept.
            Standing::Out if settled(v) => ("Settling", ""),
            Standing::Out => ("Liquidated", "bad"),
            s => (s.text(), "wait"),
        };
        let ratio = v.ratio(b.price.as_ref());
        let spec = b.market.and_then(|m| m.collaterals.get(v.collateral_index)).map(|c| &c.spec);
        let below = |bps: u32| v.is_active() && v.below(bps, b.price.as_ref());
        // 149.67% reads 150%: "just" below 150%, not at odds with it.
        let under = |bps: u32, what: &str| {
            let just = matches!(ratio, Ratio::Percent(p) if p * 100 >= u128::from(bps));
            format!("{}below its {} {what} ratio", if just { "just " } else { "" }, fmt::bps(bps.into()))
        };
        let (rule, ratio_tone) = match spec {
            Some(s) if below(s.liquidation_ratio_bps) => (under(s.liquidation_ratio_bps, "liquidation"), "bad"),
            Some(s) if below(s.secure_ratio_bps) => (under(s.secure_ratio_bps, "secure"), "wait"),
            Some(s) if v.is_active() => (format!("secure ratio {}", fmt::bps(s.secure_ratio_bps.into())), ""),
            _ => (String::new(), ""),
        };
        let stands = match ratio {
            Ratio::Percent(_) => ratio.text(),
            Ratio::Infinite => "Owes nothing".to_owned(),
            Ratio::NoPrice => "No price".to_owned(),
        };
        let owed = coins(v.liable(), "XMR");
        let collateral = b.collateral_text(env);
        json!({
            "vault": v.id, "market": v.market, "operator": v.operator, "name": env.display_name(&v.operator),
            "state": state, "stateTone": state_tone,
            "ratio": ratio.text(), "ratioTone": ratio_tone,
            "ratioLine": if rule.is_empty() { stands } else { format!("{stands} · {rule}") },
            "collateral": amount(v.collateral, collateral.clone()),
            "value": b.value.map(|x| plotted(x, worth(x), top)),
            "owed": plotted(v.liable(), owed.clone(), top),
            "detail": format!(
                "{collateral}{}, for {} owed",
                b.value.map(|x| format!(", worth {}", worth(x))).unwrap_or_default(),
                if v.liable() == 0 { "nothing" } else { &owed }
            ),
            "price": price_line(b, env),
        })
    };
    let rows: Vec<Value> = live.iter().map(row).collect();
    (rows.into(), ticks)
}

/// "165.80 USDL for 1 XMR, posted 2 min ago", with a word when its market would refuse it as too old.
fn price_line(b: &Backing, env: &Env) -> String {
    let Some(p) = b.price else { return "Its collateral has no price yet".to_owned() };
    let meta = b.token().and_then(|t| env.token_meta(t));
    format!(
        "{} for 1 XMR, posted {} ago{}",
        fmt::units(p.collateral_per_xmr, meta.as_ref()),
        fmt::duration(env.now.saturating_sub(p.updated_at)),
        if b.stale(env) { ": older than its market accepts" } else { "" }
    )
}

// ── Operators ───────────────────────────────────────────────────────────

/// Where a vault leaves its operator, best first: an operator stands where the first of its vaults does.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    Active,
    Waiting,
    Leaving,
    Out,
}

impl Standing {
    const ALL: [Standing; 4] = [Standing::Active, Standing::Waiting, Standing::Leaving, Standing::Out];

    fn of(v: &Vault, market: Option<&Market>) -> Standing {
        match (&v.status, &v.exit) {
            (Status::Closed | Status::Liquidated(_), _) => Standing::Out,
            (Status::Active, Some(_)) => Standing::Leaving,
            (Status::Active, None) if market.is_some_and(|m| v.is_waiting(m)) => Standing::Waiting,
            (Status::Active, None) => Standing::Active,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Standing::Active => "active",
            Standing::Waiting => "waiting",
            Standing::Leaving => "leaving",
            Standing::Out => "out",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Standing::Active => "Active",
            Standing::Waiting => "Waiting for approval",
            Standing::Leaving => "Leaving",
            Standing::Out => "Out",
        }
    }
}

struct Operators {
    joined: usize,
    active: usize,
    json: Value,
}

fn operators(records: &Records, env: &Env) -> Operators {
    let mut standing: BTreeMap<&str, Standing> = BTreeMap::new();
    for v in &records.vaults {
        let s = Standing::of(v, records.market(v.market));
        standing.entry(&v.operator).and_modify(|had| *had = s.min(*had)).or_insert(s);
    }
    let joined = standing.len();
    let count = |s: Standing| standing.values().filter(|had| **had == s).count();
    let states: Vec<Value> = Standing::ALL.iter().map(|s| outcome(s.key(), s.text(), "", count(*s), joined)).collect();

    let who = |v: &Vault, text: String| json!({ "vault": v.id, "market": v.market, "operator": v.operator, "name": env.display_name(&v.operator), "text": text });
    let mut opened: Vec<&Vault> = records.vaults.iter().collect();
    opened.sort_by_key(|v| std::cmp::Reverse(v.id));
    let came: Vec<Value> =
        opened.iter().map(|v| who(v, format!("opened vault {} in market {}", v.id, v.market))).collect();

    // The ones with a date first, the latest before the others.
    let mut went: Vec<(Option<u64>, &Vault, String, &str)> =
        opened.iter().filter_map(|v| departure(v).map(|(at, text, tone)| (at, *v, text, tone))).collect();
    went.sort_by_key(|(at, v, ..)| std::cmp::Reverse((*at, v.id)));
    let undated = went.iter().any(|(at, ..)| at.is_none());
    let went: Vec<Value> = went
        .into_iter()
        .map(|(at, v, text, tone)| {
            let mut row = who(v, text);
            row["at"] = json!(at);
            row["tone"] = tone.into();
            row
        })
        .collect();
    let json = json!({
        "joined": joined,
        "line": match joined {
            0 => "No operator has opened a vault yet.".to_owned(),
            n => format!("{} opened a vault.", counted(n, "operator has", "operators have")),
        },
        "states": states,
        "came": came, "cameNote": "Newest vault first. LEZ keeps no date for the opening of a vault.",
        "went": went,
        "wentNote": if undated { "LEZ keeps no date for a vault its operator closed." } else { "" },
    });
    Operators { joined, active: count(Standing::Active), json }
}

/// Whether `v` settled what it owed in collateral, as its operator announced: LEZ records it as a liquidation,
/// but nothing went wrong.
fn settled(v: &Vault) -> bool {
    matches!(&v.status, Status::Liquidated(l) if crate::curate::model::tag(&l["reason"]) == "Settled")
}

/// When and how a vault's operator went, if it did or is on its way: `(at, text, tone)`.
fn departure(v: &Vault) -> Option<(Option<u64>, String, &'static str)> {
    let id = v.id;
    match (&v.status, &v.exit) {
        (Status::Liquidated(l), _) => {
            let at = match big(&l["at"]) as u64 {
                0 => None,
                at => Some(at),
            };
            let on = at.map(|at| format!(" on {}", fmt::when_text(at))).unwrap_or_default();
            if settled(v) {
                let text = format!("had vault {id} settled in collateral{on}, as announced");
                return Some((at, text, ""));
            }
            let why = crate::exits::reason_words(&crate::curate::model::tag(&l["reason"]));
            Some((at, format!("had vault {id} liquidated{on}, for {why}"), "bad"))
        }
        (Status::Closed, _) => Some((None, format!("closed vault {id} in market {}", v.market), "")),
        (Status::Active, Some(exit)) => {
            // The notice starts when it leaves or is removed (`Bridge::leave`, `Bridge::remove_operator`).
            let at = exit.deadline.saturating_sub(exit.params.removal_notice);
            let since = fmt::when_text(at);
            // Once its settlement is announced the deadline no longer applies (`exits::exit`).
            let then = match exit.settling {
                Some(_) => format!("vault {id} is to settle what it owes in collateral"),
                None => format!("vault {id} must owe nothing by {}", fmt::when_text(exit.deadline)),
            };
            let text = match exit.kind.as_str() {
                "Removed" => format!("was removed from market {} on {since}: {then}", v.market),
                _ => format!("has been leaving market {} since {since}: {then}", v.market),
            };
            Some((Some(at), text, "wait"))
        }
        (Status::Active, None) => None,
    }
}

// ── Requests ────────────────────────────────────────────────────────────

/// One part of a whole that is counted.
fn outcome(key: &str, text: &str, tone: &str, count: usize, whole: usize) -> Value {
    json!({ "key": key, "text": text, "tone": tone, "count": count, "share": part(count as u128, whole as u128) })
}

/// The status of a request that is paid or burned for, when its vault was liquidated before it was served: its
/// owner can claim collateral now, rather than wait for the operator.
const TO_CLAIM: &str = "ToClaim";

fn stage(r: &Request, records: &Records) -> String {
    let tag = r.tag();
    let served_by_its_operator = matches!(tag.as_str(), "AwaitingKeyImage" | "Pending");
    if served_by_its_operator && records.vault(r.vault).is_some_and(|v| matches!(v.status, Status::Liquidated(_))) {
        return TO_CLAIM.to_owned();
    }
    tag
}

/// `requests` by how each ended: `kinds` are `(key, text, tone, the stages it holds)`.
fn outcomes(
    requests: &[Request],
    records: &Records,
    kinds: &[(&str, &str, &str, &[&str])],
    asked: impl Fn(&Request) -> u128,
    nouns: (&str, &str),
) -> Value {
    let parts: Vec<Value> = kinds
        .iter()
        .map(|(key, text, tone, tags)| {
            let of: Vec<&Request> = requests.iter().filter(|r| tags.contains(&stage(r, records).as_str())).collect();
            let sum = of.iter().map(|r| asked(r)).sum();
            let mut o = outcome(key, text, tone, of.len(), requests.len());
            o["amount"] = amount(sum, coins(sum, "XMR"));
            o
        })
        .collect();
    let sum = requests.iter().map(&asked).sum();
    let line = match requests.len() {
        0 => format!("No {} yet.", nouns.1),
        n => format!("{}, for {}.", counted(n, nouns.0, nouns.1), coins(sum, "XMR")),
    };
    json!({ "count": requests.len(), "line": line, "outcomes": parts })
}

fn deposits(records: &Records) -> Value {
    outcomes(
        &records.deposits,
        records,
        &[
            ("minted", "Minted", "", &["Minted"]),
            ("payment", "Waiting for the payment", "", &["AwaitingPayment"]),
            ("keyImage", "Paid, waiting for the operator", "", &["AwaitingKeyImage"]),
            ("defaulted", "Not minted, owed or paid collateral", "bad", &["Defaulted", TO_CLAIM]),
            ("cancelled", "Never paid, cancelled", "", &["Cancelled"]),
        ],
        // What it minted or is to mint, once the payment is proven; what was asked for before, and where the
        // record keeps nothing else.
        |d| match &d.body()["credit"] {
            Value::Null => u128::from(d.requested.unwrap_or(0)),
            credit => big(credit),
        },
        ("deposit", "deposits"),
    )
}

fn redemptions(records: &Records) -> Value {
    outcomes(
        &records.redemptions,
        records,
        &[
            ("paid", "Paid in XMR", "", &["Paid"]),
            ("pending", "Waiting to be paid", "", &["Pending"]),
            ("defaulted", "Defaulted, owed or paid collateral", "bad", &["Defaulted", "LateSettled", TO_CLAIM]),
        ],
        burned,
        ("redemption", "redemptions"),
    )
}

// ── Markets ─────────────────────────────────────────────────────────────

fn market(m: &Market, records: &Records, live: &[Backing]) -> Value {
    let s = Supply::of(records, |id| id == m.id);
    let own: Vec<&Backing> = live.iter().filter(|b| b.vault.market == m.id).collect();
    let held = Held::of(own.iter().copied());
    let zxmr = |v: u128| amount(v, coins(v, "zXMR"));
    json!({
        "market": m.id, "minted": zxmr(s.minted), "burned": zxmr(s.burned()), "circulating": zxmr(s.circulating),
        "vaults": own.len(), "value": amount(held.value, held.value_text()), "ratio": held.ratio().text(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curate::changes::testkit::{env_of, fixture, records_of};

    const XMR: u64 = 1_000_000_000_000;
    const DAY: u64 = 86_400_000;
    const NOW: u64 = 1_800_000_000_000;
    const USDL: &str = "aa";
    const DARK: &str = "bb";

    /// An id told apart by its first byte.
    fn id(byte: &str) -> String {
        byte.repeat(32)
    }

    fn xmr(tenths: u64) -> u64 {
        tenths * XMR / 10
    }

    fn market(id_: u64, token: String, feed: &str, secure: u32, stake: u128, approved: &[&str]) -> Value {
        json!({
            "id": id_, "curator": id("c0"), "params": fixture()["calls"]["records"]["market"][0]["params"],
            "source": { "max_fork_depth": 10, "retention": 100, "block_time": 120_000 },
            "collaterals": [{ "spec": { "token": token, "feed": id(feed), "feed_program": id("f0"),
                                        "secure_ratio_bps": secure, "liquidation_ratio_bps": 12_000 } }],
            "stake_index": 0, "stake": stake.to_string(),
            "approvals": approved.iter().map(|a| id(a)).collect::<Vec<_>>(),
        })
    }

    fn vault(id_: u64, market: u64, operator: &str, collateral: u128, more: Value) -> Value {
        let mut v = json!({ "id": id_, "market": market, "operator": id(operator), "collateral_index": 0,
                            "collateral": collateral.to_string(), "status": "Active" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    /// A bridge whose numbers add up, worked out by hand: 28 zXMR minted, 5 burned by redemptions, 4 against
    /// the liquidated vault 7, 19 left. Vault 4 handed 2.5 over to vault 5. Market 1 takes USDL at 160 an XMR,
    /// market 2 LGO at 400, market 3 a token with no price.
    fn bridge() -> Value {
        let usdl = 1_000_000u128;
        let lgo = 1_000_000_000u128;
        let mut rules = fixture()["calls"]["records"]["market"][0]["params"].clone();
        rules["removal_notice"] = (4 * DAY).into();
        json!({
            "market": [
                market(1, id(USDL), "f1", 15_000, 3_200 * usdl, &["a1", "a2", "a3"]),
                market(2, fmt::NATIVE_TOKEN.into(), "f2", 14_000, 2_000 * lgo, &["a1"]),
                market(3, id(DARK), "f3", 15_000, 50, &["a5"]),
            ],
            "vault": [
                vault(4, 1, "a1", 2_400 * usdl, json!({ "issued": xmr(60), "to_be_issued": xmr(30), "unpaid": xmr(30),
                                                        "to_be_redeemed": xmr(15), "held": xmr(80) })),
                vault(5, 1, "a2", 935 * usdl, json!({ "issued": xmr(25), "to_be_issued": xmr(175) / 10, "held": xmr(50),
                    "exit": { "kind": "Leaving", "deadline": NOW + DAY, "params": rules } })),
                vault(6, 2, "a1", 3_000 * lgo, json!({ "issued": xmr(50), "held": xmr(50) })),
                vault(7, 1, "a3", 480 * usdl, json!({ "issued": xmr(25), "held": xmr(90),
                    "status": { "Liquidated": { "reason": "Undercollateralized", "at": NOW - 5 * DAY, "swept": false } } })),
                vault(8, 1, "a4", 0, json!({ "status": "Closed" })),
                vault(9, 3, "a5", 500, json!({ "issued": xmr(30), "held": xmr(30) })),
                vault(10, 1, "a6", 320 * usdl, json!({})),
                vault(24, 2, "a4", 400 * lgo, json!({})),
            ],
            "deposit": [
                { "id": 23, "vault": 9, "requested": xmr(30), "status": { "Minted": { "credit": xmr(30) } } },
                { "id": 11, "vault": 4, "requested": xmr(100), "status": { "Minted": { "credit": xmr(100) } } },
                { "id": 12, "vault": 7, "requested": xmr(90), "status": { "Minted": { "credit": xmr(80) } } },
                { "id": 13, "vault": 6, "requested": xmr(50), "status": { "Minted": { "credit": xmr(50).to_string() } } },
                { "id": 14, "vault": 8, "requested": xmr(20), "status": { "Minted": { "credit": xmr(20) } } },
                { "id": 17, "vault": 4, "requested": xmr(30), "status": { "AwaitingPayment": { "deadline": NOW } } },
                { "id": 18, "vault": 5, "requested": xmr(20), "status": { "AwaitingKeyImage": { "credit": xmr(175) / 10 } } },
                { "id": 19, "vault": 5, "requested": xmr(40), "status": "Cancelled" },
                { "id": 20, "vault": 4, "requested": xmr(10), "status": { "Defaulted": { "paid": "5" } } },
            ],
            "redemption": [
                { "id": 15, "vault": 8, "amount": xmr(20), "status": { "Paid": {} } },
                { "id": 16, "vault": 4, "amount": xmr(15), "status": { "Pending": { "deadline": NOW } } },
                { "id": 21, "vault": 7, "amount": xmr(10), "status": { "LateSettled": { "paid": "5" } } },
                { "id": 22, "vault": 7, "amount": xmr(5), "status": { "Defaulted": { "paid": "5" } } },
            ],
        })
    }

    fn context() -> Value {
        let feed = |account: &str, price: Value| json!({ "account": id(account), "program": id("f0"), "price": price, "timestamp": NOW - 120_000 });
        json!({
            "now": NOW, "names": { (id("a1")): "ada", (id("a2")): "bo" },
            "meta": { (id(USDL)): { "symbol": "USDL", "decimals": 6 } },
            "oracle": { "feeds": [feed("f1", "160000000".into()), feed("f2", "400000000000".into()), feed("f3", Value::Null)] },
        })
    }

    fn ask(records: &Value, context: &Value) -> Value {
        view(&Records::from_json(records).unwrap(), &Env::from_json(&context.to_string()).unwrap())
    }

    fn answer() -> Value {
        ask(&bridge(), &context())
    }

    fn texts(v: &Value, keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| v[k]["text"].as_str().unwrap_or("-").to_owned()).collect()
    }

    fn vault_row(a: &Value, id: u64) -> &Value {
        a["vaults"].as_array().unwrap().iter().find(|v| v["vault"] == id).unwrap()
    }

    #[test]
    fn what_was_minted_burned_and_is_left() {
        let a = answer();
        let s = &a["supply"];
        assert_eq!(
            texts(s, &["minted", "redeemed", "liquidated", "burned", "circulating"]),
            ["28 zXMR", "5 zXMR", "4 zXMR", "9 zXMR", "19 zXMR"]
        );
        assert_eq!(s["minted"]["amount"], "28000000000000");
        assert_eq!(
            s["line"],
            "Redemptions burned 5 zXMR, and holders burned 4 zXMR against liquidated or settled vaults."
        );
        let tiles: Vec<_> = a["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["value"].as_str().unwrap(), t["caption"].as_str().unwrap()))
            .collect();
        assert_eq!(
            tiles,
            [
                ("28 zXMR", "5 deposits"),
                ("9 zXMR", "For XMR or for collateral"),
                ("19 zXMR", "3 markets"),
                ("34.34 XMR", "178% of what is owed"),
                // Not the 9 XMR the liquidated vault 7 still has on record: it pays in collateral.
                ("21 XMR", "6 operating vaults"),
                ("2 active", "6 in all"),
            ]
        );
    }

    #[test]
    fn the_history_is_in_the_order_of_the_requests() {
        let a = answer();
        let points = a["supply"]["points"].as_array().unwrap();
        let ids: Vec<_> = points.iter().map(|p| p["id"].as_u64()).collect();
        assert_eq!(
            ids,
            [Some(11), Some(12), Some(13), Some(14), Some(15), Some(16), Some(21), Some(22), Some(23), None]
        );
        let left: Vec<_> = points.iter().map(|p| p["circulating"]["text"].as_str().unwrap()).collect();
        assert_eq!(
            left,
            [
                "10 zXMR",
                "18 zXMR",
                "23 zXMR",
                "25 zXMR",
                "23 zXMR",
                "21.5 zXMR",
                "20.5 zXMR",
                "20 zXMR",
                "23 zXMR",
                "19 zXMR"
            ]
        );
        // The deposit minted what was paid (8), not what was asked for (9).
        assert_eq!(points[1]["text"], "Deposit 12 minted 8 zXMR");
        assert_eq!(points[4]["text"], "Redemption 15 burned 2 zXMR");
        // The last: what was burned against liquidated vaults, which has no id and no place in the order.
        assert_eq!(points[9]["kind"], "liquidated");
        assert_eq!(points[9]["burned"]["amount"], "9000000000000");
        // 28 on an axis that ends at 30.
        let ticks: Vec<_> =
            a["supply"]["axis"].as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap()).collect();
        assert_eq!(ticks, ["0", "10", "20", "30"]);
        assert_eq!(points[9]["minted"]["at"], 28.0 / 30.0);
    }

    #[test]
    fn a_handover_moves_nothing_in_or_out() {
        let mut b = bridge();
        b["vault"][0]["issued"] = 0.into();
        b["vault"][1]["issued"] = xmr(85).into();
        let (before, after) = (answer(), ask(&b, &context()));
        assert_eq!(before["supply"], after["supply"]);
        assert_eq!(before["markets"][0]["circulating"], after["markets"][0]["circulating"]);
    }

    #[test]
    fn collateral_is_valued_at_each_markets_feed() {
        let a = answer();
        let c = &a["collateral"];
        // USDL 4,135 / 160 = 25.84375, LGO 3,400 / 400 = 8.5: 34.34375 XMR.
        assert_eq!(c["value"]["amount"], "34343750000000");
        // 22.25 owed, 3 of it by the vault with no price: 34.34375 / 19.25.
        assert_eq!((&c["owed"]["text"], &c["ratio"]), (&json!("22.25 XMR"), &json!("178%")));
        // 3,200 / 160 + 2,000 / 400; market 3's stake has no price.
        assert_eq!(c["stake"]["text"], "25 XMR");
        let tokens: Vec<_> = c["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["text"].as_str().unwrap(), t["value"].as_str().unwrap(), t["vaults"].as_u64().unwrap()))
            .collect();
        assert_eq!(tokens, [("3,400 LGO", "8.5 XMR", 2), ("4,135 USDL", "25.84 XMR", 4), ("500 units", "No price", 1)]);
        assert_eq!(
            c["notes"],
            json!([
                "1 vault has collateral with no price: the value and the ratio leave it out.",
                "1 market's stake has no price: the first-loss stake leaves it out."
            ])
        );
        // Two hours later both prices are older than the hour the markets accept: still used, and said.
        let mut later = context();
        later["now"] = (NOW + 2 * 3_600_000).into();
        let a = ask(&bridge(), &later);
        assert_eq!(a["collateral"]["value"]["amount"], "34343750000000");
        assert_eq!(a["collateral"]["notes"][1], "6 vaults are valued at a price older than the market accepts.");
        assert_eq!(
            vault_row(&a, 4)["price"],
            "160.00 USDL for 1 XMR, posted 2 h 2 min ago: older than its market accepts"
        );
    }

    #[test]
    fn a_row_for_each_vault_that_is_not_finished() {
        let a = answer();
        // Those that operate by what they owe, then the liquidated one; the closed vault 8 is not listed.
        let ids: Vec<_> = a["vaults"].as_array().unwrap().iter().map(|v| v["vault"].as_u64().unwrap()).collect();
        assert_eq!(ids, [4, 6, 5, 9, 10, 24, 7]);
        let v4 = vault_row(&a, 4);
        // The deposit nobody paid (3 XMR) is not owed.
        assert_eq!(
            (&v4["name"], &v4["owed"]["text"], &v4["value"]["text"]),
            (&json!("ada"), &json!("7.5 XMR"), &json!("15 XMR"))
        );
        assert_eq!(
            (&v4["state"], &v4["ratioLine"], &v4["ratioTone"]),
            (&json!(""), &json!("200% · secure ratio 150%"), &json!(""))
        );
        assert_eq!((&v4["value"]["at"], &v4["owed"]["at"]), (&json!(1.0), &json!(0.5)));
        assert_eq!(v4["detail"], "2,400 USDL, worth 15 XMR, for 7.5 XMR owed");
        assert_eq!(v4["price"], "160.00 USDL for 1 XMR, posted 2 min ago");
        // 5.84375 for 4.25 is 137.5%: half up, as the vault's own page.
        let v5 = vault_row(&a, 5);
        assert_eq!(
            (&v5["ratioLine"], &v5["ratioTone"]),
            (&json!("138% · below its 150% secure ratio"), &json!("wait"))
        );
        assert_eq!((&v5["state"], &v5["stateTone"]), (&json!("Leaving"), &json!("wait")));
        let v9 = vault_row(&a, 9);
        assert_eq!((&v9["ratioLine"], &v9["value"]), (&json!("No price · secure ratio 150%"), &Value::Null));
        assert_eq!(v9["price"], "Its collateral has no price yet");
        let v10 = vault_row(&a, 10);
        assert_eq!(
            (&v10["state"], &v10["ratioLine"]),
            (&json!("Waiting for approval"), &json!("Owes nothing · secure ratio 150%"))
        );
        let v7 = vault_row(&a, 7);
        assert_eq!(
            (&v7["state"], &v7["ratioLine"], &v7["ratioTone"]),
            (&json!("Liquidated"), &json!("120%"), &json!(""))
        );
        // 149.67%, which reads 150%.
        let mut b = bridge();
        b["vault"][0]["collateral"] = "1796040000".into();
        assert_eq!(vault_row(&ask(&b, &context()), 4)["ratioLine"], "150% · just below its 150% secure ratio");
        // Below the ratio it is liquidated at.
        let mut b = bridge();
        b["vault"][0]["collateral"] = "1200000000".into();
        let a = ask(&b, &context());
        let v4 = vault_row(&a, 4);
        assert_eq!(
            (&v4["ratioLine"], &v4["ratioTone"]),
            (&json!("100% · below its 120% liquidation ratio"), &json!("bad"))
        );
    }

    #[test]
    fn an_operator_counts_once_at_its_best_vault() {
        let a = answer();
        let o = &a["operators"];
        let counts = |o: &Value| -> Vec<u64> {
            o["states"].as_array().unwrap().iter().map(|s| s["count"].as_u64().unwrap()).collect()
        };
        // a1 (two markets) and a5 active; a6 waiting, and a4, which closed vault 8 and waits with 24; a2 leaving;
        // a3 out.
        assert_eq!((o["joined"].as_u64(), counts(o)), (Some(6), vec![2, 2, 1, 1]));
        assert_eq!(o["line"], "6 operators have opened a vault.");
        let came: Vec<_> = o["came"].as_array().unwrap().iter().map(|v| v["vault"].as_u64().unwrap()).collect();
        assert_eq!(came, [24, 10, 9, 8, 7, 6, 5, 4]);
        assert_eq!(
            (&o["came"][7]["name"], &o["came"][7]["text"]),
            (&json!("ada"), &json!("opened vault 4 in market 1"))
        );
        // The latest first; the closed vault has no date, and says none.
        let went: Vec<_> =
            o["went"].as_array().unwrap().iter().map(|v| (v["vault"].as_u64().unwrap(), v["at"].as_u64())).collect();
        assert_eq!(went, [(5, Some(NOW - 3 * DAY)), (7, Some(NOW - 5 * DAY)), (8, None)]);
        assert_eq!(
            o["went"][0]["text"],
            "has been leaving market 1 since 2027-01-12 08:00 UTC: vault 5 must owe nothing by 2027-01-16 08:00 UTC"
        );
        assert_eq!(
            o["went"][1]["text"],
            "had vault 7 liquidated on 2027-01-10 08:00 UTC, for falling below its liquidation ratio"
        );
        assert_eq!(o["went"][2]["text"], "closed vault 8 in market 1");
        assert_eq!(o["wentNote"], "LEZ keeps no date for a vault its operator closed.");
    }

    #[test]
    fn how_requests_ended() {
        let a = answer();
        let rows = |k: &str| -> Vec<(String, u64, String)> {
            let o = a[k]["outcomes"].as_array().unwrap().clone();
            o.iter()
                .map(|o| {
                    let text = |v: &Value| v.as_str().unwrap().to_owned();
                    (text(&o["key"]), o["count"].as_u64().unwrap(), text(&o["amount"]["text"]))
                })
                .collect()
        };
        let row = |key: &str, count: u64, amount: &str| (key.to_owned(), count, amount.to_owned());
        assert_eq!(
            rows("deposits"),
            [
                row("minted", 5, "28 XMR"),
                row("payment", 1, "3 XMR"),
                // The payment proven (1.75), not the 2 asked for.
                row("keyImage", 1, "1.75 XMR"),
                row("defaulted", 1, "1 XMR"),
                row("cancelled", 1, "4 XMR")
            ]
        );
        assert_eq!(a["deposits"]["line"], "9 deposits, for 37.75 XMR.");
        // One defaulted and was paid late all the same: it defaulted.
        assert_eq!(
            rows("redemptions"),
            [row("paid", 1, "2 XMR"), row("pending", 1, "1.5 XMR"), row("defaulted", 2, "1.5 XMR")]
        );
        assert_eq!(a["redemptions"]["outcomes"][2]["share"], 0.5);
    }

    #[test]
    fn what_a_liquidated_vault_did_not_serve_is_to_be_claimed() {
        let mut b = bridge();
        b["deposit"][6]["vault"] = 7.into();
        b["redemption"][1]["vault"] = 7.into();
        let a = ask(&b, &context());
        let count = |k: &str, key: &str| {
            let o = a[k]["outcomes"].as_array().unwrap();
            o.iter().find(|o| o["key"] == key).unwrap()["count"].as_u64().unwrap()
        };
        assert_eq!((count("deposits", "keyImage"), count("deposits", "defaulted")), (0, 2));
        assert_eq!((count("redemptions", "pending"), count("redemptions", "defaulted")), (0, 3));
    }

    #[test]
    fn a_handover_in_flight_is_owed_once() {
        let mut b = bridge();
        b["vault"][0]["handing_over"] = xmr(25).into();
        b["vault"][1]["to_be_received"] = xmr(25).into();
        let (before, after) = (answer(), ask(&b, &context()));
        assert_eq!(after["collateral"]["owed"]["text"], "22.25 XMR");
        assert_eq!(after["collateral"], before["collateral"]);
        assert_eq!(after["markets"], before["markets"]);
        // The receiver's own ratio counts it, as the program does: 5.84375 for 6.75.
        assert_eq!(vault_row(&after, 5)["ratio"], "87%");
    }

    #[test]
    fn records_read_apart_claim_no_burn_of_a_liquidated_vault() {
        // A deposit is minted on record and its vault was read before: no vault is liquidated, so nothing says
        // that the difference was burned.
        let mut b = bridge();
        b["vault"][3]["status"] = "Active".into();
        let s = &ask(&b, &context())["supply"];
        assert_eq!(texts(s, &["minted", "liquidated", "burned"]), ["28 zXMR", "0 zXMR", "5 zXMR"]);
        assert_eq!(s["line"], "Redemptions burned 5 zXMR.");
        assert!(s["points"].as_array().unwrap().iter().all(|p| p["kind"] != "liquidated"));
        // The other way round, the vaults are ahead of the deposits: what was redeemed stays burned.
        let mut b = bridge();
        b["vault"][0]["issued"] = xmr(200).into();
        assert_eq!(texts(&ask(&b, &context())["supply"], &["redeemed", "burned"]), ["5 zXMR", "5 zXMR"]);
        // And in one market whose vaults are all well, beside another with a liquidated one.
        let mut b = bridge();
        b["vault"][2]["issued"] = xmr(40).into();
        assert_eq!(ask(&b, &context())["markets"][1]["burned"]["text"], "0 zXMR");
    }

    #[test]
    fn a_settlement_is_not_a_failure() {
        let mut b = bridge();
        b["vault"][1]["exit"]["settling"] = (NOW - DAY).into();
        b["vault"][3]["status"]["Liquidated"]["reason"] = "Settled".into();
        let a = ask(&b, &context());
        let (leaving, out) = (&a["operators"]["went"][0], &a["operators"]["went"][1]);
        assert_eq!(
            (&leaving["text"], &leaving["tone"]),
            (
                &json!("has been leaving market 1 since 2027-01-12 08:00 UTC: vault 5 is to settle what it owes in collateral"),
                &json!("wait")
            )
        );
        assert_eq!(
            (&out["text"], &out["tone"]),
            (&json!("had vault 7 settled in collateral on 2027-01-10 08:00 UTC, as announced"), &json!(""))
        );
        let v7 = vault_row(&a, 7);
        assert_eq!((&v7["state"], &v7["stateTone"]), (&json!("Settling"), &json!("")));
        // A removed operator, and one whose theft was proven.
        b["vault"][1]["exit"] = bridge()["vault"][1]["exit"].clone();
        b["vault"][1]["exit"]["kind"] = "Removed".into();
        b["vault"][3]["status"]["Liquidated"]["reason"] = json!({ "Theft": { "tx_hash": id("dd") } });
        let a = ask(&b, &context());
        assert_eq!(
            a["operators"]["went"][0]["text"],
            "was removed from market 1 on 2027-01-12 08:00 UTC: vault 5 must owe nothing by 2027-01-16 08:00 UTC"
        );
        assert_eq!(
            a["operators"]["went"][1]["text"],
            "had vault 7 liquidated on 2027-01-10 08:00 UTC, for a spend of its reserve that was not justified"
        );
    }

    #[test]
    fn a_swept_vault_is_gone_from_the_list_and_stays_in_the_history() {
        let mut b = bridge();
        b["vault"][3]["issued"] = 0.into();
        b["vault"][3]["status"]["Liquidated"]["swept"] = true.into();
        let a = ask(&b, &context());
        assert!(a["vaults"].as_array().unwrap().iter().all(|v| v["vault"] != 7));
        // The 2.5 it had left were burned for its collateral too.
        assert_eq!(texts(&a["supply"], &["liquidated", "circulating"]), ["6.5 zXMR", "16.5 zXMR"]);
        assert_eq!(a["operators"]["went"][1]["vault"], 7);
    }

    #[test]
    fn a_row_for_each_market() {
        let a = answer();
        let rows: Vec<Vec<String>> = a["markets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                let mut r = texts(m, &["minted", "burned", "circulating", "value"]);
                r.push(m["vaults"].to_string());
                r.push(m["ratio"].as_str().unwrap().to_owned());
                r
            })
            .collect();
        // Market 1: (15 + 5.84375 + 3 + 2) XMR for (7.5 + 4.25 + 2.5) owed.
        assert_eq!(rows[0], ["20 zXMR", "9 zXMR", "11 zXMR", "25.84 XMR", "4", "181%"]);
        assert_eq!(rows[1], ["5 zXMR", "0 zXMR", "5 zXMR", "8.5 XMR", "2", "170%"]);
        assert_eq!(rows[2], ["3 zXMR", "0 zXMR", "3 zXMR", "No price", "1", "—"]);
    }

    #[test]
    fn a_bridge_with_nothing_in_it() {
        let a = view(&Records::default(), &Env::default());
        assert_eq!(a["empty"], "No market has been opened yet: nothing is minted, held or owed.");
        assert_eq!(a["supply"]["empty"], "Nothing has been minted yet.");
        assert_eq!(a["supply"]["axis"], json!([{ "at": 0.0, "text": "0" }]));
        assert_eq!((&a["collateral"]["value"]["text"], &a["collateral"]["ratio"]), (&json!("0 XMR"), &json!("—")));
        assert_eq!(a["tiles"][3]["caption"], "Nothing is owed");
        assert_eq!(a["deposits"]["line"], "No deposits yet.");
        assert_eq!(a["operators"]["states"][0]["share"], 0.0);
    }

    /// The demo's vaults issued more than its few deposits minted: nothing goes below zero for it, and what its
    /// redemptions burned stays burned.
    #[test]
    fn records_that_do_not_add_up_are_clamped() {
        let f = fixture();
        let a = view(&records_of(&f), &env_of(&f));
        assert_eq!(
            texts(&a["supply"], &["minted", "burned", "circulating"]),
            ["4.75 zXMR", "7.05 zXMR", "1,958.4 zXMR"]
        );
        assert_eq!(a["supply"]["points"].as_array().unwrap().last().unwrap()["circulating"]["text"], "0 zXMR");
    }

    #[test]
    fn an_axis_has_round_ticks() {
        let ticks = |most: u128| -> Vec<String> {
            axis(most).1.as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!(ticks(2_010 * PICONERO), ["0", "500", "1,000", "1,500", "2,000", "2,500"]);
        assert_eq!(ticks(PICONERO / 4), ["0", "0.05", "0.1", "0.15", "0.2", "0.25"]);
        assert_eq!(ticks(9_000 * PICONERO), ["0", "2K", "4K", "6K", "8K", "10K"]);
        assert_eq!(ticks(31_000_000 * PICONERO), ["0", "10M", "20M", "30M", "40M"]);
        assert_eq!(ticks(u128::MAX).first().unwrap(), "0");
    }
}
