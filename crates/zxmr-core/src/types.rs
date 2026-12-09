use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use zxmr_monero::{keys::Address, Hash};

/// A LEZ account.
pub type AccountId = [u8; 32];
/// A vault's identifier.
pub type VaultId = u64;
/// A deposit or redemption request's identifier.
pub type RequestId = u64;
/// An amount of XMR or zXMR, in piconero.
pub type Piconero = u64;
/// An amount of the collateral asset, in its smallest unit.
pub type Collateral = u128;
/// LEZ time, in the unit the deployment chooses. [`crate::Params::with_defaults`]
/// takes the number of units per second (1000 for LEZ's millisecond clock).
pub type Time = u64;

/// Who calls an operation, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    /// The calling account.
    pub caller: AccountId,
    /// The current time.
    pub now: Time,
}

/// A token movement the surrounding program must perform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum Effect {
    /// Mint zXMR to an account.
    MintZxmr {
        /// The recipient.
        to: AccountId,
        /// The amount.
        amount: Piconero,
    },
    /// Burn zXMR from an account (which must hold it).
    BurnZxmr {
        /// The holder.
        from: AccountId,
        /// The amount.
        amount: Piconero,
    },
    /// Move collateral from an account into the bridge.
    LockCollateral {
        /// The payer.
        from: AccountId,
        /// The amount.
        amount: Collateral,
    },
    /// Move collateral out of the bridge to an account.
    PayCollateral {
        /// The recipient.
        to: AccountId,
        /// The amount.
        amount: Collateral,
    },
}

/// The result of an operation: a value and the effects to execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome<T> {
    /// The operation's result.
    pub value: T,
    /// The token movements to execute, in order.
    pub effects: Vec<Effect>,
}

/// The price of XMR in collateral.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Price {
    /// Collateral units per 1 XMR (10^12 piconero).
    pub collateral_per_xmr: u128,
    /// When the oracle set it.
    pub updated_at: Time,
}

/// Why a vault was liquidated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum LiquidationReason {
    /// An unjustified spend of a registered key image, in this transaction.
    Theft {
        /// The spending transaction.
        tx_hash: Hash,
    },
    /// Collateral fell below the liquidation ratio.
    Undercollateralized,
}

/// A liquidated vault's frozen exchange rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Liquidation {
    /// Why.
    pub reason: LiquidationReason,
    /// Collateral left at liquidation.
    pub collateral: Collateral,
    /// Obligations at liquidation: issued, to be issued and to be redeemed.
    pub obligations: u128,
    /// After an under-collateralised liquidation, the most paid per XMR (in
    /// collateral units): the price at liquidation plus the penalty. The rest
    /// goes back to the operator. A slashed vault has no cap.
    pub cap_per_xmr: Option<u128>,
}

/// A vault's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum VaultStatus {
    /// Operating.
    Active,
    /// Liquidated: every obligation is settled from collateral at a fixed rate.
    Liquidated(Liquidation),
}

/// A vault.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Vault {
    /// Its identifier.
    pub id: VaultId,
    /// The operator's LEZ account.
    pub operator: AccountId,
    /// The Monero standard address of the vault's reserve.
    pub reserve_address: Address,
    /// Collateral held for this vault.
    pub collateral: Collateral,
    /// zXMR minted against this vault and not yet redeemed.
    pub issued: Piconero,
    /// Requested and pending deposits.
    pub to_be_issued: Piconero,
    /// zXMR burned for redemptions not yet paid.
    pub to_be_redeemed: Piconero,
    /// XMR in the vault's reserve: its registered, unspent outputs.
    pub held: Piconero,
    /// Whether the vault takes new deposits.
    pub accepting_deposits: bool,
    /// The bond and fee new deposits pay.
    pub terms: DepositTerms,
    /// Spend reports awaiting justification.
    pub open_challenges: u32,
    /// Active or liquidated.
    pub status: VaultStatus,
}

impl Vault {
    /// Everything the collateral backs.
    pub fn obligations(&self) -> u128 {
        u128::from(self.issued) + u128::from(self.to_be_issued) + u128::from(self.to_be_redeemed)
    }

    /// The liquidation, if the vault is liquidated.
    pub fn liquidation(&self) -> Option<&Liquidation> {
        match &self.status {
            VaultStatus::Liquidated(l) => Some(l),
            VaultStatus::Active => None,
        }
    }
}

/// An output proven to pay a vault's reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct ReserveOutput {
    /// The transaction.
    pub tx_hash: Hash,
    /// The output's index.
    pub index: u32,
    /// Its one-time key.
    pub one_time_key: Hash,
    /// Its amount.
    pub amount: Piconero,
}

