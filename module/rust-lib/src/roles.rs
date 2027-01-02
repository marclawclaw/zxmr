//! The LEZ account each role acts as.
//!
//! One account used to sign for everything (`Config::account`). Each role now
//! has its own, chosen by the person in the LEZ wallet and kept in
//! [`Config::accounts`]:
//!
//! | Role | Signs | Pages |
//! |---|---|---|
//! | `curator` | every curator instruction, opening a market and its token, the program's deploy and start | Curate (and Settings · Deploy) |
//! | `operator` | the vaults' instructions and duties, the reserve's ownership message | Operate |
//! | `oracle` | the price feeds: creating one, posting a price, keeping one fresh | Relay · Oracle |
//! | `user` | deposits, payment proofs, redemptions, defaults | Use |
//!
//! The relayer's is not here: it is `monero_attestation_module`'s own
//! `account`, which that module signs with; this module reads it and sets it
//! through that module's `configure` ([`crate::service`]'s `choose_account`).
//!
//! **No fallback.** A config stored before roles had accounts holds only
//! `account`. That is not a role's account: a role with none of its own is on
//! `none` and its actions wait until the person chooses one in the app, whatever
//! `account` holds. zXMR never chooses an account for a role. [`Source`] says
//! which a role is on: `chosen` (its own) or `none`. The all-zero account is
//! none. `Config::account` is kept in the stored config for compatibility and
//! is read by nothing that signs.
//!
//! Every signing path asks [`Config::account_of`] for the role of what it
//! does; an [`Instruction`]'s role is [`role_of`], one table with no wildcard,
//! so a new instruction cannot be sent before it is given a role.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zxmr_core::{AccountId, Instruction};

use crate::{hash, Config, Result};

/// What an account acts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    Curator,
    Operator,
    Oracle,
    User,
}

impl Role {
    /// Every role, in the order the pages list them.
    pub const ALL: [Role; 4] = [Role::User, Role::Operator, Role::Curator, Role::Oracle];

    /// The name the config and the calls use.
    pub fn name(self) -> &'static str {
        match self {
            Role::Curator => "curator",
            Role::Operator => "operator",
            Role::Oracle => "oracle",
            Role::User => "user",
        }
    }

    /// The role named `s`.
    pub fn parse(s: &str) -> Result<Role> {
        Role::ALL.into_iter().find(|r| r.name() == s).ok_or_else(|| format!("unknown role {s:?}"))
    }

    /// Where the person chooses it, in words.
    pub fn page(self) -> &'static str {
        match self {
            Role::Curator => "Curate",
            Role::Operator => "Operate",
            Role::Oracle => "Relay · Oracle",
            Role::User => "Use",
        }
    }

    /// "the curator", as a sentence says it.
    pub fn noun(self) -> &'static str {
        match self {
            Role::Curator => "the curator",
            Role::Operator => "the operator",
            Role::Oracle => "the oracle",
            Role::User => "the depositor",
        }
    }
}

/// The relayer is the fifth role, kept by `monero_attestation_module`.
pub const RELAYER: &str = "relayer";

/// The role an instruction is sent as: one table, no wildcard.
pub fn role_of(ix: &Instruction) -> Role {
    use Instruction::*;
    match ix {
        OpenMarket { .. }
        | Propose { .. }
        | CancelChange { .. }
        | Execute { .. }
        | RaiseMinStake { .. }
        | LowerMaxPerOperator { .. }
        | AddStake { .. }
        | RetireCollateral { .. }
        | RemoveOperator { .. }
        | DrawStake { .. }
        | FlagUndercollateralized { .. }
        | LiquidateUndercollateralized { .. }
        | LiquidateExited { .. } => Role::Curator,
        RegisterVault { .. }
        | SetDepositTerms { .. }
        | AddCollateral { .. }
        | WithdrawCollateral { .. }
        | SetAcceptingDeposits { .. }
        | Leave { .. }
        | CloseVault { .. }
        | ReleaseOutput { .. }
        | RegisterSurplusOutput { .. }
        | RegisterDepositKeyImage { .. }
        | JustifySpend { .. }
        | OpenJustification { .. }
        | ClaimSpendOutput { .. }
        | RegisterChangeKeyImage { .. }
        | SettleJustification { .. }
        | CancelJustification { .. }
        | ReportSpend { .. }
        | Slash { .. }
        | RequestHandover { .. }
        | AcceptHandover { .. }
        | CancelHandover { .. }
        | RegisterHandoverKeyImage { .. }
        | SlashHandover { .. }
        | AnnounceSettlement { .. }
        | SettleExit { .. }
        | SweepLiquidated { .. }
        // Anyone may release an unpaid deposit; its bond goes to the operator, whose Activities offers it.
        | CancelDeposit { .. } => Role::Operator,
        RequestDeposit { .. }
        | ProveDeposit { .. }
        | ClaimDepositDefault { .. }
        | RequestRedemption { .. }
        | ClaimRedemptionDefault { .. }
        | RedeemLiquidated { .. } => Role::User,
    }
}

