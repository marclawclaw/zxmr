use alloc::{collections::BTreeSet, vec::Vec};

use borsh::{BorshDeserialize, BorshSerialize};
use monero_lightclient::{
    block::InclusionProof,
    chain::{BlockStatus, ChainView},
    key_image::KeyImageProof,
    payment::OutputProof,
    tx::TxEvidence,
    wide::mul_div,
    Hash,
};
use serde::{Deserialize, Serialize};

use crate::{
    market::pay, state::done, Bridge, Challenge, ChallengeStatus, Collateral, Context, Error, HandoverId,
    HandoverStatus, LiquidationReason, Outcome, OutputStatus, Piconero, RedemptionStatus, RegisteredOutput, RequestId,
    ReserveOutput, Time, VaultId, VaultStatus,
};

/// What an output of a spend from a vault's reserve was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum OutputUse {
    /// It pays this redemption.
    Redemption(RequestId),
    /// It pays an accepted handover into the accepting vault's reserve,
    /// exactly its amount.
    Handover(HandoverId),
    /// It returns change to the reserve; its key image is registered now.
    Change {
        /// The change output's key image.
        key_image: Hash,
        /// Its proof.
        proof: KeyImageProof,
    },
}

/// One output of a spend, with the proof of where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct OutputClaim {
    /// The payment proof for the output, made for [`spend_message`].
    pub output: OutputProof,
    /// What it was for.
    pub used_for: OutputUse,
}

/// What an output of a spend being justified over several calls is for (see
/// [`Bridge::claim_spend_output`]): an [`OutputUse`] whose change key image
/// is registered in a call of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum SpendOutputUse {
    /// It pays this redemption.
    Redemption(RequestId),
    /// It pays this accepted handover.
    Handover(HandoverId),
    /// It returns change to the reserve.
    Change,
}

/// What a proven output of a justification in progress is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum ProvenUse {
    /// It pays this redemption.
    Redemption(RequestId),
    /// It pays this handover into the reserve of `to`, the vault that
    /// had accepted it.
    Handover {
        /// The handover.
        id: HandoverId,
        /// The accepting vault the proof paid.
        to: VaultId,
    },
    /// It returns change to the reserve, with its key image once registered.
    Change {
        /// The key image, once registered.
        key_image: Option<Hash>,
    },
}

/// An output of a spend whose payment proof was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct ProvenOutput {
    /// Its index in the transaction.
    pub index: u32,
    /// Its one-time key.
    pub one_time_key: Hash,
    /// Its amount.
    pub amount: Piconero,
    /// What it is for.
    pub used_for: ProvenUse,
}

/// A justification in progress (see [`Bridge::open_justification`]): what the
/// transaction showed, and the outputs proven so far.
#[derive(Clone, Debug, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct PendingJustification {
    /// The block the transaction is in.
    pub block: Hash,
    /// How many outputs it has.
    pub outputs: u32,
    /// Its fee.
    pub fee: Piconero,
    /// Every key image it spends.
    pub inputs: Vec<Hash>,
    /// The outputs proven so far.
    pub proven: Vec<ProvenOutput>,
}

/// What the payment proofs of a spend from `vault`'s reserve commit to, in a
/// market of domain `domain` ([`crate::Market::domain`]).
pub fn spend_message(domain: &Hash, vault: VaultId, tx_hash: &Hash) -> Hash {
    let mut data = [0u8; 72];
    data[..32].copy_from_slice(domain);
    data[32..40].copy_from_slice(&vault.to_le_bytes());
    data[40..].copy_from_slice(tx_hash);
    monero_lightclient::payment::message(b"zXMR spend", &data)
}

