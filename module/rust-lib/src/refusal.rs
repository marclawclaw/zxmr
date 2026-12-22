//! What the program's refusals say, in plain words. The program answers with an [`zxmr_core::Error`]; the person
//! reads a sentence: what stopped it, and what to do or wait for. The match has no wildcard, so a refusal
//! the program gains has to be given its words here before the module builds.

use zxmr_core::Error;

/// The sentence for a refusal of `instruction`: the same as [`plain`], except where one refusal means something
/// particular to it.
pub fn plain_for(instruction: &zxmr_core::Instruction, e: &Error) -> String {
    match (instruction, e) {
        (zxmr_core::Instruction::ProveDeposit { .. }, Error::Unauthorized) => {
            "A payment of less than the deposit requested can only be proven by the depositor's own account: choose \
             it as the account you act as in Use, or pay the whole amount."
                .to_owned()
        }
        _ => plain(e),
    }
}

/// The sentence for a refusal of the program.
pub fn plain(e: &Error) -> String {
    use Error::*;
    let s = match e {
        Monero(m) => {
            let m = format!("{m:?}");
            return if m == "BadPaymentProof" {
                "The payment proof is not accepted: a deposit or surplus proof must be the payer's (made with the \
                 transaction key of the one who sent), not the receiver's."
                    .to_owned()
            } else {
                format!("The Monero evidence is not accepted ({m}).")
            };
        }
        Unauthorized => "This account may not do this: it is not the one this action is for.",
        InvalidParams => "The values given do not go together.",
        UnknownVault => "There is no such vault.",
        UnknownRequest => "There is no such request.",
        UnknownChallenge => "There is no such challenge.",
        VaultNotActive => "The vault is liquidated or closed.",
        VaultNotLiquidated => "This needs a liquidated vault, and the vault is not.",
        NotAcceptingDeposits => "The vault takes no deposits now.",
        SubaddressReserve => "A reserve address must be a standard address, not a subaddress.",
        DuplicateReserveKey => "Another vault's reserve already uses this key.",
        AmountTooSmall => "The amount is below the minimum.",
        InsufficientCollateral => "The vault's collateral does not cover what it owes at the ratio the market asks.",
        NoPrice => "No price has been posted yet.",
        StalePrice => {
            "The price is too old, or was observed too early for this: post a new price, then try again. A settlement \
             needs a price observed more than 30 blocks' time (about an hour) after it was announced."
        }
        WrongStatus => "This is not in the state this action needs.",
        DeadlineNotPassed => {
            "Not yet: a deadline has not passed. After a liquidation nothing is paid out until the time in which a \
             theft from the vault's reserve can still be reported has ended; the page shows when that is."
        }
        NotEnoughConfirmations => "The Monero transaction has too few confirmations yet.",
        OutputAlreadyCounted => "This output was already counted.",
        ZeroAmount => "The output pays nothing.",
        KeyImageAlreadyRegistered => "This key image is already registered.",
        SpendsRegisteredOutput => "The transaction spends a registered output of a reserve, so its outputs are not deposits.",
        ExceedsIssued => "The vault has not issued that much, less what is set aside for handovers it accepted.",
        NoRegisteredInputs => "The transaction spends no registered output of this vault's reserve.",
        InputOfOtherVault => "The transaction spends a registered output of another vault's reserve.",
        InputNotLive => "The transaction spends a registered output that is not live.",
        OutputsNotCovered => "Each output of the spend must be claimed exactly once, and some are not.",
        DuplicateClaim => "An output or request is claimed twice.",
        FeeTooHigh => "The spend's fee is above what the bridge allows.",
        WrongVault => "This request or handover belongs to another vault.",
        WrongAmount => "The output does not pay exactly what the redemption or handover is owed.",
        KeyImageSpent => "This key image was spent by a transaction proven as a deposit.",
        ReserveAddress => "A redemption cannot be paid to a vault's own reserve address.",
        UnknownOutput => "There is no such registered output.",
        AlreadyJustified => "This transaction was already justified.",
        AlreadyReported => "This spend was already reported.",
        OpenChallenge => "A report against the vault's reserve is open: it has to be settled first.",
        NotUndercollateralized => "The vault is not under-collateralised.",
        ObligationsOutstanding => "The vault still owes zXMR.",
        WouldUnderback => {
            "Not allowed: a late payment of a redemption that defaulted may take only the XMR that default left \
             over, and that XMR was already released (by the operator, or by an earlier late payment). The fees of \
             earlier payments do not count."
        }
        InvalidTerms => "The deposit terms are invalid: the fee is above the bond, or the bond is above what the market allows.",
        TermsChanged => "The vault's deposit terms, or the curator's fee, changed since you accepted them: read them again.",
        UnknownMarket => "There is no such market.",
        UnknownCollateral => "The market has no such collateral.",
        DuplicateCollateral => "The market already accepts this token.",
        CollateralRetired => "The curator retired this collateral.",
        StakeCollateral => "The market's stake token cannot be retired.",
        UnknownChange => "There is no such pending change.",
        TimelockNotPassed => "The change's waiting time has not passed.",
        StaleParams => "The market's parameters changed after this change was proposed, so it would undo the newer value. Cancel it and propose it again if you still want it.",
        NotApproved => "The operator is not approved in this market.",
        BelowMinimumCollateral => "The collateral is below the market's minimum for this token.",
        AlreadyHasVault => "This account already has a vault in the market that is not finished.",
        OverCap => "This would take the vault past the most one operator may back in this market.",
        InsufficientStake => "The market's first-loss stake would not cover what it has issued.",
        VaultExiting => "The vault is winding down: this is not allowed any more.",
        UnknownHandover => "There is no such handover.",
        SlashPending => "A handover paid to this vault is past its key-image deadline: it is to be slashed, not liquidated.",
        ChainBehind => "The Monero attestation is behind LEZ's time by more than it may be: no deadline that waits for Monero runs until it catches up.",
        NotFlagged => "The vault was not flagged under its liquidation ratio, or the flag lapsed: flag it first.",
        BreachNotConfirmed => "No price has been posted since the vault was flagged: post one to confirm the breach.",
        Overflow => "An amount is too large.",
        WrongAttestation => "This is not the market's Monero attestation.",
        WrongNetwork => "The chain view or market follows another Monero network.",
        BlockUnknown => "A block this relies on is neither on the main chain nor known to be orphaned: it cannot be decided on this evidence.",
        ConfirmationsPastForkDepth => "The number of confirmations asked is not below how deep the source can fork.",
        PeriodsOutlastEvidence => "A period of this market outlasts the headers the attestation keeps.",
        ChainLagUnderWindow => "The chain lag of this market is not above the attestation's challenge window.",
        PeriodUnderEvidence => {
            "A redemption's period or a payment's grace is shorter than the Monero evidence takes: the confirmations, \
             the chain lag allowed and a proof."
        }
        TimelockUnderExit => "The market timelock is shorter than a redemption and its justification.",
        RemovalNoticeUnderExit => "The removal notice is shorter than a redemption and its justification.",
        JustificationOpen => "A justification of this transaction is in progress: go on with it, or cancel it.",
        NoJustificationOpen => "No justification of this transaction is in progress.",
        KeyImageMissing => "A change output's key image is not registered yet: register it first.",
        AttestationMissing => "This needs the market's Monero attestation, and none was given.",
        MixedAttestations => "This would rely on two different attestation programs.",
        UncheckedPow => "The attestation does not check proof of work, and this bridge is not built for a devnet.",
        OverExposure => "The zXMR this attestation backs would pass the market's exposure cap.",
        WrongFeed => "The price feed's account is not XMR priced in the collateral's token.",
        TooManyChanges => {
            "The market already has as many changes waiting as it may (16, and none expires). Wait for one to \
             be executed, or cancel one."
        }
    };
    s.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_a_sentence_not_a_debug_name() {
        for e in [
            Error::DeadlineNotPassed,
            Error::StalePrice,
            Error::TooManyChanges,
            Error::WouldUnderback,
            Error::OpenChallenge,
        ] {
            let t = plain(&e);
            assert!(t.ends_with('.') && t.contains(' ') && !t.contains(&format!("{e:?}")), "{t}");
        }
        assert!(plain(&Error::DeadlineNotPassed).contains("nothing is paid out until"));
        assert!(plain(&Error::StalePrice).contains("30 blocks"));
        assert!(plain(&Error::TooManyChanges).contains("16"));
        // A late payment may take only what its default left over; earlier fees do not count.
        assert!(plain(&Error::WouldUnderback).contains("only the XMR that default left over"));
        // Another instruction's refusal is the general one.
        let cancel = zxmr_core::Instruction::CancelDeposit { deposit: 1 };
        assert_eq!(plain_for(&cancel, &Error::Unauthorized), plain(&Error::Unauthorized));
        assert!(plain(&Error::Monero(monero_lightclient::Error::BadPaymentProof)).contains("must be the payer's"));
    }
}
