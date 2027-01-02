//! The records and the view's context, as Curate reads them.
//!
//! The records are [`crate::view`]'s JSON (what `records()` answers): amounts
//! above 64 bits are decimal strings, accounts and hashes hex. They are read
//! here into plain structs holding only what the curator's pages use, with
//! real integers (`u64`, `u128`), so nothing passes through a double.
//! [`Records::from_json`] is the one way in; a module keeps the last it read
//! and [`super::plan`], [`super::view`] and [`super::wizard`] work on it.

use std::collections::BTreeMap;

use monero_lightclient::{attestation::StallHistory, wide::mul_div};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use zxmr_core::MarketParams;

use super::fmt;

/// A whole number written as a JSON number or a decimal string.
pub fn u128_any<'de, D: Deserializer<'de>>(d: D) -> Result<u128, D::Error> {
    match Value::deserialize(d)? {
        Value::Number(n) => n.as_u64().map(u128::from).ok_or_else(|| serde::de::Error::custom("not a whole number")),
        Value::String(s) => s.trim().parse().map_err(|_| serde::de::Error::custom("not a whole number")),
        Value::Null => Ok(0),
        _ => Err(serde::de::Error::custom("not a whole number")),
    }
}

/// [`u128_any`] for a `u64`.
pub fn u64_any<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    u64::try_from(u128_any(d)?).map_err(|_| serde::de::Error::custom("above 64 bits"))
}

fn opt_u64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    match Value::deserialize(d)? {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_u64()),
        Value::String(s) => Ok(s.trim().parse().ok()),
        _ => Ok(None),
    }
}

fn opt_u128<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u128>, D::Error> {
    match Value::deserialize(d)? {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_u64().map(u128::from)),
        Value::String(s) => Ok(s.trim().parse().ok()),
        _ => Ok(None),
    }
}

fn hex_lower<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(fmt::hex(&String::deserialize(d)?))
}

/// What a market's attestation lets its parameters be checked against.
#[derive(Clone, Debug, Deserialize)]
pub struct Source {
    /// The attestation program's account (hex): the market names it for life.
    #[serde(default, deserialize_with = "hex_lower")]
    pub program: String,
    /// Its image id as the curator published it (hex).
    #[serde(default, deserialize_with = "hex_lower")]
    pub image_id: String,
    #[serde(default)]
    pub network: String,
    pub max_fork_depth: u64,
    pub retention: u64,
    pub block_time: u64,
    /// How its proofs of work are checked (`PowMode`, as the program serialises it: `"Unchecked"` or
    /// `{ "FraudProof": { "challenge_window": ms, .. } }`).
    #[serde(default)]
    pub pow: Option<serde_json::Value>,
    /// The most zXMR (piconero) every market on this attestation may have issued in all, if it is capped.
    #[serde(default, deserialize_with = "opt_u128")]
    pub exposure_cap: Option<u128>,
}