/// A vault's terms for new deposits, set by its operator.
///
/// The depositor locks a bond of `bond_bps` of the deposit's value. Once the
/// payment is proven, the bond less the operator's fee comes back; the fee,
/// `fee_bps` of the value, goes to the operator when the zXMR is minted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct DepositTerms {
    /// The bond, as a share of the deposit's value (basis points).
    pub bond_bps: u32,
    /// The operator's fee, as a share of the deposit's value (basis points),
    /// taken from the bond: at most `bond_bps`.
    pub fee_bps: u32,
}

/// Where a deposit stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum DepositStatus {
    /// Capacity requested; waiting for the user to prove the payment.
    AwaitingPayment {
        /// After this, anyone may cancel the request.
        deadline: Time,
    },
    /// Payment proven; waiting for the operator to register the key image.
    AwaitingKeyImage {
        /// After this, the user may claim collateral instead.
        deadline: Time,
        /// The output that paid the reserve.
        output: ReserveOutput,
        /// The zXMR to mint: the payment, capped at the request.
        credit: Piconero,
        /// The operator's fee, kept from the bond until the zXMR is minted.
        fee: Collateral,
    },
    /// zXMR minted.
    Minted {
        /// The registered key image.
        key_image: Hash,
        /// The amount minted.
        credit: Piconero,
        /// The fee paid to the operator.
        fee: Collateral,
    },
    /// The operator did not register the key image; the user was paid collateral.
    Defaulted {
        /// Collateral paid.
        paid: Collateral,
    },
    /// The request expired unpaid.
    Cancelled,
}

/// A deposit request.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Deposit {
    /// Its identifier.
    pub id: RequestId,
    /// The depositor, who receives the zXMR.
    pub user: AccountId,
    /// The vault.
    pub vault: VaultId,
    /// The capacity requested.
    pub requested: Piconero,
    /// Collateral the depositor locked against griefing: returned, less the
    /// fee, when the payment is proven; paid to the operator if the request is
    /// cancelled.
    pub bond: Collateral,
    /// The operator's fee for the whole requested amount, under the vault's
    /// terms when the deposit was requested. An underpayment pays it in
    /// proportion.
    pub fee: Collateral,
    /// Its state.
    pub status: DepositStatus,
}

/// Where a redemption stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum RedemptionStatus {
    /// zXMR burned; waiting for the operator to pay.
    Pending {
        /// After this, the user may claim collateral instead.
        deadline: Time,
    },
    /// Paid by this output.
    Paid {
        /// The paying transaction.
        tx_hash: Hash,
        /// The output's index.
        index: u32,
    },
    /// Not paid in time; the user was paid collateral. A late payment can
    /// still be shown (so that the spend carrying it is justified), but changes
    /// nothing.
    Defaulted {
        /// Collateral paid.
        paid: Collateral,
    },
}

/// A redemption request.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Redemption {
    /// Its identifier.
    pub id: RequestId,
    /// The redeemer, who receives collateral on default.
    pub user: AccountId,
    /// The vault that must pay.
    pub vault: VaultId,
    /// The XMR owed.
    pub amount: Piconero,
    /// Where to pay it.
    pub address: Address,
    /// Its state.
    pub status: RedemptionStatus,
}

/// Whether a registered output is still in the reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum OutputStatus {
    /// Unspent, as far as the bridge knows.
    Live,
    /// Spent by a justified transaction.
    Spent {
        /// The spending transaction.
        tx_hash: Hash,
    },
    /// Released by the operator as surplus; no longer watched.
    Released,
}

/// An output whose key image the bridge watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct RegisteredOutput {
    /// The vault holding it.
    pub vault: VaultId,
    /// Its one-time key.
    pub one_time_key: Hash,
    /// Its amount.
    pub amount: Piconero,
    /// Its state.
    pub status: OutputStatus,
}

/// A reported spend of registered key images.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Challenge {
    /// The vault whose reserve outputs were spent.
    pub vault: VaultId,
    /// The spending transaction.
    pub tx_hash: Hash,
    /// Who reported it (rewarded if the vault is slashed).
    pub reporter: AccountId,
    /// The operator must justify the spend by then.
    pub deadline: Time,
    /// Open, justified or slashed.
    pub status: ChallengeStatus,
}

/// A challenge's outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum ChallengeStatus {
    /// Awaiting justification.
    Open,
    /// The operator justified the spend.
    Justified,
    /// The deadline passed; the vault was slashed.
    Slashed,
}
