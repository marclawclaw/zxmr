//! A market's parameters: each one's label, help and kind, how a value is
//! read from what a person typed and written back, and what the program
//! refuses (`MarketParams::validate_for`) in words.
//!
//! Every value is an exact integer: percentages are basis points, periods are
//! milliseconds (typed in minutes, hours or days: see [`unit_of`]), amounts are
//! piconero. What a person typed is read with integer arithmetic, so a period
//! or an amount never passes through a double.

use serde_json::{json, Value};
use zxmr_core::{
    monero::{
        attestation::PowMode,
        fraud::{FraudProofParams, MAX_SPLIT},
        keys::Network,
    },
    ChainSource, Error, MarketParams, CHAIN_LAG_ALLOWANCE_BLOCKS, EVIDENCE_MARGIN_BLOCKS, MAX_PERIOD, MAX_RATIO_BPS,
    PROVING_ALLOWANCE_BLOCKS,
};

use super::fmt;
use super::model::{Source, SourceHint};

/// How a parameter is typed and read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A percentage, typed with up to 2 decimals, held in basis points.
    Bps,
    /// A time, typed in minutes, hours or days ([`unit_of`]), held in milliseconds.
    Time,
    /// A whole number.
    Count,
    /// XMR, held in piconero.
    Xmr,
}

impl Kind {
    /// The name the pages use for it.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Bps => "bps",
            Kind::Time => "time",
            Kind::Count => "count",
            Kind::Xmr => "xmr",
        }
    }
}

/// One parameter of `MarketParams`.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// A time typed in days (from one day on), not hours.
    pub days: bool,
    pub help: &'static str,
}

const fn bps(key: &'static str, label: &'static str, help: &'static str) -> Field {
    Field { key, label, kind: Kind::Bps, days: false, help }
}

const fn time(key: &'static str, label: &'static str, days: bool, help: &'static str) -> Field {
    Field { key, label, kind: Kind::Time, days, help }
}

const fn count(key: &'static str, label: &'static str, help: &'static str) -> Field {
    Field { key, label, kind: Kind::Count, days: false, help }
}

const fn xmr(key: &'static str, label: &'static str, help: &'static str) -> Field {
    Field { key, label, kind: Kind::Xmr, days: false, help }
}

static FEES: [Field; 3] = [
    bps(
        "curator_fee_bps",
        "Curator fee",
        "What you earn on each deposit, as a share of its value. It comes out of the depositor's bond, beside the operator's fee, so it is at most the highest bond.",
    ),
    bps(
        "max_bond_bps",
        "Highest bond",
        "The most a depositor is asked to bond, as a share of the deposit's value: the operator's fee and the curator fee both come out of it, and the rest is returned.",
    ),
    bps(
        "handover_bond_bps",
        "Handover bond",
        "What an operator locks (a share of the collateral backing the amount) when it asks to hand its obligations to another vault. It compensates the new vault if the old one never pays, and is returned once it pays.",
    ),
];

static STAKE: [Field; 1] = [bps(
    "min_stake_bps",
    "Stake minimum",
    "How much first-loss stake the market needs per unit of zXMR in circulation, valued at the stake token's feed price. Below it the market takes no deposits.",
)];

static PENALTIES: [Field; 3] = [
    bps(
        "penalty_bps",
        "Default penalty",
        "The premium over the XMR's value that a user is paid, in collateral, when an operator defaults on a redemption or is liquidated.",
    ),
    bps(
        "removal_penalty_bps",
        "Removal penalty",
        "Extra premium when a removed or leaving vault is liquidated at its deadline.",
    ),
    bps(
        "reporter_reward_bps",
        "Reporter reward",
        "The share of a slashed vault's collateral paid to whoever reported the spend. At most 100%.",
    ),
];

static PERIODS: [Field; 11] = [
    time("deposit_period", "Time to pay a deposit", true, "Time a user has to pay a deposit."),
    time(
        "payment_grace",
        "Payment grace",
        false,
        "Extra time after a payment deadline before anyone may cancel, so a late payment can gather its confirmations.",
    ),
    time(
        "key_image_period",
        "Time to register a key image",
        true,
        "Time an operator has to register a deposit's or handover's key image.",
    ),
    time("redemption_period", "Time to pay a redemption", true, "Time an operator has to pay a redemption."),
    time("justification_period", "Time to justify a spend", true, "Time an operator has to justify a reported spend."),
    time("handover_period", "Time to pay a handover", true, "Time an old vault has to pay an accepted handover."),
    time(
        "removal_notice",
        "Removal notice",
        true,
        "Time an operator who leaves, or is removed, has to wind its vault down before anyone may liquidate it.",
    ),
    time(
        "max_price_age",
        "Oldest price accepted",
        false,
        "How old a feed's price may be and still be used. Past it, deposits and liquidations wait for a new price.",
    ),
    time(
        "max_chain_lag",
        "Monero lag allowed",
        false,
        "How far the attestation's tip may trail LEZ time before the chain counts as behind and deadlines wait.",
    ),
    time(
        "liquidation_delay",
        "Liquidation delay",
        false,
        "Time between flagging an under-collateralised vault and liquidating it. Zero liquidates at once.",
    ),
    time(
        "timelock",
        "Market timelock",
        true,
        "The delay before a change you make to the market takes effect, such as approving an operator, changing these parameters, listing a collateral, changing a collateral's least amount or price feed, or withdrawing stake, so holders and operators who disagree can leave first. A change can be executed once it is due, whenever after that: it does not expire, and stays until it is executed or cancelled. A change of the parameters is refused if the parameters changed after it was proposed. Removing an operator and raising the stake minimum do not wait.",
    ),
];

static SIZES: [Field; 5] = [
    count("min_confirmations", "Monero confirmations", "Confirmations a Monero transaction needs."),
    count(
        "redemptions_per_period",
        "Redemptions per period",
        "How many redemptions a vault must pay per redemption period; more queue up.",
    ),
    xmr("max_spend_fee", "Highest Monero fee on a spend", "The highest Monero fee a spend of reserve outputs may pay."),
    xmr("min_amount", "Smallest amount", "The smallest deposit, redemption or handover."),
    xmr(
        "max_per_operator",
        "Most one operator may back",
        "The most any one operator's vault may owe in this market: the same for every operator you approve. A vault can take up to the least of this and what its collateral covers.",
    ),
];

static GROUPS: [(&str, &[Field]); 5] = [
    ("Fees and bonds", &FEES),
    ("First-loss stake", &STAKE),
    ("Penalties", &PENALTIES),
    ("Periods", &PERIODS),
    ("Confirmations and sizes", &SIZES),
];

/// The parameters in the order the pages show them, by group.
pub fn groups() -> &'static [(&'static str, &'static [Field])] {
    &GROUPS
}

/// Every parameter, in the order the pages show them.
pub fn fields() -> impl Iterator<Item = &'static Field> {
    GROUPS.iter().flat_map(|(_, items)| items.iter())
}

pub fn field(key: &str) -> Option<&'static Field> {
    fields().find(|f| f.key == key)
}

/// A parameter's value, whatever its type (0 for an unknown key).
pub fn get(p: &MarketParams, key: &str) -> u128 {
    match key {
        "min_confirmations" => p.min_confirmations.into(),
        "penalty_bps" => p.penalty_bps.into(),
        "removal_penalty_bps" => p.removal_penalty_bps.into(),
        "reporter_reward_bps" => p.reporter_reward_bps.into(),
        "curator_fee_bps" => p.curator_fee_bps.into(),
        "min_stake_bps" => p.min_stake_bps.into(),
        "max_bond_bps" => p.max_bond_bps.into(),
        "handover_bond_bps" => p.handover_bond_bps.into(),
        "deposit_period" => p.deposit_period.into(),
        "payment_grace" => p.payment_grace.into(),
        "key_image_period" => p.key_image_period.into(),
        "redemption_period" => p.redemption_period.into(),
        "justification_period" => p.justification_period.into(),
        "handover_period" => p.handover_period.into(),
        "removal_notice" => p.removal_notice.into(),
        "max_price_age" => p.max_price_age.into(),
        "max_chain_lag" => p.max_chain_lag.into(),
        "liquidation_delay" => p.liquidation_delay.into(),
        "redemptions_per_period" => p.redemptions_per_period.into(),
        "timelock" => p.timelock.into(),
        "max_spend_fee" => p.max_spend_fee.into(),
        "min_amount" => p.min_amount.into(),
        "max_per_operator" => p.max_per_operator.into(),
        _ => 0,
    }
}

