//! The timing rules of `docs/timing.md`: the defaults, and what
//! `MarketParams::validate_for` refuses (each at its edge, and just past it).

mod common;

use common::*;
use monero_lightclient::{
    attestation::PowMode,
    fraud::{FraudProofParams, MAX_SPLIT},
    keys::Network,
};
use zxmr_core::{
    ChainSource, Error, MarketParams, CHAIN_LAG_ALLOWANCE_BLOCKS, EVIDENCE_MARGIN_BLOCKS, PROVING_ALLOWANCE_BLOCKS,
};

const MIN: u64 = 60;
const HOUR: u64 = 3600;

/// A mainnet-like attestation on a clock in seconds: forks up to 120 blocks
/// deep, 21,600 blocks kept, a 48-hour challenge window.
fn mainnet() -> ChainSource {
    ChainSource { max_fork_depth: 120, pow: fraud(48 * HOUR), ..source(&sim().chain) }
}

fn fraud(window: u64) -> PowMode {
    PowMode::FraudProof(FraudProofParams {
        machine: [7; 32],
        challenge_window: window,
        response_window: 24 * HOUR,
        stake: 1_000,
        burn_bps: 5_000,
        withdraw_delay: 15 * 24 * HOUR,
        challenger_bond: 10,
        split: MAX_SPLIT,
    })
}

fn sim() -> monero_lightclient::sim::SimChain {
    monero_lightclient::sim::SimChain::with_max_fork_depth(120)
}

#[test]
fn the_defaults_are_the_documents_mainnet_column() {
    let p = MarketParams::with_defaults(1);
    assert_eq!(p.min_confirmations, 60);
    assert_eq!(
        [
            p.deposit_period,
            p.payment_grace,
            p.key_image_period,
            p.redemption_period,
            p.justification_period,
            p.handover_period,
            p.removal_notice,
            p.max_price_age,
            p.max_chain_lag,
            p.liquidation_delay,
            p.timelock,
        ],
        [24, 120, 48, 120, 48, 48, 336, 1, 52, 1, 240].map(|h| h * HOUR)
    );
    assert_eq!(p.redemptions_per_period, 2_500);
    // On LEZ's millisecond clock the same values, in milliseconds.
    assert_eq!(MarketParams::with_defaults(1000).timelock, 240 * HOUR * 1000);
    // And they pass every rule against the attestation they are made for.
    assert_eq!(p.validate_for(&mainnet()), Ok(()));
}

/// The deepest confirmations an attestation follows: the light client's own
/// default fork bound (50) would refuse the defaults' 60, so an attestation
/// for them is configured with more (120).
#[test]
fn the_confirmations_stay_under_the_fork_bound() {
    let p = MarketParams::with_defaults(1);
    let at = |depth| ChainSource { max_fork_depth: depth, ..mainnet() };
    assert_eq!(p.validate_for(&at(61)), Ok(()));
    assert_eq!(p.validate_for(&at(60)), Err(Error::ConfirmationsPastForkDepth));
    assert_eq!(p.validate_for(&at(50)), Err(Error::ConfirmationsPastForkDepth));
}

