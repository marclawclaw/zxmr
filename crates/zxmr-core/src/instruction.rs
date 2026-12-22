//! The program's instructions: one per [`Bridge`] operation, and
//! [`Program`], the state they act on. Monero chain state comes from each
//! market's attestation ([`monero_lightclient::attestation`]), a separate program
//! whose state an instruction is given, read-only.
//!
//! This is the ABI a LEZ program would expose and a client would encode
//! (borsh, or JSON through serde). The program would keep a [`Program`] in its
//! state, read the caller and the time from the transaction, call
//! [`Program::execute`], and turn the returned [`crate::Effect`]s into token-program
//! calls.
//!
//! A [`Program`] can run with all its records at hand, or partially, with
//! only those an instruction needs loaded (see [`monero_lightclient::store`]): a
//! program that keeps each record in an account of its own runs the
//! instruction once off-chain to learn which records it touches, then
//! on-chain with exactly those.

use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use monero_lightclient::{
    attestation::Attestation,
    block::InclusionProof,
    key_image::KeyImageProof,
    keys::{Address, Network},
    message::MessageSignature,
    payment::OutputProof,
    store::{Misses, Partial, StoreError, StoredChange},
    tx::TxEvidence,
    Hash,
};
use serde::{Deserialize, Serialize};

use crate::{
    AccountId, AttestationChoice, Bridge, BridgeGlobals, ChainClock, ChainSource, Change, ChangeId, Collateral,
    CollateralIndex, CollateralSpec, Context, DepositTerms, Error, HandoverId, MarketId, MarketParams, Outcome,
    OutputClaim, Piconero, RequestId, SpendOutputUse, Time, VaultId,
};