/// A collateral's token, feed and ratios.
#[derive(Clone, Debug, Deserialize)]
pub struct Spec {
    #[serde(deserialize_with = "hex_lower")]
    pub token: String,
    #[serde(deserialize_with = "hex_lower")]
    pub feed: String,
    #[serde(deserialize_with = "hex_lower")]
    pub feed_program: String,
    pub secure_ratio_bps: u32,
    pub liquidation_ratio_bps: u32,
    /// The least collateral a vault registers with, in the token's base units.
    #[serde(default, deserialize_with = "u128_any")]
    pub min_collateral: u128,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Collateral {
    pub spec: Spec,
    #[serde(default)]
    pub retired: bool,
}

/// An operator's approval: yes or no. What its vault may owe is the market's
/// `max_per_operator`, the same for every operator.
#[derive(Clone, Copy, Debug, Default)]
pub struct Approval {}

/// The approved operators, as the program holds them (a set of accounts, said
/// in hex), by account.
fn approved<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Approval>, D::Error> {
    let accounts = match Value::deserialize(d)? {
        Value::Array(list) => list.iter().filter_map(|a| a.as_str().map(fmt::hex)).collect::<Vec<_>>(),
        Value::Object(map) => map.keys().map(|a| fmt::hex(a)).collect(),
        _ => Vec::new(),
    };
    Ok(accounts.into_iter().map(|a| (a, Approval {})).collect())
}

/// A change on the timelock, as the program holds it.
#[derive(Clone, Debug, Deserialize)]
pub enum Change {
    ApproveOperator {
        #[serde(deserialize_with = "hex_lower")]
        operator: String,
    },
    SetParams(MarketParams),
    ListCollateral(Spec),
    SetFeed {
        index: usize,
        #[serde(deserialize_with = "hex_lower")]
        feed: String,
        #[serde(deserialize_with = "hex_lower")]
        feed_program: String,
    },
    Unstake {
        #[serde(deserialize_with = "u128_any")]
        amount: u128,
    },
    SetMinCollateral {
        index: usize,
        #[serde(deserialize_with = "u128_any")]
        amount: u128,
    },
}

impl Change {
    /// The variant's name, as the records tag it.
    pub fn kind(&self) -> &'static str {
        match self {
            Change::ApproveOperator { .. } => "ApproveOperator",
            Change::SetParams(_) => "SetParams",
            Change::ListCollateral(_) => "ListCollateral",
            Change::SetFeed { .. } => "SetFeed",
            Change::Unstake { .. } => "Unstake",
            Change::SetMinCollateral { .. } => "SetMinCollateral",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Pending {
    pub change: Change,
    pub executable_at: u64,
    /// The market's `params_version` when it was proposed: a replacement of the parameters executes only
    /// while it is still the market's.
    #[serde(default, deserialize_with = "u64_any")]
    pub params_version: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Market {
    pub id: u64,
    pub source: Source,
    #[serde(deserialize_with = "hex_lower")]
    pub curator: String,
    pub params: MarketParams,
    /// How many times the parameters changed since the market opened.
    #[serde(default, deserialize_with = "u64_any")]
    pub params_version: u64,
    pub collaterals: Vec<Collateral>,
    pub stake_index: usize,
    #[serde(deserialize_with = "u128_any")]
    pub stake: u128,
    /// Approved operators by account (hex).
    #[serde(default, deserialize_with = "approved")]
    pub approvals: BTreeMap<String, Approval>,
    /// Changes waiting, by id.
    #[serde(default)]
    pub pending: BTreeMap<u64, Pending>,
    #[serde(default, deserialize_with = "u128_any")]
    pub supply: u128,
}

impl Market {
    /// The least first-loss stake (base units) for the market's supply at the stake token's `price`, rounded as the
    /// program does (`check_stake`). None above a `u128`.
    pub fn stake_needed(&self, price: u128) -> Option<u128> {
        let covered = mul_div(self.supply, u128::from(self.params.min_stake_bps), 10_000, true)?;
        mul_div(covered, price, fmt::PICONERO, true)
    }
}

impl Market {
    /// The operator's approval, whatever the case its account is written in.
    pub fn approval_of(&self, operator: &str) -> Option<&Approval> {
        let op = fmt::hex(operator);
        self.approvals.get(&op).or_else(|| self.approvals.iter().find(|(k, _)| fmt::hex(k) == op).map(|(_, a)| a))
    }
}

/// A vault's winding down.
#[derive(Clone, Debug, Deserialize)]
pub struct Exit {
    /// `Leaving` or `Removed`.
    pub kind: String,
    pub deadline: u64,
    /// The market's rules frozen for it.
    pub params: MarketParams,
    /// When its operator announced that it settles what the vault owes at a later price
    /// (`AnnounceSettlement`); none before.
    #[serde(default, deserialize_with = "opt_u64")]
    pub settling: Option<u64>,
}

/// A vault's deposit terms.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Terms {
    #[serde(default)]
    pub bond_bps: u32,
    #[serde(default)]
    pub operator_fee_bps: u32,
}

/// A vault's state: `"Active"`, `"Closed"` or `{ "Liquidated": … }`.
#[derive(Clone, Debug, Deserialize)]
pub enum Status {
    Active,
    Closed,
    Liquidated(Value),
}

impl Status {
    /// The state's name, as the records tag it.
    pub fn name(&self) -> &'static str {
        match self {
            Status::Active => "Active",
            Status::Closed => "Closed",
            Status::Liquidated(_) => "Liquidated",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Vault {
    pub id: u64,
    pub market: u64,
    #[serde(deserialize_with = "hex_lower")]
    pub operator: String,
    pub collateral_index: usize,
    #[serde(deserialize_with = "u128_any")]
    pub collateral: u128,
    /// The reserve's address, as the records write it (base58, or its keys).
    #[serde(default)]
    pub reserve_address: Value,
    /// What new deposits pay.
    #[serde(default)]
    pub terms: Terms,
    #[serde(default)]
    pub accepting_deposits: bool,
    #[serde(default, deserialize_with = "u64_any")]
    pub issued: u64,
    #[serde(default, deserialize_with = "u64_any")]
    pub to_be_issued: u64,
    #[serde(default, deserialize_with = "u64_any")]
    pub unpaid: u64,
    #[serde(default, deserialize_with = "u64_any")]
    pub to_be_redeemed: u64,
    #[serde(default, deserialize_with = "u64_any")]
    pub to_be_received: u64,
    /// The part of `issued` set aside for handovers that other vaults accepted.
    #[serde(default, deserialize_with = "u64_any")]
    pub handing_over: u64,
    /// The XMR in its reserve: its registered, unspent outputs.
    #[serde(default, deserialize_with = "u64_any")]
    pub held: u64,
    #[serde(default)]
    pub exit: Option<Exit>,
    #[serde(default, deserialize_with = "opt_u64")]
    pub flagged_at: Option<u64>,
    pub status: Status,
    #[serde(default)]
    pub open_challenges: u64,
    /// When the key image of a handover paid to it is first due (the handovers' records say it): after that the
    /// vault may be slashed, and until it is, neither settled nor liquidated.
    #[serde(skip)]
    pub handover_due: Option<u64>,
}

impl Vault {
    /// What it may come to owe: issued, requested and being redeemed.
    pub fn obligations(&self) -> u128 {
        u128::from(self.issued) + u128::from(self.to_be_issued) + u128::from(self.to_be_redeemed)
    }

    /// What it owes now: obligations less requests nobody paid.
    pub fn owed(&self) -> u128 {
        self.obligations() - u128::from(self.unpaid)
    }

    /// What a liquidation counts: what it owes plus handovers it accepted.
    pub fn liable(&self) -> u128 {
        self.owed() + u128::from(self.to_be_received)
    }

    pub fn is_active(&self) -> bool {
        matches!(self.status, Status::Active)
    }

    /// Closed, or liquidated and swept: it holds nothing and owes nothing.
    pub fn is_finished(&self) -> bool {
        match &self.status {
            Status::Active => false,
            Status::Closed => true,
            Status::Liquidated(l) => l["swept"].as_bool().unwrap_or(false),
        }
    }

    /// Whether it waits for its operator's approval: operating, not winding
    /// down, and its operator has no approval in the market (the program's
    /// `Bridge::waiting_for_approval`). It has taken no deposit: both need the
    /// approval.
    pub fn is_waiting(&self, market: &Market) -> bool {
        self.is_active() && self.exit.is_none() && market.approval_of(&self.operator).is_none()
    }

    /// The rules that apply to it: frozen ones while it winds down.
    pub fn rules<'a>(&'a self, market: &'a Market) -> &'a MarketParams {
        self.exit.as_ref().map_or(&market.params, |e| &e.params)
    }
}

/// A deposit or redemption, with its status as the records write it.
#[derive(Clone, Debug, Deserialize)]
pub struct Request {
    pub id: u64,
    /// Whose it is.
    #[serde(default, deserialize_with = "hex_lower")]
    pub user: String,
    pub vault: u64,
    #[serde(default, deserialize_with = "opt_u64")]
    pub requested: Option<u64>,
    #[serde(default, deserialize_with = "opt_u64")]
    pub amount: Option<u64>,
    pub status: Value,
}

impl Request {
    /// The status variant's name: `"Paid"` from `{ "Paid": … }` or `"Paid"`.
    pub fn tag(&self) -> String {
        tag(&self.status)
    }

    /// A field of the status variant's body.
    pub fn body(&self) -> &Value {
        body(&self.status)
    }
}

/// The variant of an externally tagged enum.
pub fn tag(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Object(m) => m.keys().next().cloned().unwrap_or_default(),
        _ => String::new(),
    }
}

/// The body of an externally tagged enum's variant (`Null` for a unit one).
pub fn body(v: &Value) -> &Value {
    static NULL: Value = Value::Null;
    match v {
        Value::Object(m) => m.values().next().unwrap_or(&NULL),
        _ => &NULL,
    }
}

/// Every record the curator's pages read.
#[derive(Clone, Debug, Default)]
pub struct Records {
    pub markets: Vec<Market>,
    pub vaults: Vec<Vault>,
    pub deposits: Vec<Request>,
    pub redemptions: Vec<Request>,
}

impl Records {
    /// From `records()`'s JSON: `{ market: […], vault: […], deposit: […],
    /// redemption: […], handover: […], … }`.
    pub fn from_json(v: &Value) -> Result<Records, String> {
        fn list<T: serde::de::DeserializeOwned>(v: &Value, key: &str) -> Result<Vec<T>, String> {
            match v.get(key) {
                None | Some(Value::Null) => Ok(vec![]),
                Some(a) => serde_json::from_value(a.clone()).map_err(|e| format!("{key} records: {e}")),
            }
        }
        let mut vaults: Vec<Vault> = list(v, "vault")?;
        for paid in v["handover"].as_array().into_iter().flatten().map(|h| &h["status"]["Paid"]) {
            let Some(vault) = vaults.iter_mut().find(|v| paid["to"] == v.id) else { continue };
            vault.handover_due = vault.handover_due.into_iter().chain(paid["deadline"].as_u64()).min();
        }
        Ok(Records {
            markets: list(v, "market")?,
            vaults,
            deposits: list(v, "deposit")?,
            redemptions: list(v, "redemption")?,
        })
    }

    pub fn market(&self, id: u64) -> Option<&Market> {
        self.markets.iter().find(|m| m.id == id)
    }

    pub fn vault(&self, id: u64) -> Option<&Vault> {
        self.vaults.iter().find(|v| v.id == id)
    }

    /// The vaults of one market.
    pub fn vaults_of(&self, market: u64) -> Vec<&Vault> {
        self.vaults.iter().filter(|v| v.market == market).collect()
    }
}

/// A vault's collateral ratio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ratio {
    /// Its collateral has no price.
    NoPrice,
    /// It owes nothing.
    Infinite,
    /// Collateral value over what it is liable for, in whole percent.
    Percent(u128),
}

impl Ratio {
    /// "176%", or the dash.
    pub fn text(self) -> String {
        match self {
            Ratio::Percent(p) => fmt::percent(Some(p)),
            _ => fmt::percent(None),
        }
    }
}

/// Collateral needed to back `obligations` at `ratio_bps`, rounded up
/// (the program's `required_collateral`).
pub fn required_collateral(obligations: u128, ratio_bps: u32, price: u128) -> Option<u128> {
    mul_div(obligations.checked_mul(u128::from(ratio_bps))?, price, fmt::PICONERO * 10_000, true)
}

impl Vault {
    /// Whether it owes something and its collateral is below `ratio_bps` at
    /// `price`: the program's test (liquidation.rs), on integers. False with
    /// no price.
    pub fn below(&self, ratio_bps: u32, price: Option<&Price>) -> bool {
        match price {
            Some(p) => {
                self.liable() > 0
                    && required_collateral(self.liable(), ratio_bps, p.collateral_per_xmr)
                        .is_some_and(|need| self.collateral < need)
            }
            None => false,
        }
    }

    /// Its collateral over what it is liable for, at the market's price.
    pub fn ratio(&self, price: Option<&Price>) -> Ratio {
        let Some(p) = price else { return Ratio::NoPrice };
        let owed_value = self.liable().checked_mul(p.collateral_per_xmr);
        match owed_value {
            Some(0) => Ratio::Infinite,
            Some(d) => {
                // Whole percent, half up: floor((2x + 1) / 2) of x = collateral * 100 * 1e12 / d.
                match mul_div(self.collateral, 200 * fmt::PICONERO, d, false) {
                    Some(q) => Ratio::Percent(q.div_ceil(2)),
                    None => Ratio::Percent(u128::MAX),
                }
            }
            None => Ratio::NoPrice,
        }
    }
}

impl Records {
    /// The vault a market's operator runs, for its row: the last active one,
    /// else the first it has.
    pub fn vault_of(&self, market: u64, operator: &str) -> Option<&Vault> {
        let mut found = None;
        for v in self.vaults.iter().filter(|v| v.market == market && v.operator == operator) {
            if v.is_active() || found.is_none() {
                found = Some(v);
            }
        }
        found
    }
}

/// What the view knows of a token: its symbol and decimals (no call names
/// them for a token: `token_info`'s name and decimals, or the fixture's).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct TokenMeta {
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default)]
    pub decimals: Option<u32>,
}

