//! The JSON the app's Curate pages send to `zxmr_module.submit`
//! (`module/rust-lib/src/curate/plans.rs`) reads as the instruction it names. The module turns hex
//! strings into byte arrays and decimal strings into numbers before serde
//! (`instruction_from_json`); `unview` does the same here, so a renamed
//! variant or field breaks this test instead of the curator's click.

use serde_json::Value;
use zxmr_core::{Change, Instruction, MarketParams};

fn unview(v: &mut Value) {
    match v {
        Value::String(s) => {
            if s.len() >= 64 && s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
                *v = Value::Array(hex::decode(&*s).unwrap().into_iter().map(Value::from).collect());
            } else if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(n) = s.parse::<u64>() {
                    *v = Value::from(n);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(unview),
        Value::Object(m) => m.values_mut().for_each(unview),
        _ => {}
    }
}

fn parse(json: &str) -> Instruction {
    let mut v: Value = serde_json::from_str(json).unwrap();
    unview(&mut v);
    serde_json::from_value(v).unwrap_or_else(|e| panic!("{json}: {e}"))
}

fn account(byte: u8) -> [u8; 32] {
    [byte; 32]
}

#[test]
fn the_curator_pages_instructions_read_back() {
    let operator = "ab".repeat(32);
    let cases = [
        (
            format!(
                r#"{{"op":"propose","market":1,"change":{{"ApproveOperator":{{"operator":"{operator}","cap":10000000000000000}}}}}}"#
            ),
            Instruction::Propose {
                market: 1,
                change: Change::ApproveOperator { operator: account(0xab), cap: 10_000_000_000_000_000 },
            },
        ),
        (
            format!(r#"{{"op":"lower_cap","market":1,"operator":"{operator}","cap":500000000000000}}"#),
            Instruction::LowerCap { market: 1, operator: account(0xab), cap: 500_000_000_000_000 },
        ),
        (
            r#"{"op":"raise_min_stake","market":1,"min_stake_bps":1200}"#.into(),
            Instruction::RaiseMinStake { market: 1, min_stake_bps: 1200 },
        ),
        (
            r#"{"op":"add_stake","market":1,"amount":1250500000}"#.into(),
            Instruction::AddStake { market: 1, amount: 1_250_500_000 },
        ),
        (
            r#"{"op":"propose","market":1,"change":{"Unstake":{"amount":100000000}}}"#.into(),
            Instruction::Propose { market: 1, change: Change::Unstake { amount: 100_000_000 } },
        ),
        (
            r#"{"op":"retire_collateral","market":1,"index":1}"#.into(),
            Instruction::RetireCollateral { market: 1, index: 1 },
        ),
        (
            format!(r#"{{"op":"remove_operator","market":1,"operator":"{operator}"}}"#),
            Instruction::RemoveOperator { market: 1, operator: account(0xab) },
        ),
        (
            r#"{"op":"cancel_change","market":1,"change":23}"#.into(),
            Instruction::CancelChange { market: 1, change: 23 },
        ),
        (r#"{"op":"execute","market":1,"change":24}"#.into(), Instruction::Execute { market: 1, change: 24 }),
        (r#"{"op":"flag_undercollateralized","vault":11}"#.into(), Instruction::FlagUndercollateralized { vault: 11 }),
        (
            r#"{"op":"liquidate_undercollateralized","vault":11}"#.into(),
            Instruction::LiquidateUndercollateralized { vault: 11 },
        ),
        (r#"{"op":"liquidate_exited","vault":12}"#.into(), Instruction::LiquidateExited { vault: 12 }),
    ];
    for (json, expected) in cases {
        assert_eq!(parse(&json), expected, "{json}");
    }
}

#[test]
fn a_proposal_of_parameters_carries_every_one() {
    let params = MarketParams::with_defaults(1000);
    // What the app writes: the market's parameters as the module shows them,
    // one changed (here the curator fee).
    let mut changed = params.clone();
    changed.curator_fee_bps = 25;
    let mut value = serde_json::to_value(&changed).unwrap();
    // u64 amounts as exact digits, as the app writes them.
    value["min_amount"] = Value::from(2_000_000_000u64);
    changed.min_amount = 2_000_000_000;
    let json = serde_json::json!({ "op": "propose", "market": 1, "change": { "SetParams": value } }).to_string();
    assert_eq!(parse(&json), Instruction::Propose { market: 1, change: Change::SetParams(changed) });
}

#[test]
fn a_listing_reads_back() {
    let (token, feed) = ("11".repeat(32), "22".repeat(32));
    let json = format!(
        r#"{{"op":"propose","market":1,"change":{{"ListCollateral":{{"token":"{token}","feed":"{feed}","feed_program":"{feed}","secure_ratio_bps":16000,"liquidation_ratio_bps":12500,"min_collateral":"2500000000"}}}}}}"#
    );
    let Instruction::Propose { change: Change::ListCollateral(spec), .. } = parse(&json) else {
        panic!("not a listing")
    };
    assert_eq!(
        (spec.secure_ratio_bps, spec.liquidation_ratio_bps, spec.min_collateral, spec.token, spec.feed),
        (16000, 12500, 2_500_000_000, account(0x11), account(0x22))
    );
    assert_eq!(
        parse(r#"{"op":"propose","market":1,"change":{"SetMinCollateral":{"index":1,"amount":"3000000000"}}}"#),
        Instruction::Propose { market: 1, change: Change::SetMinCollateral { index: 1, amount: 3_000_000_000 } }
    );
    let json = format!(
        r#"{{"op":"propose","market":1,"change":{{"SetFeed":{{"index":1,"feed":"{feed}","feed_program":"{feed}"}}}}}}"#
    );
    assert_eq!(
        parse(&json),
        Instruction::Propose {
            market: 1,
            change: Change::SetFeed { index: 1, feed: account(0x22), feed_program: account(0x22) }
        }
    );
}

/// `OpenMarket` as the Dashboard's form writes it, the attestation as
/// `zxmr_module.attestation_choice` returns it.
#[test]
fn open_market_reads_back() {
    let (program, config, image) = ("81".repeat(32), "e5".repeat(32), "b2".repeat(32));
    let (token, feed) = ("00".repeat(32), "c8".repeat(32));
    let p = MarketParams::with_defaults(1000);
    let params = serde_json::to_value(&p).unwrap();
    let json = format!(
        r#"{{"op":"open_market","attestation":{{"program":"{program}","config":"{config}","image_id":"{image}","exposure_cap":null}},"network":"Mainnet","params":{params},"collaterals":[{{"token":"{token}","feed":"{feed}","feed_program":"{feed}","secure_ratio_bps":15000,"liquidation_ratio_bps":12000,"min_collateral":"1000000000"}}],"stake_index":0,"stake":50000000000}}"#
    );
    let Instruction::OpenMarket { attestation, network, params, collaterals, stake_index, stake } = parse(&json) else {
        panic!("not OpenMarket")
    };
    assert_eq!(attestation.program, account(0x81));
    assert_eq!(attestation.config, account(0xe5));
    assert_eq!(attestation.exposure_cap, None);
    assert_eq!(format!("{network:?}"), "Mainnet");
    assert_eq!(params, p);
    assert_eq!(collaterals.len(), 1);
    assert_eq!(collaterals[0].secure_ratio_bps, 15_000);
    assert_eq!(collaterals[0].min_collateral, 1_000_000_000);
    assert_eq!((stake_index, stake), (0, 50_000_000_000));
}
