use alloc::{vec, vec::Vec};

use zxmr_monero::{
    block::InclusionProof,
    chain::ChainView,
    key_image::KeyImageProof,
    payment::{verify_payment, OutputProof, PaidOutput},
    tx::{Tx, TxEvidence},
    wide::mul_div,
    Hash,
};

use crate::{
    state::{required_collateral, value},
    Bridge, Context, Deposit, DepositStatus, DepositTerms, Effect, Error, Outcome, OutputStatus, Piconero,
    RegisteredOutput, RequestId, ReserveOutput, Vault, VaultId, VaultStatus,
};

/// What the payment proof for deposit `deposit` commits to.
///
/// The proof shows the payment without revealing the transaction secret key,
/// and only for this deposit, so nobody who sees it can claim the payment for
/// another deposit request.
pub fn deposit_message(deposit: RequestId) -> Hash {
    zxmr_monero::payment::message(b"zXMR deposit", &deposit.to_le_bytes())
}

impl Bridge {
    /// Step 1: hold `amount` of a vault's capacity for a deposit.
    ///
    /// The vault's collateral must cover all its obligations plus this amount
    /// at the secure ratio. `terms` are the vault's deposit terms as the
    /// caller saw them: if the operator has changed them since, the request is
    /// refused. The caller locks a bond of `terms.bond_bps` of the amount's
    /// value; once the payment is proven, the bond less the operator's fee
    /// (`terms.fee_bps` of the value) comes back. The caller has
    /// `deposit_period` to pay; the request can be cancelled `payment_grace`
    /// later.
    pub fn request_deposit(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Piconero,
        terms: DepositTerms,
    ) -> Result<Outcome<RequestId>, Error> {
        let v = self.active_vault(vault)?;
        if !v.accepting_deposits {
            return Err(Error::NotAcceptingDeposits);
        }
        if v.terms != terms {
            return Err(Error::TermsChanged);
        }
        // The admin may have lowered `max_bond_bps` since the terms were set.
        self.check_terms(&terms)?;
        if amount < self.params.min_amount {
            return Err(Error::AmountTooSmall);
        }
        let price = self.fresh_price(ctx.now)?;
        let obligations = v.obligations() + u128::from(amount);
        if v.collateral < required_collateral(obligations, self.params.secure_ratio_bps, price)? {
            return Err(Error::InsufficientCollateral);
        }
        let to_be_issued = v.to_be_issued.checked_add(amount).ok_or(Error::Overflow)?;
        let worth = value(amount, price, true)?;
        let bond = mul_div(worth, u128::from(terms.bond_bps), 10_000, true).ok_or(Error::Overflow)?;
        // Rounded down while the bond rounds up, so the fee never exceeds it.
        let fee = mul_div(worth, u128::from(terms.fee_bps), 10_000, false).ok_or(Error::Overflow)?;
        let bonds = self.bonds.checked_add(bond).ok_or(Error::Overflow)?;
        let id = self.alloc_id();
        self.vaults.get_mut(&vault).expect("checked").to_be_issued = to_be_issued;
        self.bonds = bonds;
        self.deposits.insert(
            id,
            Deposit {
                id,
                user: ctx.caller,
                vault,
                requested: amount,
                bond,
                fee,
                status: DepositStatus::AwaitingPayment { deadline: ctx.now.saturating_add(self.params.deposit_period) },
            },
        );
        Ok(Outcome { value: id, effects: vec![Effect::LockCollateral { from: ctx.caller, amount: bond }] })
    }

    /// Step 2: prove the payment to the vault's reserve (anyone may submit it).
    ///
    /// The transaction must be confirmed, carry no `unlock_time` and spend no
    /// registered output (so a reserve's own change is not a deposit); the output
    /// must pay the vault's reserve address, open its commitment and not have been
    /// counted before; and the proof must be made for this deposit
    /// ([`deposit_message`]). The credit is the amount paid, capped at the
    /// request: an overpayment is not minted, and the unused part of an
    /// underpayment's request is released. Accepted until the request
    /// is cancelled, even past its deadline. The bond is returned less the
    /// fee, which an underpayment owes in proportion to its credit; the fee
    /// is held until the zXMR is minted.
    pub fn prove_deposit(
        &mut self,
        ctx: &Context,
        deposit: RequestId,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
        output: &OutputProof,
    ) -> Result<Outcome<Piconero>, Error> {
        let d = self.deposits.get(&deposit).ok_or(Error::UnknownRequest)?;
        if !matches!(d.status, DepositStatus::AwaitingPayment { .. }) {
            return Err(Error::WrongStatus);
        }
        let v = self.vault_ref(d.vault)?;
        let (parsed, _) = self.confirmed_tx(chain, tx, inclusion)?;
        let paid = self.check_incoming(v, &parsed, output, &deposit_message(deposit))?;
        let credit = paid.amount.min(d.requested);
        let release = d.requested - credit;
        let fee = mul_div(d.fee, u128::from(credit), u128::from(d.requested), false).ok_or(Error::Overflow)?;
        let (vault, user, back) = (d.vault, d.user, d.bond - fee);
        let deadline = ctx.now.saturating_add(self.params.key_image_period);

        self.counted_output_keys.insert(paid.one_time_key);
        self.deposit_input_key_images.extend(parsed.key_images.iter().copied());
        self.bonds -= back;
        self.vaults.get_mut(&vault).expect("checked").to_be_issued -= release;
        self.deposits.get_mut(&deposit).expect("checked").status = DepositStatus::AwaitingKeyImage {
            deadline,
            output: ReserveOutput {
                tx_hash: parsed.hash,
                index: paid.index,
                one_time_key: paid.one_time_key,
                amount: paid.amount,
            },
            credit,
            fee,
        };
        Ok(Outcome { value: credit, effects: refund(user, back) })
    }

