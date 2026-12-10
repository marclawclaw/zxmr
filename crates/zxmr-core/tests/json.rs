//! Instructions round-trip through JSON, amounts too large for a JSON number
//! included.

use zxmr_core::Instruction;

#[test]
fn large_amounts_round_trip_through_json() {
    for ix in [
        Instruction::AddStake { market: 1, amount: u128::MAX },
        Instruction::AddCollateral { vault: 2, amount: 10u128.pow(30) },
    ] {
        let json = serde_json::to_string(&ix).unwrap();
        let back: Instruction = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json}: {e}"));
        assert_eq!(back, ix);
    }
}

#[test]
fn amounts_read_as_strings_or_small_numbers() {
    let a: Instruction = serde_json::from_str(r#"{"op":"add_stake","market":1,"amount":"5"}"#).unwrap();
    let b: Instruction = serde_json::from_str(r#"{"op":"add_stake","market":1,"amount":5}"#).unwrap();
    assert_eq!(a, b);
    assert_eq!(serde_json::to_string(&a).unwrap(), r#"{"op":"add_stake","market":1,"amount":"5"}"#);
    let change = Instruction::Propose { market: 1, change: zxmr_core::Change::Unstake { amount: u128::MAX } };
    let json = serde_json::to_string(&change).unwrap();
    assert_eq!(serde_json::from_str::<Instruction>(&json).unwrap(), change);
}