/// The largest value a parameter's type holds.
fn max_of(key: &str) -> u128 {
    match key {
        "penalty_bps"
        | "removal_penalty_bps"
        | "reporter_reward_bps"
        | "curator_fee_bps"
        | "min_stake_bps"
        | "max_bond_bps"
        | "handover_bond_bps"
        | "redemptions_per_period" => u32::MAX.into(),
        _ => u64::MAX.into(),
    }
}

/// Set a parameter; refused if the value does not fit its type.
pub fn set(p: &mut MarketParams, key: &str, v: u128) -> Result<(), String> {
    if field(key).is_none() {
        return Err("Not a parameter of the market.".to_owned());
    }
    if v > max_of(key) {
        return Err("Too large.".to_owned());
    }
    // Both casts are in range: checked above.
    let small = v as u32;
    let big = v as u64;
    match key {
        "min_confirmations" => p.min_confirmations = big,
        "penalty_bps" => p.penalty_bps = small,
        "removal_penalty_bps" => p.removal_penalty_bps = small,
        "reporter_reward_bps" => p.reporter_reward_bps = small,
        "curator_fee_bps" => p.curator_fee_bps = small,
        "min_stake_bps" => p.min_stake_bps = small,
        "max_bond_bps" => p.max_bond_bps = small,
        "handover_bond_bps" => p.handover_bond_bps = small,
        "deposit_period" => p.deposit_period = big,
        "payment_grace" => p.payment_grace = big,
        "key_image_period" => p.key_image_period = big,
        "redemption_period" => p.redemption_period = big,
        "justification_period" => p.justification_period = big,
        "handover_period" => p.handover_period = big,
        "removal_notice" => p.removal_notice = big,
        "max_price_age" => p.max_price_age = big,
        "max_chain_lag" => p.max_chain_lag = big,
        "liquidation_delay" => p.liquidation_delay = big,
        "redemptions_per_period" => p.redemptions_per_period = small,
        "timelock" => p.timelock = big,
        "max_spend_fee" => p.max_spend_fee = big,
        "min_amount" => p.min_amount = big,
        "max_per_operator" => p.max_per_operator = big,
        _ => return Err("Not a parameter of the market.".to_owned()),
    }
    Ok(())
}

fn value_of(f: &Field, p: &MarketParams) -> u64 {
    u64::try_from(get(p, f.key)).unwrap_or(u64::MAX)
}

/// The value as it reads on a page: "10%", "3 days", "0.001 XMR", "30".
pub fn text(f: &Field, p: &MarketParams) -> String {
    let v = value_of(f, p);
    match f.kind {
        Kind::Bps => fmt::bps(v),
        Kind::Time => fmt::duration(v),
        Kind::Xmr => fmt::xmr_amount(u128::from(v), 6),
        Kind::Count => v.to_string(),
    }
}

/// `whole.frac` with `frac` (`width` digits) cut of its trailing zeros.
fn decimal(whole: u128, frac: u128, width: usize) -> String {
    let f = format!("{frac:0width$}");
    let f = f.trim_end_matches('0');
    if f.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{f}")
    }
}

/// The value as a field shows it: "0.1", "3", "0.001", "30" (minutes). A time
/// is in the unit [`unit_of`] picks for it, named by [`suffix`].
pub fn input(f: &Field, p: &MarketParams) -> String {
    let v = value_of(f, p);
    match f.kind {
        Kind::Bps => decimal(u128::from(v / 100), u128::from(v % 100), 2),
        Kind::Time => {
            // Rounded half up to a millionth of the unit.
            let unit = u128::from(unit_of(f, v).ms());
            let scaled = (u128::from(v) * 1_000_000 + unit / 2) / unit;
            decimal(scaled / 1_000_000, scaled % 1_000_000, 6)
        }
        Kind::Xmr => fmt::xmr(u128::from(v), 12),
        Kind::Count => v.to_string(),
    }
}

/// The Monero network a form is for, as far as its starting values go
/// ([`FORM_START`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    /// Mainnet, and any network not named: the program's own, longer defaults.
    Mainnet,
    /// Testnet and stagenet: real Monero blocks, a sitting's worth of time.
    Test,
    /// Regtest: a devnet whose blocks come in seconds.
    Regtest,
}

impl Net {
    /// The network as the app (`regtest`, `stagenet`, `testnet`, `mainnet`) or a
    /// market's source (`Mainnet`, `Stagenet`, `Testnet`) names it. What is
    /// not named is taken for mainnet: the longer, safer defaults.
    pub fn of(network: &str) -> Net {
        match network.trim().to_ascii_lowercase().as_str() {
            "regtest" => Net::Regtest,
            "stagenet" | "testnet" => Net::Test,
            _ => Net::Mainnet,
        }
    }

    fn column(self) -> usize {
        match self {
            Net::Mainnet => 0,
            Net::Test => 1,
            Net::Regtest => 2,
        }
    }
}

/// The unit a time is typed in, which follows its value: minutes under an hour,
/// hours from an hour on, and days from a day on where the field is in days
/// (`Field::days`). Zero keeps the field's own (hours, or days).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Minutes,
    Hours,
    Days,
}

impl Unit {
    /// The unit in milliseconds.
    pub fn ms(self) -> u64 {
        match self {
            Unit::Minutes => MINUTE_MS,
            Unit::Hours => fmt::unit_ms(false),
            Unit::Days => fmt::unit_ms(true),
        }
    }

    /// What follows the field.
    pub fn name(self) -> &'static str {
        match self {
            Unit::Minutes => "minutes",
            Unit::Hours => "hours",
            Unit::Days => "days",
        }
    }
}

const MINUTE_MS: u64 = 60_000;

/// The unit time field `f` is typed in when its value is `ms`. The form takes
/// it from the value the field starts with (a form's default, or a market's
/// current value) and reads what is typed in that same unit, so what is
/// shown is what is read. Minutes under an hour, and also from an hour where
/// the hours would not be exact to a tenth (100 minutes is not "1.666667
/// hours": a rounded value would be read back a millisecond off).
pub fn unit_of(f: &Field, ms: u64) -> Unit {
    let base = if f.days { Unit::Days } else { Unit::Hours };
    if ms == 0 {
        base
    } else if ms < Unit::Hours.ms() {
        Unit::Minutes
    } else if ms < Unit::Days.ms() {
        if ms.is_multiple_of(Unit::Hours.ms() / 10) {
            Unit::Hours
        } else {
            Unit::Minutes
        }
    } else {
        base
    }
}

/// What follows the field: "%", "days", "hours", "minutes", "XMR", "". A time
/// is in the unit of its value in `p` ([`unit_of`]).
pub fn suffix(f: &Field, p: &MarketParams) -> &'static str {
    match f.kind {
        Kind::Bps => "%",
        Kind::Time => unit_of(f, value_of(f, p)).name(),
        Kind::Xmr => "XMR",
        Kind::Count => "",
    }
}

/// `a` or `a.b` of digits only.
fn plain_decimal(t: &str) -> Option<(&str, &str)> {
    let (whole, frac) = match t.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (t, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(whole) && frac.is_none_or(digits)).then_some((whole, frac.unwrap_or("")))
}

/// What a person typed as the parameter's value, or why not (in words).
/// `shown`: the parameters the field was shown with (a form's defaults, a
/// market's own): a time is read in the unit [`suffix`] gave it there.
pub fn parse(f: &Field, text: &str, shown: &MarketParams) -> Result<u128, String> {
    let t = fmt::ungroup(text).ok_or(fmt::DECIMAL_COMMA)?;
    let value = match f.kind {
        Kind::Xmr => {
            let p = fmt::parse_xmr(&t).ok_or("Not an amount of XMR (up to 12 decimals).")?;
            u128::from(p)
        }
        Kind::Bps => {
            let b = fmt::parse_bps(&t, u64::from(MAX_RATIO_BPS))
                .ok_or("Not a percentage (up to 2 decimals, for example 0.25).")?;
            u128::from(b)
        }
        Kind::Time => {
            let (whole, frac) = plain_decimal(&t).ok_or_else(|| format!("Not a number of {}.", suffix(f, shown)))?;
            let unit = u128::from(unit_of(f, value_of(f, shown)).ms());
            let whole: u128 = match whole.trim_start_matches('0') {
                "" => 0,
                w => w.parse().map_err(|_| "Too long.")?,
            };
            // A fraction's first 18 digits: a millisecond is far coarser.
            let frac = &frac[..frac.len().min(18)];
            let numerator: u128 = if frac.is_empty() { 0 } else { frac.parse().unwrap_or(0) };
            let denominator = 10u128.pow(frac.len() as u32);
            let ms = whole
                .checked_mul(unit)
                .and_then(|w| w.checked_add((numerator * unit + denominator / 2) / denominator))
                .filter(|&ms| ms <= u128::from(MAX_PERIOD));
            ms.ok_or("Too long.")?
        }
        Kind::Count => {
            if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Not a whole number.".to_owned());
            }
            t.parse().map_err(|_| "Not a whole number.".to_owned())?
        }
    };
    if value > max_of(f.key) {
        return Err("Too large.".to_owned());
    }
    Ok(value)
}

