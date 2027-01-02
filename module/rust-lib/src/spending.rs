//! What a send costs: the gas of each kind of transaction the app's pages confirm, priced at LEZ's
//! current fees, and the words that say it.
//!
//! LEZ charges `cycles * base_fee_exec + bytes * base_fee_stor` (`docs/gas.md`, "How LEZ charges").
//! The gas is measured, not simulated: the bridge's is `docs/gas.md`'s and `program/README.md`'s
//! tables (where those give a message's bytes, its transaction adds about 1.2 KB), the attestation's
//! is logos-monero-attestation's README ("What relaying costs") and the measurements above its
//! `FINALIZE_BATCH`; a deploy's, a feed's, a redemption's and its proof's are the receipts of a
//! `tools/demo-up.sh` devnet. A row marked `to measure` has no measurement of its own: it takes
//! `docs/gas.md`'s estimate, or the nearest measured message's figure.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::curate::fmt::{native_meta, units};
use crate::Result;

/// LEZ's floor for both base fees.
const BASE_FEE_FLOOR: u128 = 8;
/// What the pages say when LEZ's fees cannot be read.
const UNREAD: &str = "LEZ charges a fee for this. The current price could not be read.";

/// What one transaction uses: RISC Zero cycles, and its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gas {
    pub exec: u64,
    pub stor: u64,
}

const fn gas(exec: u64, stor: u64) -> Gas {
    Gas { exec, stor }
}

/// Something the app sends that its account pays for. The bridge's are its instructions' `op`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Spend {
    // The attestation. A batch of headers costs a fixed part once, and each header its own.
    SubmitHeader,
    ClaimBatch,
    ClaimHeader,
    FinalizeBatch,
    FinalizeHeader,
    Stake,
    Unstake,
    Withdraw,
    Challenge,
    StartAttestation,
    // The bridge.
    StartBridge,
    CreateToken,
    OpenMarket,
    Propose,
    Execute,
    CancelChange,
    RaiseMinStake,
    LowerMaxPerOperator,
    AddStake,
    DrawStake,
    RetireCollateral,
    RemoveOperator,
    FlagUndercollateralized,
    LiquidateUndercollateralized,
    LiquidateExited,
    RegisterVault,
    SetDepositTerms,
    SetAcceptingDeposits,
    AddCollateral,
    WithdrawCollateral,
    Leave,
    CloseVault,
    AnnounceSettlement,
    SettleExit,
    SweepLiquidated,
    RequestDeposit,
    ProveDeposit,
    RegisterDepositKeyImage,
    CancelDeposit,
    ClaimDepositDefault,
    RequestRedemption,
    /// The proof of a redemption paid from the reserve, with its change: five transactions.
    JustifySpend,
    ClaimRedemptionDefault,
    RedeemLiquidated,
    // The price feed.
    FeedCreate,
    FeedPost,
    /// A program's upload, for each of its segments: writing it, and its share of the transaction that
    /// finishes the program.
    DeploySegment,
}

impl Spend {
    /// Every kind, for what an account may not afford (`able.rs`).
    pub const ALL: &[Spend] = &[
        Spend::SubmitHeader,
        Spend::ClaimBatch,
        Spend::ClaimHeader,
        Spend::FinalizeBatch,
        Spend::FinalizeHeader,
        Spend::Stake,
        Spend::Unstake,
        Spend::Withdraw,
        Spend::Challenge,
        Spend::StartAttestation,
        Spend::StartBridge,
        Spend::CreateToken,
        Spend::OpenMarket,
        Spend::Propose,
        Spend::Execute,
        Spend::CancelChange,
        Spend::RaiseMinStake,
        Spend::LowerMaxPerOperator,
        Spend::AddStake,
        Spend::DrawStake,
        Spend::RetireCollateral,
        Spend::RemoveOperator,
        Spend::FlagUndercollateralized,
        Spend::LiquidateUndercollateralized,
        Spend::LiquidateExited,
        Spend::RegisterVault,
        Spend::SetDepositTerms,
        Spend::SetAcceptingDeposits,
        Spend::AddCollateral,
        Spend::WithdrawCollateral,
        Spend::Leave,
        Spend::CloseVault,
        Spend::AnnounceSettlement,
        Spend::SettleExit,
        Spend::SweepLiquidated,
        Spend::RequestDeposit,
        Spend::ProveDeposit,
        Spend::RegisterDepositKeyImage,
        Spend::CancelDeposit,
        Spend::ClaimDepositDefault,
        Spend::RequestRedemption,
        Spend::JustifySpend,
        Spend::ClaimRedemptionDefault,
        Spend::RedeemLiquidated,
        Spend::FeedCreate,
        Spend::FeedPost,
        Spend::DeploySegment,
    ];

