use alloc::vec;

use zxmr_monero::wide::mul_div;

use crate::{
    market::pay,
    state::{liquidation_share, penalised, required_collateral, value},
    AccountId, Bridge, Collateral, Context, Effect, Error, Exit, HandoverStatus, Liquidation, LiquidationReason,
    Outcome, Piconero, Time, VaultId, VaultStatus,
};

impl Bridge {
    /// The stake to draw from the vault's market if `collateral` is worth
    /// less than what the vault owes, at the current prices: the shortfall,
    /// converted into the stake token, up to the stake. With a shortfall and
    /// a stale stake price, `StalePrice`: whoever liquidates must not decide
    /// whether the stake pays by picking the moment.
    pub(crate) fn stake_to_draw(&self, vault: VaultId, collateral: Collateral, now: Time) -> Result<Collateral, Error> {
        let v = self.vault_ref(vault)?;
        self.shortfall_stake(v.market, v.collateral_index, v.liable(), collateral, now)
    }

    /// The stake that covers `obligations` backed by `collateral` of token
    /// `index`, at the current prices, up to the market's stake.
    fn shortfall_stake(
        &self,
        market: crate::MarketId,
        index: crate::CollateralIndex,
        obligations: u128,
        collateral: Collateral,
        now: Time,
    ) -> Result<Collateral, Error> {
        let price = self.fresh_price(market, index, now)?;
        let owed = value(obligations, price, true)?;
        if collateral >= owed {
            return Ok(0);
        }
        let m = self.market_ref(market)?;
        if m.stake == 0 {
            return Ok(0);
        }
        let stake_price = self.fresh_price(market, m.stake_index, now)?;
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
            obligations: v.liable(),
            cap_per_xmr,
            stake_drawn,
            stake_left: stake_drawn,
            reporter,
            swept: false,
            stake_pending: false,
        });
        v.accepting_deposits = false;
        let market = v.market;
        self.markets.get_mut(&market).expect("market").stake -= stake_drawn;
    }

    /// Draw the first-loss stake for a slashed vault whose stake price was
    /// stale when it was slashed (anyone may call): the shortfall of its
    /// collateral at liquidation against what it owed then, at the current
    /// prices. Claims settled before this got no share of it; what they leave
    /// goes back to the market at the sweep.
    pub fn draw_stake(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<Collateral>, Error> {
        let v = self.vault_ref(vault)?;
        let l = *v.liquidation().ok_or(Error::VaultNotLiquidated)?;
        if !l.stake_pending || l.swept {
            return Err(Error::WrongStatus);
        }
        let drawn = self.shortfall_stake(v.market, v.collateral_index, l.obligations, l.collateral, ctx.now)?;
        let market = v.market;
        self.markets.get_mut(&market).expect("market").stake -= drawn;
        if let VaultStatus::Liquidated(l) = &mut self.vaults.get_mut(&vault).expect("checked").status {
            l.stake_drawn = drawn;
            l.stake_left = drawn;
            l.stake_pending = false;
        }
        Ok(Outcome { value: drawn, effects: vec![] })
    }

    /// Liquidate a vault whose collateral is below its liquidation ratio (anyone may call).
    ///
    /// Obligations are then settled at the pro-rata rate, but at most the
    /// current price plus the penalty per XMR; the operator gets the rest. If
    /// the collateral is worth less than the obligations, the market's stake
    /// makes up the difference, as far as it goes.
    pub fn liquidate_undercollateralized(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        self.check_no_slash_pending(vault, ctx.now)?;
        let v = self.active_vault(vault)?;
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let obligations = v.liable();
        let ratio = self.collateral_of(v)?.spec.liquidation_ratio_bps;
        if obligations == 0 || v.collateral >= required_collateral(obligations, ratio, price)? {
            return Err(Error::NotUndercollateralized);
        }
        let cap = penalised(price, self.params_of(v)?.penalty_bps)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(vault, LiquidationReason::Undercollateralized, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Refuse a liquidation that would pre-empt a slash: a spend report is
    /// open, or a handover paid to the vault is past its key image deadline.
    /// A liquidation caps what holders are paid and returns the rest to the
    /// operator, so a thief would otherwise liquidate its own vault first.
    fn check_no_slash_pending(&self, vault: VaultId, now: Time) -> Result<(), Error> {
        if self.vault_ref(vault)?.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        let overdue = self
            .handovers
            .values()
            .any(|h| matches!(h.status, HandoverStatus::Paid { to, deadline, .. } if to == vault && now > deadline));
        if overdue {
            return Err(Error::SlashPending);
        }
        Ok(())
    }

    /// Liquidate a removed vault that still owes zXMR at its removal deadline
    /// (anyone may call). What it owes is settled as for an
    /// under-collateralised vault, at most the price plus the penalty plus the
    /// removal penalty per XMR. Refused while a spend report is open or a
    /// handover paid to it is past its key image deadline.
    pub fn liquidate_removed(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        self.check_no_slash_pending(vault, ctx.now)?;
        let v = self.active_vault(vault)?;
        let Some(Exit::Removed { deadline }) = v.exit else {
            return Err(Error::WrongStatus);
        };
        if ctx.now <= deadline {
            return Err(Error::DeadlineNotPassed);
        }
        if v.liable() == 0 {
            return Err(Error::WrongStatus);
        }
        let params = self.params_of(v)?;
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let cap = penalised(price, params.penalty_bps + params.removal_penalty_bps)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(vault, LiquidationReason::Removed, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Settle a removed vault before its deadline (its operator only): what it
    /// owes is paid in collateral at the current price, with no penalty, and
    /// the operator keeps its reserve's XMR and gets the rest of its
    /// collateral back once everything is settled.
    ///
    /// The removal penalty is for operators that ignore a removal. Without
    /// this way out, a curator holding the market's zXMR could remove an
    /// operator, block every handover by lowering the other caps, and collect
    /// the penalty itself.
    pub fn settle_removed(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        self.check_no_slash_pending(vault, ctx.now)?;
        let v = self.operated(ctx, vault)?;
        if !matches!(v.exit, Some(Exit::Removed { .. })) {
            return Err(Error::WrongStatus);
        }
        if v.liable() == 0 {
            return Err(Error::WrongStatus);
        }
        let cap = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(vault, LiquidationReason::Settled, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Burn `amount` of the vault's market's zXMR against a liquidated vault
    /// for its pro-rata collateral and stake.
    ///
    /// A market's zXMR is fungible, so any holder may do this, up to what the
    /// vault issued. Returns the collateral paid; the share of the stake, in
    /// the stake's token, is paid beside it.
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
    /// needed goes back to the market's stake. The vault is then finished:
    /// its registered outputs are released, its reserve's spend key is freed,
    /// and its operator may open a new vault in the market.
    pub fn sweep_liquidated(&mut self, _ctx: &Context, vault: VaultId) -> Result<Outcome<u128>, Error> {
        let v = self.vault_ref(vault)?;
        let l = *v.liquidation().ok_or(Error::VaultNotLiquidated)?;
        if v.obligations() > 0 || v.to_be_received > 0 {
            return Err(Error::ObligationsOutstanding);
        }
        let to = match l.reason {
            LiquidationReason::Undercollateralized | LiquidationReason::Removed | LiquidationReason::Settled => {
                v.operator
            }
            LiquidationReason::Theft { .. } | LiquidationReason::UnregisteredHandover { .. } => {
                l.reporter.unwrap_or(v.operator)
            }
        };
        if l.swept {
            return Err(Error::WrongStatus);
        }
        let token = self.token_of(v).expect("vault's token");
        let (market, spend_key) = (v.market, v.reserve_address.spend);
        self.release_all(vault);
        self.reserve_spend_keys.remove(&spend_key);
        let v = self.vaults.get_mut(&vault).expect("checked");
        let amount = core::mem::take(&mut v.collateral);
        v.held = 0;
        if let VaultStatus::Liquidated(l) = &mut v.status {
            let back = core::mem::take(&mut l.stake_left);
            l.swept = true;
            self.markets.get_mut(&market).expect("market").stake += back;
        }
        Ok(Outcome { value: amount, effects: pay(token, to, amount) })
    }
}