/// The effect of a justified spend, computed before anything changes.
struct SpendPlan {
    tx_hash: Hash,
    /// The block the transaction is in.
    block: Hash,
    spent: Vec<Hash>,
    /// `(redemption, output index)`, for redemptions still pending.
    paid: Vec<(RequestId, u32)>,
    /// Defaulted redemptions it pays late.
    late: Vec<RequestId>,
    left_over: Piconero,
    change: Vec<(Hash, RegisteredOutput)>,
    counted: Vec<Hash>,
    held: Piconero,
    to_be_redeemed: Piconero,
    /// `(handover, output, whether the obligations move)`, for accepted
    /// handovers this spend pays.
    handed: Vec<(HandoverId, ReserveOutput, bool)>,
    /// What those handovers move off the vault.
    handed_amount: Piconero,
    /// What they all set aside on the vault.
    released: Piconero,
    /// Every key image the transaction spends.
    inputs: Vec<Hash>,
    /// The market's attestation id.
    attestation: Hash,
}

impl Bridge {
    /// Show where a reserve transaction's outputs went (operator only): the
    /// redemption proof, and the justification of a spend of registered key
    /// images, all in one call. [`Bridge::open_justification`] does the same
    /// over several calls, one output at a time, for a program whose calls
    /// are bounded.
    ///
    /// If the transaction spends live registered outputs of `vault`, it is
    /// legitimate only if every output is claimed, each either paying a
    /// redemption of this vault exactly what it is owed, paying a handover the
    /// vault asked for into the accepting vault's reserve, or returning change
    /// to the reserve with its key image registered, and the fee is within
    /// `max_spend_fee`. A paid handover moves its obligations to the accepting
    /// vault, and the griefing bond comes back. Then the spent outputs are marked spent and a report of
    /// the spend is closed. Paying exactly keeps the reserve's value from
    /// leaving through a redemption the operator opened for itself.
    ///
    /// A transaction that spends no live registered output (the operator
    /// paying from elsewhere) may claim redemption and handover outputs only,
    /// and need not claim every output. Released outputs count as unregistered.
    ///
    /// A redemption that has already defaulted may still be claimed, which
    /// changes nothing for it but lets a late payment justify its spend. All of
    /// a transaction's claims go in one call: a spend is justified once per
    /// vault. A justification still counts after a report's deadline, until
    /// the vault is slashed.
    pub fn justify_spend(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
        claims: &[OutputClaim],
    ) -> Result<Outcome<()>, Error> {
        let v = self.vault_ref(vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        let (parsed, at) = self.spend_evidence(v, chain, tx, inclusion)?;
        if self.justified.contains_key(&(vault, parsed.hash)) {
            return Err(Error::AlreadyJustified);
        }
        if self.justifying.contains_key(&(vault, parsed.hash)) {
            return Err(Error::JustificationOpen);
        }
        // The checks that need no proof first.
        let (spent, _) = self.live_inputs(vault, v, &parsed.key_images)?;
        let spends = !spent.is_empty();
        if claims.is_empty() || (spends && claims.len() != parsed.outputs.len()) {
            return Err(Error::OutputsNotCovered);
        }
        let mut proven = Vec::with_capacity(claims.len());
        let (mut indices, mut requests) = (BTreeSet::new(), BTreeSet::new());
        for claim in claims {
            let request = match claim.used_for {
                OutputUse::Redemption(id) | OutputUse::Handover(id) => Some(id),
                OutputUse::Change { .. } => None,
            };
            if !indices.insert(claim.output.index) || request.is_some_and(|id| !requests.insert(id)) {
                return Err(Error::DuplicateClaim);
            }
            let used_for = match claim.used_for {
                OutputUse::Redemption(id) => SpendOutputUse::Redemption(id),
                OutputUse::Handover(id) => SpendOutputUse::Handover(id),
                OutputUse::Change { .. } if !spends => return Err(Error::NoRegisteredInputs),
                OutputUse::Change { .. } => SpendOutputUse::Change,
            };
            let mut p = self.prove_spend_output(vault, v, &parsed, &claim.output, used_for)?;
            if let (OutputUse::Change { key_image, proof }, ProvenUse::Change { key_image: k }) =
                (claim.used_for, &mut p.used_for)
            {
                self.check_key_image(v, &p.one_time_key, &key_image, &proof)?;
                *k = Some(key_image);
            }
            proven.push(p);
        }
        let pending = PendingJustification {
            block: at.block_hash,
            outputs: u32::try_from(parsed.outputs.len()).map_err(|_| Error::Overflow)?,
            fee: parsed.fee,
            inputs: parsed.key_images.clone(),
            proven,
        };
        let plan = self.plan_spend(vault, parsed.hash, &pending)?;
        let effects = self.apply_spend(vault, plan, ctx.now);
        Ok(Outcome { value: (), effects })
    }

    /// Start justifying a reserve transaction of `vault` over several calls
    /// (operator only): the transaction and its inclusion, checked as in
    /// [`Bridge::justify_spend`]. Then [`Bridge::claim_spend_output`] proves
    /// each output's use, one per call, [`Bridge::register_change_key_image`]
    /// registers each change output's key image, and
    /// [`Bridge::settle_justification`] applies the whole, as `justify_spend`
    /// would have. A justification in progress answers no report: only once
    /// settled does it close one, within the report's `justification_period`
    /// as ever.
    pub fn open_justification(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
    ) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        let (parsed, at) = self.spend_evidence(v, chain, tx, inclusion)?;
        let key = (vault, parsed.hash);
        if self.justified.contains_key(&key) {
            return Err(Error::AlreadyJustified);
        }
        if self.justifying.contains_key(&key) {
            return Err(Error::JustificationOpen);
        }
        let pending = PendingJustification {
            block: at.block_hash,
            outputs: u32::try_from(parsed.outputs.len()).map_err(|_| Error::Overflow)?,
            fee: parsed.fee,
            inputs: parsed.key_images.clone(),
            proven: Vec::new(),
        };
        self.justifying.insert(key, pending);
        Ok(done(()))
    }