/// Every role an instruction may be sent as, the first being the one its own page sends it as ([`role_of`]).
/// One role for each instruction but `SettleExit`: anyone may settle an announced settlement, so the
/// operator (on its own vault), a holder (Use) or the curator (its duties) may, each signing as its own
/// account. The caller names the role ([`role_for`]); a role not listed here is refused.
pub fn roles_of(ix: &Instruction) -> Vec<Role> {
    match ix {
        Instruction::SettleExit { .. } => vec![Role::Operator, Role::User, Role::Curator],
        other => vec![role_of(other)],
    }
}

/// The role `ix` is sent as: `asked` if it is one of [`roles_of`], else (when none is asked) [`role_of`].
pub fn role_for(ix: &Instruction, asked: Option<Role>) -> Result<Role> {
    let allowed = roles_of(ix);
    match asked {
        None => Ok(allowed[0]),
        Some(r) if allowed.contains(&r) => Ok(r),
        Some(r) => Err(format!(
            "this cannot be sent as the {} role: it is sent as {}.",
            r.name(),
            allowed.iter().map(|a| format!("the {} role", a.name())).collect::<Vec<_>>().join(" or ")
        )),
    }
}

/// The account of each role, hex; "" for one never chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoleAccounts {
    pub curator: String,
    pub operator: String,
    pub oracle: String,
    pub user: String,
}

impl RoleAccounts {
    /// `role`'s, as stored.
    pub fn get(&self, role: Role) -> &str {
        match role {
            Role::Curator => &self.curator,
            Role::Operator => &self.operator,
            Role::Oracle => &self.oracle,
            Role::User => &self.user,
        }
    }

    /// Choose `role`'s account (hex).
    pub fn set(&mut self, role: Role, account: String) {
        match role {
            Role::Curator => self.curator = account,
            Role::Operator => self.operator = account,
            Role::Oracle => self.oracle = account,
            Role::User => self.user = account,
        }
    }
}

/// What the LEZ wallet said of an account when the person chose it (the entry of the intent `lez.accounts.select`'s
/// receipt, LIP 601): the CAIP-10 account and the name the person gave it in the wallet. Kept with the role's choice.
/// The module signs as `account`; the ref and the label are what the person recognizes it by.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// The account, hex: what the ref names. A choice is read only while this is the role's account.
    pub account: String,
    /// `<chain>:<base58 account id>`.
    #[serde(rename = "ref")]
    pub account_ref: String,
    pub label: String,
}

/// What `choose_account` and `account_change` are given as the account: 64 hex digits or a base58 address (as ever), or the
/// wallet's entry `{ "ref", "kind", "label"? }` of `lez.accounts.select`. The account (hex), and the wallet's words
/// for it when it was an entry. An entry is refused unless it is a public account with a CAIP-10 ref in the `lez`
/// namespace (zXMR signs as public accounts only), with a sentence for the person. Which LEZ network the ref names
/// (`lez:testnet`, `lez:local`, ...) was matched with the wallet's own by the app; the module keeps the one it is given.
pub fn read_choice(text: &str) -> Result<(String, Option<Choice>)> {
    let t = text.trim();
    if !t.starts_with('{') {
        return Ok((crate::address::hex_of(t)?, None));
    }
    let v: Value = serde_json::from_str(t).map_err(|e| format!("the account the wallet gave: {e}"))?;
    match v["kind"].as_str() {
        Some("public") => {}
        Some("private") => {
            return Err("That is a private account, and zXMR signs as public accounts only: choose a public one.".into())
        }
        _ => return Err("The account the wallet gave is not a public account.".into()),
    }
    let (chain, id) = crate::address::parse_caip10(v["ref"].as_str().unwrap_or(""), "lez")?;
    let label: String = v["label"].as_str().unwrap_or("").trim().chars().take(128).collect();
    let account = hex::encode(id);
    Ok((account.clone(), Some(Choice { account, account_ref: crate::address::caip10(&chain, &id), label })))
}

/// Where a role's account comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The person chose it for this role.
    Chosen,
    /// Nothing: its actions wait for a choice. Whatever the config's old
    /// single `account` holds, it is never a role's account: zXMR does not
    /// choose one for the person.
    None,
}

/// Whether a stored account stands for none: empty or all zero.
pub fn is_none(account: &str) -> bool {
    let t = account.trim();
    t.is_empty() || t.bytes().all(|b| b == b'0')
}

impl Config {
    /// Where `role`'s account comes from.
    pub fn source_of(&self, role: Role) -> Source {
        if !is_none(self.accounts.get(role)) {
            Source::Chosen
        } else {
            Source::None
        }
    }

    /// `role`'s account as hex, or "" when it has none.
    pub fn account_hex(&self, role: Role) -> String {
        match self.source_of(role) {
            Source::Chosen => self.accounts.get(role).trim().to_ascii_lowercase(),
            Source::None => String::new(),
        }
    }

    /// The account `role` acts as: what signs, pays and is the caller the
    /// program sees for everything `role` does. An error that starts with
    /// `no_account` when it has none.
    pub fn account_of(&self, role: Role) -> Result<AccountId> {
        let hex = self.account_hex(role);
        if hex.is_empty() {
            return Err(format!(
                "no_account: choose the account {} acts as ({}: Select account)",
                role.noun(),
                role.page()
            ));
        }
        hash(&hex).map_err(|e| format!("{} account: {e}", role.name()))
    }

