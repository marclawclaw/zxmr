use alloc::vec;

use monero_lightclient::{
    block::InclusionProof,
    chain::ChainView,
    key_image::KeyImageProof,
    keys::Address,
    payment::{verify_payment_to_checked, OutputProof, PaidOutput},
    tx::{Tx, TxEvidence},
    wide::mul_div,
    Hash,
};

use crate::{
    market::{lock, pay},
    state::{liquidation_share, required_collateral, saturating_u64, value},
    Bridge, Context, Deposit, DepositStatus, DepositTerms, Effect, Error, Outcome, OutputStatus, Piconero,
    RegisteredOutput, RequestId, ReserveOutput, Vault, VaultId, VaultStatus,
};

/// What the payment proof for deposit `deposit` commits to.
///
/// The proof shows the payment without revealing the transaction secret key,
/// and only for this deposit, so nobody who sees it can claim the payment for
/// another deposit request.
/// `domain` is the market's ([`crate::Market::domain`]).
pub fn deposit_message(domain: &Hash, deposit: RequestId) -> Hash {
    let mut data = [0u8; 40];
    data[..32].copy_from_slice(domain);
    data[32..].copy_from_slice(&deposit.to_le_bytes());
    monero_lightclient::payment::message(b"zXMR deposit", &data)
}

impl Bridge {
    /// Step 1: hold `amount` of a vault's capacity for a deposit.
    ///
    /// The vault must be open to deposits, its operator still approved and
    /// the market's cap per operator ([`crate::MarketParams::max_per_operator`])
    /// covering this amount on top of what it is committed to, its collateral token not retired, and its
    /// collateral must cover everything it is committed to plus this amount
    /// at the secure ratio. The market's first-loss stake must cover its
    /// supply plus this amount, and the zXMR backed by the market's
    /// attestation must stay within the market's exposure cap. `terms` and `curator_fee_bps` are the vault's
    /// deposit terms and the market's curator fee as the caller saw them: if
    /// either has changed since, the request is refused. The caller locks a
    /// bond of `terms.bond_bps` of the amount's value, in the vault's
    /// collateral token; once the payment is proven, the bond less the
    /// operator's fee (`terms.operator_fee_bps` of the value) and the curator's fee
    /// (`curator_fee_bps`) comes back.
    /// The caller has `deposit_period` to pay; the request can be cancelled
    /// `payment_grace` later.
    pub fn request_deposit(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Piconero,
        terms: DepositTerms,
        curator_fee_bps: u32,
    ) -> Result<Outcome<RequestId>, Error> {
        let v = self.active_vault(vault)?;
        if !v.accepting_deposits || v.exit.is_some() {
            return Err(Error::NotAcceptingDeposits);
        }
        if v.terms != terms {
            return Err(Error::TermsChanged);
        }
        let m = self.market_ref(v.market)?;
        if m.params.curator_fee_bps != curator_fee_bps {
            return Err(Error::TermsChanged);
        }
        // The curator may have lowered `max_bond_bps`, or raised its fee,
        // since the terms were set.
        self.check_terms(v.market, &terms)?;
        if amount < m.params.min_amount {
            return Err(Error::AmountTooSmall);
        }
        if !m.approvals.contains(&v.operator) {
            return Err(Error::NotApproved);
        }
        let committed = v.committed() + u128::from(amount);
        if committed > u128::from(m.params.max_per_operator) {
            return Err(Error::OverCap);
        }
        let c = self.collateral_of(v)?;
        if c.retired {
            return Err(Error::CollateralRetired);
        }
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        if v.collateral < required_collateral(committed, c.spec.secure_ratio_bps, price)? {
            return Err(Error::InsufficientCollateral);
        }
        self.check_stake(m, amount, ctx.now)?;
        self.check_exposure(m, amount)?;
        let to_be_issued = v.to_be_issued.checked_add(amount).ok_or(Error::Overflow)?;
        let worth = value(amount, price, true)?;
        let bond = mul_div(worth, u128::from(terms.bond_bps), 10_000, true).ok_or(Error::Overflow)?;
        // Rounded down while the bond rounds up, so the fee never exceeds it.
        let fee = mul_div(worth, u128::from(terms.operator_fee_bps), 10_000, false).ok_or(Error::Overflow)?;
        let curator_fee = mul_div(worth, u128::from(curator_fee_bps), 10_000, false).ok_or(Error::Overflow)?;
        let (market, token) = (v.market, c.spec.token);
        let deadline = ctx.now.saturating_add(m.params.deposit_period);
        self.add_bond(token, bond)?;
        let id = self.alloc_id();
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.to_be_issued = to_be_issued;
        v.unpaid += amount;
        self.deposits.insert(
            id,
            Deposit {
                id,
                user: ctx.caller,
                vault,
                requested: amount,
                bond,
                fee,
                curator_fee,
                status: DepositStatus::AwaitingPayment { deadline },
            },
        );
        Ok(Outcome { value: id, effects: lock(market, token, ctx.caller, bond) })
    }