/// A price feed, as `oracle_status` lists it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    #[serde(deserialize_with = "hex_lower")]
    pub account: String,
    #[serde(default, deserialize_with = "hex_lower_opt")]
    pub program: String,
    /// The id of the token it prices XMR in.
    #[serde(default, deserialize_with = "hex_lower_opt")]
    pub quote: String,
    #[serde(default)]
    pub base_is_xmr: Option<bool>,
    /// Collateral base units per XMR.
    #[serde(default, deserialize_with = "opt_u128")]
    pub price: Option<u128>,
    #[serde(default, deserialize_with = "opt_u64")]
    pub timestamp: Option<u64>,
    #[serde(default)]
    pub state: String,
}

fn hex_lower_opt<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.map(|s| fmt::hex(&s)).unwrap_or_default())
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Oracle {
    #[serde(default)]
    pub feeds: Vec<Feed>,
}

/// The attestation facts a new market's parameters are checked against.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct SourceHint {
    pub max_fork_depth: u64,
    pub retention: u64,
    pub block_time: u64,
    /// The attestation's challenge window in milliseconds, if it uses fraud proofs; `None`: unknown,
    /// or none.
    #[serde(default)]
    pub challenge_window: Option<u64>,
}

/// How far an attestation has come, as the program's deadlines read it (`zxmr_core::ChainClock`), in LEZ's time units.
#[derive(Clone, Debug, Deserialize)]
pub struct Clock {
    /// The attestation program (hex).
    #[serde(deserialize_with = "hex_lower")]
    pub program: String,
    /// When its last block was mined.
    pub tip: u64,
    /// When it caught up after falling behind.
    pub stalls: StallHistory,
}