    /// An account to ask LEZ about, to tell a locked wallet from an empty
    /// answer: the first role's that has one; "" with none.
    pub fn probe_account(&self) -> String {
        Role::ALL.into_iter().map(|r| self.account_hex(r)).find(|a| !a.is_empty()).unwrap_or_default()
    }

    /// Each stored account is none or a 32-byte hex.
    pub fn check_accounts(&self) -> Result<()> {
        if !is_none(&self.account) {
            hash(self.account.trim()).map_err(|e| format!("account: {e}"))?;
        }
        for role in Role::ALL {
            let a = self.accounts.get(role);
            if !is_none(a) {
                hash(a.trim()).map_err(|e| format!("{} account: {e}", role.name()))?;
            }
        }
        Ok(())
    }

    /// What each role acts as: `{ "<role>": { account, source } }`, `account`
    /// "" for none, `source` `chosen` or `none`.
    pub fn roles_json(&self) -> Value {
        let mut o = serde_json::Map::new();
        for role in Role::ALL {
            let mut entry = json!({ "account": self.account_hex(role), "source": self.source_of(role) });
            if let Some(c) = self.choice_of(role.name(), &self.account_hex(role)) {
                entry["ref"] = json!(c.account_ref);
                entry["label"] = json!(c.label);
            }
            o.insert(role.name().to_owned(), entry);
        }
        // The relayer's account is the attestation module's: only what the wallet said of the one chosen here.
        if let Some(c) = self.account_choices.get(RELAYER) {
            o.insert(RELAYER.to_owned(), json!({ "account": c.account, "ref": c.account_ref, "label": c.label }));
        }
        Value::Object(o)
    }

    /// What the wallet said of `role`'s account (`account`, hex, the one it acts as now), while the choice kept is for that account.
    pub fn choice_of(&self, role: &str, account: &str) -> Option<&Choice> {
        self.account_choices.get(role).filter(|c| !account.is_empty() && c.account == account)
    }
}

// ── Changing an account ─────────────────────────────────────────────────

/// What changing an account would do, before it happens: refused with a
/// reason, or allowed with what the person should know.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Change {
    pub role: String,
    /// The account now ("" none) and the one asked for, hex.
    pub from: String,
    pub to: String,
    pub ok: bool,
    /// Why not, in words; "" when `ok`.
    pub refusal: String,
    /// What stays with the account that is left, in words. A change that
    /// asks nothing of the person beyond choosing has none.
    pub warnings: Vec<String>,
}

/// What an account holds in the bridge, counted from its records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holdings {
    /// Markets it curates.
    pub markets: usize,
    /// Its vaults that are active.
    pub vaults: usize,
    /// Its deposit requests that are not over.
    pub deposits: usize,
    /// Its redemption requests that are pending.
    pub redemptions: usize,
}

fn tag(v: &Value) -> &str {
    match v {
        Value::String(s) => s,
        Value::Object(m) => m.keys().next().map_or("", String::as_str),
        _ => "",
    }
}

/// What `account` holds, from `records()`'s JSON.
pub fn holdings(records: &Value, account: &str) -> Holdings {
    let mine = |r: &Value, field: &str| r[field].as_str().is_some_and(|a| a.eq_ignore_ascii_case(account));
    let list = |k: &str| records[k].as_array().cloned().unwrap_or_default();
    Holdings {
        markets: list("market").iter().filter(|m| mine(m, "curator")).count(),
        vaults: list("vault").iter().filter(|v| mine(v, "operator") && tag(&v["status"]) == "Active").count(),
        deposits: list("deposit")
            .iter()
            .filter(|d| mine(d, "user") && matches!(tag(&d["status"]), "AwaitingPayment" | "AwaitingKeyImage"))
            .count(),
        redemptions: list("redemption").iter().filter(|d| mine(d, "user") && tag(&d["status"]) == "Pending").count(),
    }
}

/// What a change of the user's account leaves behind that `check_change` cannot see: the zXMR the
/// account holds (`balances`: market and piconero, each non-zero; `unread`: a balance could not be
/// read). The tokens are held by the account, in the token program: only it can send them or redeem them.
pub fn user_balance_warning(from: &str, balances: &[(u64, u128)], unread: bool) -> Option<String> {
    let who = short(from);
    if balances.is_empty() {
        return unread.then(|| {
            format!("How much zXMR {who} holds could not be read now: whatever it holds stays with {who}, and only {who} can redeem or send it.")
        });
    }
    let held: Vec<String> = balances
        .iter()
        .map(|(market, b)| format!("{} zXMR (market {market})", crate::curate::fmt::xmr(*b, 6)))
        .collect();
    Some(format!(
        "{who} holds {}: it stays with {who}, and only {who} can redeem or send it. Choose {who} again to act on it{}.",
        held.join(" and "),
        if unread { " (and some of what it holds could not be read now)" } else { "" }
    ))
}