    /// Step 3 and 4: register the deposit output's key image, mint zXMR and
    /// pay the operator its fee.
    ///
    /// Anyone may submit it, but only the operator can produce the proof.
    pub fn register_deposit_key_image(
        &mut self,
        _ctx: &Context,
        deposit: RequestId,
        key_image: &Hash,
        proof: &KeyImageProof,
    ) -> Result<Outcome<()>, Error> {
        let d = self.deposits.get(&deposit).ok_or(Error::UnknownRequest)?;
        let DepositStatus::AwaitingKeyImage { output, credit, fee, .. } = d.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.active_vault(d.vault)?;
        let operator = v.operator;
        self.check_key_image(&output.one_time_key, key_image, proof)?;
        let issued = v.issued.checked_add(credit).ok_or(Error::Overflow)?;
        let held = v.held.checked_add(output.amount).ok_or(Error::Overflow)?;
        let (vault, user) = (d.vault, d.user);

        self.outputs.insert(
            *key_image,
            RegisteredOutput {
                vault,
                one_time_key: output.one_time_key,
                amount: output.amount,
                status: OutputStatus::Live,
            },
        );
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.to_be_issued -= credit;
        v.issued = issued;
        v.held = held;
        self.bonds -= fee;
        self.deposits.get_mut(&deposit).expect("checked").status =
            DepositStatus::Minted { key_image: *key_image, credit, fee };
        let mut effects = vec![Effect::MintZxmr { to: user, amount: credit }];
        effects.extend(refund(operator, fee));
        Ok(Outcome { value: (), effects })
    }

    /// The operator did not register the key image in time (or the vault was
    /// liquidated): pay the depositor from collateral (anyone may trigger it).
    /// The fee held from the bond goes back to the depositor too.
    pub fn claim_deposit_default(&mut self, ctx: &Context, deposit: RequestId) -> Result<Outcome<u128>, Error> {
        let d = self.deposits.get(&deposit).ok_or(Error::UnknownRequest)?;
        let DepositStatus::AwaitingKeyImage { deadline, credit, fee, .. } = d.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.vault_ref(d.vault)?;
        if matches!(v.status, VaultStatus::Active) && ctx.now <= deadline {
            return Err(Error::DeadlineNotPassed);
        }
        let paid = self.default_payout(v, credit, ctx.now)?;
        let (vault, user) = (d.vault, d.user);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.to_be_issued -= credit;
        v.collateral -= paid;
        self.bonds -= fee;
        self.deposits.get_mut(&deposit).expect("checked").status = DepositStatus::Defaulted { paid };
        Ok(Outcome { value: paid, effects: refund(user, paid + fee) })
    }

    /// Release an unpaid deposit request `payment_grace` after its deadline
    /// (anyone may call). The depositor's bond goes to the operator.
    pub fn cancel_deposit(&mut self, ctx: &Context, deposit: RequestId) -> Result<Outcome<()>, Error> {
        let d = self.deposits.get(&deposit).ok_or(Error::UnknownRequest)?;
        let DepositStatus::AwaitingPayment { deadline } = d.status else {
            return Err(Error::WrongStatus);
        };
        if ctx.now <= deadline.saturating_add(self.params.payment_grace) {
            return Err(Error::DeadlineNotPassed);
        }
        let (vault, requested, bond) = (d.vault, d.requested, d.bond);
        let operator = self.vault_ref(vault)?.operator;
        self.bonds -= bond;
        self.vaults.get_mut(&vault).expect("checked").to_be_issued -= requested;
        self.deposits.get_mut(&deposit).expect("checked").status = DepositStatus::Cancelled;
        Ok(Outcome { value: (), effects: refund(operator, bond) })
    }

    /// Check an output pays `vault`'s reserve, is proven for `message`, and may be
    /// counted as new XMR for it.
    pub(crate) fn check_incoming(
        &self,
        vault: &Vault,
        tx: &Tx,
        output: &OutputProof,
        message: &Hash,
    ) -> Result<PaidOutput, Error> {
        if tx.key_images.iter().any(|ki| self.outputs.contains_key(ki)) {
            return Err(Error::SpendsRegisteredOutput);
        }
        let paid = verify_payment(tx, output, &vault.reserve_address, message)?;
        if paid.amount == 0 {
            return Err(Error::ZeroAmount);
        }
        if self.counted_output_keys.contains(&paid.one_time_key) {
            return Err(Error::OutputAlreadyCounted);
        }
        Ok(paid)
    }

    /// Check a key image may be registered for the output `one_time_key`.
    pub(crate) fn check_key_image(
        &self,
        one_time_key: &Hash,
        key_image: &Hash,
        proof: &KeyImageProof,
    ) -> Result<(), Error> {
        if self.outputs.contains_key(key_image) {
            return Err(Error::KeyImageAlreadyRegistered);
        }
        if self.deposit_input_key_images.contains(key_image) {
            return Err(Error::KeyImageSpent);
        }
        proof.verify(one_time_key, key_image)?;
        Ok(())
    }
}

fn refund(to: crate::AccountId, amount: u128) -> Vec<Effect> {
    if amount == 0 {
        Vec::new()
    } else {
        vec![Effect::PayCollateral { to, amount }]
    }
}