/// One call into the program. Each variant names the [`Bridge`] operation of
/// the same name (in snake case) and carries its arguments; the caller and the
/// time come from the transaction.
#[allow(missing_docs)]
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Instruction {
    /// Open a market on Monero network `network`, trusting the attestation
    /// `attestation` names: its config must have the hash named, and follow
    /// that network. The choice is fixed for the market's life.
    OpenMarket {
        attestation: AttestationChoice,
        network: Network,
        params: MarketParams,
        collaterals: Vec<CollateralSpec>,
        stake_index: CollateralIndex,
        #[serde(with = "crate::amount")]
        stake: Collateral,
    },
    Propose {
        market: MarketId,
        change: Change,
    },
    CancelChange {
        market: MarketId,
        change: ChangeId,
    },
    Execute {
        market: MarketId,
        change: ChangeId,
    },
    RaiseMinStake {
        market: MarketId,
        min_stake_bps: u32,
    },
    AddStake {
        market: MarketId,
        #[serde(with = "crate::amount")]
        amount: Collateral,
    },
    RetireCollateral {
        market: MarketId,
        index: CollateralIndex,
    },
    RemoveOperator {
        market: MarketId,
        operator: AccountId,
    },

    RegisterVault {
        market: MarketId,
        collateral_index: CollateralIndex,
        reserve_address: Address,
        ownership: MessageSignature,
        #[serde(with = "crate::amount")]
        collateral: Collateral,
        terms: DepositTerms,
    },
    SetDepositTerms {
        vault: VaultId,
        terms: DepositTerms,
    },
    AddCollateral {
        vault: VaultId,
        #[serde(with = "crate::amount")]
        amount: Collateral,
    },
    WithdrawCollateral {
        vault: VaultId,
        #[serde(with = "crate::amount")]
        amount: Collateral,
    },
    SetAcceptingDeposits {
        vault: VaultId,
        accepting: bool,
    },
    Leave {
        vault: VaultId,
    },
    CloseVault {
        vault: VaultId,
    },
    ReleaseOutput {
        key_image: Hash,
    },
    RegisterSurplusOutput {
        vault: VaultId,
        tx: TxEvidence,
        inclusion: InclusionProof,
        output: OutputProof,
        key_image: Hash,
        key_image_proof: KeyImageProof,
    },

    RequestDeposit {
        vault: VaultId,
        amount: Piconero,
        terms: DepositTerms,
        curator_fee_bps: u32,
    },
    ProveDeposit {
        deposit: RequestId,
        tx: TxEvidence,
        inclusion: InclusionProof,
        output: OutputProof,
    },
    RegisterDepositKeyImage {
        deposit: RequestId,
        key_image: Hash,
        proof: KeyImageProof,
    },
    ClaimDepositDefault {
        deposit: RequestId,
    },
    CancelDeposit {
        deposit: RequestId,
    },

    RequestRedemption {
        vault: VaultId,
        amount: Piconero,
        address: Address,
    },
    ClaimRedemptionDefault {
        redemption: RequestId,
    },
    JustifySpend {
        vault: VaultId,
        tx: TxEvidence,
        inclusion: InclusionProof,
        claims: Vec<OutputClaim>,
    },
    /// The same, over several messages: open, claim each output, register
    /// each change key image, settle.
    OpenJustification {
        vault: VaultId,
        tx: TxEvidence,
        inclusion: InclusionProof,
    },
    ClaimSpendOutput {
        vault: VaultId,
        tx: TxEvidence,
        output: OutputProof,
        used_for: SpendOutputUse,
    },
    RegisterChangeKeyImage {
        vault: VaultId,
        tx_hash: Hash,
        index: u32,
        key_image: Hash,
        proof: KeyImageProof,
    },
    SettleJustification {
        vault: VaultId,
        tx_hash: Hash,
    },
    CancelJustification {
        vault: VaultId,
        tx_hash: Hash,
    },
    ReportSpend {
        vault: VaultId,
        tx: TxEvidence,
        inclusion: InclusionProof,
    },
    Slash {
        vault: VaultId,
        tx_hash: Hash,
    },

    RequestHandover {
        vault: VaultId,
        amount: Piconero,
    },
    AcceptHandover {
        handover: HandoverId,
        vault: VaultId,
    },
    CancelHandover {
        handover: HandoverId,
    },
    RegisterHandoverKeyImage {
        handover: HandoverId,
        key_image: Hash,
        proof: KeyImageProof,
    },
    SlashHandover {
        handover: HandoverId,
    },

    DrawStake {
        vault: VaultId,
    },
    FlagUndercollateralized {
        vault: VaultId,
    },
    LiquidateUndercollateralized {
        vault: VaultId,
    },
    LiquidateExited {
        vault: VaultId,
    },
    SettleExit {
        vault: VaultId,
    },
    RedeemLiquidated {
        vault: VaultId,
        amount: Piconero,
    },
    SweepLiquidated {
        vault: VaultId,
    },
    AnnounceSettlement {
        vault: VaultId,
    },
    // Appended last. NOTE the tags above did NOT all stay as they were in this change: it removed
    // `LowerCap` (tag 4), so every variant after `Execute` moved down by one, and `Market` and
    // `PendingChange` gained `params_version` and `approvals` changed. Instructions and state written
    // before it do not read after it: a devnet is deployed afresh. From here a variant is only ever
    // appended (`tests/instruction_tags.rs` fails when a tag moves).
    LowerMaxPerOperator {
        market: MarketId,
        max_per_operator: Piconero,
    },
}

/// What an instruction returned, besides its effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Returned {
    /// Nothing.
    Nothing,
    /// The id of what was created (a market, vault, request, change or handover).
    Id(u64),
    /// An amount: collateral paid, or piconero credited.
    Amount(u128),
}

impl From<()> for Returned {
    fn from(_: ()) -> Self {
        Returned::Nothing
    }
}

impl From<u64> for Returned {
    fn from(id: u64) -> Self {
        Returned::Id(id)
    }
}

impl From<u128> for Returned {
    fn from(amount: u128) -> Self {
        Returned::Amount(amount)
    }
}