    pub const fn gas(self) -> Gas {
        use Spend::*;
        match self {
            SubmitHeader => gas(790_000, 12_700),
            // `ClaimHeaders` of 1: 0.92M / 14.7 KB, of 8: 3.03M to 3.24M / 19.8 KB.
            ClaimBatch => gas(590_000, 14_000),
            ClaimHeader => gas(330_000, 730),
            // `FinalizeAll` of 1: 0.91M / 13.8 KB, of 4: 1.59M / 17.2 KB, of 6: 2.17M, of 8: 2.64M / 24.1 KB.
            FinalizeBatch => gas(680_000, 12_000),
            FinalizeHeader => gas(250_000, 1_500),
            Stake => gas(57_461, 1_100),
            Unstake => gas(55_426, 1_100),
            Withdraw => gas(54_642, 1_100),
            Challenge => gas(249_418, 2_200),
            StartAttestation => gas(1_395_350, 48_300),
            StartBridge => gas(15_948, 1_300),
            CreateToken => gas(77_898, 1_250),
            OpenMarket => gas(225_454, 1_900),
            Propose => gas(110_901, 1_800),
            Execute => gas(117_172, 1_850),
            RegisterVault => gas(3_048_593, 1_910),
            RequestDeposit => gas(357_692, 2_200),
            ProveDeposit => gas(3_347_695, 3_587),
            RegisterDepositKeyImage => gas(3_435_543, 2_468),
            CancelDeposit => gas(320_368, 2_650),
            WithdrawCollateral => gas(199_771, 2_100),
            RequestRedemption => gas(2_265_475, 2_363),
            JustifySpend => gas(10_000_000, 14_800),
            CloseVault => gas(162_732, 1_961),
            // One record changed, as `Propose`.
            CancelChange
            | RaiseMinStake
            | LowerMaxPerOperator
            | RetireCollateral
            | RemoveOperator
            | FlagUndercollateralized
            | SetDepositTerms
            | SetAcceptingDeposits
            | Leave
            | AnnounceSettlement => gas(110_901, 1_800), // to measure
            // One payment in or out, as `WithdrawCollateral`.
            AddStake | DrawStake | AddCollateral => gas(199_771, 2_100), // to measure
            // Several records and payments: "small to ~0.6M".
            LiquidateUndercollateralized
            | LiquidateExited
            | SettleExit
            | SweepLiquidated
            | ClaimDepositDefault
            | ClaimRedemptionDefault
            | RedeemLiquidated => gas(600_000, 2_500), // to measure
            FeedCreate => gas(50_929, 667),
            FeedPost => gas(15_098, 578),
            DeploySegment => gas(196_700, 99_100),
        }
    }
}

/// LEZ's two base fees now, in base units of LGO for a cycle and for a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeeState {
    pub exec: u128,
    pub stor: u128,
}

impl FeeState {
    /// Out of `lez_core`'s `get_fee_state`: JSON with decimal strings, empty when it cannot be read.
    pub fn parse(text: &str) -> Result<FeeState> {
        let v: Value = serde_json::from_str(text).map_err(|_| "LEZ's fees could not be read".to_owned())?;
        let of = |key: &str| {
            decimal(&v[key]).map(|f| f.max(BASE_FEE_FLOOR)).ok_or_else(|| format!("LEZ's fees have no {key}"))
        };
        Ok(FeeState { exec: of("base_fee_exec")?, stor: of("base_fee_stor")? })
    }
}

/// An amount as `lez_core` writes them: a decimal string (or a number).
fn decimal(v: &Value) -> Option<u128> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64().map(u128::from))
}

/// What `count` of `spend` cost at `fees`, in base units of LGO.
pub fn estimate(spend: Spend, count: u64, fees: &FeeState) -> u128 {
    let g = spend.gas();
    let one = u128::from(g.exec).saturating_mul(fees.exec).saturating_add(u128::from(g.stor).saturating_mul(fees.stor));
    one.saturating_mul(u128::from(count))
}