/// `max_chain_lag` must cover the challenge window and a relay allowance:
/// the tip trails by that much even when relayed at once.
#[test]
fn the_chain_lag_covers_the_challenge_window() {
    let s = mainnet();
    let floor = 48 * HOUR + CHAIN_LAG_ALLOWANCE_BLOCKS * s.block_time;
    // The periods that wait for evidence follow the lag, so they are lifted with it.
    let with_lag = |lag: u64| MarketParams {
        max_chain_lag: lag,
        redemption_period: 120 * HOUR,
        payment_grace: 120 * HOUR,
        ..MarketParams::with_defaults(1)
    };
    assert_eq!(with_lag(floor).validate_for(&s), Ok(()));
    assert_eq!(with_lag(floor - 1).validate_for(&s), Err(Error::ChainLagUnderWindow));
    // The old default, 2 hours, would leave a 48-hour window's chain behind for good.
    assert_eq!(with_lag(2 * HOUR).validate_for(&s), Err(Error::ChainLagUnderWindow));
    // It follows the attestation's window.
    let short = ChainSource { pow: fraud(5 * MIN), ..s };
    assert_eq!(with_lag(5 * MIN + 2 * s.block_time).validate_for(&short), Ok(()));
    let long = ChainSource { pow: fraud(100 * HOUR), ..s };
    assert_eq!(with_lag(52 * HOUR).validate_for(&long), Err(Error::ChainLagUnderWindow));
    // An attestation that checks nothing has no window to wait out.
    let unchecked = ChainSource { pow: PowMode::Unchecked, ..s };
    assert_eq!(with_lag(2 * HOUR).validate_for(&unchecked), Ok(()));
}

/// A redemption (and a payment's grace) must leave room for the
/// confirmations, the allowed lag and a proof.
#[test]
fn redemption_and_grace_leave_room_for_the_evidence() {
    let s = mainnet();
    let d = MarketParams::with_defaults(1);
    let evidence = (d.min_confirmations + PROVING_ALLOWANCE_BLOCKS) * s.block_time + d.max_chain_lag;
    for edge in [evidence, evidence - 1] {
        let ok = edge == evidence;
        let redemption = MarketParams { redemption_period: edge, ..d.clone() };
        let grace = MarketParams { payment_grace: edge, ..d.clone() };
        let want = if ok { Ok(()) } else { Err(Error::PeriodUnderEvidence) };
        assert_eq!(redemption.validate_for(&s), want, "redemption {edge}");
        assert_eq!(grace.validate_for(&s), want, "grace {edge}");
    }
    // More confirmations raise the floor, a longer lag too.
    let more = MarketParams { min_confirmations: 100, redemption_period: evidence, ..d.clone() };
    assert_eq!(more.validate_for(&s), Err(Error::PeriodUnderEvidence));
    // The justification is the operator's own time on a spend already reported: no evidence floor.
    let quick = MarketParams { justification_period: MIN, ..d };
    assert_eq!(quick.validate_for(&s), Ok(()));
}

/// A holder must be able to leave, and have its redemption justified,
/// before a change applies or a removal's notice ends: on every network but
/// regtest. (A mainnet bridge is not built with `devnet`, so its source is
/// never taken for regtest: `validate_with(.., false)` is what it runs.)
#[test]
fn the_timelock_and_the_removal_notice_cover_an_exit() {
    let s = mainnet();
    let d = MarketParams::with_defaults(1);
    let exit = d.redemption_period + d.justification_period;
    let strict = |p: &MarketParams| p.validate_with(&s, false);
    assert_eq!(strict(&MarketParams { timelock: exit, ..d.clone() }), Ok(()));
    assert_eq!(strict(&MarketParams { timelock: exit - 1, ..d.clone() }), Err(Error::TimelockUnderExit));
    assert_eq!(strict(&MarketParams { removal_notice: exit, ..d.clone() }), Ok(()));
    assert_eq!(strict(&MarketParams { removal_notice: exit - 1, ..d.clone() }), Err(Error::RemovalNoticeUnderExit));
    // No timelock at all is under any exit.
    assert_eq!(strict(&MarketParams { timelock: 0, ..d }), Err(Error::TimelockUnderExit));
}