/// The whole program state: the bridge, on a clock. Monero chain state comes
/// from the attestation of the market an instruction concerns, given to
/// [`Program::execute`].
#[derive(Clone, Debug, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Program {
    /// The bridge.
    pub bridge: Bridge,
    /// Time units per second of the deployment's clock (1000 for LEZ's
    /// millisecond clock), to compare Monero timestamps, in seconds, with it.
    pub second: Time,
    /// Whether changes are kept for [`Partial::changes`] until
    /// [`Program::settle`], rather than settled after each instruction.
    #[borsh(skip)]
    #[serde(skip)]
    tracking: bool,
}

/// The small part of a [`Program`], always at hand: everything but its
/// records.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct ProgramHead {
    /// The bridge's globals.
    pub bridge: BridgeGlobals,
    /// Time units per second.
    pub second: Time,
}

impl Program {
    /// A program with an empty bridge, on a clock that counts `second` units
    /// per second.
    pub fn new(second: Time) -> Self {
        Program { bridge: Bridge::new(), second, tracking: false }
    }

    /// A program holding only `head`, its records to be loaded with
    /// [`Partial::load`]. It keeps its changes for [`Partial::changes`].
    pub fn partial(head: ProgramHead) -> Self {
        Program { bridge: Bridge::partial(head.bridge), second: head.second, tracking: true }
    }

    /// Set the bridge's identity, which every market's messages commit to
    /// (see [`crate::market_domain`]): on LEZ, the program's account, set
    /// when the program starts.
    pub fn set_bridge_id(&mut self, id: Hash) {
        self.bridge.set_bridge_id(id);
    }

    /// Keep changes for [`Partial::changes`] until [`Program::settle`].
    pub fn track_changes(&mut self) {
        self.tracking = true;
    }

    /// The small part kept outside the records.
    pub fn head(&self) -> ProgramHead {
        ProgramHead { bridge: self.bridge.globals().clone(), second: self.second }
    }

    /// Every record, as stored keys and values: what a program starting
    /// from this state writes.
    pub fn records(&self) -> Vec<StoredChange> {
        let mut out = Vec::new();
        self.bridge.records(&mut out);
        out
    }

    /// Forget the changes so far.
    pub fn settle(&mut self) {
        self.bridge.fold();
        self.bridge.forget_changes();
    }

    /// The attestation program `instruction` may read
    /// ([`Bridge::attestation_for`]).
    pub fn attestation_for(&self, instruction: &Instruction) -> Option<AccountId> {
        self.bridge.attestation_for(instruction)
    }

    /// The attestation program the run consulted since the last settle
    /// ([`Bridge::consulted`]): a program must check that `attestation`, as
    /// given to [`Program::execute`], is that program's state.
    pub fn consulted(&self) -> Option<Hash> {
        self.bridge.consulted()
    }

    /// Run one instruction, with `attestation` the state of the attestation
    /// of the market it concerns, if it needs one: for evidence, for a
    /// deadline that waits for Monero evidence, or to open a market. A
    /// refused instruction changes nothing. Amounts returned as piconero (a
    /// deposit's credit) are widened to `u128`, and a flag's state as 1 or
    /// 0.
    ///
    /// The bridge checks the attestation's config is the market's, but
    /// cannot tell whose state it is: a program must check that it holds
    /// what [`Program::consulted`] names.
    pub fn execute(
        &mut self,
        ctx: &Context,
        instruction: Instruction,
        attestation: Option<&Attestation>,
    ) -> Result<Outcome<Returned>, Error> {
        self.run(ctx, instruction, attestation, crate::Checked::default(), false)
    }

    /// [`Program::execute`], taking the proof checks `checked` made away
    /// from the bridge in place of making them ([`Bridge::set_checked`]).
    /// The caller must have made them ([`crate::Checked::check`]).
    pub fn execute_checked(
        &mut self,
        ctx: &Context,
        instruction: Instruction,
        attestation: Option<&Attestation>,
        checked: crate::Checked,
    ) -> Result<Outcome<Returned>, Error> {
        self.run(ctx, instruction, attestation, checked, true)
    }