    /// Step 2: prove the payment to the vault's reserve (anyone may submit it,
    /// but only the depositor one of less than it requested).
    ///
    /// The transaction must be confirmed, carry no `unlock_time` and spend no
    /// registered output (so a reserve's own change is not a deposit); the output
    /// must pay the vault's reserve address, open its commitment and not have been
    /// counted before; and the proof must be made for this deposit
    /// ([`deposit_message`]). The credit is the amount paid, capped at the
    /// request: an overpayment is not minted, and the unused part of an
    /// underpayment's request is released. Accepted until the request
    /// is cancelled, even past its deadline. The proof must be the payer's: a
    /// receiver's is refused. The bond is returned less the part of it for
    /// the XMR requested and not paid, which goes to the operator, and the
    /// fees, which an underpayment owes in proportion to its credit; the fees
    /// are held until the zXMR is minted.
    ///
    /// If the vault was liquidated before the payment was proven, nothing is
    /// minted: the depositor gets the whole bond back and, for the credit,
    /// the liquidation's rate paid from what the operator would otherwise get
    /// back at the sweep, never from what the vault's holders are owed.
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
        let params = self.params_of(v)?;
        let (parsed, _) = self.confirmed_tx(chain, v, tx, inclusion)?;
        let paid = self.check_incoming(v, &parsed, output, &deposit_message(&self.domain_of(v), deposit))?;
        let attestation = self.attestation_of(v);
        // Anyone may prove a payment made in full. Less is the depositor's to
        // settle for: somebody else's dust must not use up its request.
        if paid.amount < d.requested && ctx.caller != d.user {
            return Err(Error::Unauthorized);
        }
        let credit = paid.amount.min(d.requested);
        let release = d.requested - credit;
        let prorate = |f: u128| mul_div(f, u128::from(credit), u128::from(d.requested), false).ok_or(Error::Overflow);
        let (fee, curator_fee) = (prorate(d.fee)?, prorate(d.curator_fee)?);
        // What was requested and not paid held the vault's capacity: its part
        // of the bond is the operator's, as when the request is cancelled.
        let kept = mul_div(d.bond, u128::from(release), u128::from(d.requested), false).ok_or(Error::Overflow)?;
        let (vault, user) = (d.vault, d.user);
        let back = d.bond.saturating_sub(kept).saturating_sub(fee).saturating_sub(curator_fee);
        let kept = d.bond - back - fee - curator_fee;
        let operator = v.operator;
        let (market, token) = (v.market, self.token_of(v).expect("vault's token"));
        let deadline = ctx.now.saturating_add(params.key_image_period);
        let requested = d.requested;
        let late = match v.liquidation() {
            Some(l) => {
                self.check_payouts(v, ctx.now)?;
                let reserved = liquidation_share(l, saturating_u64(v.liable()), v.collateral)?.0;
                let share = liquidation_share(l, credit, v.collateral)?.0;
                Some((share.min(v.collateral - reserved), d.bond))
            }
            None => None,
        };