/// Testnet and stagenet are real networks: both rules hold on them, in a devnet build too.
#[test]
fn testnet_and_stagenet_keep_both_exit_rules() {
    let d = MarketParams::with_defaults(1);
    let exit = d.redemption_period + d.justification_period;
    for network in [Network::Testnet, Network::Stagenet] {
        let s = ChainSource { network, ..mainnet() };
        assert!(!s.is_regtest(), "{network:?}");
        assert_eq!(MarketParams { timelock: exit, ..d.clone() }.validate_for(&s), Ok(()), "{network:?}");
        assert_eq!(
            MarketParams { timelock: exit - 1, ..d.clone() }.validate_for(&s),
            Err(Error::TimelockUnderExit),
            "{network:?}"
        );
        assert_eq!(
            MarketParams { removal_notice: exit - 1, ..d.clone() }.validate_for(&s),
            Err(Error::RemovalNoticeUnderExit),
            "{network:?}"
        );
        assert_eq!(MarketParams { timelock: 0, ..d.clone() }.validate_for(&s), Err(Error::TimelockUnderExit));
    }
}

/// A devnet's attestation: a 5-minute challenge window, as tools/demo-up.sh and the e2e run it.
fn devnet() -> ChainSource {
    ChainSource { max_fork_depth: 30, pow: fraud(5 * MIN), ..source(&sim().chain) }
}

/// Which sources are regtest: a `Mainnet` one in a devnet build whose attestation is not production-grade
/// (no proof-of-work check, or a challenge window under an hour). The guest that is built has `devnet`
/// on, so a real mainnet attestation (48 hours) must keep every rule all the same.
#[test]
fn only_a_devnet_attestation_on_a_devnet_build_is_regtest() {
    let block = source(&sim().chain).block_time;
    let is = |network, pow: &PowMode, devnet_build| ChainSource::regtest_in(network, pow, block, devnet_build);
    let (unchecked, short, real) = (PowMode::Unchecked, fraud(5 * MIN), fraud(48 * HOUR));
    assert!(is(Network::Mainnet, &unchecked, true));
    assert!(is(Network::Mainnet, &short, true));
    assert!(!is(Network::Mainnet, &real, true), "a real mainnet attestation, in a build with devnet");
    // The hour itself is production-grade, a second under is not.
    assert!(!is(Network::Mainnet, &fraud(HOUR), true));
    assert!(is(Network::Mainnet, &fraud(HOUR - 1), true));
    // Not a build for devnets: nothing is regtest.
    assert!(!is(Network::Mainnet, &unchecked, false));
    assert!(!is(Network::Mainnet, &short, false));
    // Testnet and stagenet are real networks in any build.
    for network in [Network::Testnet, Network::Stagenet] {
        assert!(!is(network, &unchecked, true) && !is(network, &short, true), "{network:?}");
    }
    // The same through the source: the sim chain (unchecked) and a devnet's are regtest, a real one is not.
    assert!(source(&sim().chain).is_regtest());
    assert!(devnet().is_regtest());
    assert!(!mainnet().is_regtest());
}

/// A real mainnet attestation (48-hour window) keeps both exit rules in a build with `devnet`, which is
/// the one the guest is built as today: a curator cannot open a market with no timelock on it.
#[test]
fn a_real_mainnet_attestation_keeps_both_exit_rules_in_a_devnet_build() {
    let s = mainnet();
    assert!(!s.is_regtest());
    let d = MarketParams::with_defaults(1);
    assert_eq!(MarketParams { timelock: 0, ..d.clone() }.validate_for(&s), Err(Error::TimelockUnderExit));
    assert_eq!(
        MarketParams { removal_notice: 15 * MIN, ..d.clone() }.validate_for(&s),
        Err(Error::RemovalNoticeUnderExit)
    );
    assert_eq!(MarketParams { timelock: 10 * MIN, ..d }.validate_for(&s), Err(Error::TimelockUnderExit));
    // A 5-minute window is a devnet: the same parameters pass.
    let dev = devnet();
    let p = MarketParams { timelock: 10 * MIN, ..MarketParams::with_regtest_defaults(1) };
    assert_eq!(p.validate_for(&dev), Ok(()));
    assert_eq!(MarketParams { timelock: 0, ..p }.validate_for(&dev), Ok(()));
}