    /// Run `instruction` with `checked`, `proved` if it is proved off the
    /// root ([`Bridge::set_proved`]).
    fn run(
        &mut self,
        ctx: &Context,
        instruction: Instruction,
        attestation: Option<&Attestation>,
        checked: crate::Checked,
        proved: bool,
    ) -> Result<Outcome<Returned>, Error> {
        self.bridge.set_checked(checked);
        self.bridge.set_proved(proved);
        let outcome = self.execute_unchecked(ctx, instruction, attestation);
        self.bridge.set_checked(crate::Checked::default());
        self.bridge.set_proved(false);
        outcome
    }

    fn execute_unchecked(
        &mut self,
        ctx: &Context,
        instruction: Instruction,
        attestation: Option<&Attestation>,
    ) -> Result<Outcome<Returned>, Error> {
        let clock = attestation.map(|a| ChainClock {
            config: a.config_hash(),
            tip: a.chain().tip().timestamp.saturating_mul(self.second),
            stalls: a.stalls().clone(),
        });
        if attestation.is_some_and(|a| a.config().second != self.second) {
            return Err(Error::WrongAttestation);
        }
        self.bridge.set_clock(clock);
        let outcome = self.dispatch(ctx, instruction, attestation);
        self.bridge.set_clock(None);
        let outcome = outcome?;
        self.finish();
        Ok(outcome)
    }

    fn finish(&mut self) {
        self.bridge.fold();
        if !self.tracking {
            self.settle();
        }
    }

