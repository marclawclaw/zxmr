//! A market's parameters: each one's label, help and kind, how a value is
//! read from what a person typed and written back, and what the program
//! refuses (`MarketParams::validate_for`) in words.
//!
//! Every value is an exact integer: percentages are basis points, periods are
//! milliseconds (typed in hours, or days where the field says so), amounts are
//! piconero. What a person typed is read with integer arithmetic, so a period
//! or an amount never passes through a double.

use serde_json::{json, Value};
use zxmr_core::{
    monero::{attestation::PowMode, keys::Network},
    ChainSource, Error, MarketParams, EVIDENCE_MARGIN_BLOCKS, MAX_PERIOD, MAX_RATIO_BPS,
};

use super::fmt;
use super::model::{Source, SourceHint};

/// How a parameter is typed and read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A percentage, typed with up to 2 decimals, held in basis points.
    Bps,
    /// A time, typed in hours (or days, where `days`), held in milliseconds.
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
    /// A time typed in days, not hours.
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
        "Timelock",
        true,
        "The delay before one of your changes takes effect, so holders and operators who disagree can leave first. A change can be executed once it is due, and expires, unexecuted, one more timelock after that.",
    ),
];

static SIZES: [Field; 4] = [
    count("min_confirmations", "Monero confirmations", "Confirmations a Monero transaction needs."),
    count(
        "redemptions_per_period",
        "Redemptions per period",
        "How many redemptions a vault must pay per redemption period; more queue up.",
    ),
    xmr("max_spend_fee", "Highest Monero fee on a spend", "The highest Monero fee a spend of reserve outputs may pay."),
    xmr("min_amount", "Smallest amount", "The smallest deposit, redemption or handover."),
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

/// The value as a field starts with it: "0.1", "3", "0.001". `test`: the
/// market is on a test network ([`is_test`]), where the timelock is typed in
/// minutes.
pub fn input(f: &Field, p: &MarketParams, test: bool) -> String {
    let v = value_of(f, p);
    match f.kind {
        Kind::Bps => decimal(u128::from(v / 100), u128::from(v % 100), 2),
        Kind::Time => {
            // Rounded half up to a millionth of the unit.
            let unit = u128::from(unit_ms(f, test));
            let scaled = (u128::from(v) * 1_000_000 + unit / 2) / unit;
            decimal(scaled / 1_000_000, scaled % 1_000_000, 6)
        }
        Kind::Xmr => fmt::xmr(u128::from(v), 12),
        Kind::Count => v.to_string(),
    }
}

/// Whether `network` (the app's, as the person knows it: `regtest`,
/// `stagenet`, `testnet`, `mainnet`, or a market's `Mainnet`/`Stagenet`/
/// `Testnet`) is a test network. What is not named is taken for mainnet: the
/// longer, safer defaults.
pub fn is_test(network: &str) -> bool {
    matches!(network.trim().to_ascii_lowercase().as_str(), "regtest" | "stagenet" | "testnet")
}

/// The unit a time field is typed in, in milliseconds: hours, days where the
/// field says so, and minutes for the timelock on a test network (where it
/// starts at 10 minutes, which days could not write exactly).
fn unit_ms(f: &Field, test: bool) -> u64 {
    if test && f.key == "timelock" {
        60_000
    } else {
        fmt::unit_ms(f.days)
    }
}

/// What follows the field: "%", "days", "hours", "minutes", "XMR", "".
pub fn suffix(f: &Field, test: bool) -> &'static str {
    match f.kind {
        Kind::Bps => "%",
        Kind::Time if test && f.key == "timelock" => "minutes",
        Kind::Time if f.days => "days",
        Kind::Time => "hours",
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
pub fn parse(f: &Field, text: &str, test: bool) -> Result<u128, String> {
    let t: String = text.trim().chars().filter(|&c| c != ',').collect();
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
            let (whole, frac) = plain_decimal(&t).ok_or_else(|| format!("Not a number of {}.", suffix(f, test)))?;
            let unit = u128::from(unit_ms(f, test));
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
    SourceHint { max_fork_depth: s.max_fork_depth, retention: s.retention, block_time: s.block_time }
}

fn label(key: &str) -> &'static str {
    field(key).map_or("A parameter", |f| f.label)
}

/// What the program refuses in `p` (and in words), or `Ok`. `source`: the
/// market's attestation, if known.
pub fn validate(p: &MarketParams, source: Option<&SourceHint>) -> Result<(), String> {
    validate_on(p, source, Network::Mainnet)
}

/// [`validate`] on a market of `network` (the program's own check is run last
/// with it).
pub fn validate_on(p: &MarketParams, source: Option<&SourceHint>, network: Network) -> Result<(), String> {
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
            return Err(format!("{} is longer than the program's arithmetic allows.", label(key)));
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
            return Err(format!("{} is above 10,000%.", label(key)));
        }
    }
    if p.reporter_reward_bps > 10_000 {
        return Err("The reporter reward is at most 100%.".to_owned());
    }
    if p.curator_fee_bps > p.max_bond_bps {
        return Err(format!(
            "The curator fee is at most the highest bond ({}): both fees come out of the bond.",
            fmt::bps(u64::from(p.max_bond_bps))
        ));
    }
    if p.min_amount < 1 {
        return Err("The smallest amount is at least 1 piconero.".to_owned());
    }
    if p.redemptions_per_period < 1 {
        return Err("A vault must pay at least one redemption per period.".to_owned());
    }
    if let Some(s) = source {
        if p.min_confirmations >= s.max_fork_depth {
            return Err(format!(
                "Confirmations must stay under the attestation's fork bound ({} blocks).",
                s.max_fork_depth
            ));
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
            return Err(format!(
                "The longest period ({}) plus the evidence margin ({}) outlasts what the attestation keeps ({}).",
                fmt::duration(longest),
                fmt::duration(margin),
                fmt::duration(retention)
            ));
        }
    }
    // A safety net: the program's own check, for anything the above missed.
    let checked = match source {
        Some(s) => p.validate_for(&ChainSource {
            program: [0; 32],
            config: [0; 32],
            image_id: [0; 32],
            exposure_cap: None,
            network,
            max_fork_depth: s.max_fork_depth,
            retention: s.retention,
            block_time: s.block_time,
            pow: PowMode::Unchecked,
        }),
        None => p.validate(),
    };
    checked.map_err(|e| match e {
        Error::ConfirmationsPastForkDepth => "Confirmations must stay under the attestation's fork bound.".to_owned(),
        Error::PeriodsOutlastEvidence => "The longest period outlasts what the attestation keeps.".to_owned(),
        _ => "The program refuses these parameters.".to_owned(),
    })
}

