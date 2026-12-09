use alloc::{collections::BTreeSet, vec, vec::Vec};

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use zxmr_monero::{
    block::InclusionProof,
    chain::ChainView,
    key_image::KeyImageProof,
    payment::{verify_payment, OutputProof},
    tx::TxEvidence,
    wide::mul_div,
    Hash,
};

use crate::{
    liquidation::liquidate, state::done, Bridge, Challenge, ChallengeStatus, Context, Effect, Error, LiquidationReason,
    Outcome, OutputStatus, Piconero, RedemptionStatus, RegisteredOutput, RequestId, VaultId,
};

/// What an output of a spend from a vault's reserve was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum OutputUse {
    /// It pays this redemption.
    Redemption(RequestId),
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

/// What the payment proofs of a spend from `vault`'s reserve commit to.
pub fn spend_message(vault: VaultId, tx_hash: &Hash) -> Hash {
    let mut data = [0u8; 40];
    data[..8].copy_from_slice(&vault.to_le_bytes());
    data[8..].copy_from_slice(tx_hash);
    zxmr_monero::payment::message(b"zXMR spend", &data)
}

/// The effect of a justified spend, computed before anything changes.
struct SpendPlan {
    tx_hash: Hash,
    spent: Vec<Hash>,
    /// `(redemption, output index)`, for redemptions still pending.
    paid: Vec<(RequestId, u32)>,
    change: Vec<(Hash, RegisteredOutput)>,
    counted: Vec<Hash>,
    held: Piconero,
    to_be_redeemed: Piconero,
}

