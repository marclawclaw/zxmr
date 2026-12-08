use alloc::vec;

use crate::{
    state::{liquidation_share, penalised, required_collateral},
    Bridge, Context, Effect, Error, Liquidation, LiquidationReason, Outcome, Piconero, Vault, VaultId, VaultStatus,
};

/// Freeze the vault's exchange rate: from now on each unit of obligation is
/// worth `collateral / obligations`, at most `cap_per_xmr`.
pub(crate) fn liquidate(v: &mut Vault, reason: LiquidationReason, cap_per_xmr: Option<u128>) {
    v.status = VaultStatus::Liquidated(Liquidation {
        reason,
        collateral: v.collateral,
        obligations: v.obligations(),
        cap_per_xmr,
    });
    v.accepting_deposits = false;
}

impl Bridge {
    /// Liquidate a vault whose collateral is below the liquidation ratio (anyone may call).
    ///
    /// Obligations are then settled at the pro-rata rate, but at most the
    /// current price plus the penalty per XMR; the operator gets the rest.
    pub fn liquidate_undercollateralized(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        let price = self.fresh_price(ctx.now)?;
        let obligations = v.obligations();
        if obligations == 0
            || v.collateral >= required_collateral(obligations, self.params.liquidation_ratio_bps, price)?
        {
            return Err(Error::NotUndercollateralized);
        }
        let cap = penalised(price, self.params.penalty_bps)?;
        liquidate(self.vaults.get_mut(&vault).expect("checked"), LiquidationReason::Undercollateralized, Some(cap));
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Burn `amount` zXMR against a liquidated vault for its pro-rata collateral.
    ///
    /// zXMR is fungible, so any holder may do this, up to what the vault issued.
    pub fn redeem_liquidated(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Piconero,
    ) -> Result<Outcome<u128>, Error> {
        let v = self.vault_ref(vault)?;
        let l = v.liquidation().ok_or(Error::VaultNotLiquidated)?;
        if amount == 0 {
            return Err(Error::AmountTooSmall);
        }
        if amount > v.issued {
            return Err(Error::ExceedsIssued);
        }
        let paid = liquidation_share(l, amount)?.min(v.collateral);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.issued -= amount;
        v.collateral -= paid;
        Ok(Outcome {
            value: paid,
            effects: vec![
                Effect::BurnZxmr { from: ctx.caller, amount },
                Effect::PayCollateral { to: ctx.caller, amount: paid },
            ],
        })
    }

    /// Once a liquidated vault's obligations are all settled, pay out what is
    /// left (anyone may call): to the operator after an under-collateralised
    /// liquidation, to the treasury after a theft.
    pub fn sweep_liquidated(&mut self, _ctx: &Context, vault: VaultId) -> Result<Outcome<u128>, Error> {
        let v = self.vault_ref(vault)?;
        let l = v.liquidation().ok_or(Error::VaultNotLiquidated)?;
        if v.obligations() > 0 {
            return Err(Error::ObligationsOutstanding);
        }
        let to = match l.reason {
            LiquidationReason::Undercollateralized => v.operator,
            LiquidationReason::Theft { .. } => self.params.treasury,
        };
        let v = self.vaults.get_mut(&vault).expect("checked");
        let amount = core::mem::take(&mut v.collateral);
        Ok(Outcome { value: amount, effects: vec![Effect::PayCollateral { to, amount }] })
    }
}
