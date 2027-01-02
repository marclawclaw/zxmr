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

use crate::{curate::attestations::join_and, hash, Config, Result};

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
        | SweepLiquidated { .. } => Role::Operator,
        RequestDeposit { .. }
        | ProveDeposit { .. }
        | ClaimDepositDefault { .. }
        | CancelDeposit { .. }
        | RequestRedemption { .. }
        | ClaimRedemptionDefault { .. }
        | RedeemLiquidated { .. } => Role::User,
    }
}

/// Every role an instruction may be sent as, the first being the one its own page sends it as ([`role_of`]).
/// One role for each instruction but two that anyone may send. An announced settlement is settled by the
/// operator (on its own vault), a holder (Use) or the curator (its duties), each signing as its own
/// account. A redemption's default is claimed by its redeemer, or for a private one ([`not_privately`])
/// by the operator's or the curator's account: it pays the redeemer whoever sends it. The caller names the role ([`role_for`]); a role not listed here is refused.
pub fn roles_of(ix: &Instruction) -> Vec<Role> {
    match ix {
        Instruction::SettleExit { .. } => vec![Role::Operator, Role::User, Role::Curator],
        Instruction::ClaimRedemptionDefault { .. } => vec![Role::User, Role::Operator, Role::Curator],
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
    /// The account is private: what it sends is proven ([`crate::private`]), and its own state is the wallet's to read.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
}

/// What `choose_account` and `account_change` are given as the account: 64 hex digits or a base58 address (as ever), or the
/// wallet's entry `{ "ref", "kind", "label"? }` of `lez.accounts.select`. The account (hex), and the wallet's words
/// for it when it was an entry. An entry is refused, with a sentence for the person, unless it is a public or a private
/// account with a CAIP-10 ref in the `lez` namespace ([`takes_private`] says which roles a private one may have). Which LEZ network the ref names
/// (`lez:testnet`, `lez:local`, ...) was matched with the wallet's own by the app; the module keeps the one it is given.
pub fn read_choice(text: &str) -> Result<(String, Option<Choice>)> {
    let t = text.trim();
    if !t.starts_with('{') {
        return Ok((crate::address::hex_of(t)?, None));
    }
    let v: Value = serde_json::from_str(t).map_err(|e| format!("the account the wallet gave: {e}"))?;
    let private = match v["kind"].as_str() {
        Some("public") => false,
        Some("private") => true,
        _ => return Err("The LEZ wallet did not say whether the account is public or private.".into()),
    };
    let (chain, id) = crate::address::parse_caip10(v["ref"].as_str().unwrap_or(""), "lez")?;
    let label: String = v["label"].as_str().unwrap_or("").trim().chars().take(128).collect();
    let account = hex::encode(id);
    Ok((account.clone(), Some(Choice { account, account_ref: crate::address::caip10(&chain, &id), label, private })))
}

/// Whether a private account may act in `role` ([`RELAYER`] too): a depositor's may. The other roles send often, or
/// against deadlines shorter than a proof.
pub fn takes_private(role: &str) -> bool {
    role == Role::User.name()
}

/// Why a private account is refused for a role that takes none.
pub const NO_PRIVATE: &str = "zXMR can't act from a private account for this yet.";

/// Why a private depositor does not send `ix` itself; `None` when it does. What reads the attestation must name its
/// exact root, which each Monero block changes, and proving takes longer than that. A deposit also has to be paid
/// within a window fixed before its request is proven.
pub fn not_privately(ix: &Instruction) -> Option<&'static str> {
    use Instruction::*;
    match ix {
        RequestRedemption { .. } => None,
        RedeemLiquidated { .. } => Some(
            "A private account can't send this: proving takes too long. Send the zXMR to a public account, then redeem it there.",
        ),
        ClaimRedemptionDefault { .. } | SettleExit { .. } => {
            Some("A private account can't send this: proving takes too long. Any public account may, and it pays the same.")
        }
        _ => Some("zXMR can't deposit from a private account yet. Deposit from a public account, then send the zXMR to your private one."),
    }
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

    /// Whether `role` acts as a private account.
    pub fn is_private(&self, role: Role) -> bool {
        self.choice_of(role.name(), &self.account_hex(role)).is_some_and(|c| c.private)
    }

    /// An account to ask LEZ about, to tell a locked wallet from an empty
    /// answer: the first role's that has one; "" with none.
    pub fn probe_account(&self) -> String {
        let public = Role::ALL.into_iter().filter(|r| !self.is_private(*r));
        public.map(|r| self.account_hex(r)).find(|a| !a.is_empty()).unwrap_or_default()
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
                if c.private {
                    entry["private"] = json!(true);
                }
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

/// What an account holds in the bridge, from its records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holdings {
    /// The ids of the markets it curates.
    pub markets: Vec<u64>,
    /// Its vaults that are active: the vault's id and its market's.
    pub vaults: Vec<(u64, u64)>,
    /// How many of its deposit requests are not over.
    pub deposits: usize,
    /// How many of its redemption requests are pending.
    pub redemptions: usize,
}

/// The zXMR an account holds. The account holds it in the token program, so it is not in the bridge's records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Balances {
    /// The market and the piconero, each non-zero.
    pub held: Vec<(u64, u128)>,
    /// A balance could not be read.
    pub unread: bool,
}