    fn dispatch(
        &mut self,
        ctx: &Context,
        instruction: Instruction,
        attestation: Option<&Attestation>,
    ) -> Result<Outcome<Returned>, Error> {
        use Instruction as I;
        let second = self.second;
        let b = &mut self.bridge;
        let chain = || attestation.ok_or(Error::AttestationMissing);
        fn out<T: Into<Returned>>(o: Outcome<T>) -> Outcome<Returned> {
            Outcome { value: o.value.into(), effects: o.effects }
        }
        Ok(match instruction {
            I::OpenMarket { attestation: choice, network, params, collaterals, stake_index, stake } => {
                let source = ChainSource::of(&choice, chain()?, second)?;
                if network != source.network {
                    return Err(Error::WrongNetwork);
                }
                b.consult(&source)?;
                out(b.open_market(ctx, source, params, collaterals, stake_index, stake)?)
            }
            I::Propose { market, change } => out(b.propose(ctx, market, change)?),
            I::CancelChange { market, change } => out(b.cancel_change(ctx, market, change)?),
            I::Execute { market, change } => out(b.execute(ctx, market, change)?),
            I::RaiseMinStake { market, min_stake_bps } => out(b.raise_min_stake(ctx, market, min_stake_bps)?),
            I::LowerMaxPerOperator { market, max_per_operator } => {
                out(b.lower_max_per_operator(ctx, market, max_per_operator)?)
            }
            I::AddStake { market, amount } => out(b.add_stake(ctx, market, amount)?),
            I::RetireCollateral { market, index } => out(b.retire_collateral(ctx, market, index)?),
            I::RemoveOperator { market, operator } => out(b.remove_operator(ctx, market, operator)?),

            I::RegisterVault { market, collateral_index, reserve_address, ownership, collateral, terms } => {
                out(b.register_vault(ctx, market, collateral_index, reserve_address, &ownership, collateral, terms)?)
            }
            I::SetDepositTerms { vault, terms } => out(b.set_deposit_terms(ctx, vault, terms)?),
            I::AddCollateral { vault, amount } => out(b.add_collateral(ctx, vault, amount)?),
            I::WithdrawCollateral { vault, amount } => out(b.withdraw_collateral(ctx, vault, amount)?),
            I::SetAcceptingDeposits { vault, accepting } => out(b.set_accepting_deposits(ctx, vault, accepting)?),
            I::Leave { vault } => out(b.leave(ctx, vault)?),
            I::CloseVault { vault } => out(b.close_vault(ctx, vault)?),
            I::ReleaseOutput { key_image } => out(b.release_output(ctx, &key_image)?),
            I::RegisterSurplusOutput { vault, tx, inclusion, output, key_image, key_image_proof } => out(b
                .register_surplus_output(
                    ctx,
                    vault,
                    chain()?,
                    &tx,
                    &inclusion,
                    &output,
                    &key_image,
                    &key_image_proof,
                )?),

            I::RequestDeposit { vault, amount, terms, curator_fee_bps } => {
                out(b.request_deposit(ctx, vault, amount, terms, curator_fee_bps)?)
            }
            I::ProveDeposit { deposit, tx, inclusion, output } => {
                let o = b.prove_deposit(ctx, deposit, chain()?, &tx, &inclusion, &output)?;
                Outcome { value: Returned::Amount(u128::from(o.value)), effects: o.effects }
            }
            I::RegisterDepositKeyImage { deposit, key_image, proof } => {
                out(b.register_deposit_key_image(ctx, deposit, &key_image, &proof)?)
            }
            I::ClaimDepositDefault { deposit } => out(b.claim_deposit_default(ctx, deposit)?),
            I::CancelDeposit { deposit } => out(b.cancel_deposit(ctx, deposit)?),

            I::RequestRedemption { vault, amount, address } => out(b.request_redemption(ctx, vault, amount, address)?),
            I::ClaimRedemptionDefault { redemption } => out(b.claim_redemption_default(ctx, redemption)?),
            I::JustifySpend { vault, tx, inclusion, claims } => {
                out(b.justify_spend(ctx, vault, chain()?, &tx, &inclusion, &claims)?)
            }
            I::OpenJustification { vault, tx, inclusion } => {
                out(b.open_justification(ctx, vault, chain()?, &tx, &inclusion)?)
            }
            I::ClaimSpendOutput { vault, tx, output, used_for } => {
                out(b.claim_spend_output(ctx, vault, &tx, &output, used_for)?)
            }
            I::RegisterChangeKeyImage { vault, tx_hash, index, key_image, proof } => {
                out(b.register_change_key_image(ctx, vault, &tx_hash, index, &key_image, &proof)?)
            }
            I::SettleJustification { vault, tx_hash } => out(b.settle_justification(ctx, vault, chain()?, &tx_hash)?),
            I::CancelJustification { vault, tx_hash } => out(b.cancel_justification(ctx, vault, &tx_hash)?),
            I::ReportSpend { vault, tx, inclusion } => out(b.report_spend(ctx, vault, chain()?, &tx, &inclusion)?),
            I::Slash { vault, tx_hash } => out(b.slash(ctx, vault, &tx_hash)?),

            I::RequestHandover { vault, amount } => out(b.request_handover(ctx, vault, amount)?),
            I::AcceptHandover { handover, vault } => out(b.accept_handover(ctx, handover, vault)?),
            I::CancelHandover { handover } => out(b.cancel_handover(ctx, handover)?),
            I::RegisterHandoverKeyImage { handover, key_image, proof } => {
                out(b.register_handover_key_image(ctx, handover, &key_image, &proof)?)
            }
            I::SlashHandover { handover } => out(b.slash_handover(ctx, handover)?),

            I::DrawStake { vault } => out(b.draw_stake(ctx, vault)?),
            I::FlagUndercollateralized { vault } => {
                let o = b.flag_undercollateralized(ctx, vault)?;
                Outcome { value: Returned::Amount(u128::from(o.value)), effects: o.effects }
            }
            I::LiquidateUndercollateralized { vault } => out(b.liquidate_undercollateralized(ctx, vault)?),
            I::LiquidateExited { vault } => out(b.liquidate_exited(ctx, vault)?),
            I::AnnounceSettlement { vault } => out(b.announce_settlement(ctx, vault)?),
            I::SettleExit { vault } => out(b.settle_exit(ctx, vault)?),
            I::RedeemLiquidated { vault, amount } => out(b.redeem_liquidated(ctx, vault, amount)?),
            I::SweepLiquidated { vault } => out(b.sweep_liquidated(ctx, vault)?),
        })
    }
}

