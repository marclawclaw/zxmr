//! The Borsh tag of each `Instruction` variant is its position in the enum. Moving, inserting or removing
//! a variant shifts every one after it, and an instruction already signed or stored then means another
//! one: this test fails when any tag moves. A new variant is appended last and added to the list below;
//! a deliberate break (a fresh deploy) edits the list, and says so in `docs/spec.md`.

use zxmr_core::{Change, Instruction};

/// The variants in tag order: `TAGS[n]` has tag `n`.
const TAGS: [&str; 46] = [
    "OpenMarket",
    "Propose",
    "CancelChange",
    "Execute",
    "RaiseMinStake",
    "AddStake",
    "RetireCollateral",
    "RemoveOperator",
    "RegisterVault",
    "SetDepositTerms",
    "AddCollateral",
    "WithdrawCollateral",
    "SetAcceptingDeposits",
    "Leave",
    "CloseVault",
    "ReleaseOutput",
    "RegisterSurplusOutput",
    "RequestDeposit",
    "ProveDeposit",
    "RegisterDepositKeyImage",
    "ClaimDepositDefault",
    "CancelDeposit",
    "RequestRedemption",
    "ClaimRedemptionDefault",
    "JustifySpend",
    "OpenJustification",
    "ClaimSpendOutput",
    "RegisterChangeKeyImage",
    "SettleJustification",
    "CancelJustification",
    "ReportSpend",
    "Slash",
    "RequestHandover",
    "AcceptHandover",
    "CancelHandover",
    "RegisterHandoverKeyImage",
    "SlashHandover",
    "DrawStake",
    "FlagUndercollateralized",
    "LiquidateUndercollateralized",
    "LiquidateExited",
    "SettleExit",
    "RedeemLiquidated",
    "SweepLiquidated",
    "AnnounceSettlement",
    "LowerMaxPerOperator",
];

/// The variant names of `Instruction`, in the order the source declares them.
fn declared() -> Vec<String> {
    let source = include_str!("../src/instruction.rs");
    let start = source.find("pub enum Instruction {").expect("the enum");
    let body = &source[start..];
    let end = body.find("\n}\n").expect("its end");
    let mut depth = 0i32;
    let mut names = vec![];
    for line in body[..end].lines().skip(1) {
        let t = line.trim();
        if depth == 0 && t.starts_with(|c: char| c.is_ascii_uppercase()) {
            names.push(t.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect());
        }
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
    }
    names
}

#[test]
fn every_instruction_variant_keeps_its_borsh_tag() {
    let declared = declared();
    assert_eq!(declared.len(), TAGS.len(), "a variant was added or removed: update TAGS (append only)");
    for (tag, (name, want)) in declared.iter().zip(TAGS).enumerate() {
        assert_eq!(name, want, "tag {tag} is {want}, and the source declares {name} there: a variant moved");
    }
}

/// The tag is the first byte of the serialized instruction: checked on variants of both ends and the middle.
#[test]
fn the_first_byte_is_the_tag() {
    let tag = |i: &Instruction| borsh::to_vec(i).expect("serializes")[0] as usize;
    let at = |name: &str| TAGS.iter().position(|t| *t == name).expect("listed");
    assert_eq!(tag(&Instruction::CancelChange { market: 1, change: 2 }), at("CancelChange"));
    assert_eq!(tag(&Instruction::Execute { market: 1, change: 2 }), at("Execute"));
    assert_eq!(tag(&Instruction::RaiseMinStake { market: 1, min_stake_bps: 2 }), at("RaiseMinStake"));
    assert_eq!(tag(&Instruction::AddStake { market: 1, amount: 2 }), at("AddStake"));
    assert_eq!(tag(&Instruction::AnnounceSettlement { vault: 1 }), at("AnnounceSettlement"));
    assert_eq!(tag(&Instruction::LowerMaxPerOperator { market: 1, max_per_operator: 2 }), TAGS.len() - 1);
    assert_eq!(tag(&Instruction::Propose { market: 1, change: Change::Unstake { amount: 1 } }), at("Propose"));
}