/// The Monero network a market's source names; `None` if it names none known.
pub fn network_of(text: &str) -> Option<Network> {
    match text.trim() {
        "Mainnet" => Some(Network::Mainnet),
        "Stagenet" => Some(Network::Stagenet),
        "Testnet" => Some(Network::Testnet),
        _ => None,
    }
}

/// What a market's source lets its parameters be checked against.
pub fn hint_of(s: &Source) -> SourceHint {
    SourceHint {
        max_fork_depth: s.max_fork_depth,
        retention: s.retention,
        block_time: s.block_time,
        challenge_window: s.pow.as_ref().and_then(|p| p["FraudProof"]["challenge_window"].as_u64()),
    }
}

fn label(key: &str) -> &'static str {
    field(key).map_or("A parameter", |f| f.label)
}

/// What the program refuses in `p` (and in words), or `Ok`. `source`: the
/// market's attestation, if known.
pub fn validate(p: &MarketParams, source: Option<&SourceHint>) -> Result<(), String> {
    validate_on(p, source, Network::Mainnet, false)
}

/// [`validate`] on a market of `network` (the program's own check is run last
/// with it). `regtest`: the market is on a regtest devnet, which says `Mainnet`
/// (it uses mainnet's address format), so only the app's own network says it;
/// there the two rules that keep a holder's exit possible are not applied
/// (`MarketParams::validate_for`).
pub fn validate_on(
    p: &MarketParams,
    source: Option<&SourceHint>,
    network: Network,
    regtest: bool,
) -> Result<(), String> {
    validate_keyed(p, source, network, regtest).map_err(|(_, message)| message)
}

/// The periods over which a market may need Monero evidence.
const EVIDENCE_PERIODS: [&str; 6] = [
    "deposit_period",
    "payment_grace",
    "redemption_period",
    "justification_period",
    "handover_period",
    "removal_notice",
];

/// [`validate_on`], with what it refuses as the keys of the parameters it is
/// about (the form shows it where the last of them is asked) and the words.
pub fn validate_keyed(
    p: &MarketParams,
    source: Option<&SourceHint>,
    network: Network,
    regtest: bool,
) -> Result<(), (Vec<&'static str>, String)> {
    let periods = [
        ("deposit_period", p.deposit_period),
        ("payment_grace", p.payment_grace),
        ("key_image_period", p.key_image_period),
        ("redemption_period", p.redemption_period),
        ("justification_period", p.justification_period),
        ("handover_period", p.handover_period),
        ("removal_notice", p.removal_notice),
        ("max_price_age", p.max_price_age),
        ("timelock", p.timelock),
        ("max_chain_lag", p.max_chain_lag),
        ("liquidation_delay", p.liquidation_delay),
    ];
    for (key, v) in periods {
        if v > MAX_PERIOD {
            return Err((vec![key], format!("{} is longer than the program's arithmetic allows.", label(key))));
        }
    }
    let bounded = [
        ("penalty_bps", p.penalty_bps),
        ("removal_penalty_bps", p.removal_penalty_bps),
        ("min_stake_bps", p.min_stake_bps),
        ("max_bond_bps", p.max_bond_bps),
        ("handover_bond_bps", p.handover_bond_bps),
    ];
    for (key, v) in bounded {
        if v > MAX_RATIO_BPS {
            return Err((vec![key], format!("{} is above 10,000%.", label(key))));
        }
    }
    if p.reporter_reward_bps > 10_000 {
        return Err((vec!["reporter_reward_bps"], "The reporter reward is at most 100%.".to_owned()));
    }
    if p.curator_fee_bps > p.max_bond_bps {
        return Err((
            vec!["curator_fee_bps", "max_bond_bps"],
            format!(
                "The curator fee is at most the highest bond ({}): both fees come out of the bond.",
                fmt::bps(u64::from(p.max_bond_bps))
            ),
        ));
    }
    if p.min_amount < 1 {
        return Err((vec!["min_amount"], "The smallest amount is at least 1 piconero.".to_owned()));
    }
    if p.max_per_operator < p.min_amount {
        return Err((
            vec!["max_per_operator", "min_amount"],
            "The most one operator may back is at least the smallest amount: a deposit must fit under it.".to_owned(),
        ));
    }
    if p.redemptions_per_period < 1 {
        return Err((
            vec!["redemptions_per_period"],
            "A vault must pay at least one redemption per period.".to_owned(),
        ));
    }
    if let Some(s) = source {
        if p.min_confirmations >= s.max_fork_depth {
            return Err((
                vec!["min_confirmations"],
                format!("Confirmations must stay under the attestation's fork bound ({} blocks).", s.max_fork_depth),
            ));
        }
        if let Some(window) = s.challenge_window {
            let floor = window.saturating_add(CHAIN_LAG_ALLOWANCE_BLOCKS.saturating_mul(s.block_time));
            if p.max_chain_lag < floor {
                return Err((
                    vec!["max_chain_lag"],
                    format!(
                        "The chain lag must be at least the attestation's challenge window ({}) and a relay \
                         allowance: {}. Under it the chain always counts as behind, and no deadline that waits for \
                         Monero would run.",
                        fmt::duration(window),
                        fmt::duration(floor)
                    ),
                ));
            }
        }
        let evidence = p
            .min_confirmations
            .saturating_add(PROVING_ALLOWANCE_BLOCKS)
            .saturating_mul(s.block_time)
            .saturating_add(p.max_chain_lag);
        for key in ["redemption_period", "payment_grace"] {
            if get(p, key) < u128::from(evidence) {
                return Err((
                    vec![key, "min_confirmations", "max_chain_lag"],
                    format!(
                        "{} must be at least {}: the confirmations, the chain lag allowed and a proof must fit \
                         before it ends.",
                        label(key),
                        fmt::duration(evidence)
                    ),
                ));
            }
        }
        let exit = p.redemption_period.saturating_add(p.justification_period);
        // Not on regtest: a demo's changes take effect in minutes.
        for key in ["timelock", "removal_notice"].into_iter().filter(|_| !regtest) {
            if get(p, key) < u128::from(exit) {
                return Err((
                    vec![key, "redemption_period", "justification_period"],
                    format!(
                        "{} must be at least a redemption and its justification ({}), so that a holder can leave \
                         in time.",
                        label(key),
                        fmt::duration(exit)
                    ),
                ));
            }
        }
        let longest = [
            p.deposit_period.saturating_add(p.payment_grace),
            p.redemption_period,
            p.justification_period,
            p.handover_period,
            p.removal_notice,
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        let margin = EVIDENCE_MARGIN_BLOCKS.saturating_mul(s.block_time);
        let retention = s.retention.saturating_mul(s.block_time);
        if longest.saturating_add(margin) > retention {
            return Err((
                EVIDENCE_PERIODS.to_vec(),
                format!(
                    "The longest period ({}) plus the evidence margin ({}) outlasts what the attestation keeps ({}).",
                    fmt::duration(longest),
                    fmt::duration(margin),
                    fmt::duration(retention)
                ),
            ));
        }
    }
    // A safety net: the program's own check, for anything the above missed.
    let checked = match source {
        Some(s) => p.validate_with(
            &ChainSource {
                program: [0; 32],
                config: [0; 32],
                image_id: [0; 32],
                exposure_cap: None,
                network,
                max_fork_depth: s.max_fork_depth,
                retention: s.retention,
                block_time: s.block_time,
                pow: s.challenge_window.map_or(PowMode::Unchecked, |challenge_window| {
                    PowMode::FraudProof(FraudProofParams {
                        machine: [0; 32],
                        challenge_window,
                        response_window: 1,
                        stake: 0,
                        burn_bps: 0,
                        withdraw_delay: 0,
                        challenger_bond: 0,
                        split: MAX_SPLIT,
                    })
                }),
            },
            regtest,
        ),
        None => p.validate(),
    };
    checked.map_err(|e| match e {
        Error::ConfirmationsPastForkDepth => {
            (vec!["min_confirmations"], "Confirmations must stay under the attestation's fork bound.".to_owned())
        }
        Error::PeriodsOutlastEvidence => {
            (EVIDENCE_PERIODS.to_vec(), "The longest period outlasts what the attestation keeps.".to_owned())
        }
        Error::ChainLagUnderWindow => {
            (vec!["max_chain_lag"], "The chain lag must exceed the attestation's challenge window.".to_owned())
        }
        Error::PeriodUnderEvidence => (
            vec!["redemption_period", "payment_grace"],
            "A redemption or a payment's grace is shorter than the evidence takes.".to_owned(),
        ),
        Error::TimelockUnderExit => {
            (vec!["timelock"], "The market timelock is shorter than a redemption and its justification.".to_owned())
        }
        Error::RemovalNoticeUnderExit => (
            vec!["removal_notice"],
            "The removal notice is shorter than a redemption and its justification.".to_owned(),
        ),
        _ => (vec![], "The program refuses these parameters.".to_owned()),
    })
}

const MIN: u64 = MINUTE_MS;
const HOUR: u64 = 60 * MIN;
const SEC: u64 = 1000;

/// What the form starts with, for each network: `[mainnet, testnet or stagenet, regtest]`, in
/// milliseconds (`min_confirmations` and `redemptions_per_period` as counts). The table of
/// `docs/timing.md`: mainnet's values are derived there from one principle (every window lets an
/// honest party correct in time), a test network's are mainnet's divided by 100 where a time
/// scales (and recomputed where it does not: Monero's blocks stay two minutes, so confirmations are
/// a small fixed count), and regtest's are the same formulas with floors, for a devnet whose
/// attestation has a 5-minute challenge window and a 1-minute response window.
///
/// These are only the form's starting values, so that a market can be tried in a sitting on a test
/// network: every field stays editable, the program has no say in them beyond the rules of
/// `MarketParams::validate_for` (the mainnet column is exactly `MarketParams::with_defaults`) and
/// a market keeps what it was opened with. Each column passes `validate_for` against an
/// attestation of its network, with the challenge window it assumes (see the tests). They assume
/// the window above; against an attestation with a longer one, the chain lag, the redemption
/// period and the grace must be raised with it (the form says so, in words, when they are not).
pub const FORM_START: [(&str, [u64; 3]); 13] = [
    ("min_confirmations", [60, 3, 3]),
    ("deposit_period", [24 * HOUR, 864 * SEC, 10 * MIN]),
    ("key_image_period", [48 * HOUR, 1_728 * SEC, 5 * MIN]),
    ("redemption_period", [120 * HOUR, 100 * MIN, 24 * MIN]),
    ("justification_period", [48 * HOUR, 1_728 * SEC, 5 * MIN]),
    ("handover_period", [48 * HOUR, 1_728 * SEC, 5 * MIN]),
    ("payment_grace", [120 * HOUR, 90 * MIN, 24 * MIN]),
    ("removal_notice", [336 * HOUR, 258 * MIN, 58 * MIN]),
    ("max_price_age", [HOUR, 5 * MIN, 5 * MIN]),
    ("max_chain_lag", [52 * HOUR, 50 * MIN, 12 * MIN]),
    ("liquidation_delay", [HOUR, 5 * MIN, 5 * MIN]),
    ("timelock", [240 * HOUR, 3 * HOUR, 10 * MIN]),
    ("redemptions_per_period", [2_500, 30, 15]),
];

/// The challenge window each column assumes (`[mainnet, testnet or stagenet, regtest]`), in
/// milliseconds: the attestation's own, which the form's lag, grace and redemption period follow.
pub const FORM_WINDOW: [u64; 3] = [48 * HOUR, 1_728 * SEC, 5 * MIN];

/// `MarketParams::with_defaults(1000)` with [`FORM_START`]'s values for `net`:
/// what the form starts with.
pub fn defaults(net: Net) -> MarketParams {
    let mut p = MarketParams::with_defaults(1000);
    for (key, values) in FORM_START {
        set(&mut p, key, u128::from(values[net.column()])).expect("a parameter of the table");
    }
    p
}

/// The page that says how a parameter works: one anchor per key, the key as
/// it is in [`Field::key`].
pub const DOC_PAGE: &str = "https://github.com/marclawclaw/zxmr/blob/master/docs/market-parameters.md";

/// `DOC_PAGE#key`.
pub fn doc_url(key: &str) -> String {
    format!("{DOC_PAGE}#{key}")
}

/// The parameters one step of the Open a market wizard asks, in the order it
/// asks them. Every parameter is in exactly one step.
pub struct Step {
    /// Names the step in the wizard's list (`wizard::SEQUENCE` says where it comes).
    pub id: &'static str,
    pub name: &'static str,
    /// What the step says of itself, under its name.
    pub intro: &'static str,
    pub keys: &'static [&'static str],
}