/// What an account has to hold for a send whose fee is estimated at `fee`: the wallet takes a quarter more than the
/// fee from it before the transaction runs (its gas margin) and returns what is not used.
pub fn needed_for(fee: u128) -> u128 {
    fee.saturating_add(fee / 4)
}

/// What an account should keep for that send: [`needed_for`], and more for a base fee that rises before the block.
pub fn kept_for(fee: u128) -> u128 {
    fee.saturating_add(fee / 2)
}

/// What a page asks the price of.
#[derive(Debug, Deserialize)]
struct Request {
    items: Vec<Item>,
}

#[derive(Debug, Deserialize)]
struct Item {
    spend: Spend,
    #[serde(default = "one")]
    count: u64,
}

const fn one() -> u64 {
    1
}

/// `spend_estimate`'s answer for `request` (`{ items: [{ spend, count }] }`): `{ fee, amount, text }`,
/// `fee` in base units and both null when `fees` could not be read. Fees are read only for a request
/// that parses.
pub fn answer(request: &str, fees: impl FnOnce() -> Result<FeeState>) -> Result<Value> {
    let r: Request = serde_json::from_str(request).map_err(|e| format!("bad estimate request: {e}"))?;
    let Ok(fees) = fees() else {
        return Ok(json!({ "fee": null, "amount": null, "text": UNREAD }));
    };
    let fee = r.items.iter().fold(0u128, |sum, i| sum.saturating_add(estimate(i.spend, i.count, &fees)));
    let amount = lgo(fee, 2);
    let text = format!("About {amount} in LEZ fees at the current price.");
    Ok(json!({ "fee": fee.to_string(), "amount": amount, "text": text }))
}

/// A fee for reading, to `digits` significant digits: "0.027 LGO".
pub fn lgo(fee: u128, digits: u32) -> String {
    let cut = 10u128.pow(fee.checked_ilog10().unwrap_or(0).saturating_sub(digits - 1));
    units(fee.saturating_add(cut / 2) / cut * cut, Some(&native_meta()))
}

/// What a transaction that is in a block cost: what LEZ charged, or, when its receipt cannot be read,
/// the most it may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub fee: u128,
    /// `fee` is the most the transaction offered: LEZ charged that or less.
    pub at_most: bool,
}

impl Cost {
    pub const NOTHING: Cost = Cost { fee: 0, at_most: false };

    pub fn and(self, other: Cost) -> Cost {
        Cost { fee: self.fee.saturating_add(other.fee), at_most: self.at_most || other.at_most }
    }

    /// For reading: "0.0268 LGO", "at most 0.0268 LGO".
    pub fn text(self) -> String {
        let fee = lgo(self.fee, 3);
        if self.at_most {
            format!("at most {fee}")
        } else {
            fee
        }
    }
}

/// What LEZ charged for a transaction, out of its record (`lez_core`'s `getTransaction`): the
/// receipt's base fee and tip. None when there is no record: `lez_core` has them only of a sequencer
/// it runs itself, not of the one its wallet sends to.
pub fn charged(transaction: &Value) -> Option<u128> {
    let receipt = &transaction["receipt"];
    Some(decimal(&receipt["fee_base"])?.saturating_add(decimal(&receipt["tip"]).unwrap_or(0)))
}

/// The key a send's reply carries its cost under: `lez_core`'s own `fee` there is what was offered.
const CHARGED: &str = "charged";

/// Note in a send's reply what LEZ charged for it.
pub fn note(sent: &mut Value, fee: u128) {
    if let Some(o) = sent.as_object_mut() {
        o.insert(CHARGED.to_owned(), fee.to_string().into());
    }
}