    /// Prove what one output of a transaction being justified was for
    /// (operator only): the payment proof for `output`, made for
    /// [`spend_message`], checked as in [`Bridge::justify_spend`]. `tx` is the
    /// transaction [`Bridge::open_justification`] opened, given again.
    pub fn claim_spend_output(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        tx: &TxEvidence,
        output: &OutputProof,
        used_for: SpendOutputUse,
    ) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        let parsed = tx.parse()?;
        let key = (vault, parsed.hash);
        let pending = self.justifying.get(&key).ok_or(Error::NoJustificationOpen)?;
        if pending.proven.iter().any(|p| p.index == output.index) {
            return Err(Error::DuplicateClaim);
        }
        let proven = self.prove_spend_output(vault, v, &parsed, output, used_for)?;
        self.justifying.get_mut(&key).expect("checked").proven.push(proven);
        Ok(done(()))
    }

    /// Register the key image of change output `index` of a transaction being
    /// justified (anyone may submit it, but only the operator can produce the
    /// proof), as a deposit's is registered.
    pub fn register_change_key_image(
        &mut self,
        _ctx: &Context,
        vault: VaultId,
        tx_hash: &Hash,
        index: u32,
        key_image: &Hash,
        proof: &KeyImageProof,
    ) -> Result<Outcome<()>, Error> {
        let v = self.vault_ref(vault)?;
        let key = (vault, *tx_hash);
        let pending = self.justifying.get(&key).ok_or(Error::NoJustificationOpen)?;
        let at = pending.proven.iter().position(|p| p.index == index).ok_or(Error::UnknownOutput)?;
        let p = &pending.proven[at];
        if !matches!(p.used_for, ProvenUse::Change { key_image: None }) {
            return Err(Error::WrongStatus);
        }
        if pending.proven.iter().any(|q| q.used_for == ProvenUse::Change { key_image: Some(*key_image) }) {
            return Err(Error::DuplicateClaim);
        }
        self.check_key_image(v, &p.one_time_key, key_image, proof)?;
        self.justifying.get_mut(&key).expect("checked").proven[at].used_for =
            ProvenUse::Change { key_image: Some(*key_image) };
        Ok(done(()))
    }

    /// Apply a justification opened with [`Bridge::open_justification`] once
    /// its outputs are claimed and its change key images registered
    /// (operator only): the same checks against the current state, and the
    /// same effects, as [`Bridge::justify_spend`]. Its block must still be on
    /// the main chain.
    pub fn settle_justification(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        chain: &impl ChainView,
        tx_hash: &Hash,
    ) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        self.check_source(v, chain)?;
        let key = (vault, *tx_hash);
        let pending = self.justifying.get(&key).ok_or(Error::NoJustificationOpen)?;
        if !chain.is_on_main_chain(&pending.block) {
            return Err(Error::Monero(monero_lightclient::Error::NotInMainChain));
        }
        let plan = self.plan_spend(vault, *tx_hash, pending)?;
        self.justifying.remove(&key);
        let effects = self.apply_spend(vault, plan, ctx.now);
        Ok(Outcome { value: (), effects })
    }

    /// Drop a justification in progress (operator only), to start again.
    pub fn cancel_justification(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        tx_hash: &Hash,
    ) -> Result<Outcome<()>, Error> {
        self.operated(ctx, vault)?;
        self.justifying.remove(&(vault, *tx_hash)).ok_or(Error::NoJustificationOpen)?;
        Ok(done(()))
    }

    /// A justification of `vault`'s in progress.
    pub fn pending_justification(&self, vault: VaultId, tx_hash: &Hash) -> Option<&PendingJustification> {
        self.justifying.get(&(vault, *tx_hash))
    }

    /// The transaction, placed in the main chain of `v`'s market's source, if
    /// its outputs are spendable at once.
    fn spend_evidence(
        &self,
        v: &crate::Vault,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
    ) -> Result<(monero_lightclient::tx::Tx, monero_lightclient::chain::Inclusion), Error> {
        let (parsed, at) = self.confirmed_tx(chain, v, tx, inclusion)?;
        // Its outputs would not be spendable at once.
        if parsed.timelocked {
            return Err(Error::Monero(monero_lightclient::Error::Timelocked));
        }
        Ok((parsed, at))
    }

    /// Which of `inputs` are live registered outputs of `vault`, and what
    /// the vault holds without them.
    fn live_inputs(&self, vault: VaultId, v: &crate::Vault, inputs: &[Hash]) -> Result<(Vec<Hash>, Piconero), Error> {
        let mut spent = Vec::new();
        let mut held = v.held;
        for ki in inputs {
            match self.outputs.get(ki) {
                Some(out) if out.status == OutputStatus::Live => {
                    if out.vault != vault {
                        return Err(Error::InputOfOtherVault);
                    }
                    held = held.checked_sub(out.amount).ok_or(Error::Overflow)?;
                    spent.push(*ki);
                }
                // A spent output cannot be spent again; a released one is no longer watched.
                Some(out) if matches!(out.status, OutputStatus::Spent { .. }) => return Err(Error::InputNotLive),
                _ => {}
            }
        }
        Ok((spent, held))
    }

    /// Check one output's payment proof for `used_for`: the cryptography,
    /// and what does not change (whose request it is, where and how much it
    /// pays).
    fn prove_spend_output(
        &self,
        vault: VaultId,
        v: &crate::Vault,
        tx: &monero_lightclient::tx::Tx,
        output: &OutputProof,
        used_for: SpendOutputUse,
    ) -> Result<ProvenOutput, Error> {
        let message = spend_message(&self.domain_of(v), vault, &tx.hash);
        let (out, used_for) = match used_for {
            SpendOutputUse::Redemption(id) => {
                let r = self.redemptions.get(&id).ok_or(Error::UnknownRequest)?;
                if r.vault != vault {
                    return Err(Error::WrongVault);
                }
                let out = self.payment_to(tx, output, &r.address, &message)?;
                if out.amount != r.amount {
                    return Err(Error::WrongAmount);
                }
                (out, ProvenUse::Redemption(id))
            }
            SpendOutputUse::Handover(id) => {
                let h = self.handovers.get(&id).ok_or(Error::UnknownHandover)?;
                if h.from != vault {
                    return Err(Error::WrongVault);
                }
                let HandoverStatus::Accepted { to, .. } = h.status else {
                    return Err(Error::WrongStatus);
                };
                let dest = self.vault_ref(to)?;
                let out = self.payment_to(tx, output, &dest.reserve_address, &message)?;
                if out.amount != h.amount {
                    return Err(Error::WrongAmount);
                }
                (out, ProvenUse::Handover { id, to })
            }
            SpendOutputUse::Change => {
                let out = self.payment_to(tx, output, &v.reserve_address, &message)?;
                (out, ProvenUse::Change { key_image: None })
            }
        };
        Ok(ProvenOutput { index: out.index, one_time_key: out.one_time_key, amount: out.amount, used_for })
    }

    /// What applying `pending`, a justification of `tx_hash` with its outputs
    /// proven, does to the current state, or why it may not.
    fn plan_spend(&self, vault: VaultId, tx_hash: Hash, pending: &PendingJustification) -> Result<SpendPlan, Error> {
        let v = self.vault_ref(vault)?;
        let params = self.params_of(v)?;
        if self.justified.contains_key(&(vault, tx_hash)) {
            return Err(Error::AlreadyJustified);
        }
        let attestation = self.attestation_of(v);
        let (spent, mut held) = self.live_inputs(vault, v, &pending.inputs)?;
        let spends = !spent.is_empty();
        let claims = &pending.proven;
        if claims.is_empty() || (spends && claims.len() != pending.outputs as usize) {
            return Err(Error::OutputsNotCovered);
        }
        if spends && pending.fee > params.max_spend_fee {
            return Err(Error::FeeTooHigh);
        }

        let mut indices = BTreeSet::new();
        let mut requests = BTreeSet::new();
        let mut images = BTreeSet::new();
        let mut paid = Vec::new();
        let mut late = Vec::new();
        let mut change = Vec::new();
        let mut counted = Vec::new();
        let mut to_be_redeemed = v.to_be_redeemed;
        let mut handed = Vec::new();
        let mut handed_amount: Piconero = 0;
        let mut released: Piconero = 0;
        for claim in claims {
            if !indices.insert(claim.index) {
                return Err(Error::DuplicateClaim);
            }
            match claim.used_for {
                ProvenUse::Redemption(id) => {
                    let r = self.redemptions.get(&id).ok_or(Error::UnknownRequest)?;
                    if !requests.insert(id) {
                        return Err(Error::DuplicateClaim);
                    }
                    match r.status {
                        RedemptionStatus::Pending { .. } => {
                            to_be_redeemed = to_be_redeemed.checked_sub(r.amount).ok_or(Error::Overflow)?;
                            paid.push((id, claim.index));
                        }
                        RedemptionStatus::Defaulted { .. } => late.push(id),
                        RedemptionStatus::Paid { .. } | RedemptionStatus::LateSettled { .. } => {
                            return Err(Error::WrongStatus)
                        }
                    }
                }
                ProvenUse::Handover { id, to } => {
                    let h = self.handovers.get(&id).ok_or(Error::UnknownHandover)?;
                    if !requests.insert(id) {
                        return Err(Error::DuplicateClaim);
                    }
                    // Still accepted by the vault the proof paid.
                    if !matches!(h.status, HandoverStatus::Accepted { to: t, .. } if t == to) {
                        return Err(Error::WrongStatus);
                    }
                    // The obligations follow the XMR. A liquidated acceptor
                    // counted them in its liquidation; a liquidated payer
                    // stops counting them.
                    let moves = self.vault_ref(to)?.status == VaultStatus::Active;
                    handed_amount = handed_amount.checked_add(h.amount).ok_or(Error::Overflow)?;
                    released = released.checked_add(h.amount).ok_or(Error::Overflow)?;
                    let output = ReserveOutput {
                        tx_hash,
                        index: claim.index,
                        one_time_key: claim.one_time_key,
                        amount: claim.amount,
                    };
                    handed.push((id, output, moves));
                }
                ProvenUse::Change { key_image } => {
                    if !spends {
                        return Err(Error::NoRegisteredInputs);
                    }
                    let key_image = key_image.ok_or(Error::KeyImageMissing)?;
                    if !images.insert(key_image) {
                        return Err(Error::DuplicateClaim);
                    }
                    self.key_image_free(v, &key_image)?;
                    held = held.checked_add(claim.amount).ok_or(Error::Overflow)?;
                    change.push((
                        key_image,
                        RegisteredOutput {
                            vault,
                            one_time_key: claim.one_time_key,
                            amount: claim.amount,
                            status: OutputStatus::Live,
                        },
                    ));
                }
            }
            if self.counted_output_keys.contains(&(attestation, claim.one_time_key)) {
                return Err(Error::OutputAlreadyCounted);
            }
            counted.push(claim.one_time_key);
        }
        // A late payment is owed by nobody any more: it may take only the XMR
        // defaults left over. Otherwise an operator could release that XMR
        // and then take as much again out of the reserve.
        let late_amount = if spends {
            late.iter().try_fold(0u64, |t, id| t.checked_add(self.redemptions[id].amount)).ok_or(Error::Overflow)?
        } else {
            0
        };
        let left_over = v.left_over.checked_sub(late_amount).ok_or(Error::WouldUnderback)?;
        Ok(SpendPlan {
            tx_hash,
            block: pending.block,
            spent,
            paid,
            late,
            left_over,
            change,
            counted,
            held,
            to_be_redeemed,
            handed,
            handed_amount,
            inputs: pending.inputs.clone(),
            released,
            attestation,
        })
    }

    fn apply_spend(&mut self, vault: VaultId, plan: SpendPlan, now: Time) -> Vec<crate::Effect> {
        let (tx_hash, block) = (plan.tx_hash, plan.block);
        let record = crate::state::Justification {
            spent: plan.spent.clone(),
            paid: plan.paid.iter().map(|&(id, _)| id).collect(),
            late: plan.late.clone(),
        };
        for ki in plan.spent {
            self.outputs.get_mut(&ki).expect("planned").status = OutputStatus::Spent { tx_hash, block };
        }
        for (id, index) in plan.paid {
            self.redemptions.get_mut(&id).expect("planned").status = RedemptionStatus::Paid { tx_hash, index };
        }
        for id in plan.late {
            let r = self.redemptions.get_mut(&id).expect("planned");
            if let RedemptionStatus::Defaulted { paid } = r.status {
                r.status = RedemptionStatus::LateSettled { paid };
            }
        }
        self.outputs.extend(plan.change);
        let attestation = plan.attestation;
        self.counted_output_keys.add_all(plan.counted.into_iter().map(|k| (attestation, k)));
        self.spent_key_images.add_all(plan.inputs.into_iter().map(|ki| (attestation, ki)));
        self.justified.insert((vault, tx_hash), record);
        let mut effects = Vec::new();
        let (market, operator, token) = {
            let v = &self.vaults[&vault];
            (v.market, v.operator, self.token_of(v).expect("vault's token"))
        };
        for (id, output, moves) in plan.handed {
            let h = self.handovers[&id];
            let HandoverStatus::Accepted { to, .. } = h.status else { unreachable!("planned") };
            let period = self.params_of(&self.vaults[&to]).expect("market").key_image_period;
            let dest = self.vaults.get_mut(&to).expect("planned");
            dest.to_be_received -= h.amount;
            dest.issued += h.amount;
            let status = if moves {
                HandoverStatus::Paid { to, output, deadline: now.saturating_add(period) }
            } else {
                HandoverStatus::Stranded { to, output }
            };
            self.take_bond(token, h.bond);
            effects.extend(pay(market, token, operator, h.bond));
            self.handovers.get_mut(&id).expect("planned").status = status;
        }
        let v = self.vaults.get_mut(&vault).expect("planned");
        v.held = plan.held;
        v.left_over = plan.left_over;
        v.to_be_redeemed = plan.to_be_redeemed;
        v.issued -= plan.handed_amount;
        v.handing_over -= plan.released;
        if let VaultStatus::Liquidated(l) = &mut v.status {
            l.obligations -= u128::from(plan.handed_amount);
        }
        if let Some(ch) = self.challenges.get_mut(&(vault, tx_hash)) {
            if ch.status == ChallengeStatus::Open {
                ch.status = ChallengeStatus::Justified;
                v.open_challenges -= 1;
                if let VaultStatus::Liquidated(l) = &mut v.status {
                    l.quiet_since = now;
                }
            }
        }
        effects
    }

    /// Report a confirmed transaction that spends a live registered output of
    /// `vault` and has not been justified (anyone may report). The operator
    /// then has `justification_period` to justify it. A transaction spending
    /// several vaults' reserve outputs is reported once per vault.
    ///
    /// It may also spend an output whose justified spend a reorganisation
    /// took off the main chain: the operator spent it again, differently.
    /// That justification is then undone: the outputs it spent are live
    /// again, and the redemptions it paid are pending again (due
    /// `redemption_period` from now), so the new spend must pay them to be
    /// justified. Handovers it paid stay paid: the accepting vault answers
    /// for what it never received, up to its collateral.
    ///
    /// A vault liquidated at a capped rate (under-collateralised, past its
    /// exit deadline, or settled) may still be reported for a while
    /// ([`Bridge::reports_open`]), for a spend of a live output only: its
    /// operator leaves the reserve alone until then, except to pay what the
    /// vault owes.
    pub fn report_spend(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
    ) -> Result<Outcome<()>, Error> {
        let v = self.vault_ref(vault)?;
        let liquidated = match &v.status {
            VaultStatus::Active => false,
            // Nothing is paid out while reports are open; a caller whose time
            // trails the one of the first payout must not report after it.
            VaultStatus::Liquidated(l)
                if v.collateral == l.collateral
                    && l.stake_left == l.stake_drawn
                    && self.reports_open(v, l, ctx.now)? =>
            {
                true
            }
            _ => return Err(Error::VaultNotActive),
        };
        let params = self.params_of(v)?;
        let (parsed, _) = self.confirmed_tx(chain, v, tx, inclusion)?;
        let attestation = self.attestation_of(v);
        let deadline = ctx.now.saturating_add(params.justification_period);
        let key = (vault, parsed.hash);
        if self.justified.contains_key(&key) {
            return Err(Error::AlreadyJustified);
        }
        if self.challenges.contains_key(&key) {
            return Err(Error::AlreadyReported);
        }
        let mut live = false;
        let mut orphaned = BTreeSet::new();
        for ki in &parsed.key_images {
            match self.outputs.get(ki) {
                Some(o) if o.vault == vault && o.status == OutputStatus::Live => live = true,
                // What a liquidated vault owes is frozen: nothing is undone.
                Some(o) if o.vault == vault && !liquidated => {
                    if let OutputStatus::Spent { tx_hash, block } = o.status {
                        if tx_hash != parsed.hash {
                            // Undone only on proof its block was orphaned;
                            // a block forgotten proves nothing.
                            match chain.block_status(&block) {
                                BlockStatus::Orphaned => {
                                    orphaned.insert(tx_hash);
                                }
                                BlockStatus::Unknown => return Err(Error::BlockUnknown),
                                BlockStatus::Main => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !live && orphaned.is_empty() {
            return Err(Error::NoRegisteredInputs);
        }
        let redemption_deadline = ctx.now.saturating_add(params.redemption_period);
        for j in orphaned {
            self.undo_justification(vault, &j, redemption_deadline);
        }
        self.spent_key_images.add_all(parsed.key_images.iter().map(|ki| (attestation, *ki)));
        self.challenges.insert(
            key,
            Challenge { vault, tx_hash: parsed.hash, reporter: ctx.caller, deadline, status: ChallengeStatus::Open },
        );
        self.vaults.get_mut(&vault).expect("checked").open_challenges += 1;
        Ok(done(()))
    }

    /// The spend was not justified in time: forfeit the vault's collateral
    /// (anyone may call; not while the market's attestation is behind, see
    /// `max_chain_lag`). Whoever reported the spend, not the caller, gets
    /// `reporter_reward_bps` of it; the rest settles the vault's obligations
    /// pro rata. Returns the reward.
    ///
    /// A vault liquidated since the report (under-collateralised, or winding
    /// down) is slashed all the same: its liquidation becomes a theft
    /// liquidation, with no cap on the rate.
    pub fn slash(&mut self, ctx: &Context, vault: VaultId, tx_hash: &Hash) -> Result<Outcome<u128>, Error> {
        let key = (vault, *tx_hash);
        let ch = *self.challenges.get(&key).ok_or(Error::UnknownChallenge)?;
        if ch.status != ChallengeStatus::Open {
            return Err(Error::WrongStatus);
        }
        let v = self.vault_ref(vault)?;
        let converts = match &v.status {
            VaultStatus::Active => false,
            VaultStatus::Liquidated(l) if !l.swept && l.cap_per_xmr.is_some() => true,
            _ => return Err(Error::VaultNotActive),
        };
        self.check_deadline(ctx, v, ch.deadline)?;
        self.challenges.get_mut(&key).expect("checked").status = ChallengeStatus::Slashed;
        self.vaults.get_mut(&vault).expect("checked").open_challenges -= 1;
        let reason = LiquidationReason::Theft { tx_hash: *tx_hash };
        let (reward, effects) = if converts {
            self.convert_to_theft(vault, reason, ch.reporter, ctx.now)
        } else {
            self.forfeit(vault, reason, ch.reporter, ctx.now)
        };
        Ok(Outcome { value: reward, effects })
    }

    /// Undo `vault`'s justification of `tx_hash`, whose block left the main
    /// chain: the outputs it spent are live again and the redemptions it paid
    /// are pending again, due by `deadline`.
    fn undo_justification(&mut self, vault: VaultId, tx_hash: &Hash, deadline: Time) {
        let record = self.justified.remove(&(vault, *tx_hash)).unwrap_or_default();
        let mut back: Piconero = 0;
        for ki in &record.spent {
            if let Some(o) = self.outputs.get_mut(ki) {
                if o.vault == vault && matches!(o.status, OutputStatus::Spent { tx_hash: t, .. } if t == *tx_hash) {
                    o.status = OutputStatus::Live;
                    back = back.saturating_add(o.amount);
                }
            }
        }
        let mut owed: Piconero = 0;
        for id in &record.paid {
            if let Some(r) = self.redemptions.get_mut(id) {
                if r.vault == vault && matches!(r.status, RedemptionStatus::Paid { tx_hash: t, .. } if t == *tx_hash) {
                    r.status = RedemptionStatus::Pending { deadline };
                    owed = owed.saturating_add(r.amount);
                }
            }
        }
        let mut left_over: Piconero = 0;
        for id in &record.late {
            if let Some(r) = self.redemptions.get_mut(id) {
                if let (true, RedemptionStatus::LateSettled { paid }) = (r.vault == vault, r.status) {
                    r.status = RedemptionStatus::Defaulted { paid };
                    if !record.spent.is_empty() {
                        left_over = left_over.saturating_add(r.amount);
                    }
                }
            }
        }
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.held = v.held.saturating_add(back);
        v.left_over = v.left_over.saturating_add(left_over);
        v.to_be_redeemed = v.to_be_redeemed.saturating_add(owed);
    }

    /// Forfeit an active vault's collateral: `reporter_reward_bps` of it to
    /// `reporter`, the rest, with what the market's stake can add if it falls
    /// short, settles its obligations pro rata at no cap.
    pub(crate) fn forfeit(
        &mut self,
        vault: VaultId,
        reason: LiquidationReason,
        reporter: crate::AccountId,
        now: Time,
    ) -> (Collateral, Vec<crate::Effect>) {
        let v = &self.vaults[&vault];
        debug_assert_eq!(v.status, VaultStatus::Active);
        let bps = self.params_of(v).expect("market").reporter_reward_bps;
        let reward = mul_div(v.collateral, u128::from(bps), 10_000, false).expect("bps <= 10_000");
        let (market, token) = (v.market, self.token_of(v).expect("vault's token"));
        // A stale price must not stop a slash: the stake is then drawn later.
        let drawn = self.stake_to_draw(vault, v.collateral - reward, now);
        self.vaults.get_mut(&vault).expect("checked").collateral -= reward;
        self.liquidate(now, vault, reason, None, *drawn.as_ref().unwrap_or(&0), Some(reporter));
        // A thief takes no more deposits, here or with a new vault: the curator approves it again, or not.
        let operator = self.vaults[&vault].operator;
        self.withdraw_approval(market, &operator);
        if drawn.is_err() {
            if let VaultStatus::Liquidated(l) = &mut self.vaults.get_mut(&vault).expect("checked").status {
                l.stake_pending = true;
            }
        }
        (reward, pay(market, token, reporter, reward))
    }
}