fn short(account: &str) -> String {
    crate::account_short(account)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// Why the oracle's account may not change now: the price feeds its node keeps
/// fresh are posted by it, and would be left behind. `None` when it may.
pub fn oracle_refusal(config: &Config) -> Option<String> {
    let from = config.account_hex(Role::Oracle);
    let kept = config.oracle.prices.len();
    if from.is_empty() || !(config.oracle.auto || kept > 0) {
        return None;
    }
    Some(format!(
        "Your node keeps {} fresh as {}: stop keeping {} fresh first (Relay · Oracle), then change the account. A feed is posted by the account that made it.",
        plural(kept, "price feed", "price feeds"),
        short(&from),
        if kept == 1 { "it" } else { "them" }
    ))
}

/// What changing or clearing `role`'s account `from` (not empty) leaves behind with it, in words; `held` is what
/// it holds, when the records could be read.
fn left_behind(role: Role, from: &str, held: Option<Holdings>) -> Vec<String> {
    let mut w: Vec<String> = Vec::new();
    let who = short(from);
    // "it" for one, "them" for several.
    let them = |n: usize| if n == 1 { "it" } else { "them" };
    match (role, held) {
        (Role::Curator, Some(h)) if h.markets > 0 => w.push(format!(
            "{} curated by {who}: {} with {who}, and only {who} can change {}. Choose {who} again to act on {}.",
            plural(h.markets, "market is", "markets are"),
            if h.markets == 1 { "it stays" } else { "they stay" },
            them(h.markets),
            them(h.markets),
        )),
        (Role::Operator, Some(h)) if h.vaults > 0 => w.push(format!(
            "{} of {who} {} open: {} with {who}, and only {who} can change {}, close {} or do {} duties (your node's too). Choose {who} again to act on {}.",
            plural(h.vaults, "vault", "vaults"),
            if h.vaults == 1 { "is" } else { "are" },
            if h.vaults == 1 { "it stays" } else { "they stay" },
            them(h.vaults),
            them(h.vaults),
            if h.vaults == 1 { "its" } else { "their" },
            them(h.vaults),
        )),
        (Role::User, Some(h)) if h.deposits + h.redemptions > 0 => {
            let n = h.deposits + h.redemptions;
            let mut open = Vec::new();
            if h.deposits > 0 {
                open.push(plural(h.deposits, "deposit request", "deposit requests"));
            }
            if h.redemptions > 0 {
                open.push(plural(h.redemptions, "redemption request", "redemption requests"));
            }
            w.push(format!(
                "{} of {who} {} not over: only {who} can finish {}. Choose {who} again to act on {}.",
                open.join(" and "),
                if n == 1 { "is" } else { "are" },
                them(n),
                them(n),
            ));
        }
        _ => {}
    }
    if held.is_none() {
        w.push(format!(
            "What {who} holds in the bridge could not be read now: it stays with {who} and needs it to act on."
        ));
    }
    w
}

/// Whether `role` may act as `to` instead of its account now, and what stays
/// behind. `sending`: a transaction is queued or running (it signs as the
/// account now: it is let end first). `held`: what the account now holds, when
/// the records could be read.
pub fn check_change(config: &Config, role: Role, to: &str, sending: bool, held: Option<Holdings>) -> Change {
    let from = config.account_hex(role);
    let to = to.trim().to_ascii_lowercase();
    let mut c = Change { role: role.name().to_owned(), from: from.clone(), to: to.clone(), ..Change::default() };
    if is_none(&to) || hash(&to).is_err() {
        c.refusal = "That is not an account: choose one of the LEZ wallet's.".to_owned();
        return c;
    }
    if from == to {
        c.refusal = "That is the account it acts as now.".to_owned();
        return c;
    }
    if sending {
        c.refusal = "A transaction is being sent as the account now: wait for it to end, then change it.".to_owned();
        return c;
    }
    if role == Role::Oracle {
        if let Some(why) = oracle_refusal(config) {
            c.refusal = why;
            return c;
        }
    }
    if from.is_empty() {
        c.ok = true;
        return c;
    }
    c.warnings = left_behind(role, &from, held);
    c.ok = true;
    c
}

/// Whether `role` may be left with no account, and what stays behind: as [`check_change`], to nothing. A role set
/// to none by a save of the settings is checked as a choice of another account is.
pub fn check_clear(config: &Config, role: Role, sending: bool, held: Option<Holdings>) -> Change {
    let from = config.account_hex(role);
    let mut c = Change { role: role.name().to_owned(), from: from.clone(), ..Change::default() };
    if from.is_empty() {
        c.refusal = "It has no account now.".to_owned();
        return c;
    }
    if sending {
        c.refusal = "A transaction is being sent as the account now: wait for it to end, then change it.".to_owned();
        return c;
    }
    if role == Role::Oracle {
        if let Some(why) = oracle_refusal(config) {
            c.refusal = why;
            return c;
        }
    }
    c.warnings = left_behind(role, &from, held);
    c.ok = true;
    c
}

// ── The relayer ─────────────────────────────────────────────────────────

/// What the relayer's account holds in `monero_attestation_module`, read from
/// it ([`RelayerHolds::read`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelayerHolds {
    /// An attestation is configured, and it is a fraud-proof one (the only
    /// kind with stakes and claims).
    pub fraud_proof: bool,
    /// The account has a stake on it.
    pub staked: bool,
    /// Its open claims: headers pushed and still in their challenge window.
    pub pending: u64,
    /// A push of headers is planning or running.
    pub pushing: bool,
    /// The module pushes headers on its own (`autoRelay`).
    pub auto_relay: bool,
    /// The module answers disputes on its own (`autoDefend`).
    pub auto_defend: bool,
    /// Disputes the account is party to that are open.
    pub open_disputes: u64,
}

