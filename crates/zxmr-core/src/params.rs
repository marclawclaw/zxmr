use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

use crate::{AccountId, Error, Piconero, Time};

/// The largest collateral ratio accepted (100x).
pub const MAX_RATIO_BPS: u32 = 1_000_000;
/// The longest period accepted, in time units (far beyond any sane setting,
/// small enough that `now + period` cannot overflow).
pub const MAX_PERIOD: Time = 1 << 48;

/// The bridge's parameters, fixed by its administrator.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Params {
    /// May change the parameters.
    pub admin: AccountId,
    /// May set the price.
    pub oracle: AccountId,
    /// Receives what is left of a slashed vault's collateral.
    pub treasury: AccountId,
    /// Confirmations a Monero transaction needs. The design suggests 20 to 30:
    /// Monero reorganised 18 blocks in September 2025.
    pub min_confirmations: u64,
    /// Collateral value over obligations required to take deposits or withdraw (basis points).
    pub secure_ratio_bps: u32,
    /// Below this ratio anyone may liquidate the vault (basis points).
    pub liquidation_ratio_bps: u32,
    /// Premium over the XMR value paid to a user when an operator defaults (basis points).
    pub penalty_bps: u32,
    /// Share of a slashed vault's collateral paid to the reporter (basis points).
    pub reporter_reward_bps: u32,
    /// Time a user has to pay a deposit. A payment can still be proven until
    /// the reservation is cancelled.
    pub deposit_period: Time,
    /// Extra time after `deposit_period` before anyone may cancel the
    /// reservation, so a payment made just before the deadline can gather its
    /// confirmations and be proven. Must exceed the time `min_confirmations` take.
    pub payment_grace: Time,
    /// Bond a depositor locks with a reservation, as a share of its value at
    /// the current price (basis points). It makes holding capacity hostage
    /// cost something.
    pub deposit_bond_bps: u32,
    /// Time an operator has to register a deposit's key image.
    pub key_image_period: Time,
    /// Time an operator has to pay a redemption.
    pub redemption_period: Time,
    /// Time an operator has to justify a reported spend.
    pub justification_period: Time,
    /// The oldest price accepted.
    pub max_price_age: Time,
    /// The highest Monero fee a spend of vault outputs may pay.
    pub max_spend_fee: Piconero,
    /// The smallest deposit or redemption.
    pub min_amount: Piconero,
}

impl Params {
    /// Defaults for a deployment whose clock counts `second` units per second
    /// (1 for seconds, 1000 for LEZ's millisecond clock).
    pub fn with_defaults(admin: AccountId, oracle: AccountId, treasury: AccountId, second: Time) -> Self {
        let hour: Time = 3600 * second;
        Params {
            admin,
            oracle,
            treasury,
            min_confirmations: 30,
            secure_ratio_bps: 15_000,
            liquidation_ratio_bps: 12_000,
            penalty_bps: 1_000,
            reporter_reward_bps: 500,
            deposit_period: 24 * hour,
            // 30 confirmations take about an hour.
            payment_grace: 6 * hour,
            deposit_bond_bps: 100,
            key_image_period: 24 * hour,
            redemption_period: 24 * hour,
            justification_period: 24 * hour,
            max_price_age: hour,
            // 0.01 XMR; typical fees are well under 0.001 XMR.
            max_spend_fee: 10_000_000_000,
            // 0.001 XMR.
            min_amount: 1_000_000_000,
        }
    }

    /// Check the parameters are consistent and bounded, so that no deadline
    /// or payout computation can overflow.
    pub fn validate(&self) -> Result<(), Error> {
        let periods = [
            self.deposit_period,
            self.payment_grace,
            self.key_image_period,
            self.redemption_period,
            self.justification_period,
            self.max_price_age,
        ];
        let ok = self.liquidation_ratio_bps >= 10_000
            && self.secure_ratio_bps >= self.liquidation_ratio_bps
            && self.secure_ratio_bps <= MAX_RATIO_BPS
            && self.penalty_bps <= 10_000
            && self.deposit_bond_bps <= 10_000
            && self.reporter_reward_bps <= 10_000
            && self.min_confirmations >= 1
            && self.min_amount >= 1
            && periods.iter().all(|&p| p <= MAX_PERIOD);
        if ok {
            Ok(())
        } else {
            Err(Error::InvalidParams)
        }
    }
}
