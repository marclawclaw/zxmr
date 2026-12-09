//! The zXMR bonded-vault bridge, as a deterministic state machine.
//!
//! zXMR is a token on LEZ backed by XMR held by vault operators. Each operator
//! posts collateral on LEZ and holds the XMR in an ordinary Monero wallet. The
//! bridge cannot stop an operator from moving the XMR; it makes theft
//! provable and costly. Every output in a vault's reserve has its key image
//! registered, so a spend shows up on Monero, and a spend that cannot be shown
//! to pay redemptions (or the reserve itself) forfeits the collateral.
//!
//! [`Bridge`] holds the whole state. Each operation takes a [`Context`]
//! (caller and time), checks everything before changing anything (a refused
//! operation leaves the state as it was), and returns
//! the token [`Effect`]s (mint and burn zXMR, move collateral) that the
//! surrounding program must execute in the same transaction. Monero evidence
//! is checked with [`zxmr_monero`] against a [`ChainView`].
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
//! * **Liquidation**: a slashed or under-collateralised vault's collateral is
//!   shared pro rata among its obligations ([`Bridge::redeem_liquidated`] and
//!   the default claims).

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(missing_docs)]

extern crate alloc;

mod deposit;
mod error;
#[cfg(feature = "sim")]
pub mod ledger;
mod liquidation;
mod params;
mod redeem;
mod spend;
mod state;
mod types;
mod vault;

pub use deposit::deposit_message;
pub use error::Error;
pub use params::Params;
pub use spend::{spend_message, OutputClaim, OutputUse};
pub use state::Bridge;
pub use types::*;
pub use vault::surplus_message;
pub use zxmr_monero::{self as monero, chain::ChainView, Hash};
