use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

use crate::{AccountId, Error, Piconero, Time};

/// The largest collateral ratio accepted (100x).
pub const MAX_RATIO_BPS: u32 = 1_000_000;
/// The longest period accepted, in time units (far beyond any sane setting,
/// small enough that `now + period` cannot overflow).
pub const MAX_PERIOD: Time = 1 << 48;
/// The fewest confirmations a market may require. Monero reorganised 18
/// blocks in September 2025.
pub const MIN_CONFIRMATIONS: u64 = 20;
/// The most collateral tokens a market accepts.
pub const MAX_COLLATERALS: usize = 16;

/// A market's rules, set by its curator. Every bound in [`MarketParams::validate`]
/// is a floor of the protocol: a curator may be stricter, never looser.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct MarketParams {
    /// Confirmations a Monero transaction needs (at least [`MIN_CONFIRMATIONS`]).
    pub min_confirmations: u64,
    /// Premium over the XMR value paid to a user when an operator defaults (basis points).
    pub penalty_bps: u32,
    /// Extra premium paid by a removed vault liquidated at its removal deadline (basis points).
    pub removal_penalty_bps: u32,
    /// Share of a slashed vault's collateral paid to the reporter (basis points).
    pub reporter_reward_bps: u32,
    /// The curator's share of each operator fee (basis points).
    pub curator_share_bps: u32,
    /// The first-loss stake the curator commits to, per unit of the market's
    /// supply, valued at the stake token's price (basis points). Below it the
    /// market takes no deposits.
    pub min_stake_bps: u32,
    /// The highest bond an operator may ask of depositors (basis points of
    /// the deposit's value). The fee is at most the bond.
    pub max_bond_bps: u32,
    /// Bond an operator locks when it asks to hand obligations over, as a
    /// share of their value (basis points). It compensates the accepting
    /// vault if the handover is never paid.
    pub handover_bond_bps: u32,
    /// Time a user has to pay a deposit. A payment can still be proven until
    /// the request is cancelled.
    pub deposit_period: Time,
    /// Extra time after `deposit_period` before anyone may cancel the
    /// request, so a payment made just before the deadline can gather its
    /// confirmations and be proven. Must exceed the time `min_confirmations` take.
    pub payment_grace: Time,
    /// Time an operator has to register a deposit's or handover's key image.
    pub key_image_period: Time,
    /// Time an operator has to pay a redemption.
    pub redemption_period: Time,
    /// Time an operator has to justify a reported spend.
    pub justification_period: Time,
    /// Time an old vault has to pay an accepted handover.
    pub handover_period: Time,
    /// The oldest price accepted.
    pub max_price_age: Time,
    /// Delay before a change that raises holders' risk, or costs operators,
    /// takes effect. At least a redemption and its justification, so holders
    /// can leave first.
    pub timelock: Time,
    /// The highest Monero fee a spend of reserve outputs may pay.
    pub max_spend_fee: Piconero,
    /// The smallest deposit, redemption or handover.
    pub min_amount: Piconero,
}

impl MarketParams {
    /// Defaults for a deployment whose clock counts `second` units per second
    /// (1 for seconds, 1000 for LEZ's millisecond clock).
    pub fn with_defaults(second: Time) -> Self {
        let hour: Time = 3600 * second;
        MarketParams {
            min_confirmations: 30,
            penalty_bps: 1_000,
            removal_penalty_bps: 500,
            reporter_reward_bps: 500,
            curator_share_bps: 2_000,
            min_stake_bps: 1_000,
            max_bond_bps: 1_000,
            handover_bond_bps: 100,
            deposit_period: 24 * hour,
            // 30 confirmations take about an hour.
            payment_grace: 6 * hour,
            key_image_period: 24 * hour,
            redemption_period: 24 * hour,
            justification_period: 24 * hour,
            handover_period: 24 * hour,
            max_price_age: hour,
            timelock: 72 * hour,
            // 0.01 XMR; typical fees are well under 0.001 XMR.
            max_spend_fee: 10_000_000_000,
            // 0.001 XMR.
            min_amount: 1_000_000_000,
        }
    }

    /// The notice a curator gives a removed operator: two redemptions and
    /// their justifications.
    pub fn removal_notice(&self) -> Time {
        2 * (self.redemption_period + self.justification_period)
    }

    /// Check the parameters respect the protocol's floors and are bounded, so
    /// that no deadline or payout computation can overflow.
    pub fn validate(&self) -> Result<(), Error> {
        let periods = [
            self.deposit_period,
            self.payment_grace,
            self.key_image_period,
            self.redemption_period,
            self.justification_period,
            self.handover_period,
            self.max_price_age,
            self.timelock,
        ];
        let shares = [
            self.penalty_bps,
            self.removal_penalty_bps,
            self.reporter_reward_bps,
            self.curator_share_bps,
            self.max_bond_bps,
        ];
        let ok = self.min_confirmations >= MIN_CONFIRMATIONS
            && shares.iter().all(|&s| s <= 10_000)
            && self.min_stake_bps <= MAX_RATIO_BPS
            && self.handover_bond_bps <= 10_000
            && self.min_amount >= 1
            && periods.iter().all(|p| (1..=MAX_PERIOD).contains(p))
            && self.timelock >= self.redemption_period + self.justification_period;
        if ok {
            Ok(())
        } else {
            Err(Error::InvalidParams)
        }
    }
}

/// A collateral token a market accepts, with its price feed and ratios.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct CollateralSpec {
    /// The token (on LEZ, its definition account).
    pub token: AccountId,
    /// The account allowed to set its price. On LEZ, the program would read
    /// an oracle's price account instead.
    pub feed: AccountId,
    /// Collateral value over obligations a vault needs to take deposits or
    /// withdraw (basis points).
    pub secure_ratio_bps: u32,
    /// Below this anyone may liquidate the vault (basis points).
    pub liquidation_ratio_bps: u32,
}

impl CollateralSpec {
    /// Check the ratios are ordered and bounded.
    pub fn validate(&self) -> Result<(), Error> {
        if self.liquidation_ratio_bps >= 10_000
            && self.secure_ratio_bps >= self.liquidation_ratio_bps
            && self.secure_ratio_bps <= MAX_RATIO_BPS
        {
            Ok(())
        } else {
            Err(Error::InvalidParams)
        }
    }
}