impl Bridge {
    /// Show where a reserve transaction's outputs went (operator only): the
    /// redemption proof, and the justification of a spend of registered key
    /// images.
    ///
    /// If the transaction spends live registered outputs of `vault`, it is
    /// legitimate only if every output is claimed, each either paying a
    /// redemption of this vault exactly what it is owed or returning change to
    /// the reserve with its key image registered, and the fee is within
    /// `max_spend_fee`. Then the spent outputs are marked spent and a report of
    /// the spend is closed. Paying exactly keeps the reserve's value from
    /// leaving through a redemption the operator opened for itself.
    ///
    /// A transaction that spends no live registered output (the operator
    /// paying from elsewhere) may claim redemption outputs only, and need not
    /// claim every output. Released outputs count as unregistered.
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
        let plan = self.plan_spend(vault, chain, tx, inclusion, claims)?;
        self.apply_spend(vault, plan);
        Ok(done(()))
    }

    fn plan_spend(
        &self,
        vault: VaultId,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
        claims: &[OutputClaim],
    ) -> Result<SpendPlan, Error> {
        let v = self.vault_ref(vault)?;
        let (parsed, _) = self.confirmed_tx(chain, tx, inclusion)?;
        if self.justified.contains(&(vault, parsed.hash)) {
            return Err(Error::AlreadyJustified);
        }
        let mut spent = Vec::new();
        let mut held = v.held;
        for ki in &parsed.key_images {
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
        let spends = !spent.is_empty();
        if claims.is_empty() || (spends && claims.len() != parsed.outputs.len()) {
            return Err(Error::OutputsNotCovered);
        }
        if spends && parsed.fee > self.params.max_spend_fee {
            return Err(Error::FeeTooHigh);
        }

        let message = spend_message(vault, &parsed.hash);
        let mut indices = BTreeSet::new();
        let mut requests = BTreeSet::new();
        let mut images = BTreeSet::new();
        let mut paid = Vec::new();
        let mut change = Vec::new();
        let mut counted = Vec::new();
        let mut to_be_redeemed = v.to_be_redeemed;
        for claim in claims {
            if !indices.insert(claim.output.index) {
                return Err(Error::DuplicateClaim);
            }
            let one_time_key = match claim.used_for {
                OutputUse::Redemption(id) => {
                    let r = self.redemptions.get(&id).ok_or(Error::UnknownRequest)?;
                    if r.vault != vault {
                        return Err(Error::WrongVault);
                    }
                    if !requests.insert(id) {
                        return Err(Error::DuplicateClaim);
                    }
                    let out = verify_payment(&parsed, &claim.output, &r.address, &message)?;
                    if out.amount != r.amount {
                        return Err(Error::WrongAmount);
                    }
                    match r.status {
                        RedemptionStatus::Pending { .. } => {
                            to_be_redeemed = to_be_redeemed.checked_sub(r.amount).ok_or(Error::Overflow)?;
                            paid.push((id, out.index));
                        }
                        RedemptionStatus::Defaulted { .. } => {}
                        RedemptionStatus::Paid { .. } => return Err(Error::WrongStatus),
                    }
                    out.one_time_key
                }
                OutputUse::Change { key_image, proof } => {
                    if !spends {
                        return Err(Error::NoRegisteredInputs);
                    }
                    let out = verify_payment(&parsed, &claim.output, &v.reserve_address, &message)?;
                    if !images.insert(key_image) {
                        return Err(Error::DuplicateClaim);
                    }
                    self.check_key_image(&out.one_time_key, &key_image, &proof)?;
                    held = held.checked_add(out.amount).ok_or(Error::Overflow)?;
                    change.push((
                        key_image,
                        RegisteredOutput {
                            vault,
                            one_time_key: out.one_time_key,
                            amount: out.amount,
                            status: OutputStatus::Live,
                        },
                    ));
                    out.one_time_key
                }
            };
            if self.counted_output_keys.contains(&one_time_key) {
                return Err(Error::OutputAlreadyCounted);
            }
            counted.push(one_time_key);
        }
        Ok(SpendPlan { tx_hash: parsed.hash, spent, paid, change, counted, held, to_be_redeemed })
    }

    fn apply_spend(&mut self, vault: VaultId, plan: SpendPlan) {
        let tx_hash = plan.tx_hash;
        for ki in plan.spent {
            self.outputs.get_mut(&ki).expect("planned").status = OutputStatus::Spent { tx_hash };
        }
        for (id, index) in plan.paid {
            self.redemptions.get_mut(&id).expect("planned").status = RedemptionStatus::Paid { tx_hash, index };
        }
        self.outputs.extend(plan.change);
        self.counted_output_keys.extend(plan.counted);
        self.justified.insert((vault, tx_hash));
        let v = self.vaults.get_mut(&vault).expect("planned");
        v.held = plan.held;
        v.to_be_redeemed = plan.to_be_redeemed;
        if let Some(ch) = self.challenges.get_mut(&(vault, tx_hash)) {
            if ch.status == ChallengeStatus::Open {
                ch.status = ChallengeStatus::Justified;
                v.open_challenges -= 1;
            }
        }
    }

    /// Report a confirmed transaction that spends a live registered output of
    /// `vault` and has not been justified (anyone may report). The operator
    /// then has `justification_period` to justify it. A transaction spending
    /// several vaults' reserve outputs is reported once per vault.
    pub fn report_spend(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
    ) -> Result<Outcome<()>, Error> {
        self.active_vault(vault)?;
        let (parsed, _) = self.confirmed_tx(chain, tx, inclusion)?;
        let key = (vault, parsed.hash);
        if self.justified.contains(&key) {
            return Err(Error::AlreadyJustified);
        }
        if self.challenges.contains_key(&key) {
            return Err(Error::AlreadyReported);
        }
        let spends = parsed
            .key_images
            .iter()
            .any(|ki| self.outputs.get(ki).is_some_and(|o| o.vault == vault && o.status == OutputStatus::Live));
        if !spends {
            return Err(Error::NoRegisteredInputs);
        }
        self.challenges.insert(
            key,
            Challenge {
                vault,
                tx_hash: parsed.hash,
                reporter: ctx.caller,
                deadline: ctx.now.saturating_add(self.params.justification_period),
                status: ChallengeStatus::Open,
            },
        );
        self.vaults.get_mut(&vault).expect("checked").open_challenges += 1;
        Ok(done(()))
    }

    /// The spend was not justified in time: forfeit the vault's collateral
    /// (anyone may call). The reporter gets `reporter_reward_bps` of it; the
    /// rest settles the vault's obligations pro rata.
    pub fn slash(&mut self, ctx: &Context, vault: VaultId, tx_hash: &Hash) -> Result<Outcome<u128>, Error> {
        let key = (vault, *tx_hash);
        let ch = *self.challenges.get(&key).ok_or(Error::UnknownChallenge)?;
        if ch.status != ChallengeStatus::Open {
            return Err(Error::WrongStatus);
        }
        if ctx.now <= ch.deadline {
            return Err(Error::DeadlineNotPassed);
        }
        let v = self.active_vault(vault)?;
        let reward =
            mul_div(v.collateral, u128::from(self.params.reporter_reward_bps), 10_000, false).ok_or(Error::Overflow)?;
        self.challenges.get_mut(&key).expect("checked").status = ChallengeStatus::Slashed;
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.open_challenges -= 1;
        v.collateral -= reward;
        liquidate(v, LiquidationReason::Theft { tx_hash: *tx_hash }, None);
        Ok(Outcome { value: reward, effects: vec![Effect::PayCollateral { to: ch.reporter, amount: reward }] })
    }
}