/// The wizard's parameter steps, as groups of [`groups`] cut into small
/// ones: fees, bonds with the stake, penalties, XMR amounts, times, and the
/// Monero confirmations.
pub static STEPS: [Step; 6] = [
    Step {
        id: "fees",
        name: "Rates and fees",
        intro: "What you earn on each deposit. It can be changed later, on the market timelock.",
        keys: &["curator_fee_bps"],
    },
    Step {
        id: "bonds",
        name: "Bonds and stake",
        intro: "What a depositor bonds and an operator locks to hand over, and the first-loss stake: the stake you lock when the market opens, and the least it must be per unit of zXMR in circulation.",
        keys: &["max_bond_bps", "handover_bond_bps", "min_stake_bps"],
    },
    Step {
        id: "penalties",
        name: "Penalties",
        intro: "What an operator that defaults, or is removed and liquidated, pays; and what whoever reports a spend is paid.",
        keys: &["penalty_bps", "removal_penalty_bps", "reporter_reward_bps"],
    },
    Step {
        id: "amounts",
        name: "Amounts (XMR)",
        intro: "The smallest deposit, redemption or handover, the most one operator may back, and the highest Monero fee a spend of the reserve may pay.",
        keys: &["min_amount", "max_per_operator", "max_spend_fee"],
    },
    Step {
        id: "periods",
        name: "Time periods",
        intro: "How long each duty takes, and how old a price or the Monero chain may be. A time under an hour is typed in minutes.",
        keys: &[
            "deposit_period",
            "payment_grace",
            "key_image_period",
            "redemption_period",
            "justification_period",
            "handover_period",
            "removal_notice",
            "max_price_age",
            "max_chain_lag",
            "liquidation_delay",
            "timelock",
            "redemptions_per_period",
        ],
    },
    Step {
        id: "confirmations",
        name: "Monero confirmations",
        intro: "Blocks a Monero transaction needs before the market accepts it: more is safer against a reorganisation and slower for a depositor.",
        keys: &["min_confirmations"],
    },
];

/// The step that asks the parameter `key`.
pub fn step_of(key: &str) -> Option<&'static Step> {
    STEPS.iter().find(|s| s.keys.contains(&key))
}

/// One parameter as the pages are given it: `{ key, label, kind, suffix, help,
/// default, unit?, doc }`, the default and its unit as `d` has them.
fn item(f: &Field, d: &MarketParams) -> Value {
    let mut o = json!({
        "key": f.key,
        "label": f.label,
        "kind": f.kind.as_str(),
        "suffix": suffix(f, d),
        "help": f.help,
        "default": input(f, d),
        "doc": doc_url(f.key),
    });
    if f.kind == Kind::Time {
        o["unit"] = json!(suffix(f, d));
    }
    o
}

/// The wizard's parameter steps for `net`: `{ id, name, intro, items }` each.
pub fn steps_meta(net: Net) -> Vec<Value> {
    let d = defaults(net);
    STEPS
        .iter()
        .map(|s| {
            let items: Vec<Value> = s.keys.iter().filter_map(|k| field(k)).map(|f| item(f, &d)).collect();
            json!({ "id": s.id, "name": s.name, "intro": s.intro, "items": items })
        })
        .collect()
}

