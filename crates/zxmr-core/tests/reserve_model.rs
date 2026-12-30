//! A model checker over the real [`Bridge`]: every order of steps, within the
//! bounds of a [`Scenario`], keeps every active vault's watched XMR covering
//! the zXMR it owes.
//!
//! There is no hand-written model of the bridge. Each step calls the public
//! operation a transaction would, on real (synthetic) Monero transactions and
//! proofs. Only Monero is modelled ([`chain::ModelChain`]): which of a fixed
//! menu of transactions are mined, or orphaned. The search is breadth first,
//! so the steps it prints for a broken property are a shortest way there.
//!
//! Run it, and read what it covers, as
//! `.claude/skills/verify-reserve-backing/SKILL.md` says. The scenarios are
//! `#[ignore]`d in a plain `cargo test`: they want a release build.

#[path = "reserve_model/chain.rs"]
mod chain;
#[path = "common/mod.rs"]
mod common;
#[path = "reserve_model/explore.rs"]
mod explore;
#[path = "reserve_model/properties.rs"]
mod properties;
#[path = "reserve_model/steps.rs"]
mod steps;

use explore::{explore, Found};
use steps::Scenario;

/// Explore `s` to the end and fail with the shortest steps to a broken property.
fn holds(s: Scenario) {
    if let Some(Found { property, steps }) = explore(&s) {
        panic!("{}: {property}\n{}", s.name, steps.join("\n"));
    }
}

/// Redemptions paid from the reserve or from elsewhere, paid late, defaulted
/// or stolen, reported and slashed, with XMR released in between.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn redemptions() {
    holds(Scenario {
        name: "redemptions",
        txs: &["pay 1", "pay 1+1", "steal", "then pay 1", "then steal", "pay 1 from outside", "surplus"],
        redemptions: 2,
        release: true,
        days: 2,
        ..Scenario::NONE
    });
}

/// A handover between two vaults beside a redemption, paid together, apart or
/// from outside, cancelled, stranded, or never registered.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn handovers() {
    holds(Scenario {
        name: "handovers",
        txs: &["hand over 2", "pay 1 and hand over 2", "steal", "hand over 2 from outside", "steal the handover"],
        redemptions: 1,
        handovers: 1,
        known_panic: true,
        days: 2,
        ..Scenario::NONE
    });
}

/// Payments of more than a redemption or a handover asks for: a way to take
/// XMR out through a redemption the operator opened for itself.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn wrong_amounts() {
    holds(Scenario {
        name: "wrong amounts",
        txs: &["pay 2", "hand over 3"],
        redemptions: 2,
        handovers: 1,
        days: 1,
        ..Scenario::NONE
    });
}

/// Redemptions and handovers justified one output per call, with the state moving
/// between the calls.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn justified_in_steps() {
    holds(Scenario {
        name: "justified in steps",
        txs: &["pay 1", "pay 1 and hand over 2", "pay 1 from outside"],
        redemptions: 1,
        handovers: 1,
        known_panic: true,
        in_steps: true,
        release: true,
        days: 1,
        ..Scenario::NONE
    });
}

/// A vault liquidated under its ratio while its reserve is spent, reported and
/// slashed (which turns the liquidation into a theft's), down to the sweep.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn liquidated_under_the_ratio() {
    holds(Scenario {
        name: "liquidated under the ratio",
        txs: &["pay 1", "steal"],
        redemptions: 1,
        price_jump: true,
        hours: 1,
        days: 2,
        ..Scenario::NONE
    });
}

/// The same with a handover under way beside the redemption.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn liquidated_while_handing_over() {
    holds(Scenario {
        name: "liquidated while handing over",
        txs: &["hand over 2", "pay 1 and hand over 2", "steal"],
        redemptions: 1,
        handovers: 1,
        known_panic: true,
        price_jump: true,
        hours: 1,
        days: 1,
        ..Scenario::NONE
    });
}

/// A vault on its way out: settled, or late and liquidated, or slashed.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn leaving() {
    holds(Scenario {
        name: "leaving",
        txs: &["pay 1", "steal"],
        redemptions: 1,
        exit: true,
        days: 4,
        ..Scenario::NONE
    });
}

/// A second deposit, minted, defaulted or cancelled, beside a redemption and
/// a surplus output.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn deposits() {
    holds(Scenario {
        name: "deposits",
        txs: &["deposit 1", "pay 1", "surplus", "steal"],
        redemptions: 1,
        deposits: 1,
        release: true,
        days: 2,
        ..Scenario::NONE
    });
}

/// Reorganisations: what the bridge records stays consistent, and what it
/// watches covers what it owes, by its own count.
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn reorganisations() {
    holds(Scenario {
        name: "reorganisations",
        txs: &["pay 1", "pay 1 instead", "steal", "surplus"],
        redemptions: 1,
        release: true,
        reorgs: 1,
        days: 1,
        ..Scenario::NONE
    });
}

/// A known gap, not a pass: docs/spec.md (`ReportSpend`, Effects) says that
/// after a reorganisation `held` counts change that no longer exists, "and
/// `ReleaseOutput` with it". This finds the steps by which an operator uses it
/// to take real XMR out unwatched. If it stops finding them, the gap is
/// closed: delete this test and set `on_monero` in [`reorganisations`].
#[test]
#[ignore = "run in release: .claude/skills/verify-reserve-backing/check.sh"]
fn known_gap_release_after_a_reorganisation() {
    let found = explore(&Scenario {
        name: "known gap",
        txs: &["pay 1", "pay 1 instead", "surplus"],
        redemptions: 1,
        release: true,
        reorgs: 1,
        on_monero: true,
        ..Scenario::NONE
    });
    let Found { property, steps } = found.expect("the documented gap is closed: see this test's comment");
    println!("known gap: {property}\n{}", steps.join("\n"));
    assert!(property.starts_with("backing on Monero"), "another property broke: {property}");
    assert!(steps.iter().any(|s| s.contains("reorganisation")), "broken without a reorganisation");
}