/// What the view adds to the records: the program's clock, names, tokens'
/// symbols and decimals, the price feeds, and (for a market not opened yet)
/// the attestation's facts.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Env {
    /// The program's clock, milliseconds.
    #[serde(default)]
    pub now: u64,
    /// Account names, by account (hex).
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Token metadata, by token id (hex).
    #[serde(default)]
    pub meta: BTreeMap<String, TokenMeta>,
    /// `oracle_status`'s answer.
    #[serde(default)]
    pub oracle: Option<Oracle>,
    #[serde(default)]
    pub source: Option<SourceHint>,
    /// The account that sends (hex): who signs what the plans say.
    #[serde(default)]
    pub account: String,
    /// The network the app is set to, as the person knows it (`regtest`,
    /// `testnet`, `stagenet`, `mainnet`).
    #[serde(default)]
    pub network: String,
    /// The attestation this node relays for, if it was read.
    #[serde(default)]
    pub attestation: Option<Clock>,
    /// The LEZ fee (base units of LGO) of the send asked about, if it was read.
    #[serde(default, deserialize_with = "opt_u128")]
    pub fee: Option<u128>,
}

impl Env {
    pub fn from_json(v: &str) -> Result<Env, String> {
        if v.trim().is_empty() {
            return Ok(Env::default());
        }
        let mut e: Env = serde_json::from_str(v).map_err(|e| format!("env: {e}"))?;
        e.names = e.names.into_iter().map(|(k, v)| (fmt::hex(&k), v)).collect();
        e.meta = e.meta.into_iter().map(|(k, v)| (fmt::hex(&k), v)).collect();
        e.account = fmt::hex(&e.account);
        Ok(e)
    }