/// How long a change waits on a test network (regtest, stagenet, testnet):
/// ten minutes, so a market can be tried in a sitting. Mainnet keeps the
/// program's own 72 hours.
pub const TEST_TIMELOCK_MS: u64 = 10 * 60_000;

/// `MarketParams::with_defaults(1000)`: a start for the form, with the timelock
/// of [`TEST_TIMELOCK_MS`] where `test`. The program's own defaults are not
/// touched: this is only what the form starts with, and every field stays
/// editable.
pub fn defaults(test: bool) -> MarketParams {
    let mut p = MarketParams::with_defaults(1000);
    if test {
        p.timelock = TEST_TIMELOCK_MS;
    }
    p
}

/// `curate_meta`'s answer, for an app set to a test network or not.
pub fn meta(test: bool) -> Value {
    let d = defaults(test);
    let groups: Vec<Value> = groups()
        .iter()
        .map(|(group, items)| {
            let items: Vec<Value> = items
                .iter()
                .map(|f| {
                    let mut o = json!({
                        "key": f.key,
                        "label": f.label,
                        "kind": f.kind.as_str(),
                        "suffix": suffix(f, test),
                        "help": f.help,
                        "default": input(f, &d, test),
                    });
                    if f.kind == Kind::Time && (f.days || (test && f.key == "timelock")) {
                        o["unit"] = json!(suffix(f, test));
                    }
                    o
                })
                .collect();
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

    fn fork() -> SourceHint {
        // The fixture's market: a fork bound of 60 blocks, 20,000 kept, 2 minutes a block.
        SourceHint { max_fork_depth: 60, retention: 20_000, block_time: 120_000 }
    }

    #[test]
    fn every_parameter_has_a_label_and_reads_back() {
        let d = defaults(false);
        assert_eq!(fields().count(), 22);
        let mut p = d.clone();
        for field in fields() {
            assert!(!field.label.is_empty() && !field.help.is_empty());
            let v = get(&d, field.key);
            set(&mut p, field.key, v).unwrap();
            // What a field starts with reads back as the same value.
            assert_eq!(parse(field, &input(field, &d, false), false), Ok(v), "{}", field.key);
        }
        assert_eq!(p, d);
    }

    #[test]
    fn writes_values_as_the_pages_always_did() {
        let d = defaults(false);
        assert_eq!(text(f("penalty_bps"), &d), "10%");
        assert_eq!(text(f("timelock"), &d), "3 days");
        assert_eq!(text(f("max_price_age"), &d), "1 h");
        assert_eq!(text(f("min_amount"), &d), "0.001 XMR");
        assert_eq!(text(f("max_spend_fee"), &d), "0.01 XMR");
        assert_eq!(text(f("min_confirmations"), &d), "30");
        assert_eq!(input(f("penalty_bps"), &d, false), "10");
        assert_eq!(input(f("curator_fee_bps"), &d, false), "0");
        assert_eq!(input(f("deposit_period"), &d, false), "1");
        assert_eq!(input(f("removal_notice"), &d, false), "4");
        assert_eq!(input(f("payment_grace"), &d, false), "6");
        assert_eq!(input(f("min_amount"), &d, false), "0.001");
        assert_eq!(input(f("redemptions_per_period"), &d, false), "500");
        let mut p = d;
        p.curator_fee_bps = 25;
        p.timelock = 36 * 3_600_000;
        p.max_spend_fee = 18_000_000_000_000_001;
        assert_eq!(input(f("curator_fee_bps"), &p, false), "0.25");
        assert_eq!(input(f("timelock"), &p, false), "1.5");
        assert_eq!(input(f("max_spend_fee"), &p, false), "18,000.000000000001");
        assert_eq!(text(f("max_spend_fee"), &p), "18,000 XMR");
        assert_eq!(suffix(f("curator_fee_bps"), false), "%");
        assert_eq!(suffix(f("timelock"), false), "days");
        assert_eq!(suffix(f("max_price_age"), false), "hours");
        assert_eq!(suffix(f("min_amount"), false), "XMR");
        assert_eq!(suffix(f("min_confirmations"), false), "");
    }

    #[test]
    fn reads_what_was_typed() {
        assert_eq!(parse(f("curator_fee_bps"), "0.2", false), Ok(20));
        assert_eq!(parse(f("curator_fee_bps"), " 12 ", false), Ok(1200));
        assert_eq!(
            parse(f("curator_fee_bps"), "abc", false),
            Err("Not a percentage (up to 2 decimals, for example 0.25).".to_owned())
        );
        assert!(parse(f("curator_fee_bps"), "0.123", false).is_err());
        assert!(parse(f("curator_fee_bps"), "10001", false).is_err());
        assert_eq!(parse(f("timelock"), "2.5", false), Ok(216_000_000));
        assert_eq!(parse(f("timelock"), "2.5.1", false), Err("Not a number of days.".to_owned()));
        assert_eq!(parse(f("max_price_age"), "x", false), Err("Not a number of hours.".to_owned()));
        assert_eq!(parse(f("max_price_age"), "0.5", false), Ok(1_800_000));
        assert_eq!(parse(f("max_price_age"), "1,5", false), Ok(15 * 3_600_000));
        assert_eq!(parse(f("timelock"), "100000000", false), Err("Too long.".to_owned()));
        assert_eq!(
            parse(f("timelock"), "99999999999999999999999999999999999999999", false),
            Err("Too long.".to_owned())
        );
        assert_eq!(parse(f("min_confirmations"), "60", false), Ok(60));
        assert_eq!(parse(f("min_confirmations"), "6.5", false), Err("Not a whole number.".to_owned()));
        assert_eq!(parse(f("min_confirmations"), "", false), Err("Not a whole number.".to_owned()));
        assert_eq!(parse(f("redemptions_per_period"), "4294967296", false), Err("Too large.".to_owned()));
        assert_eq!(parse(f("min_amount"), "0.002", false), Ok(2_000_000_000));
        assert_eq!(parse(f("max_spend_fee"), "18000.000000000001", false), Ok(18_000_000_000_000_001));
        assert_eq!(parse(f("max_spend_fee"), "x", false), Err("Not an amount of XMR (up to 12 decimals).".to_owned()));
        // The longest period is 2^48 milliseconds, just over 78,187,493 hours.
        assert_eq!(parse(f("max_chain_lag"), "78187493", false), Ok(78_187_493 * 3_600_000));
        assert_eq!(parse(f("max_chain_lag"), "78187494", false), Err("Too long.".to_owned()));
    }

    #[test]
    fn set_refuses_what_does_not_fit() {
        let mut p = defaults(false);
        assert!(set(&mut p, "penalty_bps", u128::from(u32::MAX) + 1).is_err());
        assert!(set(&mut p, "min_amount", u128::from(u64::MAX) + 1).is_err());
        assert!(set(&mut p, "nope", 1).is_err());
        set(&mut p, "min_amount", u128::from(u64::MAX)).unwrap();
        assert_eq!(p.min_amount, u64::MAX);
        assert_eq!(get(&p, "min_amount"), u128::from(u64::MAX));
    }

    #[test]
    fn refuses_what_the_program_refuses_in_words() {
        let ok = defaults(false);
        assert_eq!(validate(&ok, None), Ok(()));
        assert_eq!(validate(&ok, Some(&fork())), Ok(()));
        let with = |key: &str, v: u128| {
            let mut p = ok.clone();
            set(&mut p, key, v).unwrap();
            p
        };
        assert_eq!(
            validate(&with("timelock", u128::from(MAX_PERIOD) + 1), None),
            Err("Timelock is longer than the program's arithmetic allows.".to_owned())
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
        assert_eq!(
            validate(&with("redemptions_per_period", 0), None),
            Err("A vault must pay at least one redemption per period.".to_owned())
        );
        assert_eq!(
            validate(&with("min_confirmations", 60), Some(&fork())),
            Err("Confirmations must stay under the attestation's fork bound (60 blocks).".to_owned())
        );
        // 20,000 blocks of 2 minutes are 27 days 18 h kept; the margin is 2 days 0 h.
        let e = validate(&with("removal_notice", 100_000 * 3_600_000), Some(&fork())).unwrap_err();
        assert!(e.starts_with("The longest period (4166 days 16 h) plus the evidence margin (2 days) outlasts"), "{e}");
        assert!(e.ends_with("what the attestation keeps (27 days 18 h)."), "{e}");
        // The order: a period too long is named before a fee too high.
        let mut p = with("timelock", u128::from(MAX_PERIOD) + 1);
        p.reporter_reward_bps = 10_001;
        assert!(validate(&p, None).unwrap_err().starts_with("Timelock"));
    }

    #[test]
    fn meta_lists_every_parameter_with_its_start() {
        let m = meta(false);
        assert_eq!(m["maxCollaterals"], 16);
        let groups = m["params"].as_array().unwrap();
        let names: Vec<_> = groups.iter().map(|g| g["group"].as_str().unwrap()).collect();
        assert_eq!(names, ["Fees and bonds", "First-loss stake", "Penalties", "Periods", "Confirmations and sizes"]);
        let items: Vec<&Value> = groups.iter().flat_map(|g| g["items"].as_array().unwrap()).collect();
        assert_eq!(items.len(), 22);
        let find = |key: &str| items.iter().find(|i| i["key"] == key).copied().unwrap();
        assert_eq!(find("deposit_period")["unit"], "days");
        assert_eq!(find("deposit_period")["default"], "1");
        assert_eq!(find("deposit_period")["suffix"], "days");
        assert_eq!(find("payment_grace")["unit"], Value::Null);
        assert_eq!(find("payment_grace")["default"], "6");
        assert_eq!(find("curator_fee_bps")["kind"], "bps");
        assert_eq!(find("curator_fee_bps")["default"], "0");
        assert_eq!(find("min_amount")["kind"], "xmr");
        assert_eq!(find("min_amount")["default"], "0.001");
        assert_eq!(find("min_confirmations")["kind"], "count");
        assert_eq!(find("timelock")["label"], "Timelock");
        assert_eq!(find("timelock")["default"], "3");
    }

    #[test]
    fn a_test_networks_timelock_starts_at_ten_minutes_in_minutes() {
        for network in ["regtest", "Regtest", "stagenet", "testnet", "Testnet", " testnet "] {
            assert!(is_test(network), "{network}");
        }
        // Mainnet, and anything not named, keeps the program's own 72 hours.
        for network in ["mainnet", "Mainnet", "", "somenet"] {
            assert!(!is_test(network), "{network:?}");
        }
        let test = defaults(true);
        let main = defaults(false);
        assert_eq!(test.timelock, 600_000);
        assert_eq!(main.timelock, 72 * 3_600_000);
        assert_eq!(main, MarketParams::with_defaults(1000));
        // Nothing else differs: only the timelock.
        let mut same = test.clone();
        same.timelock = main.timelock;
        assert_eq!(same, main);
        // It reads "10 min", is typed as 10 minutes, and comes back exact.
        assert_eq!(text(f("timelock"), &test), "10 min");
        assert_eq!(input(f("timelock"), &test, true), "10");
        assert_eq!(suffix(f("timelock"), true), "minutes");
        assert_eq!(parse(f("timelock"), "10", true), Ok(600_000));
        assert_eq!(input(f("timelock"), &main, false), "3");
        assert_eq!(suffix(f("timelock"), false), "days");
        // The other times keep their hours.
        assert_eq!(suffix(f("max_price_age"), true), "hours");
        assert_eq!(input(f("deposit_period"), &test, true), "1");
        // Minutes are exact for any whole minute and for a fraction of one.
        for minutes in [1u64, 5, 10, 59, 60, 1_440, 4_320, 100_000] {
            let mut p = test.clone();
            p.timelock = minutes * 60_000;
            let typed = input(f("timelock"), &p, true);
            assert_eq!(typed, minutes.to_string());
            assert_eq!(parse(f("timelock"), &typed, true), Ok(u128::from(minutes) * 60_000));
        }
        assert_eq!(parse(f("timelock"), "0.5", true), Ok(30_000));
        assert_eq!(parse(f("timelock"), "x", true), Err("Not a number of minutes.".to_owned()));
        assert_eq!(parse(f("timelock"), "100000000000", true), Err("Too long.".to_owned()));
        // A market opened with 3 days reads and edits as 4320 minutes on a test network, and as 3 days on mainnet.
        let mut three = test;
        three.timelock = 72 * 3_600_000;
        assert_eq!(text(f("timelock"), &three), "3 days");
        assert_eq!(input(f("timelock"), &three, true), "4320");
        assert_eq!(parse(f("timelock"), "4320", true), Ok(259_200_000));
        assert_eq!(input(f("timelock"), &three, false), "3");
        assert_eq!(parse(f("timelock"), "3", false), Ok(259_200_000));
    }

    #[test]
    fn the_meta_follows_the_network() {
        let timelock = |m: &Value| {
            m["params"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|g| g["items"].as_array().unwrap().clone())
                .find(|i| i["key"] == "timelock")
                .unwrap()
        };
        let test = timelock(&meta(true));
        assert_eq!(
            (test["default"].as_str(), test["suffix"].as_str(), test["unit"].as_str()),
            (Some("10"), Some("minutes"), Some("minutes"))
        );
        let main = timelock(&meta(false));
        assert_eq!(
            (main["default"].as_str(), main["suffix"].as_str(), main["unit"].as_str()),
            (Some("3"), Some("days"), Some("days"))
        );
        assert!(test["help"].as_str().unwrap().contains("expires, unexecuted, one more timelock"));
    }
}