impl RelayerHolds {
    /// From the module's answers: its `get_config`, `attestation("")`,
    /// `relayer("", "")`, `push_status()` and `disputes()`.
    pub fn read(config: &Value, attestation: &Value, relayer: &Value, push: &Value, disputes: &Value) -> Self {
        let configured = config["attestation"].as_str().is_some_and(|a| !is_none(a));
        let pow = &attestation["config"]["pow"];
        let fraud_proof = configured && tag(pow) == "FraudProof";
        let count = |v: &Value| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                .or_else(|| v.as_array().map(|a| a.len() as u64))
        };
        RelayerHolds {
            fraud_proof,
            staked: fraud_proof && relayer["staked"].as_bool() == Some(true),
            pending: if fraud_proof { count(&relayer["pending"]).unwrap_or(0) } else { 0 },
            pushing: is_pushing(push),
            auto_relay: config["autoRelay"].as_bool() == Some(true),
            auto_defend: config["autoDefend"].as_bool() == Some(true),
            open_disputes: disputes
                .as_array()
                .map_or(0, |d| d.iter().filter(|x| x["outcome"].as_str() == Some("open")).count() as u64),
        }
    }
}

/// Whether the attestation module pushes headers now, from its `push_status()`.
pub fn is_pushing(push: &Value) -> bool {
    push["running"].as_bool() == Some(true) || matches!(push["state"].as_str(), Some("planning" | "running"))
}

