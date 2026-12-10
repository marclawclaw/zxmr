//! The program's instructions: one per [`Bridge`] operation, plus header
//! submission for the light client, and [`Program`], the state they act on.
//!
//! This is the ABI a LEZ program would expose and a client would encode
//! (borsh, or JSON through serde). The program would keep a [`Program`] in its
//! state, read the caller and the time from the transaction, call
//! [`Program::execute`], and turn the returned [`Effect`]s into token-program
//! calls.
//!
//! A [`Program`] can run with all its records at hand, or partially, with
//! only those an instruction needs loaded (see [`zxmr_monero::store`]): a
//! program that keeps each record in an account of its own runs the
//! instruction once off-chain to learn which records it touches, then
//! on-chain with exactly those.

use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use zxmr_monero::{
    block::InclusionProof,
    chain::{ChainHead, HeaderChain, PowVerifier},
    key_image::KeyImageProof,
    keys::{Address, Network},
    message::MessageSignature,
    payment::OutputProof,
    store::{Misses, Partial, StoreError, StoredChange},
    tx::TxEvidence,
    Hash,
};

use crate::{
    AccountId, Bridge, BridgeGlobals, ChainSource, Change, ChangeId, Collateral, CollateralIndex, CollateralSpec,
    Context, DepositTerms, Effect, Error, HandoverId, MarketId, MarketParams, Outcome, OutputClaim, Piconero,
    RequestId, SpendOutputUse, Time, VaultId,
};

