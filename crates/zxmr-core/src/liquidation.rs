use alloc::vec;

use zxmr_monero::wide::mul_div;

use crate::{
    market::pay,
    state::{liquidation_share, penalised, required_collateral, value},
    AccountId, Bridge, Collateral, Context, Effect, Error, Exit, Liquidation, LiquidationReason, Outcome, Piconero,
    Time, VaultId, VaultStatus,
};

impl Bridge {
    /// The stake to draw from the vault's market if `collateral` is worth
    /// less than what the vault owes, at the current prices: the shortfall,
    /// converted into the stake token, up to the stake. Nothing if the stake
    /// token's price is stale.
    pub(crate) fn stake_to_draw(&self, vault: VaultId, collateral: Collateral, now: Time) -> Result<Collateral, Error> {
        let v = self.vault_ref(vault)?;
        let price = self.fresh_price(v.market, v.collateral_index, now)?;
        let owed = value(v.obligations(), price, true)?;
        if collateral >= owed {
            return Ok(0);
        }
        let m = self.market_ref(v.market)?;
        if m.stake == 0 {
            return Ok(0);
        }
        // A stale stake feed must not block the liquidation: then nothing is drawn.
        let Ok(stake_price) = self.fresh_price(v.market, m.stake_collateral, now) else {
            return Ok(0);
        };
        let short = mul_div(owed - collateral, stake_price, price, true).ok_or(Error::Overflow)?;
        Ok(short.min(m.stake))
    }

    /// Freeze the vault's exchange rate: from now on each unit of obligation
    /// is worth `collateral / obligations` (at most `cap_per_xmr`) plus its
    /// share of `stake_drawn`, which leaves the market's stake.
    pub(crate) fn liquidate(
        &mut self,
        vault: VaultId,
        reason: LiquidationReason,
        cap_per_xmr: Option<u128>,
        stake_drawn: Collateral,
        reporter: Option<AccountId>,
    ) {
        let v = self.vaults.get_mut(&vault).expect("vault");
        v.status = VaultStatus::Liquidated(Liquidation {
            reason,
            collateral: v.collateral,
            obligations: v.obligations(),
            cap_per_xmr,
            stake_drawn,
            stake_left: stake_drawn,
            reporter,
        });
        v.accepting_deposits = false;
        let market = v.market;
        self.markets.get_mut(&market).expect("market").stake -= stake_drawn;
    }

    /// Liquidate a vault whose collateral is below its liquidation ratio (anyone may call).
    ///
    /// Obligations are then settled at the pro-rata rate, but at most the
    /// current price plus the penalty per XMR; the operator gets the rest. If
    /// the collateral is worth less than the obligations, the market's stake
    /// makes up the difference, as far as it goes.
    pub fn liquidate_undercollateralized(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let obligations = v.obligations();
        let ratio = self.collateral_of(v)?.spec.liquidation_ratio_bps;
        if obligations == 0 || v.collateral >= required_collateral(obligations, ratio, price)? {
            return Err(Error::NotUndercollateralized);
        }
        let cap = penalised(price, self.params_of(v)?.penalty_bps)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(vault, LiquidationReason::Undercollateralized, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Liquidate a removed vault that still owes zXMR at its removal deadline
    /// (anyone may call). Obligations are settled as for an
    /// under-collateralised vault, at most the price plus the penalty plus the
    /// removal penalty per XMR.
    pub fn liquidate_removed(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        let Some(Exit::Removed { deadline }) = v.exit else {
            return Err(Error::WrongStatus);
        };
        if ctx.now <= deadline {
            return Err(Error::DeadlineNotPassed);
        }
        if v.obligations() == 0 {
            return Err(Error::WrongStatus);
        }
        let params = self.params_of(v)?;
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let cap = penalised(price, params.penalty_bps + params.removal_penalty_bps)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(vault, LiquidationReason::Removed, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Burn `amount` of the vault's market's zXMR against a liquidated vault
    /// for its pro-rata collateral and stake.
    ///
    /// A market's zXMR is fungible, so any holder may do this, up to what the
    /// vault issued. Returns the collateral paid.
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
        let paid = liquidation_share(l, amount, v.collateral)?;
        let mut effects = vec![Effect::BurnZxmr { market: v.market, from: ctx.caller, amount }];
        effects.extend(self.pay_out(v, ctx.caller, paid));
        self.settle(vault, paid);
        self.vaults.get_mut(&vault).expect("checked").issued -= amount;
        Ok(Outcome { value: paid.0, effects })
    }

    /// Once a liquidated vault's obligations are all settled, pay out what is
    /// left (anyone may call). Collateral goes to the operator, or after a
    /// theft (its rounding dust) to whoever proved it; stake drawn and not
    /// needed goes back to the market's stake.
    pub fn sweep_liquidated(&mut self, _ctx: &Context, vault: VaultId) -> Result<Outcome<u128>, Error> {
        let v = self.vault_ref(vault)?;
        let l = *v.liquidation().ok_or(Error::VaultNotLiquidated)?;
        if v.obligations() > 0 {
            return Err(Error::ObligationsOutstanding);
        }
        let to = match l.reason {
            LiquidationReason::Undercollateralized | LiquidationReason::Removed => v.operator,
            LiquidationReason::Theft { .. } | LiquidationReason::UnregisteredHandover { .. } => {
                l.reporter.unwrap_or(v.operator)
            }
        };
        let token = self.token_of(v).expect("vault's token");
        let market = v.market;
        let v = self.vaults.get_mut(&vault).expect("checked");
        let amount = core::mem::take(&mut v.collateral);
        if let VaultStatus::Liquidated(l) = &mut v.status {
            let back = core::mem::take(&mut l.stake_left);
            self.markets.get_mut(&market).expect("market").stake += back;
        }
        Ok(Outcome { value: amount, effects: pay(token, to, amount) })
    }
}
