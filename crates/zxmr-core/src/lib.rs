//! The zXMR bonded-vault bridge, as a deterministic state machine.
//!
//! zXMR is a family of tokens on LEZ, one per market, backed by XMR held by
//! the market's vault operators. Each operator
//! posts collateral on LEZ and holds the XMR in an ordinary Monero wallet. The
//! bridge cannot stop an operator from moving the XMR; it makes theft
//! provable and costly. Every output in a vault's reserve has its key image
//! registered, so a spend shows up on Monero, and a spend that cannot be shown
//! to pay redemptions or an accepted handover (or the reserve itself)
//! forfeits the collateral.
//!
//! [`Bridge`] holds the whole state. Each operation takes a [`Context`]
//! (caller and time), checks everything before changing anything (a refused
//! operation leaves the state as it was), and returns
//! the token [`Effect`]s (mint and burn zXMR, move collateral) that the
//! surrounding program must execute in the same transaction. Monero evidence
//! is checked with [`monero_lightclient`] against a [`ChainView`].
//!
//! Vaults are grouped into markets ([`Bridge::open_market`], open to anyone).
//! Each market mints its own zXMR and has a curator, who stakes first-loss
//! collateral, approves operators, lists collateral tokens with their
//! price feeds (token program tokens, LEZ's native token ([`NATIVE_TOKEN`]),
//! or both), and changes its rules through a timelock ([`Bridge::propose`],
//! [`Bridge::execute`]). Operators leave ([`Bridge::leave`]) or are removed
//! ([`Bridge::remove_operator`]), wind down by redemptions or by handing their
//! obligations to another vault ([`Bridge::request_handover`]), and close
//! ([`Bridge::close_vault`]).
//!
//! The flows, as in the design:
//!
//! * **Deposit**: [`Bridge::request_deposit`], the user pays the vault's reserve and calls
//!   [`Bridge::prove_deposit`], the operator calls
//!   [`Bridge::register_deposit_key_image`] and zXMR is minted. If the operator
//!   stays silent past the deadline, [`Bridge::claim_deposit_default`] pays the
//!   user from collateral.
//! * **Redemption**: [`Bridge::request_redemption`] burns zXMR; the operator
//!   pays and calls [`Bridge::justify_spend`]; otherwise
//!   [`Bridge::claim_redemption_default`].
//! * **Theft**: anyone shows a spend of a registered key image with
//!   [`Bridge::report_spend`]; unless the operator justifies it in time,
//!   [`Bridge::slash`] liquidates the vault.
//! * **Liquidation**: the collateral of a vault that is slashed
//!   ([`Bridge::slash`], [`Bridge::slash_handover`]), under-collateralised
//!   (flagged with [`Bridge::flag_undercollateralized`], then
//!   [`Bridge::liquidate_undercollateralized`]), winding down and late
//!   ([`Bridge::liquidate_exited`]) or settled because its leaving or
//!   removed operator announced it ([`Bridge::announce_settlement`],
//!   [`Bridge::settle_exit`]), topped up from its share of the
//!   market's stake if it falls short, is shared pro rata among its obligations
//!   ([`Bridge::redeem_liquidated`] and the default claims), and the rest is
//!   swept ([`Bridge::sweep_liquidated`]).

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(missing_docs)]

extern crate alloc;

mod amount;
pub mod checked;
mod deposit;
mod error;
pub mod feed;
mod handover;
pub mod instruction;
#[cfg(feature = "sim")]
pub mod ledger;
mod liquidation;
mod market;
mod params;
mod redeem;
mod spend;
mod state;
mod types;
mod vault;

pub use checked::{CheckRequest, Checked, CheckedKeyImage, CheckedPayment};
pub use deposit::deposit_message;
pub use error::Error;
pub use feed::{PriceAccount, PRICE_CLOCK_SKEW, PRICE_PROVING_SKEW, PRICE_STATE_TAG, XMR_ASSET_ID};
pub use instruction::{Instruction, Program, ProgramHead, Returned};
pub use liquidation::SETTLEMENT_DELAY_BLOCKS;
pub use market::MAX_PENDING_CHANGES;
pub use monero_lightclient::{self as monero, chain::ChainView, Hash};
pub use params::{
    CollateralSpec, MarketParams, CHAIN_LAG_ALLOWANCE_BLOCKS, EVIDENCE_MARGIN_BLOCKS, MAX_COLLATERALS, MAX_PERIOD,
    MAX_RATIO_BPS, PROVING_ALLOWANCE_BLOCKS,
};
pub use spend::{spend_message, OutputClaim, OutputUse, PendingJustification, ProvenOutput, ProvenUse, SpendOutputUse};
pub use state::{tags, Bridge, BridgeGlobals, Justification};
pub use types::*;
pub use vault::{reserve_message, surplus_message};