    /// The network a market on the Monero network `format` (an attestation's
    /// `Mainnet`, `Stagenet` or `Testnet`: the format of the addresses it
    /// reads) is on, as the person knows it. A regtest chain has no network
    /// of its own to name: it uses mainnet's address format, so an app set to
    /// regtest says "regtest" of a market recorded as Mainnet.
    pub fn network_name(&self, format: &str) -> String {
        let app = self.network.trim().to_ascii_lowercase();
        if app == "regtest" && format.trim().eq_ignore_ascii_case("mainnet") {
            return "regtest".to_owned();
        }
        format.trim().to_owned()
    }

    /// The network the app is set to, as the form's starting values go: a new
    /// market starts with that network's ([`super::params::defaults`]).
    pub fn net(&self) -> super::params::Net {
        super::params::Net::of(&self.network)
    }

    pub fn feeds(&self) -> &[Feed] {
        self.oracle.as_ref().map_or(&[], |o| &o.feeds)
    }

    /// The feed at `account` (and of `program`, when given), or none.
    pub fn feed_at(&self, account: &str, program: Option<&str>) -> Option<&Feed> {
        let a = fmt::hex(account);
        self.feeds()
            .iter()
            .find(|f| f.account == a && program.is_none_or(|p| fmt::hex(p).is_empty() || f.program == fmt::hex(p)))
    }