/// What a send's reply says it cost: what LEZ charged ([`note`]), else the most it offered (`lez_core`'s
/// `fee`).
pub fn cost(sent: &Value) -> Option<Cost> {
    let charged = decimal(&sent[CHARGED]).map(|fee| Cost { fee, at_most: false });
    charged.or_else(|| decimal(&sent["fee"]["max_fee"]).map(|fee| Cost { fee, at_most: true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOOR: &str = r#"{"height":"12","base_fee_exec":"8","base_fee_stor":"8","max_gas_exec":"10000000"}"#;

    fn ask(items: Value, fees: &str) -> Value {
        answer(&json!({ "items": items }).to_string(), || FeeState::parse(fees)).unwrap()
    }

    #[test]
    fn an_estimate_is_the_gas_at_lezs_fees() {
        // (3,347,695 cycles + 3,587 bytes) * 8.
        let one = ask(json!([{ "spend": "prove_deposit", "count": 1 }]), FLOOR);
        assert_eq!(one["fee"], "26810256");
        assert_eq!(one["amount"], "0.027 LGO");
        assert_eq!(one["text"], "About 0.027 LGO in LEZ fees at the current price.");
        // The two fees apart: 3,347,695 * 10 + 3,587 * 100.
        let busy = ask(json!([{ "spend": "prove_deposit" }]), r#"{"base_fee_exec":"10","base_fee_stor":"100"}"#);
        assert_eq!(busy["fee"], "33835650");
    }

    #[test]
    fn a_batch_of_headers_is_priced_as_it_was_measured() {
        // `ClaimHeaders` of 8 was measured at 3.03M to 3.24M cycles and 19.8 KB, 24.4M fee units and up.
        let items = json!([{ "spend": "claim_batch", "count": 1 }, { "spend": "claim_header", "count": 8 }]);
        let fee: u128 = ask(items, FLOOR)["fee"].as_str().unwrap().parse().unwrap();
        assert!((24_400_000..=26_100_000).contains(&fee), "{fee}");
        // `FinalizeAll` of 8: 2.39M to 2.64M cycles and 24.1 KB, 19.3M and up.
        let items = json!([{ "spend": "finalize_batch", "count": 1 }, { "spend": "finalize_header", "count": 8 }]);
        let fee: u128 = ask(items, FLOOR)["fee"].as_str().unwrap().parse().unwrap();
        assert!((19_300_000..=21_700_000).contains(&fee), "{fee}");
    }

    #[test]
    fn fees_that_cannot_be_read_are_said_and_are_not_an_error() {
        // lez_core answers an empty string when it cannot read them.
        let v = ask(json!([{ "spend": "stake", "count": 1 }]), "");
        assert_eq!(v, json!({ "fee": null, "amount": null, "text": UNREAD }));
        assert!(FeeState::parse(r#"{"base_fee_exec":"8"}"#).is_err());
    }

    #[test]
    fn a_fee_under_the_floor_is_the_floor() {
        let f = FeeState::parse(r#"{"base_fee_exec":"0","base_fee_stor":"9"}"#).unwrap();
        assert_eq!(f, FeeState { exec: 8, stor: 9 });
    }

    #[test]
    fn a_request_it_does_not_know_is_refused_before_lez_is_asked() {
        let asked = |request: &str| answer(request, || panic!("LEZ was asked")).unwrap_err();
        assert!(asked(r#"{"items":[{"spend":"lunch","count":1}]}"#).contains("bad estimate request"));
        assert!(asked("not json").contains("bad estimate request"));
    }

    #[test]
    fn amounts_are_rounded_to_what_an_estimate_knows() {
        assert_eq!(lgo(26_810_256, 2), "0.027 LGO");
        assert_eq!(lgo(5_449_000_000, 2), "5.40 LGO");
        assert_eq!(lgo(999_000_000, 2), "1.00 LGO");
        assert_eq!(lgo(0, 2), "0.00 LGO");
        assert_eq!(Cost { fee: 26_810_256, at_most: false }.text(), "0.0268 LGO");
        assert_eq!(Cost { fee: 26_810_256, at_most: true }.text(), "at most 0.0268 LGO");
    }

    #[test]
    fn the_cost_is_the_receipts_never_what_the_transaction_offered() {
        let declared = json!({ "payer": "aa", "max_fee": "90000000", "tip": "0" });
        let receipt = json!({ "success": true, "gas_exec": "3347695", "gas_stor": "3587", "fee_base": "26810256",
                              "tip": "4", "refund": "63189740" });
        assert_eq!(charged(&json!({ "fee": declared, "receipt": receipt })), Some(26_810_260));
        assert_eq!(charged(&json!({ "fee": declared, "receipt": null })), None);
        assert_eq!(charged(&json!({ "fee": declared, "receipt": { "success": true } })), None);
        assert_eq!(charged(&Value::Null), None);
    }
}