/// Whether the relayer's account (`from`, hex, "" none) may become `to`.
pub fn check_relayer_change(from: &str, to: &str, holds: &RelayerHolds) -> Change {
    let (from, to) = (from.trim().to_ascii_lowercase(), to.trim().to_ascii_lowercase());
    let mut c = Change { role: RELAYER.to_owned(), from: from.clone(), to: to.clone(), ..Change::default() };
    if is_none(&to) || hash(&to).is_err() {
        c.refusal = "That is not an account: choose one of the LEZ wallet's.".to_owned();
        return c;
    }
    if from == to {
        c.refusal = "That is the account it acts as now.".to_owned();
        return c;
    }
    let who = if is_none(&from) { "the relayer account".to_owned() } else { short(&from) };
    let mut reasons: Vec<String> = Vec::new();
    if holds.staked {
        reasons.push(format!("{who} has a stake on the attestation: withdraw it first (Relay · Stakes: Unstake, wait, Withdraw). A stake belongs to the account that made it"));
    }
    if holds.pending > 0 {
        reasons.push(format!(
            "{} {} pushed {} still in the challenge window: wait until {} final",
            holds.pending,
            if holds.pending == 1 { "header" } else { "headers" },
            if holds.pending == 1 { "is" } else { "are" },
            if holds.pending == 1 { "it is" } else { "they are" },
        ));
    }
    if holds.pushing {
        reasons.push("a push of headers is running: let it end or cancel it".to_owned());
    }
    if holds.open_disputes > 0 {
        reasons.push(format!(
            "{} {} of {who} {} open: its moves are {who}'s",
            holds.open_disputes,
            if holds.open_disputes == 1 { "dispute" } else { "disputes" },
            if holds.open_disputes == 1 { "is" } else { "are" },
        ));
    }
    if holds.auto_relay {
        reasons.push(
            "your node pushes headers by itself as this account: switch Automatically push headers off first"
                .to_owned(),
        );
    }
    if holds.auto_defend {
        reasons.push(
            "your node answers disputes by itself as this account: switch Answer disputes automatically off first"
                .to_owned(),
        );
    }
    if reasons.is_empty() {
        c.ok = true;
    } else {
        let mut text = reasons.join("; ");
        text.replace_range(..1, &text[..1].to_uppercase());
        c.refusal = format!("{text}.");
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    fn legacy(account: &str) -> Config {
        Config { account: account.to_owned(), ..Config::default() }
    }

    /// Every role has chosen `account`.
    fn all_on(account: &str) -> Config {
        let mut c = Config::default();
        for role in Role::ALL {
            c.accounts.set(role, account.to_owned());
        }
        c
    }

    #[test]
    fn a_config_with_only_account_gives_every_role_none() {
        let c: Config = serde_json::from_str(&format!(r#"{{"network":"regtest","account":"{A}"}}"#)).unwrap();
        for role in Role::ALL {
            assert_eq!(c.source_of(role), Source::None, "{role:?}");
            assert_eq!(c.account_hex(role), "");
            assert!(c.account_of(role).unwrap_err().starts_with("no_account: "), "{role:?}");
            assert_eq!(c.roles_json()[role.name()], json!({ "account": "", "source": "none" }));
        }
        assert_eq!(c.probe_account(), "");
        c.check_accounts().unwrap();
    }

    #[test]
    fn choosing_one_role_changes_that_role_only() {
        let mut c = legacy(A);
        c.accounts.set(Role::Curator, B.to_owned());
        assert_eq!(c.account_hex(Role::Curator), B);
        assert_eq!(c.source_of(Role::Curator), Source::Chosen);
        for role in [Role::Operator, Role::Oracle, Role::User] {
            assert_eq!(c.account_hex(role), "", "{role:?}");
            assert_eq!(c.source_of(role), Source::None);
        }
    }

    #[test]
    fn a_role_never_chosen_has_none_and_says_which() {
        // No account at all, and the all-zero one that stood for none.
        for account in ["", &"0".repeat(64)] {
            let c = legacy(account);
            for role in Role::ALL {
                assert_eq!(c.source_of(role), Source::None);
                assert_eq!(c.account_hex(role), "");
                let e = c.account_of(role).unwrap_err();
                assert!(e.starts_with("no_account: choose the account "), "{e}");
                assert!(e.contains(role.page()), "{e}");
            }
            assert_eq!(c.probe_account(), "");
        }
        // One chosen role leaves the others none, and is what the wallet is probed with.
        let mut c = legacy("");
        c.accounts.set(Role::Oracle, C.to_owned());
        assert_eq!(c.source_of(Role::Oracle), Source::Chosen);
        assert_eq!(c.source_of(Role::Curator), Source::None);
        assert_eq!(c.probe_account(), C);
    }

    #[test]
    fn the_stored_config_is_backward_compatible() {
        // Old file: no `accounts`. New file read by the old module: `accounts` is an unknown field it ignores.
        let c: Config = serde_json::from_str(r#"{"network":"regtest","programId":"11","account":""}"#).unwrap();
        assert_eq!(c.accounts, RoleAccounts::default());
        let mut c = legacy(A);
        c.accounts.set(Role::User, B.to_owned());
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(json["account"], A);
        assert_eq!(json["accounts"], json!({ "curator": "", "operator": "", "oracle": "", "user": B }));
        assert_eq!(serde_json::from_value::<Config>(json).unwrap(), c);
        assert!(legacy("zz").check_accounts().is_err());
        let mut bad = legacy(A);
        bad.accounts.set(Role::Oracle, "12".into());
        assert!(bad.check_accounts().unwrap_err().starts_with("oracle account"));
    }

    #[test]
    fn every_instruction_has_the_role_of_the_page_that_sends_it() {
        use Instruction::*;
        let ix: Vec<(Instruction, Role)> = vec![
            (Propose { market: 1, change: zxmr_core::Change::ApproveOperator { operator: [1; 32] } }, Role::Curator),
            (CancelChange { market: 1, change: 2 }, Role::Curator),
            (Execute { market: 1, change: 2 }, Role::Curator),
            (RaiseMinStake { market: 1, min_stake_bps: 1 }, Role::Curator),
            (LowerMaxPerOperator { market: 1, max_per_operator: 1 }, Role::Curator),
            (AddStake { market: 1, amount: 1 }, Role::Curator),
            (RetireCollateral { market: 1, index: 0 }, Role::Curator),
            (RemoveOperator { market: 1, operator: [1; 32] }, Role::Curator),
            (FlagUndercollateralized { vault: 1 }, Role::Curator),
            (LiquidateUndercollateralized { vault: 1 }, Role::Curator),
            (LiquidateExited { vault: 1 }, Role::Curator),
            (
                SetDepositTerms { vault: 1, terms: zxmr_core::DepositTerms { operator_fee_bps: 1, bond_bps: 1 } },
                Role::Operator,
            ),
            (AddCollateral { vault: 1, amount: 1 }, Role::Operator),
            (WithdrawCollateral { vault: 1, amount: 1 }, Role::Operator),
            (SetAcceptingDeposits { vault: 1, accepting: true }, Role::Operator),
            (Leave { vault: 1 }, Role::Operator),
            (CloseVault { vault: 1 }, Role::Operator),
            (ReleaseOutput { key_image: [1; 32] }, Role::Operator),
            (SettleJustification { vault: 1, tx_hash: [1; 32] }, Role::Operator),
            (CancelJustification { vault: 1, tx_hash: [1; 32] }, Role::Operator),
            (Slash { vault: 1, tx_hash: [1; 32] }, Role::Operator),
            (RequestHandover { vault: 1, amount: 1 }, Role::Operator),
            (CancelHandover { handover: 1 }, Role::Operator),
            (SlashHandover { handover: 1 }, Role::Operator),
            (AnnounceSettlement { vault: 1 }, Role::Operator),
            (SettleExit { vault: 1 }, Role::Operator),
            (SweepLiquidated { vault: 1 }, Role::Operator),
            (DrawStake { vault: 1 }, Role::Curator),
            (
                RequestDeposit {
                    vault: 1,
                    amount: 1,
                    terms: zxmr_core::DepositTerms { operator_fee_bps: 1, bond_bps: 1 },
                    curator_fee_bps: 0,
                },
                Role::User,
            ),
            (ClaimDepositDefault { deposit: 1 }, Role::User),
            (CancelDeposit { deposit: 1 }, Role::Operator),
            (ClaimRedemptionDefault { redemption: 1 }, Role::User),
            (RedeemLiquidated { vault: 1, amount: 1 }, Role::User),
        ];
        for (i, role) in ix {
            assert_eq!(role_of(&i), role, "{i:?}");
        }
    }

    #[test]
    fn changing_to_nothing_or_to_itself_is_refused() {
        let c = all_on(A);
        for to in ["", &"0".repeat(64), "12", "xyz"] {
            assert!(check_change(&c, Role::Curator, to, false, None).refusal.starts_with("That is not an account"));
        }
        let same = check_change(&c, Role::Curator, A, false, None);
        assert!(!same.ok);
        assert_eq!(same.refusal, "That is the account it acts as now.");
    }

    #[test]
    fn a_first_choice_asks_nothing() {
        let c = legacy("");
        let ch = check_change(&c, Role::Curator, B, false, Some(Holdings::default()));
        assert!(ch.ok && ch.warnings.is_empty() && ch.from.is_empty() && ch.to == B, "{ch:?}");
    }

    #[test]
    fn an_oracle_account_whose_price_is_kept_fresh_is_not_changed() {
        let mut c = all_on(A);
        c.oracle.auto = true;
        c.oracle.prices.insert("ee".repeat(32), 5);
        let ch = check_change(&c, Role::Oracle, B, false, None);
        assert!(!ch.ok);
        assert!(
            ch.refusal.starts_with(&format!(
                "Your node keeps 1 price feed fresh as {}: stop keeping it fresh first",
                crate::account_short(A)
            )),
            "{}",
            ch.refusal
        );
        // Another role's account is its own business.
        assert!(check_change(&c, Role::Curator, B, false, Some(Holdings::default())).ok);
        // Nothing kept: it changes.
        c.oracle.auto = false;
        c.oracle.prices.clear();
        assert!(check_change(&c, Role::Oracle, B, false, None).ok);
    }

    #[test]
    fn a_change_while_a_transaction_is_sent_waits_for_it() {
        let c = all_on(A);
        let ch = check_change(&c, Role::Operator, B, true, None);
        assert!(!ch.ok);
        assert!(ch.refusal.starts_with("A transaction is being sent as the account now"));
    }

    #[test]
    fn what_stays_behind_is_said_not_lost() {
        let c = all_on(A);
        let held = |h| check_change(&c, Role::Curator, B, false, Some(h));
        assert!(held(Holdings::default()).warnings.is_empty());
        let w = held(Holdings { markets: 2, ..Holdings::default() }).warnings;
        assert_eq!(w.len(), 1);
        assert!(
            w[0].starts_with(&format!("2 markets are curated by {0}: they stay with {0}", crate::account_short(A))),
            "{}",
            w[0]
        );
        let ch = check_change(&c, Role::Operator, B, false, Some(Holdings { vaults: 1, ..Holdings::default() }));
        assert!(ch.ok);
        assert!(
            ch.warnings[0].starts_with(&format!("1 vault of {0} is open: it stays with {0}", crate::account_short(A))),
            "{}",
            ch.warnings[0]
        );
        let ch = check_change(
            &c,
            Role::User,
            B,
            false,
            Some(Holdings { deposits: 1, redemptions: 2, ..Holdings::default() }),
        );
        assert!(
            ch.warnings[0].starts_with(&format!(
                "1 deposit request and 2 redemption requests of {} are not over",
                crate::account_short(A)
            )),
            "{}",
            ch.warnings[0]
        );
        // Records that could not be read: said, and the change is still the person's.
        let ch = check_change(&c, Role::Curator, B, false, None);
        assert!(ch.ok);
        assert!(ch.warnings[0].contains("could not be read now"));
    }

    #[test]
    fn holdings_are_counted_from_the_records() {
        let records = json!({
            "market": [{ "id": 1, "curator": A }, { "id": 2, "curator": B }],
            "vault": [
                { "id": 1, "operator": A, "status": "Active" },
                { "id": 2, "operator": A, "status": "Closed" },
                { "id": 3, "operator": A, "status": { "Liquidated": {} } },
                { "id": 4, "operator": B, "status": "Active" },
            ],
            "deposit": [
                { "id": 1, "user": A, "status": { "AwaitingPayment": { "deadline": 1 } } },
                { "id": 2, "user": A, "status": { "Minted": {} } },
                { "id": 3, "user": A, "status": { "AwaitingKeyImage": {} } },
            ],
            "redemption": [
                { "id": 1, "user": A, "status": { "Pending": {} } },
                { "id": 2, "user": A, "status": { "Paid": {} } },
            ],
        });
        assert_eq!(holdings(&records, A), Holdings { markets: 1, vaults: 1, deposits: 2, redemptions: 1 });
        assert_eq!(holdings(&records, B), Holdings { markets: 1, vaults: 1, deposits: 0, redemptions: 0 });
        assert_eq!(holdings(&Value::Null, A), Holdings::default());
    }

    fn holds(f: impl FnOnce(&mut RelayerHolds)) -> RelayerHolds {
        let mut h = RelayerHolds::default();
        f(&mut h);
        h
    }

    #[test]
    fn a_relayer_with_a_stake_pending_headers_or_a_push_keeps_its_account() {
        assert!(check_relayer_change(A, B, &RelayerHolds::default()).ok);
        for (h, expect) in [
            (
                holds(|h| h.staked = true),
                format!("{} has a stake on the attestation: withdraw it first", crate::account_short(A)),
            ),
            (holds(|h| h.pending = 3), "3 headers pushed are still in the challenge window".to_owned()),
            (holds(|h| h.pushing = true), "A push of headers is running".to_owned()),
            (holds(|h| h.open_disputes = 1), format!("1 dispute of {} is open", crate::account_short(A))),
            (holds(|h| h.auto_relay = true), "Your node pushes headers by itself as this account".to_owned()),
            (holds(|h| h.auto_defend = true), "Your node answers disputes by itself as this account".to_owned()),
        ] {
            let c = check_relayer_change(A, B, &h);
            assert!(!c.ok, "{h:?}");
            assert!(c.refusal.contains(&expect[1..]), "{}: {expect}", c.refusal);
            assert!(c.refusal.ends_with('.'));
        }
        // Several reasons are all said.
        let c = check_relayer_change(
            A,
            B,
            &holds(|h| {
                h.staked = true;
                h.pushing = true;
            }),
        );
        assert!(c.refusal.contains("stake") && c.refusal.contains("push of headers"), "{}", c.refusal);
        // A first choice (none now) holds nothing, but an automation still refuses.
        assert!(check_relayer_change("", B, &RelayerHolds::default()).ok);
        assert!(!check_relayer_change("", B, &holds(|h| h.auto_relay = true)).ok);
        assert_eq!(check_relayer_change(A, A, &RelayerHolds::default()).refusal, "That is the account it acts as now.");
    }

    #[test]
    fn the_relayers_holdings_are_read_from_the_attestation_modules_answers() {
        let config = json!({ "attestation": "ab".repeat(32), "autoRelay": false, "autoDefend": true, "account": A });
        let fraud = json!({ "config": { "pow": { "FraudProof": { "stake": "1" } } } });
        let h = RelayerHolds::read(
            &config,
            &fraud,
            &json!({ "staked": true, "amount": "5", "status": "active", "pending": 2 }),
            &json!({ "running": true, "state": "running" }),
            &json!([{ "outcome": "open" }, { "outcome": "won" }]),
        );
        assert_eq!(
            h,
            RelayerHolds {
                fraud_proof: true,
                staked: true,
                pending: 2,
                pushing: true,
                auto_relay: false,
                auto_defend: true,
                open_disputes: 1
            }
        );
        // An unchecked attestation has no stakes or claims, whatever `relayer` says.
        let unchecked = json!({ "config": { "pow": "Unchecked" } });
        let h =
            RelayerHolds::read(&config, &unchecked, &json!({ "staked": true, "pending": 4 }), &json!({}), &json!([]));
        assert!(!h.fraud_proof && !h.staked && h.pending == 0);
        // None configured.
        let h = RelayerHolds::read(
            &json!({ "attestation": "" }),
            &fraud,
            &json!({ "staked": true }),
            &json!({}),
            &json!([]),
        );
        assert!(!h.fraud_proof && !h.staked);
    }

    #[test]
    fn a_change_of_the_users_account_says_how_much_zxmr_stays_in_the_old_one() {
        let from = "b2".repeat(32);
        assert_eq!(user_balance_warning(&from, &[], false), None);
        let said = user_balance_warning(&from, &[(1, 1_500_000_000_000), (3, 250_000_000_000)], false).unwrap();
        assert!(
            said.contains(&format!(
                "holds 1.5 zXMR (market 1) and 0.25 zXMR (market 3): it stays with {}",
                crate::account_short(&from)
            )),
            "{said}"
        );
        assert!(said.contains(&format!("only {}", crate::account_short(&from))), "{said}");
        // A balance that could not be read is not taken for none.
        let unread = user_balance_warning(&from, &[], true).unwrap();
        assert!(unread.contains("could not be read now"), "{unread}");
        assert!(user_balance_warning(&from, &[(1, 5)], true)
            .unwrap()
            .contains("some of what it holds could not be read"));
    }

    #[test]
    fn only_a_settlement_may_be_sent_as_more_than_one_role_and_the_caller_names_it() {
        use zxmr_core::Instruction::*;
        let settle = SettleExit { vault: 1 };
        assert_eq!(roles_of(&settle), vec![Role::Operator, Role::User, Role::Curator]);
        assert_eq!(role_for(&settle, None), Ok(Role::Operator));
        assert_eq!(role_for(&settle, Some(Role::User)), Ok(Role::User));
        assert_eq!(role_for(&settle, Some(Role::Curator)), Ok(Role::Curator));
        let e = role_for(&settle, Some(Role::Oracle)).unwrap_err();
        assert_eq!(e, "this cannot be sent as the oracle role: it is sent as the operator role or the user role or the curator role.");
        // Every other instruction keeps its one role.
        let announce = AnnounceSettlement { vault: 1 };
        assert_eq!(roles_of(&announce), vec![Role::Operator]);
        assert!(role_for(&announce, Some(Role::User)).unwrap_err().starts_with("this cannot be sent as the user role"));
        assert_eq!(role_for(&RedeemLiquidated { vault: 1, amount: 1 }, Some(Role::User)), Ok(Role::User));
        assert!(role_for(&RedeemLiquidated { vault: 1, amount: 1 }, Some(Role::Curator)).is_err());
    }
}
