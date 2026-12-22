use core::fmt;

/// Why an operation was refused. A refused operation changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The Monero evidence failed a check.
    Monero(monero_lightclient::Error),
    /// The caller may not perform this operation.
    Unauthorized,
    /// The parameters are inconsistent.
    InvalidParams,
    /// No such vault.
    UnknownVault,
    /// No such request.
    UnknownRequest,
    /// No such challenge.
    UnknownChallenge,
    /// The vault is liquidated or closed.
    VaultNotActive,
    /// This needs a liquidated vault.
    VaultNotLiquidated,
    /// The vault does not take deposits.
    NotAcceptingDeposits,
    /// A reserve address must be a standard address.
    SubaddressReserve,
    /// Another vault's reserve uses this spend key.
    DuplicateReserveKey,
    /// The amount is below the minimum.
    AmountTooSmall,
    /// The vault's collateral does not cover the obligations at the required ratio.
    InsufficientCollateral,
    /// No price has been set.
    NoPrice,
    /// The price is older than allowed.
    StalePrice,
    /// The request is not in the state this operation needs.
    WrongStatus,
    /// The deadline has not passed.
    DeadlineNotPassed,
    /// The transaction has too few confirmations.
    NotEnoughConfirmations,
    /// This output was already counted.
    OutputAlreadyCounted,
    /// The output pays nothing.
    ZeroAmount,
    /// This key image is already registered.
    KeyImageAlreadyRegistered,
    /// The transaction spends a registered output, so its outputs are not deposits.
    SpendsRegisteredOutput,
    /// The vault has not issued that much, less what is set aside for
    /// accepted handovers.
    ExceedsIssued,
    /// The transaction spends no registered output of this vault's reserve.
    NoRegisteredInputs,
    /// The transaction spends a registered output of another vault's reserve.
    InputOfOtherVault,
    /// The transaction spends a registered output that is not live.
    InputNotLive,
    /// The spend's outputs are not each claimed exactly once.
    OutputsNotCovered,
    /// An output or request is claimed twice.
    DuplicateClaim,
    /// The spend's fee is above the bound.
    FeeTooHigh,
    /// The request or handover belongs to another vault, or a vault would
    /// hand over to itself.
    WrongVault,
    /// The output does not pay exactly what the redemption or handover is owed.
    WrongAmount,
    /// This key image was spent by a transaction proven as a deposit.
    KeyImageSpent,
    /// A redemption may not be paid to a vault's reserve address.
    ReserveAddress,
    /// No such registered output.
    UnknownOutput,
    /// The transaction was already justified.
    AlreadyJustified,
    /// The spend was already reported.
    AlreadyReported,
    /// The vault has a spend report open.
    OpenChallenge,
    /// The vault is not under-collateralised.
    NotUndercollateralized,
    /// The vault still has obligations.
    ObligationsOutstanding,
    /// Releasing this output would leave the reserve holding less than the vault owes.
    WouldUnderback,
    /// Deposit terms with a fee above the bond, or a bond above `max_bond_bps`.
    InvalidTerms,
    /// The vault's deposit terms, or the market's curator fee, are not the
    /// ones the depositor accepted.
    TermsChanged,
    /// No such market.
    UnknownMarket,
    /// The market has no such collateral token.
    UnknownCollateral,
    /// The market already accepts this token.
    DuplicateCollateral,
    /// The curator retired this collateral token.
    CollateralRetired,
    /// The stake's token cannot be retired.
    StakeCollateral,
    /// No such pending change.
    UnknownChange,
    /// The change's timelock has not passed.
    TimelockNotPassed,
    /// The operator is not approved in the market.
    NotApproved,
    /// The collateral is below the market's minimum for its token: a vault
    /// registers with at least that, and an operator not approved yet may
    /// not withdraw below it (it closes the vault instead).
    BelowMinimumCollateral,
    /// The operator already has a vault in the market that is not finished
    /// (closed, or liquidated and swept).
    AlreadyHasVault,
    /// This would take the vault past the market's cap per operator
    /// ([`crate::MarketParams::max_per_operator`]).
    OverCap,
    /// The market's first-loss stake would not cover its supply.
    InsufficientStake,
    /// The vault is winding down.
    VaultExiting,
    /// No such handover.
    UnknownHandover,
    /// A handover paid to the vault is past its key image deadline: slash it
    /// rather than liquidate it.
    SlashPending,
    /// The market's attestation trails LEZ time by more than `max_chain_lag`: no
    /// deadline that waits for Monero evidence runs until it catches up.
    ChainBehind,
    /// The vault was not flagged under its liquidation ratio, or its flag
    /// has lapsed: flag it first.
    NotFlagged,
    /// No price has been set since the vault was flagged.
    BreachNotConfirmed,
    /// An amount overflowed.
    Overflow,
    /// The chain view is not the market's attestation: another config.
    WrongAttestation,
    /// The chain view or market follows another Monero network.
    WrongNetwork,
    /// A spend's justified block is neither on the main chain nor known to
    /// be orphaned: it cannot be undone on this evidence.
    BlockUnknown,
    /// `min_confirmations` is not below the source's fork bound.
    ConfirmationsPastForkDepth,
    /// A period that needs Monero evidence, with its margin, outlasts the
    /// source's header retention.
    PeriodsOutlastEvidence,
    /// A justification of this transaction is in progress: go on with it,
    /// or cancel it.
    JustificationOpen,
    /// No justification of this transaction is in progress.
    NoJustificationOpen,
    /// A change output's key image is not registered yet.
    KeyImageMissing,
    /// The instruction needs the market's attestation state (its chain, or
    /// its clock for a deadline), and none was given.
    AttestationMissing,
    /// The instruction would rely on two attestation programs.
    MixedAttestations,
    /// The attestation does not check proofs of work, and this bridge is not
    /// built for a devnet (its `devnet` feature).
    UncheckedPow,
    /// The zXMR backed by the market's attestation would pass the market's
    /// exposure cap.
    OverExposure,
    /// The price feed's account is not XMR priced in the collateral's
    /// token (its base or quote asset differs).
    WrongFeed,
    /// The market has as many changes pending as it may
    /// ([`crate::MAX_PENDING_CHANGES`]).
    TooManyChanges,
    /// `max_chain_lag` is under the attestation's challenge window plus a
    /// relay allowance: its tip would always count as behind.
    ChainLagUnderWindow,
    /// `redemption_period` or `payment_grace` is shorter than the evidence
    /// delay: the confirmations, the allowed chain lag and a proof.
    PeriodUnderEvidence,
    /// `timelock` is shorter than a redemption and its justification: a
    /// holder could not leave before a change applied.
    TimelockUnderExit,
    /// `removal_notice` is shorter than a redemption and its justification.
    RemovalNoticeUnderExit,
    /// A proposed replacement of the parameters was made before they last
    /// changed (another replacement was executed, or the curator raised the
    /// stake minimum or lowered the cap per operator at once): it would undo
    /// a newer value. Cancel it and propose again.
    StaleParams,
}

impl From<monero_lightclient::Error> for Error {
    fn from(e: monero_lightclient::Error) -> Self {
        Error::Monero(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for Error {}