/// An account as a sentence names it: the label the wallet gave it, else the LEZ App's default, and its short address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub label: String,
    pub short: String,
}

impl Named {
    /// `account` (hex), with what the wallet said of it when it was chosen.
    pub fn new(account: &str, choice: Option<&Choice>) -> Named {
        let label = choice.map(|c| c.label.trim()).filter(|l| !l.is_empty());
        Named {
            label: label
                .map_or_else(|| crate::address::default_name(&crate::address::account_address(account)), str::to_owned),
            short: short(account),
        }
    }
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.label, self.short)
    }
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
        markets: list("market").iter().filter(|m| mine(m, "curator")).filter_map(|m| m["id"].as_u64()).collect(),
        vaults: list("vault")
            .iter()
            .filter(|v| mine(v, "operator") && tag(&v["status"]) == "Active")
            .filter_map(|v| Some((v["id"].as_u64()?, v["market"].as_u64()?)))
            .collect(),
        deposits: list("deposit")
            .iter()
            .filter(|d| mine(d, "user") && matches!(tag(&d["status"]), "AwaitingPayment" | "AwaitingKeyImage"))
            .count(),
        redemptions: list("redemption").iter().filter(|d| mine(d, "user") && tag(&d["status"]) == "Pending").count(),
    }
}