/// One call into the program. Each variant names the [`Bridge`] operation of
/// the same name (in snake case) and carries its arguments; the caller and the
/// time come from the transaction.
#[allow(missing_docs)]
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Instruction {
    /// Add a Monero block header to the light client (anyone).
    SubmitHeader {
        header: Vec<u8>,
        tx_root: Hash,
        tx_count: u64,
    },
    /// Delete blocks of forks that start deeper than the light client's fork
    /// bound (anyone). Returns how many were deleted.
    PruneFork {
        blocks: Vec<Hash>,
    },

    /// Open a market on Monero network `network`, trusting the program's
    /// light client: it must follow that network.
    OpenMarket {
        network: Network,
        params: MarketParams,
        collaterals: Vec<CollateralSpec>,
        stake_index: CollateralIndex,
        #[serde(with = "crate::amount")]
        stake: Collateral,
    },
    SetPrice {
        market: MarketId,
        index: CollateralIndex,
        #[serde(with = "crate::amount")]
        collateral_per_xmr: u128,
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
    LowerCap {
        market: MarketId,
        operator: AccountId,
        cap: Piconero,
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
    /// The hash of a submitted block.
    Block(Hash),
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

/// The whole program state: the bridge and the Monero light client it checks
/// evidence against.
#[derive(Clone, Debug, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Program {
    /// The bridge.
    pub bridge: Bridge,
    /// The light client.
    pub chain: HeaderChain,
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
    /// The light client's tip.
    pub chain: ChainHead,
    /// The bridge's globals.
    pub bridge: BridgeGlobals,
    /// Time units per second.
    pub second: Time,
}

impl Program {
    /// A program with an empty bridge, following the chain from `chain`'s
    /// checkpoint, on a clock that counts `second` units per second.
    pub fn new(chain: HeaderChain, second: Time) -> Self {
        Program { bridge: Bridge::new(), chain, second, tracking: false }
    }

    /// A program holding only `head`, its records to be loaded with
    /// [`Partial::load`]. It keeps its changes for [`Partial::changes`].
    pub fn partial(head: ProgramHead) -> Self {
        Program {
            bridge: Bridge::partial(head.bridge),
            chain: HeaderChain::partial(head.chain),
            second: head.second,
            tracking: true,
        }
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
        ProgramHead { chain: self.chain.head(), bridge: self.bridge.globals().clone(), second: self.second }
    }

    /// Every record, as stored keys and values: what a program starting
    /// from this state writes.
    pub fn records(&self) -> Vec<StoredChange> {
        let mut out = self.chain.records();
        self.bridge.records(&mut out);
        out
    }

    /// Forget the changes so far.
    pub fn settle(&mut self) {
        self.bridge.fold();
        self.bridge.forget_changes();
        self.chain.settle();
    }

    /// The light client's tip timestamp, in time units.
    pub fn tip_time(&self) -> Time {
        self.chain.tip().timestamp.saturating_mul(self.second)
    }

    /// Run one instruction. A refused instruction changes nothing. Amounts
    /// returned as piconero (a deposit's credit) are widened to `u128`, and
    /// a flag's state as 1 or 0. The light client's tip time goes into
    /// [`Context::monero_tip`], replacing whatever the caller put there.
    pub fn execute(
        &mut self,
        ctx: &Context,
        instruction: Instruction,
        pow: &impl PowVerifier,
    ) -> Result<Outcome<Returned>, Error> {
        use Instruction as I;
        let before = self.tip_time();
        let ctx = &Context { monero_tip: Some(before), ..*ctx };
        if let I::SubmitHeader { header, tx_root, tx_count } = instruction {
            // Monero's future-time limit, against LEZ time.
            let now = ctx.now / self.second.max(1);
            let hash = self.chain.submit_header_at(&header, &tx_root, tx_count, pow, now)?;
            let after = self.tip_time();
            self.bridge.chain_advanced(ctx.now, before, after);
            self.finish();
            return Ok(Outcome { value: Returned::Block(hash), effects: Vec::<Effect>::new() });
        }
        if let I::PruneFork { blocks } = instruction {
            let pruned = self.chain.prune_fork(&blocks)?;
            self.finish();
            return Ok(Outcome { value: Returned::Amount(u128::from(pruned)), effects: Vec::<Effect>::new() });
        }
        let outcome = self.dispatch(ctx, instruction)?;
        self.finish();
        Ok(outcome)
    }

    fn finish(&mut self) {
        self.bridge.fold();
        if !self.tracking {
            self.settle();
        }
    }

    fn dispatch(&mut self, ctx: &Context, instruction: Instruction) -> Result<Outcome<Returned>, Error> {
        use Instruction as I;
        let source = ChainSource::of(&self.chain, self.second);
        let b = &mut self.bridge;
        let chain = &self.chain;
        fn out<T: Into<Returned>>(o: Outcome<T>) -> Outcome<Returned> {
            Outcome { value: o.value.into(), effects: o.effects }
        }
        Ok(match instruction {
            I::SubmitHeader { .. } | I::PruneFork { .. } => unreachable!("handled above"),
            I::OpenMarket { network, params, collaterals, stake_index, stake } => {
                if network != source.network {
                    return Err(Error::WrongNetwork);
                }
                out(b.open_market(ctx, source, params, collaterals, stake_index, stake)?)
            }
            I::SetPrice { market, index, collateral_per_xmr } => {
                out(b.set_price(ctx, market, index, collateral_per_xmr)?)
            }
            I::Propose { market, change } => out(b.propose(ctx, market, change)?),
            I::CancelChange { market, change } => out(b.cancel_change(ctx, market, change)?),
            I::Execute { market, change } => out(b.execute(ctx, market, change)?),
            I::LowerCap { market, operator, cap } => out(b.lower_cap(ctx, market, operator, cap)?),
            I::RaiseMinStake { market, min_stake_bps } => out(b.raise_min_stake(ctx, market, min_stake_bps)?),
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
            I::RegisterSurplusOutput { vault, tx, inclusion, output, key_image, key_image_proof } => out(
                b.register_surplus_output(ctx, vault, chain, &tx, &inclusion, &output, &key_image, &key_image_proof)?
            ),

            I::RequestDeposit { vault, amount, terms, curator_fee_bps } => {
                out(b.request_deposit(ctx, vault, amount, terms, curator_fee_bps)?)
            }
            I::ProveDeposit { deposit, tx, inclusion, output } => {
                let o = b.prove_deposit(ctx, deposit, chain, &tx, &inclusion, &output)?;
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
                out(b.justify_spend(ctx, vault, chain, &tx, &inclusion, &claims)?)
            }
            I::OpenJustification { vault, tx, inclusion } => {
                out(b.open_justification(ctx, vault, chain, &tx, &inclusion)?)
            }
            I::ClaimSpendOutput { vault, tx, output, used_for } => {
                out(b.claim_spend_output(ctx, vault, &tx, &output, used_for)?)
            }
            I::RegisterChangeKeyImage { vault, tx_hash, index, key_image, proof } => {
                out(b.register_change_key_image(ctx, vault, &tx_hash, index, &key_image, &proof)?)
            }
            I::SettleJustification { vault, tx_hash } => out(b.settle_justification(ctx, vault, chain, &tx_hash)?),
            I::CancelJustification { vault, tx_hash } => out(b.cancel_justification(ctx, vault, &tx_hash)?),
            I::ReportSpend { vault, tx, inclusion } => out(b.report_spend(ctx, vault, chain, &tx, &inclusion)?),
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
            I::SettleExit { vault } => out(b.settle_exit(ctx, vault)?),
            I::RedeemLiquidated { vault, amount } => out(b.redeem_liquidated(ctx, vault, amount)?),
            I::SweepLiquidated { vault } => out(b.sweep_liquidated(ctx, vault)?),
        })
    }
}

impl Partial for Program {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        match key.first() {
            Some(t) if *t < 0x10 => self.chain.load(key, value),
            _ => self.bridge.load(key, value),
        }
    }

    fn misses(&self, out: &mut Misses) {
        self.chain.misses(out);
        self.bridge.misses(out);
    }

    fn make_strict(&mut self) {
        self.chain.make_strict();
        self.bridge.make_strict();
    }

    fn changes(&self, out: &mut Vec<StoredChange>) {
        self.chain.changes(out);
        self.bridge.changes(out);
    }
}