    /// The feeds that price XMR in `token` (compared by id).
    pub fn feeds_for(&self, token: &str) -> Vec<&Feed> {
        let id = fmt::token_id(token);
        self.feeds().iter().filter(|f| f.base_is_xmr != Some(false) && f.quote == id).collect()
    }

    /// A collateral's price, read from its feed: collateral units per XMR and
    /// when it was set. `None` while the feed holds none ([`Env::feed_empty`]) or was not read.
    pub fn price_of(&self, market: &Market, index: usize) -> Option<Price> {
        let spec = &market.collaterals.get(index)?.spec;
        let f = self.feed_at(&spec.feed, Some(&spec.feed_program))?;
        Some(Price { collateral_per_xmr: f.price?, updated_at: f.timestamp? })
    }

    /// Whether the feed of a collateral was read and holds no price. Not so when it was not read: then nothing is
    /// known of its price.
    pub fn feed_empty(&self, market: &Market, index: usize) -> bool {
        let spec = market.collaterals.get(index).map(|c| &c.spec);
        spec.and_then(|s| self.feed_at(&s.feed, Some(&s.feed_program)))
            .is_some_and(|f| f.price.is_none() || f.timestamp.is_none())
    }

    /// How far the attestation of `market` has come, if it is the one this node reads.
    pub fn clock_of(&self, market: &Market) -> Option<&Clock> {
        self.attestation.as_ref().filter(|c| c.program == market.source.program)
    }

    pub fn token_meta(&self, token: &str) -> Option<TokenMeta> {
        fmt::token_meta(token, &self.meta)
    }

    pub fn token_label(&self, token: &str) -> String {
        fmt::token_label(token, &self.meta)
    }

    pub fn name_of(&self, account: &str) -> String {
        fmt::name_of(account, &self.names)
    }

    /// The account's name, or "Account 3eHk": what a list calls it.
    pub fn display_name(&self, account: &str) -> String {
        fmt::display_name(account, &self.names)
    }

    /// Whether the view knows a name for the account.
    pub fn knows(&self, account: &str) -> bool {
        self.names.get(&fmt::hex(account)).is_some_and(|n| !n.is_empty())
    }

    /// The stake token's metadata in `market`.
    pub fn stake_meta(&self, market: &Market) -> Option<TokenMeta> {
        market.collaterals.get(market.stake_index).and_then(|c| self.token_meta(&c.spec.token))
    }
}

/// A collateral's price at a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Price {
    /// Collateral base units per XMR.
    pub collateral_per_xmr: u128,
    pub updated_at: u64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_records_with_big_amounts_exactly() {
        let v = json!({
            "market": [],
            "vault": [{
                "id": 7, "market": 1, "operator": "AB".repeat(32), "collateral_index": 0,
                "collateral": "340282366920938463463374607431768211455", "issued": 18446744073709551615u64,
                "to_be_issued": 0, "unpaid": 0, "to_be_redeemed": 0, "to_be_received": 0, "exit": null,
                "flagged_at": null, "status": "Active"
            }]
        });
        let r = Records::from_json(&v).unwrap();
        assert_eq!(r.vaults[0].collateral, u128::MAX);
        assert_eq!(r.vaults[0].issued, u64::MAX);
        assert_eq!(r.vaults[0].operator, "ab".repeat(32));
        assert_eq!(r.vaults[0].liable(), u128::from(u64::MAX));
    }

    #[test]
    fn env_matches_feeds_by_account_and_program() {
        let env = Env::from_json(
            &json!({ "now": 5, "oracle": { "feeds": [{ "account": "AA".repeat(32), "program": "bb".repeat(32),
                "quote": "cc".repeat(32), "baseIsXmr": true, "price": "165800000", "timestamp": 4 }] } })
            .to_string(),
        )
        .unwrap();
        assert!(env.feed_at(&"aa".repeat(32), Some(&"bb".repeat(32))).is_some());
        assert!(env.feed_at(&"aa".repeat(32), Some(&"dd".repeat(32))).is_none());
        assert_eq!(env.feeds_for(&"cc".repeat(32)).len(), 1);
    }
}