impl Partial for Program {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        self.bridge.load(key, value)
    }

    fn misses(&self, out: &mut Misses) {
        self.bridge.misses(out);
    }

    fn make_strict(&mut self) {
        self.bridge.make_strict();
    }

    fn changes(&self, out: &mut Vec<StoredChange>) {
        self.bridge.changes(out);
    }
}

impl Bridge {
    /// The attestation program `instruction` may read: the one `OpenMarket`
    /// names, or that of the market the instruction concerns (through its
    /// vault, request or handover). `None` if it concerns no market, or one
    /// not found. A client gives that program's state to a dry run, which
    /// tells whether the instruction did read it ([`Bridge::consulted`]).
    pub fn attestation_for(&self, instruction: &Instruction) -> Option<AccountId> {
        use Instruction as I;
        let b = self;
        let of_vault = |v: VaultId| b.vault(v).map(|v| v.market);
        let market = match instruction {
            I::OpenMarket { attestation, .. } => return Some(attestation.program),
            I::ReleaseOutput { .. } => return None,
            I::Propose { market, .. }
            | I::CancelChange { market, .. }
            | I::Execute { market, .. }
            | I::RaiseMinStake { market, .. }
            | I::LowerMaxPerOperator { market, .. }
            | I::AddStake { market, .. }
            | I::RetireCollateral { market, .. }
            | I::RemoveOperator { market, .. }
            | I::RegisterVault { market, .. } => *market,
            I::SetDepositTerms { vault, .. }
            | I::AddCollateral { vault, .. }
            | I::WithdrawCollateral { vault, .. }
            | I::SetAcceptingDeposits { vault, .. }
            | I::Leave { vault, .. }
            | I::CloseVault { vault, .. }
            | I::RegisterSurplusOutput { vault, .. }
            | I::RequestDeposit { vault, .. }
            | I::RequestRedemption { vault, .. }
            | I::JustifySpend { vault, .. }
            | I::OpenJustification { vault, .. }
            | I::ClaimSpendOutput { vault, .. }
            | I::RegisterChangeKeyImage { vault, .. }
            | I::SettleJustification { vault, .. }
            | I::CancelJustification { vault, .. }
            | I::ReportSpend { vault, .. }
            | I::Slash { vault, .. }
            | I::RequestHandover { vault, .. }
            | I::AcceptHandover { vault, .. }
            | I::DrawStake { vault, .. }
            | I::FlagUndercollateralized { vault, .. }
            | I::LiquidateUndercollateralized { vault, .. }
            | I::LiquidateExited { vault, .. }
            | I::AnnounceSettlement { vault, .. }
            | I::SettleExit { vault, .. }
            | I::RedeemLiquidated { vault, .. }
            | I::SweepLiquidated { vault, .. } => of_vault(*vault)?,
            I::ProveDeposit { deposit, .. }
            | I::RegisterDepositKeyImage { deposit, .. }
            | I::ClaimDepositDefault { deposit, .. }
            | I::CancelDeposit { deposit, .. } => of_vault(b.deposit(*deposit)?.vault)?,
            I::ClaimRedemptionDefault { redemption, .. } => of_vault(b.redemption(*redemption)?.vault)?,
            I::CancelHandover { handover, .. }
            | I::RegisterHandoverKeyImage { handover, .. }
            | I::SlashHandover { handover, .. } => of_vault(b.handover(*handover)?.from)?,
        };
        b.market(market).map(|m| m.source.program)
    }
}