/// Regtest skips the two exit rules, so a demo's changes take effect in minutes. Monero's regtest says
/// `Mainnet` (it uses mainnet's address format), and is told by its attestation: see
/// `only_a_devnet_attestation_on_a_devnet_build_is_regtest`.
#[test]
fn regtest_skips_the_two_exit_rules() {
    // These tests are built with `devnet`: a devnet's attestation, which says Mainnet, is regtest.
    let s = ChainSource { max_fork_depth: 120, pow: fraud(5 * MIN), ..source(&sim().chain) };
    assert!(s.is_regtest());
    let d = MarketParams::with_defaults(1);
    let exit = d.redemption_period + d.justification_period;
    // A timelock and a removal notice under a redemption and its justification are accepted ...
    let short = MarketParams { timelock: 10 * MIN, removal_notice: 15 * MIN, ..d.clone() };
    assert!(short.timelock < exit && short.removal_notice < exit);
    assert_eq!(short.validate_for(&s), Ok(()));
    assert_eq!(MarketParams { timelock: 0, ..d.clone() }.validate_for(&s), Ok(()));
    // ... and are refused where the source is not regtest, whatever else it says.
    assert_eq!(short.validate_with(&s, false), Err(Error::TimelockUnderExit));
    assert_eq!(
        MarketParams { removal_notice: 15 * MIN, ..d.clone() }.validate_with(&s, false),
        Err(Error::RemovalNoticeUnderExit)
    );
    // Every other rule holds on regtest: the evidence floors, the fork bound, the cap per operator.
    assert_eq!(
        MarketParams { max_chain_lag: 5 * MIN, ..short.clone() }.validate_for(&s),
        Err(Error::ChainLagUnderWindow)
    );
    assert_eq!(
        MarketParams { redemption_period: MIN, ..short.clone() }.validate_for(&s),
        Err(Error::PeriodUnderEvidence)
    );
    assert_eq!(MarketParams { max_per_operator: 0, ..short }.validate_for(&s), Err(Error::InvalidParams));
}

/// The longest evidence period, with its margin, within the retention (as before).
#[test]
fn the_longest_period_stays_within_the_retention() {
    let s = mainnet();
    let d = MarketParams::with_defaults(1);
    let room = s.retention_time() - EVIDENCE_MARGIN_BLOCKS * s.block_time;
    assert_eq!(MarketParams { removal_notice: room, ..d.clone() }.validate_for(&s), Ok(()));
    assert_eq!(MarketParams { removal_notice: room + 1, ..d }.validate_for(&s), Err(Error::PeriodsOutlastEvidence));
}

/// The regtest column, for a devnet's attestation: a 5-minute challenge window, forks 30 deep.
#[test]
fn the_regtest_defaults_pass_the_rules_of_a_devnet_attestation() {
    let p = MarketParams::with_regtest_defaults(1);
    let devnet = ChainSource { max_fork_depth: 30, pow: fraud(5 * MIN), ..mainnet() };
    assert_eq!(p.validate_for(&devnet), Ok(()));
    assert_eq!(
        [p.deposit_period, p.payment_grace, p.key_image_period, p.redemption_period, p.justification_period]
            .map(|t| t / MIN),
        [10, 24, 5, 24, 5]
    );
    assert_eq!(
        (p.handover_period, p.removal_notice, p.max_chain_lag, p.timelock),
        (5 * MIN, 58 * MIN, 12 * MIN, 10 * MIN)
    );
    assert_eq!((p.min_confirmations, p.redemptions_per_period), (3, 15));
    // The window it is made for is the edge: a longer one is refused until the lag follows it.
    let longer = ChainSource { pow: fraud(12 * MIN), ..devnet };
    assert_eq!(p.validate_for(&longer), Err(Error::ChainLagUnderWindow));
    // The same on LEZ's clock.
    assert_eq!(MarketParams::with_regtest_defaults(1000).timelock, 10 * MIN * 1000);
}