/// A market by its zXMR's name, as the app says it.
fn market_name(market: u64) -> String {
    format!("zXMR-{market}")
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

/// What changing `role`'s account `from` to `to` (`None`: to no account) leaves behind with it, as one sentence or
/// more for the person; nothing when nothing stays. Each account and market is named once, then by its label.
/// `held` is `None` when the records could not be read. `balances` is the zXMR of the user's account.
pub fn left_behind(
    role: Role,
    from: &Named,
    to: Option<&Named>,
    held: Option<&Holdings>,
    balances: &Balances,
) -> Vec<String> {
    let stays = &from.label;
    let switch = to.map_or("If you leave this role with no account".to_owned(), |to| format!("If you switch to {to}"));
    let Some(held) = held else {
        return vec![format!(
            "What {from} holds in the bridge could not be read now. {switch}, whatever it holds stays with {stays}, and you can't act on it from here until you switch back."
        )];
    };
    // What the person has, what they can't do after the change, and what stays.
    let (have, cannot, what) = match role {
        Role::Curator if !held.markets.is_empty() => {
            let names = join_and(&held.markets.iter().map(|m| market_name(*m)).collect::<Vec<_>>());
            let one = held.markets.len() == 1;
            (
                format!("curate {names}"),
                format!("you can't manage {}", if one { &names } else { "them" }),
                if one { "the market stays" } else { "the markets stay" },
            )
        }
        Role::Operator if !held.vaults.is_empty() => {
            let names: Vec<_> =
                held.vaults.iter().map(|(id, market)| format!("vault {id} of {}", market_name(*market))).collect();
            let one = held.vaults.len() == 1;
            (
                format!("operate {}", join_and(&names)),
                format!(
                    "you and your node can't manage {} or do {} duties",
                    if one { "it" } else { "them" },
                    if one { "its" } else { "their" }
                ),
                if one { "the vault stays" } else { "the vaults stay" },
            )
        }
        Role::User => {
            let zxmr: Vec<_> = balances
                .held
                .iter()
                .map(|(market, b)| format!("{} {}", crate::curate::fmt::xmr(*b, 6), market_name(*market)))
                .collect();
            let requests: Vec<_> = [
                (held.deposits, "deposit request", "deposit requests"),
                (held.redemptions, "redemption request", "redemption requests"),
            ]
            .into_iter()
            .filter(|(n, ..)| *n > 0)
            .map(|(n, one, many)| plural(n, one, many))
            .collect();
            let finish =
                if held.deposits + held.redemptions == 1 { "finish this request" } else { "finish these requests" };
            match (zxmr.is_empty(), requests.is_empty()) {
                (true, true) if balances.unread => {
                    return vec![format!(
                        "How much zXMR {from} holds could not be read now. {switch}, whatever it holds stays with {stays}, and you can't redeem or send it from here until you switch back."
                    )]
                }
                (true, true) => return Vec::new(),
                (false, true) => (
                    format!("hold {}", join_and(&zxmr)),
                    "you can't redeem or send this zXMR".to_owned(),
                    "the zXMR stays",
                ),
                (true, false) => (
                    format!("have {} open", join_and(&requests)),
                    format!("you can't {finish}"),
                    if held.deposits + held.redemptions == 1 { "the request stays" } else { "the requests stay" },
                ),
                (false, false) => (
                    format!("hold {}, and have {} open,", join_and(&zxmr), join_and(&requests)),
                    format!("you can't redeem or send this zXMR, or {finish},"),
                    "all of it stays",
                ),
            }
        }
        _ => return Vec::new(),
    };
    let mut said = vec![format!(
        "You {have} as {from}. {switch}, {cannot} from here until you switch back. Nothing moves: {what} with {stays}.{}",
        // What goes on without the person, and what it costs: the operator's duties, and a deposit's payment and proof.
        match role {
            Role::Operator => " Deadlines keep running, and missing one can cost you collateral.",
            Role::User if held.deposits > 0 => " Deposit deadlines keep running, and missing one can cost you the bond and any XMR you sent but didn't prove.",
            _ => "",
        }
    )];
    if role == Role::User && balances.unread {
        said.push(format!("Some zXMR balances could not be read now, so {stays} may hold more zXMR than this says."));
    }
    said
}

/// Whether `role` may act as `to` instead of its account now. `sending`: a
/// transaction is queued or running (it signs as the account now: it is let
/// end first). What stays behind is [`left_behind`]'s to say.
pub fn check_change(config: &Config, role: Role, to: &str, sending: bool) -> Change {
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
    c.ok = true;
    c
}

/// Whether `role` may be left with no account: as [`check_change`], to nothing. A role set
/// to none by a save of the settings is checked as a choice of another account is.
pub fn check_clear(config: &Config, role: Role, sending: bool) -> Change {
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
            (CancelDeposit { deposit: 1 }, Role::User),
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
            assert!(check_change(&c, Role::Curator, to, false).refusal.starts_with("That is not an account"));
        }
        let same = check_change(&c, Role::Curator, A, false);
        assert!(!same.ok);
        assert_eq!(same.refusal, "That is the account it acts as now.");
    }

    #[test]
    fn a_first_choice_asks_nothing() {
        let c = legacy("");
        let ch = check_change(&c, Role::Curator, B, false);
        assert!(ch.ok && ch.warnings.is_empty() && ch.from.is_empty() && ch.to == B, "{ch:?}");
    }

    #[test]
    fn an_oracle_account_whose_price_is_kept_fresh_is_not_changed() {
        let mut c = all_on(A);
        c.oracle.auto = true;
        c.oracle.prices.insert("ee".repeat(32), 5);
        let ch = check_change(&c, Role::Oracle, B, false);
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
        assert!(check_change(&c, Role::Curator, B, false).ok);
        // Nothing kept: it changes.
        c.oracle.auto = false;
        c.oracle.prices.clear();
        assert!(check_change(&c, Role::Oracle, B, false).ok);
    }

    #[test]
    fn a_change_while_a_transaction_is_sent_waits_for_it() {
        let c = all_on(A);
        let ch = check_change(&c, Role::Operator, B, true);
        assert!(!ch.ok);
        assert!(ch.refusal.starts_with("A transaction is being sent as the account now"));
    }

    /// What changing `role`'s account from "Main" to "Spare" says.
    fn said(role: Role, held: Holdings, balances: Balances) -> Vec<String> {
        let name = |label: &str, short: &str| Named { label: label.into(), short: short.into() };
        left_behind(role, &name("Main", "AAA…a"), Some(&name("Spare", "BBB…b")), Some(&held), &balances)
    }

    #[test]
    fn a_change_says_once_what_stays_and_what_cannot_be_done() {
        let curates = |markets: &[u64]| {
            said(Role::Curator, Holdings { markets: markets.to_vec(), ..Holdings::default() }, Balances::default())
        };
        assert_eq!(curates(&[1]), ["You curate zXMR-1 as Main (AAA…a). If you switch to Spare (BBB…b), you can't manage zXMR-1 from here until you switch back. Nothing moves: the market stays with Main."]);
        assert_eq!(curates(&[1, 2]), ["You curate zXMR-1 and zXMR-2 as Main (AAA…a). If you switch to Spare (BBB…b), you can't manage them from here until you switch back. Nothing moves: the markets stay with Main."]);
        assert!(curates(&[1, 2, 5])[0].starts_with("You curate zXMR-1, zXMR-2 and zXMR-5 as Main"));

        let operates = |vaults: &[(u64, u64)]| {
            said(Role::Operator, Holdings { vaults: vaults.to_vec(), ..Holdings::default() }, Balances::default())
        };
        assert_eq!(operates(&[(3, 1)]), ["You operate vault 3 of zXMR-1 as Main (AAA…a). If you switch to Spare (BBB…b), you and your node can't manage it or do its duties from here until you switch back. Nothing moves: the vault stays with Main. Deadlines keep running, and missing one can cost you collateral."]);
        assert_eq!(operates(&[(3, 1), (4, 2)]), ["You operate vault 3 of zXMR-1 and vault 4 of zXMR-2 as Main (AAA…a). If you switch to Spare (BBB…b), you and your node can't manage them or do their duties from here until you switch back. Nothing moves: the vaults stay with Main. Deadlines keep running, and missing one can cost you collateral."]);

        // Each role's own: a curator's change says nothing of the vaults or the requests of the account.
        let all = Holdings { vaults: vec![(1, 1)], deposits: 1, ..Holdings::default() };
        assert!(said(Role::Curator, all.clone(), Balances::default()).is_empty());
        assert!(said(Role::Oracle, all, Balances::default()).is_empty());
    }

    #[test]
    fn a_change_of_the_users_account_says_the_requests_and_the_zxmr_that_stay() {
        let user = |deposits, redemptions, held: &[(u64, u128)], unread| {
            said(
                Role::User,
                Holdings { deposits, redemptions, ..Holdings::default() },
                Balances { held: held.to_vec(), unread },
            )
        };
        let two = [(1, 1_500_000_000_000), (3, 250_000_000_000)];
        assert!(user(0, 0, &[], false).is_empty());
        assert_eq!(user(1, 0, &[], false), ["You have 1 deposit request open as Main (AAA…a). If you switch to Spare (BBB…b), you can't finish this request from here until you switch back. Nothing moves: the request stays with Main. Deposit deadlines keep running, and missing one can cost you the bond and any XMR you sent but didn't prove."]);
        assert_eq!(user(1, 2, &[], false), ["You have 1 deposit request and 2 redemption requests open as Main (AAA…a). If you switch to Spare (BBB…b), you can't finish these requests from here until you switch back. Nothing moves: the requests stay with Main. Deposit deadlines keep running, and missing one can cost you the bond and any XMR you sent but didn't prove."]);
        assert_eq!(user(0, 0, &two, false), ["You hold 1.5 zXMR-1 and 0.25 zXMR-3 as Main (AAA…a). If you switch to Spare (BBB…b), you can't redeem or send this zXMR from here until you switch back. Nothing moves: the zXMR stays with Main."]);
        assert_eq!(user(0, 1, &two[..1], false), ["You hold 1.5 zXMR-1, and have 1 redemption request open, as Main (AAA…a). If you switch to Spare (BBB…b), you can't redeem or send this zXMR, or finish this request, from here until you switch back. Nothing moves: all of it stays with Main."]);
        // A balance that could not be read is not taken for none.
        assert_eq!(user(0, 0, &[], true), ["How much zXMR Main (AAA…a) holds could not be read now. If you switch to Spare (BBB…b), whatever it holds stays with Main, and you can't redeem or send it from here until you switch back."]);
        for some in [user(0, 0, &two, true), user(1, 0, &[], true)] {
            assert_eq!(some.len(), 2);
            assert_eq!(some[1], "Some zXMR balances could not be read now, so Main may hold more zXMR than this says.");
        }
    }

    #[test]
    fn records_that_could_not_be_read_are_said() {
        let main = Named { label: "Main".into(), short: "AAA…a".into() };
        let w = left_behind(Role::Curator, &main, None, None, &Balances::default());
        assert_eq!(w, ["What Main (AAA…a) holds in the bridge could not be read now. If you leave this role with no account, whatever it holds stays with Main, and you can't act on it from here until you switch back."]);
    }

    #[test]
    fn an_account_is_named_by_the_wallets_label_else_the_lez_apps_default() {
        let id = "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0";
        let labelled = |label: &str| Choice { label: label.into(), ..Choice::default() };
        assert_eq!(Named::new(id, Some(&labelled("Curator"))).to_string(), "Curator (3eHkM3…11jV)");
        for none in [None, Some(&labelled(""))] {
            assert_eq!(Named::new(id, none).to_string(), "Account 3eHk (3eHkM3…11jV)");
        }
    }

    #[test]
    fn holdings_are_counted_from_the_records() {
        let records = json!({
            "market": [{ "id": 1, "curator": A }, { "id": 2, "curator": B }],
            "vault": [
                { "id": 1, "market": 2, "operator": A, "status": "Active" },
                { "id": 2, "operator": A, "status": "Closed" },
                { "id": 3, "operator": A, "status": { "Liquidated": {} } },
                { "id": 4, "market": 1, "operator": B, "status": "Active" },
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
        assert_eq!(
            holdings(&records, A),
            Holdings { markets: vec![1], vaults: vec![(1, 2)], deposits: 2, redemptions: 1 }
        );
        assert_eq!(
            holdings(&records, B),
            Holdings { markets: vec![2], vaults: vec![(4, 1)], deposits: 0, redemptions: 0 }
        );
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
    fn a_private_depositor_redeems_and_leaves_the_rest_to_public_accounts() {
        use zxmr_core::Instruction::*;
        let address = zxmr_core::monero::sim::SimWallet::random(&mut rand::rngs::OsRng).address();
        assert_eq!(not_privately(&RequestRedemption { vault: 1, amount: 1, address }), None);
        assert!(not_privately(&RedeemLiquidated { vault: 1, amount: 1 })
            .unwrap()
            .contains("Send the zXMR to a public account"));
        assert!(not_privately(&CancelDeposit { deposit: 1 })
            .unwrap()
            .starts_with("zXMR can't deposit from a private account yet"));
        // A redemption nobody paid is claimed by another of the person's accounts, for the redeemer.
        let claim = ClaimRedemptionDefault { redemption: 1 };
        assert!(not_privately(&claim).unwrap().contains("Any public account may"));
        assert_eq!(roles_of(&claim), vec![Role::User, Role::Operator, Role::Curator]);
        assert_eq!(role_for(&claim, None), Ok(Role::User));
    }

    #[test]
    fn the_caller_names_the_role_a_settlement_is_sent_as() {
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