        self.counted_output_keys.add((attestation, paid.one_time_key));
        self.spent_key_images.add_all(parsed.key_images.iter().map(|ki| (attestation, *ki)));
        if let Some((share, bond)) = late {
            self.take_bond(token, bond);
            let v = self.vaults.get_mut(&vault).expect("checked");
            v.to_be_issued -= requested;
            v.unpaid -= requested;
            v.collateral -= share;
            self.deposits.get_mut(&deposit).expect("checked").status = DepositStatus::Defaulted { paid: share };
            return Ok(Outcome { value: 0, effects: pay(market, token, user, share + bond) });
        }
        self.take_bond(token, back + kept);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.to_be_issued -= release;
        v.unpaid -= requested;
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
            curator_fee,
        };
        let mut effects = pay(market, token, user, back);
        effects.extend(pay(market, token, operator, kept));
        Ok(Outcome { value: credit, effects })
    }

    /// Step 3 and 4: register the deposit output's key image, mint zXMR and
    /// pay the fees: the operator's to the operator, the curator's to the
    /// curator.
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
        let DepositStatus::AwaitingKeyImage { output, credit, fee, curator_fee, .. } = d.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.active_vault(d.vault)?;
        let m = self.market_ref(v.market)?;
        let (market, operator, curator) = (v.market, v.operator, m.curator);
        let token = self.token_of(v).expect("vault's token");
        self.check_key_image(v, &output.one_time_key, key_image, proof)?;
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
        self.take_bond(token, fee + curator_fee);
        self.deposits.get_mut(&deposit).expect("checked").status =
            DepositStatus::Minted { key_image: *key_image, credit, fee, curator_fee };
        let mut effects = vec![Effect::MintZxmr { market, to: user, amount: credit }];
        effects.extend(pay(market, token, operator, fee));
        effects.extend(pay(market, token, curator, curator_fee));
        Ok(Outcome { value: (), effects })
    }

    /// The operator did not register the key image in time (or the vault was
    /// liquidated): pay the depositor from collateral (anyone may trigger it).
    /// The fees held from the bond go back to the depositor too.
    pub fn claim_deposit_default(&mut self, ctx: &Context, deposit: RequestId) -> Result<Outcome<u128>, Error> {
        let d = self.deposits.get(&deposit).ok_or(Error::UnknownRequest)?;
        let DepositStatus::AwaitingKeyImage { deadline, credit, fee, curator_fee, .. } = d.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.vault_ref(d.vault)?;
        if v.status == VaultStatus::Active {
            self.check_deadline(ctx, v, deadline)?;
        }
        let paid = self.default_payout(v, credit, ctx.now)?;
        let token = self.token_of(v).expect("vault's token");
        let (vault, user) = (d.vault, d.user);
        let fees = fee + curator_fee;
        let effects = self.pay_out(v, user, (paid.0 + fees, paid.1));
        self.settle(vault, paid);
        self.take_bond(token, fees);
        self.vaults.get_mut(&vault).expect("checked").to_be_issued -= credit;
        self.deposits.get_mut(&deposit).expect("checked").status = DepositStatus::Defaulted { paid: paid.0 };
        Ok(Outcome { value: paid.0, effects })
    }

    /// Release an unpaid deposit request `payment_grace` after its deadline
    /// (anyone may call), and not while the market's attestation is behind (see
    /// `max_chain_lag`). The depositor's bond goes to the operator.
    pub fn cancel_deposit(&mut self, ctx: &Context, deposit: RequestId) -> Result<Outcome<()>, Error> {
        let d = self.deposits.get(&deposit).ok_or(Error::UnknownRequest)?;
        let DepositStatus::AwaitingPayment { deadline } = d.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.vault_ref(d.vault)?;
        let p = self.params_of(v)?;
        let mut deadline = deadline.saturating_add(p.payment_grace);
        if let Some(l) = v.liquidation() {
            // A payment cannot be proven to a liquidated vault while its
            // payouts wait: leave `payment_grace` after that to do it.
            self.check_payouts(v, ctx.now)?;
            let provable = self.reports_end(v, l, ctx.now)?.max(l.quiet_since);
            deadline = deadline.max(provable.saturating_add(l.reports.payment_grace));
        }
        self.check_deadline(ctx, v, deadline)?;
        let (vault, requested, bond) = (d.vault, d.requested, d.bond);
        let (market, operator, token) = (v.market, v.operator, self.token_of(v).expect("vault's token"));
        self.take_bond(token, bond);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.to_be_issued -= requested;
        v.unpaid -= requested;
        self.deposits.get_mut(&deposit).expect("checked").status = DepositStatus::Cancelled;
        Ok(Outcome { value: (), effects: pay(market, token, operator, bond) })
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
        if tx.timelocked {
            return Err(Error::Monero(monero_lightclient::Error::Timelocked));
        }
        // Only who paid can say what for: the operator holds the reserve's
        // view key, and could claim anyone's payment with a receiver's proof.
        if output.by_receiver {
            return Err(Error::Monero(monero_lightclient::Error::BadPaymentProof));
        }
        if tx.key_images.iter().any(|ki| self.outputs.contains_key(ki)) {
            return Err(Error::SpendsRegisteredOutput);
        }
        let paid = self.payment_to(tx, output, &vault.reserve_address, message)?;
        if paid.amount == 0 {
            return Err(Error::ZeroAmount);
        }
        if self.counted_output_keys.contains(&(self.attestation_of(vault), paid.one_time_key)) {
            return Err(Error::OutputAlreadyCounted);
        }
        Ok(paid)
    }

    /// Check a key image may be registered for the output `one_time_key`
    /// of `vault`'s reserve.
    pub(crate) fn check_key_image(
        &self,
        vault: &Vault,
        one_time_key: &Hash,
        key_image: &Hash,
        proof: &KeyImageProof,
    ) -> Result<(), Error> {
        self.key_image_free(vault, key_image)?;
        if !self.checked.key_image(one_time_key, key_image) {
            proof.verify(one_time_key, key_image)?;
        }
        Ok(())
    }

    /// What `output` of `tx` pays `to` (an address the bridge validated when
    /// storing it), proven for `message`: from a matching check made away
    /// from the bridge ([`Bridge::set_checked`]) if there is one, else
    /// checked here.
    pub(crate) fn payment_to(
        &self,
        tx: &Tx,
        output: &OutputProof,
        to: &Address,
        message: &Hash,
    ) -> Result<PaidOutput, Error> {
        match self.checked.payment(&tx.hash, output, to, message) {
            Some(paid) => Ok(paid),
            None => Ok(verify_payment_to_checked(tx, output, to, message)?),
        }
    }

    /// Check a key image is neither registered nor seen spent under
    /// `vault`'s market's source.
    pub(crate) fn key_image_free(&self, vault: &Vault, key_image: &Hash) -> Result<(), Error> {
        if self.outputs.contains_key(key_image) {
            return Err(Error::KeyImageAlreadyRegistered);
        }
        if self.spent_key_images.contains(&(self.attestation_of(vault), *key_image)) {
            return Err(Error::KeyImageSpent);
        }
        Ok(())
    }
}