/// `curate_meta`'s answer, for an app set to `net`.
pub fn meta(net: Net) -> Value {
    let d = defaults(net);
    let groups: Vec<Value> = groups()
        .iter()
        .map(|(group, items)| {
            let items: Vec<Value> = items.iter().map(|f| item(f, &d)).collect();
            json!({ "group": group, "items": items })
        })
        .collect();
    json!({ "maxCollaterals": zxmr_core::MAX_COLLATERALS, "params": groups })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(key: &str) -> &'static Field {
        field(key).expect("a parameter")
    }

    /// The program's own defaults: mainnet's form, a time in hours or days.
    fn main() -> MarketParams {
        defaults(Net::Mainnet)
    }

    fn fork() -> SourceHint {
        // The fixture's market: a fork bound of 120 blocks (the mainnet column's 60 confirmations
        // need one), 20,000 kept, 2 minutes a block.
        SourceHint { max_fork_depth: 120, retention: 20_000, block_time: 120_000, challenge_window: None }
    }

    #[test]
    fn every_parameter_has_a_label_and_reads_back() {
        let d = defaults(Net::Mainnet);
        assert_eq!(fields().count(), 23);
        let mut p = d.clone();
        for field in fields() {
            assert!(!field.label.is_empty() && !field.help.is_empty());
            let v = get(&d, field.key);
            set(&mut p, field.key, v).unwrap();
            // What a field starts with reads back as the same value.
            assert_eq!(parse(field, &input(field, &d), &d), Ok(v), "{}", field.key);
        }
        assert_eq!(p, d);
    }

    #[test]
    fn writes_values_as_the_pages_always_did() {
        let d = defaults(Net::Mainnet);
        assert_eq!(text(f("penalty_bps"), &d), "10%");
        assert_eq!(text(f("timelock"), &d), "10 days");
        assert_eq!(text(f("max_price_age"), &d), "1 h");
        assert_eq!(text(f("min_amount"), &d), "0.001 XMR");
        assert_eq!(text(f("max_spend_fee"), &d), "0.01 XMR");
        assert_eq!(text(f("min_confirmations"), &d), "60");
        assert_eq!(input(f("penalty_bps"), &d), "10");
        assert_eq!(input(f("curator_fee_bps"), &d), "0");
        assert_eq!(input(f("deposit_period"), &d), "1");
        assert_eq!(input(f("removal_notice"), &d), "14");
        assert_eq!(input(f("payment_grace"), &d), "120");
        assert_eq!(input(f("min_amount"), &d), "0.001");
        assert_eq!(input(f("redemptions_per_period"), &d), "2500");
        let mut p = d;
        p.curator_fee_bps = 25;
        p.timelock = 36 * 3_600_000;
        p.max_spend_fee = 18_000_000_000_000_001;
        assert_eq!(input(f("curator_fee_bps"), &p), "0.25");
        assert_eq!(input(f("timelock"), &p), "1.5");
        assert_eq!(input(f("max_spend_fee"), &p), "18,000.000000000001");
        assert_eq!(text(f("max_spend_fee"), &p), "18,000 XMR");
        assert_eq!(suffix(f("curator_fee_bps"), &main()), "%");
        assert_eq!(suffix(f("timelock"), &main()), "days");
        assert_eq!(suffix(f("max_price_age"), &main()), "hours");
        assert_eq!(suffix(f("min_amount"), &main()), "XMR");
        assert_eq!(suffix(f("min_confirmations"), &main()), "");
    }

    #[test]
    fn reads_what_was_typed() {
        assert_eq!(parse(f("curator_fee_bps"), "0.2", &main()), Ok(20));
        assert_eq!(parse(f("curator_fee_bps"), " 12 ", &main()), Ok(1200));
        assert_eq!(
            parse(f("curator_fee_bps"), "abc", &main()),
            Err("Not a percentage (up to 2 decimals, for example 0.25).".to_owned())
        );
        assert!(parse(f("curator_fee_bps"), "0.123", &main()).is_err());
        assert!(parse(f("curator_fee_bps"), "10001", &main()).is_err());
        assert_eq!(parse(f("timelock"), "2.5", &main()), Ok(216_000_000));
        assert_eq!(parse(f("timelock"), "2.5.1", &main()), Err("Not a number of days.".to_owned()));
        assert_eq!(parse(f("max_price_age"), "x", &main()), Err("Not a number of hours.".to_owned()));
        assert_eq!(parse(f("max_price_age"), "0.5", &main()), Ok(1_800_000));
        assert_eq!(parse(f("max_price_age"), "1,5", &main()), Err(fmt::DECIMAL_COMMA.to_owned()));
        assert_eq!(parse(f("timelock"), "100000000", &main()), Err("Too long.".to_owned()));
        assert_eq!(
            parse(f("timelock"), "99999999999999999999999999999999999999999", &main()),
            Err("Too long.".to_owned())
        );
        assert_eq!(parse(f("min_confirmations"), "60", &main()), Ok(60));
        assert_eq!(parse(f("min_confirmations"), "6.5", &main()), Err("Not a whole number.".to_owned()));
        assert_eq!(parse(f("min_confirmations"), "", &main()), Err("Not a whole number.".to_owned()));
        assert_eq!(parse(f("redemptions_per_period"), "4294967296", &main()), Err("Too large.".to_owned()));
        assert_eq!(parse(f("min_amount"), "0.002", &main()), Ok(2_000_000_000));
        assert_eq!(parse(f("max_spend_fee"), "18000.000000000001", &main()), Ok(18_000_000_000_000_001));
        assert_eq!(
            parse(f("max_spend_fee"), "x", &main()),
            Err("Not an amount of XMR (up to 12 decimals).".to_owned())
        );
        // The longest period is 2^48 milliseconds, just over 78,187,493 hours.
        assert_eq!(parse(f("max_chain_lag"), "78187493", &main()), Ok(78_187_493 * 3_600_000));
        assert_eq!(parse(f("max_chain_lag"), "78187494", &main()), Err("Too long.".to_owned()));
    }

    #[test]
    fn set_refuses_what_does_not_fit() {
        let mut p = defaults(Net::Mainnet);
        assert!(set(&mut p, "penalty_bps", u128::from(u32::MAX) + 1).is_err());
        assert!(set(&mut p, "min_amount", u128::from(u64::MAX) + 1).is_err());
        assert!(set(&mut p, "nope", 1).is_err());
        set(&mut p, "min_amount", u128::from(u64::MAX)).unwrap();
        assert_eq!(p.min_amount, u64::MAX);
        assert_eq!(get(&p, "min_amount"), u128::from(u64::MAX));
    }

    #[test]
    fn refuses_what_the_program_refuses_in_words() {
        let ok = defaults(Net::Mainnet);
        assert_eq!(validate(&ok, None), Ok(()));
        assert_eq!(validate(&ok, Some(&fork())), Ok(()));
        let with = |key: &str, v: u128| {
            let mut p = ok.clone();
            set(&mut p, key, v).unwrap();
            p
        };
        assert_eq!(
            validate(&with("timelock", u128::from(MAX_PERIOD) + 1), None),
            Err("Market timelock is longer than the program's arithmetic allows.".to_owned())
        );
        assert_eq!(
            validate(&with("penalty_bps", 1_000_001), None),
            Err("Default penalty is above 10,000%.".to_owned())
        );
        assert_eq!(
            validate(&with("reporter_reward_bps", 10_001), None),
            Err("The reporter reward is at most 100%.".to_owned())
        );
        assert_eq!(
            validate(&with("curator_fee_bps", 1_100), None),
            Err("The curator fee is at most the highest bond (10%): both fees come out of the bond.".to_owned())
        );
        assert_eq!(
            validate(&with("min_amount", 0), None),
            Err("The smallest amount is at least 1 piconero.".to_owned())
        );
        // The market's cap per operator is required and a deposit must fit under it.
        let min_amount = main().min_amount;
        assert_eq!(
            validate(&with("max_per_operator", u128::from(min_amount) - 1), None),
            Err("The most one operator may back is at least the smallest amount: a deposit must fit under it."
                .to_owned())
        );
        assert!(validate(&with("max_per_operator", u128::from(min_amount)), None).is_ok());
        assert_eq!(
            validate(&with("redemptions_per_period", 0), None),
            Err("A vault must pay at least one redemption per period.".to_owned())
        );
        assert_eq!(
            validate(&with("min_confirmations", 120), Some(&fork())),
            Err("Confirmations must stay under the attestation's fork bound (120 blocks).".to_owned())
        );
        // 20,000 blocks of 2 minutes are 27 days 18 h kept; the margin is 2 days 0 h.
        let e = validate(&with("removal_notice", 100_000 * 3_600_000), Some(&fork())).unwrap_err();
        assert!(e.starts_with("The longest period (4166 days 16 h) plus the evidence margin (2 days) outlasts"), "{e}");
        assert!(e.ends_with("what the attestation keeps (27 days 18 h)."), "{e}");
        // The order: a period too long is named before a fee too high.
        let mut p = with("timelock", u128::from(MAX_PERIOD) + 1);
        p.reporter_reward_bps = 10_001;
        assert!(validate(&p, None).unwrap_err().starts_with("Market timelock"));
    }

    #[test]
    fn a_decimal_comma_is_refused() {
        let p = defaults(Net::Mainnet);
        for (key, text) in
            [("curator_fee_bps", "0,7"), ("min_amount", "0,5"), ("timelock", "1,5"), ("min_confirmations", "1,0")]
        {
            let f = fields().find(|f| f.key == key).unwrap();
            assert_eq!(parse(f, text, &p), Err(fmt::DECIMAL_COMMA.to_owned()), "{key}");
        }
    }

    #[test]
    fn meta_lists_every_parameter_with_its_start() {
        let m = meta(Net::Mainnet);
        assert_eq!(m["maxCollaterals"], 16);
        let groups = m["params"].as_array().unwrap();
        let names: Vec<_> = groups.iter().map(|g| g["group"].as_str().unwrap()).collect();
        assert_eq!(names, ["Fees and bonds", "First-loss stake", "Penalties", "Periods", "Confirmations and sizes"]);
        let items: Vec<&Value> = groups.iter().flat_map(|g| g["items"].as_array().unwrap()).collect();
        assert_eq!(items.len(), 23);
        let find = |key: &str| items.iter().find(|i| i["key"] == key).copied().unwrap();
        assert_eq!(find("deposit_period")["unit"], "days");
        assert_eq!(find("deposit_period")["default"], "1");
        assert_eq!(find("deposit_period")["suffix"], "days");
        assert_eq!(find("payment_grace")["unit"], "hours");
        assert_eq!(find("curator_fee_bps")["unit"], Value::Null);
        assert_eq!(find("payment_grace")["default"], "120");
        assert_eq!(find("curator_fee_bps")["kind"], "bps");
        assert_eq!(find("curator_fee_bps")["default"], "0");
        assert_eq!(find("min_amount")["kind"], "xmr");
        assert_eq!(find("min_amount")["default"], "0.001");
        assert_eq!(find("max_per_operator")["kind"], "xmr");
        assert_eq!(find("max_per_operator")["label"], "Most one operator may back");
        assert_eq!(find("max_per_operator")["default"], "1,000");
        assert_eq!(find("max_per_operator")["doc"], format!("{DOC_PAGE}#max_per_operator"));
        assert_eq!(find("min_confirmations")["kind"], "count");
        assert_eq!(find("timelock")["label"], "Market timelock");
        assert_eq!(find("timelock")["default"], "10");
    }

    #[test]
    fn the_networks_are_told_apart() {
        for (network, net) in [
            ("regtest", Net::Regtest),
            ("Regtest", Net::Regtest),
            ("stagenet", Net::Test),
            ("testnet", Net::Test),
            ("Testnet", Net::Test),
            ("Stagenet", Net::Test),
            (" testnet ", Net::Test),
            ("mainnet", Net::Mainnet),
            ("Mainnet", Net::Mainnet),
            // What is not named gets the longer, safer defaults.
            ("", Net::Mainnet),
            ("somenet", Net::Mainnet),
        ] {
            assert_eq!(Net::of(network), net, "{network:?}");
        }
    }

    #[test]
    fn the_forms_start_follows_the_network() {
        let (main, test, reg) = (defaults(Net::Mainnet), defaults(Net::Test), defaults(Net::Regtest));
        // Mainnet is the program's own defaults.
        assert_eq!(main, MarketParams::with_defaults(1000));
        // And regtest's the program's own for a devnet (the smoke and the demo open markets with it).
        assert_eq!(reg, MarketParams::with_regtest_defaults(1000));
        let ms = |p: &MarketParams, key: &str| get(p, key);
        // (key, mainnet, testnet or stagenet, regtest): docs/timing.md's table, in seconds
        // (confirmations and redemptions per period are counts).
        let table: [(&str, u128, u128, u128); 13] = [
            ("min_confirmations", 60, 3, 3),
            ("deposit_period", 24 * 3600, 864, 10 * 60),
            ("key_image_period", 48 * 3600, 1_728, 5 * 60),
            ("redemption_period", 120 * 3600, 100 * 60, 24 * 60),
            ("justification_period", 48 * 3600, 1_728, 5 * 60),
            ("handover_period", 48 * 3600, 1_728, 5 * 60),
            ("payment_grace", 120 * 3600, 90 * 60, 24 * 60),
            ("removal_notice", 336 * 3600, (4 * 60 + 18) * 60, 58 * 60),
            ("max_price_age", 3600, 5 * 60, 5 * 60),
            ("max_chain_lag", 52 * 3600, 50 * 60, 12 * 60),
            ("liquidation_delay", 3600, 5 * 60, 5 * 60),
            ("timelock", 240 * 3600, 3 * 3600, 10 * 60),
            ("redemptions_per_period", 2_500, 30, 15),
        ];
        let scale = |key: &str| if key == "min_confirmations" || key == "redemptions_per_period" { 1 } else { 1000 };
        for (key, m, t, r) in table {
            assert_eq!(ms(&main, key), m * scale(key), "mainnet {key}");
            assert_eq!(ms(&test, key), t * scale(key), "testnet {key}");
            assert_eq!(ms(&reg, key), r * scale(key), "regtest {key}");
        }
        // The windows the columns assume are the table's: 48 h, 28.8 min, 5 min.
        assert_eq!(FORM_WINDOW, [48 * 3_600_000, 1_728_000, 300_000]);
        // Nothing else differs from the program's defaults.
        for field in fields().filter(|f| !table.iter().any(|(k, ..)| *k == f.key)) {
            assert_eq!(get(&test, field.key), get(&main, field.key), "{}", field.key);
            assert_eq!(get(&reg, field.key), get(&main, field.key), "{}", field.key);
        }
        assert_eq!(FORM_START.len(), table.len());
        // The cap per operator is not on the table (nothing in it scales): every column starts from the
        // program's 1,000 XMR, a cap a deposit fits under (`validate_for`'s test below checks each column).
        for p in [&main, &test, &reg] {
            assert_eq!(p.max_per_operator, 1_000_000_000_000_000);
        }
    }

    #[test]
    fn a_time_is_typed_in_the_unit_of_its_value() {
        let (test, reg) = (defaults(Net::Test), defaults(Net::Regtest));
        let main = main();
        // Under an hour: minutes. From an hour: hours. From a day, in a field in days: days.
        let shows = |p: &MarketParams, key: &str| (input(f(key), p), suffix(f(key), p));
        assert_eq!(shows(&reg, "deposit_period"), ("10".to_owned(), "minutes"));
        assert_eq!(shows(&reg, "payment_grace"), ("24".to_owned(), "minutes"));
        assert_eq!(shows(&reg, "max_price_age"), ("5".to_owned(), "minutes"));
        assert_eq!(shows(&reg, "timelock"), ("10".to_owned(), "minutes"));
        assert_eq!(shows(&test, "deposit_period"), ("14.4".to_owned(), "minutes"));
        assert_eq!(shows(&test, "payment_grace"), ("1.5".to_owned(), "hours"));
        assert_eq!(shows(&test, "liquidation_delay"), ("5".to_owned(), "minutes"));
        assert_eq!(shows(&test, "timelock"), ("3".to_owned(), "hours"));
        assert_eq!(shows(&test, "removal_notice"), ("4.3".to_owned(), "hours"));
        assert_eq!(shows(&main, "deposit_period"), ("1".to_owned(), "days"));
        assert_eq!(shows(&main, "removal_notice"), ("14".to_owned(), "days"));
        assert_eq!(shows(&main, "redemption_period"), ("5".to_owned(), "days"));
        assert_eq!(shows(&main, "timelock"), ("10".to_owned(), "days"));
        assert_eq!(shows(&main, "payment_grace"), ("120".to_owned(), "hours"));
        assert_eq!(shows(&main, "max_chain_lag"), ("52".to_owned(), "hours"));
        assert_eq!(shows(&main, "liquidation_delay"), ("1".to_owned(), "hours"));
        // Hours only where they are exact to a tenth: 100 minutes stays in minutes (testnet's redemption).
        assert_eq!(shows(&test, "redemption_period"), ("100".to_owned(), "minutes"));
        assert_eq!(shows(&test, "removal_notice"), ("4.3".to_owned(), "hours"));
        // A field in days shows hours between an hour and a day; zero keeps the field's own unit.
        let mut p = main.clone();
        p.deposit_period = 36 * 3_600_000;
        assert_eq!(shows(&p, "deposit_period"), ("1.5".to_owned(), "days"));
        p.deposit_period = 12 * 3_600_000;
        assert_eq!(shows(&p, "deposit_period"), ("12".to_owned(), "hours"));
        p.deposit_period = 0;
        assert_eq!(shows(&p, "deposit_period"), ("0".to_owned(), "days"));
        p.payment_grace = 0;
        assert_eq!(shows(&p, "payment_grace"), ("0".to_owned(), "hours"));
        // A time is only shown in minutes where it is under an hour, whatever the network.
        let mut p = main;
        p.max_price_age = 90_000;
        assert_eq!(shows(&p, "max_price_age"), ("1.5".to_owned(), "minutes"));
    }

    #[test]
    fn what_is_typed_is_read_in_the_unit_shown() {
        let d = defaults(Net::Regtest);
        // 30 minutes reads back as 30 minutes, and 2 hours as 2 hours, in any field.
        for field in fields().filter(|f| f.kind == Kind::Time) {
            for ms in [30 * 60_000u64, 7_200_000, 10 * 60_000, 3_600_000, 90_000, 36 * 3_600_000, 4 * 86_400_000] {
                let mut p = d.clone();
                set(&mut p, field.key, u128::from(ms)).unwrap();
                let typed = input(field, &p);
                assert_eq!(parse(field, &typed, &p), Ok(u128::from(ms)), "{} {ms} typed {typed}", field.key);
            }
        }
        // The unit is the one shown with the form's starting value: "30" there is 30 minutes, "2" is 2 hours.
        assert_eq!(parse(f("deposit_period"), "30", &d), Ok(30 * 60_000));
        assert_eq!(parse(f("max_price_age"), "2", &d), Ok(2 * 60_000));
        let test = defaults(Net::Test);
        assert_eq!(parse(f("payment_grace"), "2", &test), Ok(2 * 3_600_000));
        assert_eq!(parse(f("timelock"), "2", &test), Ok(2 * 3_600_000));
        assert_eq!(parse(f("liquidation_delay"), "30", &test), Ok(30 * 60_000));
        assert_eq!(parse(f("deposit_period"), "14.4", &test), Ok(864_000));
        assert_eq!(parse(f("timelock"), "0.5", &test), Ok(1_800_000));
        assert_eq!(parse(f("liquidation_delay"), "x", &test), Err("Not a number of minutes.".to_owned()));
        assert_eq!(parse(f("liquidation_delay"), "100000000000", &test), Err("Too long.".to_owned()));
        // A market opened with 3 days reads and edits as 3 days, on any network: its own value sets the unit.
        let mut three = test;
        three.timelock = 72 * 3_600_000;
        assert_eq!(text(f("timelock"), &three), "3 days");
        assert_eq!(input(f("timelock"), &three), "3");
        assert_eq!(suffix(f("timelock"), &three), "days");
        assert_eq!(parse(f("timelock"), "3", &three), Ok(259_200_000));
        // Editing a market whose value is 30 minutes: "45" is 45 minutes, "1.5" is 1.5 minutes.
        assert_eq!(parse(f("deposit_period"), "45", &d), Ok(45 * 60_000));
        assert_eq!(parse(f("deposit_period"), "1.5", &d), Ok(90_000));
    }

    #[test]
    fn the_meta_follows_the_network() {
        let item = |m: &Value, key: &str| {
            m["params"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|g| g["items"].as_array().unwrap().clone())
                .find(|i| i["key"] == key)
                .unwrap()
        };
        let shows = |net: Net, key: &str| {
            let i = item(&meta(net), key);
            (i["default"].as_str().unwrap().to_owned(), i["suffix"].as_str().unwrap().to_owned(), i["unit"].clone())
        };
        let s = |a: &str, b: &str| (a.to_owned(), b.to_owned(), json!(b));
        assert_eq!(shows(Net::Test, "timelock"), s("3", "hours"));
        assert_eq!(shows(Net::Regtest, "timelock"), s("10", "minutes"));
        assert_eq!(shows(Net::Mainnet, "timelock"), s("10", "days"));
        assert_eq!(shows(Net::Regtest, "payment_grace"), s("24", "minutes"));
        assert_eq!(shows(Net::Test, "payment_grace"), s("1.5", "hours"));
        assert_eq!(shows(Net::Mainnet, "payment_grace"), s("120", "hours"));
        let count = |net: Net| item(&meta(net), "min_confirmations")["default"].clone();
        assert_eq!((count(Net::Mainnet), count(Net::Test), count(Net::Regtest)), (json!("60"), json!("3"), json!("3")));
        let help = item(&meta(Net::Test), "timelock")["help"].as_str().unwrap().to_owned();
        assert!(help.contains("it does not expire"), "{help}");
        assert!(!help.contains("expires, unexecuted"), "{help}");
        assert!(help.contains("approving an operator") && help.contains("Removing an operator"), "{help}");
    }

    /// An attestation as `validate_for` sees it: its fork bound, header retention (blocks), Monero's
    /// two minutes a block and, with a window, fraud proofs.
    fn chain(max_fork_depth: u64, retention: u64, window: Option<u64>) -> ChainSource {
        ChainSource {
            program: [0; 32],
            config: [0; 32],
            image_id: [0; 32],
            exposure_cap: None,
            network: Network::Mainnet,
            max_fork_depth,
            retention,
            block_time: 120_000,
            pow: window.map_or(PowMode::Unchecked, |challenge_window| {
                PowMode::FraudProof(FraudProofParams {
                    machine: [0; 32],
                    challenge_window,
                    response_window: 1,
                    stake: 0,
                    burn_bps: 0,
                    withdraw_delay: 0,
                    challenger_bond: 0,
                    split: MAX_SPLIT,
                })
            }),
        }
    }

    fn hint(source: &ChainSource) -> SourceHint {
        let challenge_window = match &source.pow {
            PowMode::FraudProof(f) => Some(f.challenge_window),
            PowMode::Unchecked => None,
        };
        SourceHint {
            max_fork_depth: source.max_fork_depth,
            retention: source.retention,
            block_time: 120_000,
            challenge_window,
        }
    }

    #[test]
    fn each_networks_start_passes_the_programs_checks() {
        // The attestation each column is made for (docs/timing.md): its fork bound (120 blocks on
        // mainnet, 30 on a test network and regtest), the default retention of 21,600 blocks (about
        // 30 days) and its challenge window.
        let for_net =
            |net: Net| chain(if net == Net::Mainnet { 120 } else { 30 }, 21_600, Some(FORM_WINDOW[net.column()]));
        // The wizard fixture's attestation: a fork bound of 60, 20,000 blocks kept, no fraud proofs.
        let fixture = chain(60, 20_000, None);
        for net in [Net::Mainnet, Net::Test, Net::Regtest] {
            let source = for_net(net);
            let p = defaults(net);
            // Only regtest skips the two exit rules, so the other columns are checked with them.
            let regtest = net == Net::Regtest;
            assert_eq!(p.validate_with(&source, regtest), Ok(()), "{net:?}");
            // And in words, as the wizard checks it, with its own wording of the same rules.
            assert_eq!(validate_on(&p, Some(&hint(&source)), Network::Mainnet, regtest), Ok(()), "{net:?}");
            // A longer window than the column assumes is refused, in words, until the lag follows it.
            let long = chain(source.max_fork_depth, source.retention, Some(p.max_chain_lag));
            assert_eq!(p.validate_with(&long, regtest), Err(Error::ChainLagUnderWindow), "{net:?}");
            let words = validate_on(&p, Some(&hint(&long)), Network::Mainnet, regtest).unwrap_err();
            assert!(words.contains("challenge window"), "{words}");
        }
        // An attestation that does not check proofs of work has no window to wait out.
        for net in [Net::Test, Net::Regtest] {
            let regtest = net == Net::Regtest;
            assert_eq!(defaults(net).validate_with(&fixture, regtest), Ok(()), "{net:?}");
            assert_eq!(
                validate_on(&defaults(net), Some(&hint(&fixture)), Network::Mainnet, regtest),
                Ok(()),
                "{net:?}"
            );
        }
        // Mainnet's confirmations need a fork bound above them: the fixture's 60 is not.
        assert_eq!(defaults(Net::Mainnet).validate_with(&fixture, false), Err(Error::ConfirmationsPastForkDepth));
        // The relations the program checks as floors also hold with room: the evidence delay
        // (confirmations, the lag and a proof) under the redemption and the grace; a redemption and
        // its justification under the timelock and the removal notice.
        for net in [Net::Mainnet, Net::Test, Net::Regtest] {
            let p = defaults(net);
            let evidence = (p.min_confirmations + 1) * 120_000 + p.max_chain_lag;
            assert!(evidence < p.redemption_period && evidence < p.payment_grace, "{net:?}");
            // (Not regtest's timelock: it skips that rule, so a demo's changes take effect in minutes.)
            let exit = p.redemption_period + p.justification_period;
            assert!(exit < p.removal_notice, "{net:?}");
            assert!(exit < p.timelock || net == Net::Regtest, "{net:?}");
            // The lag covers the window and more.
            assert!(FORM_WINDOW[net.column()] < p.max_chain_lag, "{net:?}");
        }
        // The program's refusals, in words, for what a curator might type.
        let source = hint(&for_net(Net::Test));
        let mut p = defaults(Net::Test);
        p.min_confirmations = 60;
        assert!(validate(&p, Some(&hint(&fixture))).unwrap_err().contains("fork bound"));
        p.min_confirmations = 3;
        p.timelock = p.redemption_period;
        assert!(validate(&p, Some(&source)).unwrap_err().contains("timelock"));
        let mut p = defaults(Net::Test);
        p.redemption_period = 60_000;
        assert!(validate(&p, Some(&source)).unwrap_err().contains("must be at least"));
    }

    #[test]
    fn every_parameter_is_asked_in_exactly_one_step_and_in_a_stable_order() {
        let mut seen: Vec<&str> = vec![];
        for step in &STEPS {
            assert!(!step.name.is_empty() && !step.intro.is_empty() && !step.keys.is_empty(), "{}", step.id);
            for key in step.keys {
                assert!(field(key).is_some(), "{key} is a parameter");
                assert!(!seen.contains(key), "{key} is asked twice");
                seen.push(key);
            }
        }
        assert_eq!(seen.len(), fields().count());
        for field in fields() {
            assert!(seen.contains(&field.key), "{} is asked nowhere", field.key);
            assert_eq!(step_of(field.key).map(|s| s.keys.contains(&field.key)), Some(true));
        }
        // The steps and their order are the wizard's.
        assert_eq!(
            STEPS.iter().map(|s| (s.id, s.name)).collect::<Vec<_>>(),
            [
                ("fees", "Rates and fees"),
                ("bonds", "Bonds and stake"),
                ("penalties", "Penalties"),
                ("amounts", "Amounts (XMR)"),
                ("periods", "Time periods"),
                ("confirmations", "Monero confirmations"),
            ]
        );
        assert_eq!(seen[0], "curator_fee_bps");
        assert_eq!(STEPS[3].keys, ["min_amount", "max_per_operator", "max_spend_fee"]);
        assert_eq!(STEPS[5].keys, ["min_confirmations"]);
        // The XMR amounts are together, and the times: every time field is in the periods' step.
        for field in fields() {
            let step = step_of(field.key).unwrap().id;
            match field.kind {
                Kind::Xmr => assert_eq!(step, "amounts", "{}", field.key),
                Kind::Time => assert_eq!(step, "periods", "{}", field.key),
                _ => {}
            }
        }
        // The meta gives the same, with each parameter's values.
        let steps = steps_meta(Net::Regtest);
        assert_eq!(steps.len(), STEPS.len());
        let mut keys: Vec<String> = vec![];
        for (step, got) in STEPS.iter().zip(&steps) {
            assert_eq!(got["id"], step.id);
            assert_eq!(got["name"], step.name);
            let items: Vec<&str> =
                got["items"].as_array().unwrap().iter().map(|i| i["key"].as_str().unwrap()).collect();
            assert_eq!(items, step.keys);
            keys.extend(items.iter().map(|k| (*k).to_owned()));
        }
        assert_eq!(keys.len(), 23);
        let confirmations = &steps[5]["items"][0];
        assert_eq!((confirmations["default"].as_str(), confirmations["suffix"].as_str()), (Some("3"), Some("")));
        let grace = steps[4]["items"].as_array().unwrap().iter().find(|i| i["key"] == "payment_grace").unwrap();
        assert_eq!((grace["default"].as_str(), grace["suffix"].as_str()), (Some("24"), Some("minutes")));
    }

    #[test]
    fn every_parameter_links_to_how_it_works_by_its_key() {
        let base = "https://github.com/marclawclaw/zxmr/blob/master/docs/market-parameters.md";
        assert_eq!(doc_url("deposit_period"), format!("{base}#deposit_period"));
        for net in [Net::Mainnet, Net::Test, Net::Regtest] {
            let m = meta(net);
            let mut n = 0;
            for g in m["params"].as_array().unwrap() {
                for i in g["items"].as_array().unwrap() {
                    let key = i["key"].as_str().unwrap();
                    assert_eq!(i["doc"], format!("{base}#{key}"), "{key}");
                    n += 1;
                }
            }
            assert_eq!(n, 23);
            for s in steps_meta(net) {
                for i in s["items"].as_array().unwrap() {
                    assert_eq!(i["doc"], doc_url(i["key"].as_str().unwrap()));
                }
            }
        }
    }

    #[test]
    fn the_programs_refusals_name_the_parameters_they_are_about() {
        let ok = defaults(Net::Mainnet);
        let keys = |key: &str, v: u128, source: Option<&SourceHint>| {
            let mut p = ok.clone();
            set(&mut p, key, v).unwrap();
            validate_keyed(&p, source, Network::Mainnet, false).unwrap_err().0
        };
        assert_eq!(keys("curator_fee_bps", 1_100, None), ["curator_fee_bps", "max_bond_bps"]);
        assert_eq!(keys("min_amount", 0, None), ["min_amount"]);
        assert_eq!(keys("max_per_operator", 1, None), ["max_per_operator", "min_amount"]);
        assert_eq!(keys("min_confirmations", 120, Some(&fork())), ["min_confirmations"]);
        assert!(keys("removal_notice", 100_000 * 3_600_000, Some(&fork())).contains(&"removal_notice"));
        assert_eq!(validate_keyed(&ok, Some(&fork()), Network::Mainnet, false), Ok(()));
    }

    /// Regtest alone skips the two rules that keep a holder's exit possible: a timelock (and a removal
    /// notice) under a redemption and its justification. Every network keeps them.
    #[test]
    fn regtest_alone_skips_the_exit_rules() {
        let exit = |p: &MarketParams| p.redemption_period + p.justification_period;
        let mut p = defaults(Net::Regtest);
        // The regtest column's own timelock is under an exit: 10 minutes against 24 + 5.
        assert_eq!(p.timelock, 10 * 60_000);
        assert!(p.timelock < exit(&p));
        assert_eq!(validate_keyed(&p, Some(&fork()), Network::Mainnet, true), Ok(()));
        assert_eq!(validate_on(&p, Some(&fork()), Network::Mainnet, true), Ok(()));
        // On any other network, with the same values, both are refused, in words that name the parameter.
        let (keys, words) = validate_keyed(&p, Some(&fork()), Network::Mainnet, false).unwrap_err();
        assert_eq!(keys, ["timelock", "redemption_period", "justification_period"]);
        assert!(words.contains("at least a redemption and its justification"), "{words}");
        for network in [Network::Mainnet, Network::Testnet, Network::Stagenet] {
            assert!(validate_keyed(&p, Some(&fork()), network, false).is_err(), "{network:?}");
        }
        p.timelock = exit(&p);
        assert_eq!(validate_keyed(&p, Some(&fork()), Network::Mainnet, false), Ok(()));
        p.removal_notice = exit(&p) - 1;
        let (keys, _) = validate_keyed(&p, Some(&fork()), Network::Mainnet, false).unwrap_err();
        assert_eq!(keys[0], "removal_notice");
        assert_eq!(validate_keyed(&p, Some(&fork()), Network::Mainnet, true), Ok(()));
        // Every other rule still holds on regtest.
        let mut q = defaults(Net::Regtest);
        q.max_chain_lag = 1;
        let window = SourceHint { challenge_window: Some(5 * 60_000), ..fork() };
        assert_eq!(validate_keyed(&q, Some(&window), Network::Mainnet, true).unwrap_err().0, ["max_chain_lag"]);
    }
}
