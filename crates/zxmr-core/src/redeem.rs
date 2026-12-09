use alloc::vec;

use zxmr_monero::keys::Address;

use crate::{
    Bridge, Context, Effect, Error, Outcome, Piconero, Redemption, RedemptionStatus, RequestId, VaultId, VaultStatus,
};

impl Bridge {
    /// Step 1: burn `amount` zXMR and ask `vault` to pay it to `address` from its reserve.
    ///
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
        if amount < self.params.min_amount {
            return Err(Error::AmountTooSmall);
        }
        if amount > v.issued {
            return Err(Error::ExceedsIssued);
        }
        address.decode()?;
        // A payment to a vault's reserve would look like a deposit to it.
        if self.reserve_spend_keys.contains(&address.spend) {
            return Err(Error::ReserveAddress);
        }
        let to_be_redeemed = v.to_be_redeemed.checked_add(amount).ok_or(Error::Overflow)?;
        let id = self.alloc_id();
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.issued -= amount;
        v.to_be_redeemed = to_be_redeemed;
        self.redemptions.insert(
            id,
            Redemption {
                id,
                user: ctx.caller,
                vault,
                amount,
                address,
                status: RedemptionStatus::Pending { deadline: ctx.now.saturating_add(self.params.redemption_period) },
            },
        );
        Ok(Outcome { value: id, effects: vec![Effect::BurnZxmr { from: ctx.caller, amount }] })
    }

    /// Step 3: the operator did not pay in time (or the vault was liquidated):
    /// pay the redeemer from collateral (anyone may trigger it).
    pub fn claim_redemption_default(&mut self, ctx: &Context, redemption: RequestId) -> Result<Outcome<u128>, Error> {
        let r = self.redemptions.get(&redemption).ok_or(Error::UnknownRequest)?;
        let RedemptionStatus::Pending { deadline } = r.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.vault_ref(r.vault)?;
        if matches!(v.status, VaultStatus::Active) && ctx.now <= deadline {
            return Err(Error::DeadlineNotPassed);
        }
        let paid = self.default_payout(v, r.amount, ctx.now)?;
        let (vault, user, amount) = (r.vault, r.user, r.amount);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.to_be_redeemed -= amount;
        v.collateral -= paid;
        self.redemptions.get_mut(&redemption).expect("checked").status = RedemptionStatus::Defaulted { paid };
        Ok(Outcome { value: paid, effects: vec![Effect::PayCollateral { to: user, amount: paid }] })
    }
}
