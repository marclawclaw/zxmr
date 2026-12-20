use alloc::vec;

use monero_lightclient::keys::Address;

use crate::{
    Bridge, Context, Effect, Error, Outcome, Piconero, Redemption, RedemptionStatus, RequestId, VaultId, VaultStatus,
};

impl Bridge {
    /// Step 1: burn `amount` of the vault's market's zXMR and ask `vault` to
    /// pay it to `address` from its reserve.
    ///
    /// The vault must have issued that much, beyond what it is handing over,
    /// and the amount must be at least `min_amount`, unless it is all the
    /// vault has left to redeem. The operator has `redemption_period` to
    /// pay, or longer if more than `redemptions_per_period` are queued: each
    /// redemption is due at least `redemption_period /
    /// redemptions_per_period` after the vault's previous one.
    /// The address keys must be canonical, torsion-free and not the identity:
    /// a wallet refuses to pay a torsioned address, so accepting one would let
    /// the user force a default.
    pub fn request_redemption(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Piconero,
        address: Address,
    ) -> Result<Outcome<RequestId>, Error> {
        let v = self.active_vault(vault)?;
        let params = self.params_of(v)?;
        let available = v.issued - v.handing_over;
        if amount > available {
            return Err(Error::ExceedsIssued);
        }
        // Below the minimum only to clear what is left, so no dust can keep
        // a vault from closing.
        if amount == 0 || (amount < params.min_amount && amount != available) {
            return Err(Error::AmountTooSmall);
        }
        address.decode()?;
        // A payment to a vault's reserve would look like a deposit to it.
        if self.reserve_spend_keys.contains(&address.spend) {
            return Err(Error::ReserveAddress);
        }
        let to_be_redeemed = v.to_be_redeemed.checked_add(amount).ok_or(Error::Overflow)?;
        // A flood of small redemptions queues up rather than forcing defaults.
        let spacing = params.redemption_period / u64::from(params.redemptions_per_period);
        let deadline =
            ctx.now.saturating_add(params.redemption_period).max(v.last_redemption_deadline.saturating_add(spacing));
        let market = v.market;
        let id = self.alloc_id();
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.issued -= amount;
        v.to_be_redeemed = to_be_redeemed;
        v.last_redemption_deadline = deadline;
        self.redemptions.insert(
            id,
            Redemption { id, user: ctx.caller, vault, amount, address, status: RedemptionStatus::Pending { deadline } },
        );
        Ok(Outcome { value: id, effects: vec![Effect::BurnZxmr { market, from: ctx.caller, amount }] })
    }

    /// Step 3: the operator did not pay in time (or the vault was liquidated):
    /// pay the redeemer from collateral (anyone may trigger it).
    pub fn claim_redemption_default(&mut self, ctx: &Context, redemption: RequestId) -> Result<Outcome<u128>, Error> {
        let r = self.redemptions.get(&redemption).ok_or(Error::UnknownRequest)?;
        let RedemptionStatus::Pending { deadline } = r.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.vault_ref(r.vault)?;
        if v.status == VaultStatus::Active {
            self.check_deadline(ctx, v, deadline)?;
        }
        let paid = self.default_payout(v, r.amount, ctx.now)?;
        let (vault, user, amount) = (r.vault, r.user, r.amount);
        let effects = self.pay_out(v, user, paid);
        self.settle(vault, paid);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.to_be_redeemed -= amount;
        v.left_over = v.left_over.saturating_add(amount);
        self.redemptions.get_mut(&redemption).expect("checked").status = RedemptionStatus::Defaulted { paid: paid.0 };
        Ok(Outcome { value: paid.0, effects })
    }
}
