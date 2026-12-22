use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

use crate::{AccountId, Error, Piconero, Time};

/// The largest ratio, penalty or share accepted, in basis points: 1,000,000,
/// or 100 times the value. A bound on the arithmetic, not a policy.
pub const MAX_RATIO_BPS: u32 = 1_000_000;
/// The longest period accepted, in time units: small enough that
/// `now + period` cannot overflow.
pub const MAX_PERIOD: Time = 1 << 48;
/// The most collateral tokens a market lists, which bounds its state.
pub const MAX_COLLATERALS: usize = 16;
/// Monero blocks (about two days) of header retention a market keeps beyond
/// its longest evidence period (see [`MarketParams::validate_for`]): time
/// for confirmations, a stalled attestation and a late report.
pub const EVIDENCE_MARGIN_BLOCKS: u64 = 1440;

/// A market's rules, set by its curator. The protocol imposes no policy on
/// them: [`MarketParams::validate`] only keeps them consistent and the
/// arithmetic in range. Holders and operators judge a market by its rules.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct MarketParams {
    /// Confirmations a Monero transaction needs.
    pub min_confirmations: u64,
    /// Premium over the XMR value paid to a user when an operator defaults (basis points).
    pub penalty_bps: u32,
    /// Extra premium paid by a removed vault liquidated at its removal deadline (basis points).
    pub removal_penalty_bps: u32,
    /// Share of a slashed vault's collateral paid to the reporter (basis points).
    pub reporter_reward_bps: u32,
    /// The curator's fee on each deposit, a share of its value (basis
    /// points), kept from the depositor's bond alongside the operator's fee.
    /// Operators' bonds must cover both.
    pub curator_fee_bps: u32,
    /// The first-loss stake the curator commits to, per unit of the market's
    /// supply, valued at the stake token's price (basis points). Below it the
    /// market takes no deposits.
    pub min_stake_bps: u32,
    /// The highest bond an operator may ask of depositors (basis points of
    /// the deposit's value). The operator's and curator's fees together are
    /// at most the bond.
    pub max_bond_bps: u32,
    /// Bond an operator locks when it asks to hand obligations over, as a
    /// share of their value (basis points), in its vault's token. It comes
    /// back once the handover is paid, or if it is withdrawn before anyone
    /// accepts; it compensates the accepting operator if the handover is
    /// accepted and never paid.
    pub handover_bond_bps: u32,
    /// Time a user has to pay a deposit. A payment can still be proven until
    /// the request is cancelled.
    pub deposit_period: Time,
    /// Extra time after a deposit's or a handover's payment deadline before
    /// anyone may cancel it, so a payment made just before the deadline can
    /// gather its confirmations and be proven. It should exceed the time
    /// `min_confirmations` take; the program does not check this.
    pub payment_grace: Time,
    /// Time an operator has to register a deposit's or handover's key image.
    pub key_image_period: Time,
    /// Time an operator has to pay a redemption.
    pub redemption_period: Time,
    /// Time an operator has to justify a reported spend.
    pub justification_period: Time,
    /// Time an old vault has to pay an accepted handover.
    pub handover_period: Time,
    /// Time an operator who leaves, or is removed, has to wind its vault
    /// down before anyone may liquidate it.
    pub removal_notice: Time,
    /// The oldest price accepted.
    pub max_price_age: Time,
    /// How far the market's attestation's tip may trail LEZ time before the chain
    /// counts as behind. While it is, no deadline that waits for Monero
    /// evidence is enforced, and once it catches up each such deadline is
    /// pushed back to `payment_grace` after that moment. It must exceed how
    /// far block timestamps normally trail the clock.
    pub max_chain_lag: Time,
    /// Time between flagging an under-collateralised vault and liquidating
    /// it, for its operator to add collateral and for the price to confirm
    /// the breach. Zero liquidates at once.
    pub liquidation_delay: Time,
    /// How many redemptions a vault must pay per `redemption_period`:
    /// redemptions beyond that queue up, each due
    /// `redemption_period / redemptions_per_period` after the one before.
    pub redemptions_per_period: u32,
    /// Delay before a curator's change takes effect, so holders and operators
    /// who disagree can leave first: it should exceed a redemption and its
    /// justification.
    pub timelock: Time,
    /// The highest Monero fee a spend of reserve outputs may pay.
    pub max_spend_fee: Piconero,
    /// The smallest deposit, redemption or handover.
    pub min_amount: Piconero,
    /// The most any one operator's vault may owe in this market, handovers
    /// it accepted included: the market's cap per operator, the same for
    /// every approved operator. A vault past it (after the curator lowered
    /// it) keeps what it owes but takes no deposit or handover. At least
    /// `min_amount`. The curator changes it through the timelock
    /// ([`crate::Change::SetParams`]).
    pub max_per_operator: Piconero,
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
            curator_fee_bps: 0,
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
            // Two redemptions and their justifications.
            removal_notice: 96 * hour,
            max_price_age: hour,
            // Monero blocks come every two minutes, and their timestamps may
            // trail by the median of the last 60 blocks.
            max_chain_lag: 2 * hour,
            liquidation_delay: hour,
            // A transaction pays at most 15 redemptions and its change is
            // locked for 10 blocks: about 1,000 a day from a single output.
            redemptions_per_period: 500,
            timelock: 72 * hour,
            // 0.01 XMR; typical fees are well under 0.001 XMR.
            max_spend_fee: 10_000_000_000,
            // 0.001 XMR.
            min_amount: 1_000_000_000,
            // 1,000 XMR.
            max_per_operator: 1_000_000_000_000_000,
        }
    }

    /// [`MarketParams::validate`], and consistency with the market's chain
    /// source: `min_confirmations` below its fork bound (deeper
    /// confirmations would protect against reorganisations it never
    /// follows), and every period over which the market may need Monero
    /// evidence (`deposit_period` plus `payment_grace`, `redemption_period`,
    /// `justification_period`, `handover_period`, `removal_notice`), plus
    /// [`EVIDENCE_MARGIN_BLOCKS`], within its header retention: evidence
    /// older than the retention can no longer be proven.
    pub fn validate_for(&self, source: &crate::ChainSource) -> Result<(), Error> {
        self.validate()?;
        if self.min_confirmations >= source.max_fork_depth {
            return Err(Error::ConfirmationsPastForkDepth);
        }
        let longest = [
            self.deposit_period.saturating_add(self.payment_grace),
            self.redemption_period,
            self.justification_period,
            self.handover_period,
            self.removal_notice,
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        let margin = EVIDENCE_MARGIN_BLOCKS.saturating_mul(source.block_time);
        if longest.saturating_add(margin) > source.retention_time() {
            return Err(Error::PeriodsOutlastEvidence);
        }
        Ok(())
    }

    /// Check the parameters are consistent and bounded, so that no deadline or
    /// payout computation can overflow. No policy: a curator may choose
    /// one confirmation or no timelock, and holders may avoid its market.
    pub fn validate(&self) -> Result<(), Error> {
        let periods = [
            self.deposit_period,
            self.payment_grace,
            self.key_image_period,
            self.redemption_period,
            self.justification_period,
            self.handover_period,
            self.removal_notice,
            self.max_price_age,
            self.timelock,
            self.max_chain_lag,
            self.liquidation_delay,
        ];
        let bounded =
            [self.penalty_bps, self.removal_penalty_bps, self.min_stake_bps, self.max_bond_bps, self.handover_bond_bps];
        let ok = bounded.iter().all(|&b| b <= MAX_RATIO_BPS)
            // A slashed vault pays the reporter from its collateral.
            && self.reporter_reward_bps <= 10_000
            // Both fees come out of the bond.
            && self.curator_fee_bps <= self.max_bond_bps
            // A zero amount would divide by zero when its fee is prorated.
            && self.min_amount >= 1
            // A cap no deposit could fit under is a mistake.
            && self.max_per_operator >= self.min_amount
            && self.redemptions_per_period >= 1
            && periods.iter().all(|&p| p <= MAX_PERIOD);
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
    /// The token: on LEZ, a token program token's definition account, or
    /// [`crate::NATIVE_TOKEN`] for LEZ's native token ([`CollateralSpec::asset`]).
    pub token: AccountId,
    /// Its price feed: an account holding a [`crate::PriceAccount`] of XMR in
    /// this token, read at every use of the price ([`crate::feed`]).
    pub feed: AccountId,
    /// The oracle program that owns `feed`: the market trusts this
    /// program's account, not a copy another program holds.
    pub feed_program: AccountId,
    /// Collateral value over obligations a vault needs to take deposits or
    /// withdraw (basis points).
    pub secure_ratio_bps: u32,
    /// Below this anyone may liquidate the vault (basis points).
    pub liquidation_ratio_bps: u32,
    /// The least collateral a vault must post to register, in this token's
    /// smallest unit. An operator that is not approved yet may not withdraw
    /// below it either, except by closing its vault. Zero asks for none.
    /// The curator changes it through the timelock
    /// ([`crate::Change::SetMinCollateral`]); a vault already registered is
    /// not held to a later change.
    #[serde(with = "crate::amount")]
    pub min_collateral: crate::Collateral,
}

impl CollateralSpec {
    /// What the token is: LEZ's native token or a token program token.
    pub fn asset(&self) -> crate::CollateralAsset {
        crate::CollateralAsset::of(&self.token)
    }

    /// Check the ratios are ordered and bounded.
    pub fn validate(&self) -> Result<(), Error> {
        if self.secure_ratio_bps >= self.liquidation_ratio_bps && self.secure_ratio_bps <= MAX_RATIO_BPS {
            Ok(())
        } else {
            Err(Error::InvalidParams)
        }
    }
}
