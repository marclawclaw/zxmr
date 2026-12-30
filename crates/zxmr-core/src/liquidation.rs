use alloc::vec;

use monero_lightclient::wide::mul_div;

use crate::{
    market::pay,
    state::{liquidation_share, penalised, required_collateral, value},
    AccountId, Bridge, Collateral, Context, Effect, Error, HandoverStatus, Liquidation, LiquidationReason, Outcome,
    Piconero, ReportPeriod, Time, Vault, VaultId, VaultStatus,
};

/// How much later than the announcement of a settlement its price must have
/// been observed, in Monero blocks' time: an hour, as far as the time a
/// sender states may trail the clock.
pub const SETTLEMENT_DELAY_BLOCKS: u64 = 30;

impl Bridge {
    /// The stake to draw from the vault's market if `collateral` is worth
    /// less than what the vault owes, at the current prices: the shortfall,
    /// converted into the stake token, up to the vault's share of the stake.
    /// With a shortfall and a stale stake price, `StalePrice`: whoever
    /// liquidates must not decide whether the stake pays by picking the
    /// moment.
    pub(crate) fn stake_to_draw(&self, vault: VaultId, collateral: Collateral, now: Time) -> Result<Collateral, Error> {
        let v = self.vault_ref(vault)?;
        self.shortfall_stake(v, v.liable(), collateral, now)
    }

    /// The stake that covers `obligations` of `v` backed by `collateral`, at
    /// the current prices, up to `v`'s share of the market's stake: the
    /// stake times its obligations over those of every vault still operating
    /// and its own. One vault's failure cannot drain the stake the others'
    /// holders count on.
    fn shortfall_stake(
        &self,
        v: &Vault,
        obligations: u128,
        collateral: Collateral,
        now: Time,
    ) -> Result<Collateral, Error> {
        let price = self.vault_price(v, now)?;
        let owed = value(obligations, price, true)?;
        if collateral >= owed {
            return Ok(0);
        }
        let m = self.market_ref(v.market)?;
        if m.stake == 0 {
            return Ok(0);
        }
        let stake_price = self.fresh_price(v.market, m.stake_index, now)?;
        let short = mul_div(owed - collateral, stake_price, price, true).ok_or(Error::Overflow)?;
        // What the market's other operating vaults owe: its total, less this
        // vault's part of it as recorded.
        let own = self.vaults.get(&v.id).filter(|o| o.status == VaultStatus::Active).map_or(0, Vault::liable);
        let others = self.operating_liable(v.market).saturating_sub(own);
        let share = mul_div(m.stake, obligations, others + obligations, false).ok_or(Error::Overflow)?;
        Ok(short.min(share))
    }

    /// Freeze the vault's exchange rate: from now on each unit of obligation
    /// is worth `collateral / obligations` (at most `cap_per_xmr`) plus its
    /// share of `stake_drawn`, which leaves the market's stake.
    pub(crate) fn liquidate(
        &mut self,
        now: Time,
        vault: VaultId,
        reason: LiquidationReason,
        cap_per_xmr: Option<u128>,
        stake_drawn: Collateral,
        reporter: Option<AccountId>,
    ) {
        let p = self.params_of(&self.vaults[&vault]).expect("market");
        let reports = ReportPeriod {
            max_chain_lag: p.max_chain_lag,
            payment_grace: p.payment_grace,
            removal_notice: p.removal_notice,
        };
        let v = self.vaults.get_mut(&vault).expect("vault");
        v.status = VaultStatus::Liquidated(Liquidation {
            reason,
            at: now,
            reports,
            quiet_since: now,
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
        v.flagged_at = None;
        let market = v.market;
        self.markets.get_mut(&market).expect("market").stake -= stake_drawn;
    }

    /// Turn the liquidation of a vault whose reported spend was not justified
    /// into a slash, as if it had been slashed first: `reporter_reward_bps`
    /// of its collateral to `reporter`, no cap on the rate, and the stake
    /// drawn again for the larger shortfall. Nothing has been paid out of
    /// the liquidation, since payouts wait for open reports.
    pub(crate) fn convert_to_theft(
        &mut self,
        vault: VaultId,
        reason: LiquidationReason,
        reporter: AccountId,
        now: Time,
    ) -> (Collateral, alloc::vec::Vec<Effect>) {
        let v = &self.vaults[&vault];
        let l = *v.liquidation().expect("liquidated");
        let bps = self.params_of(v).expect("market").reporter_reward_bps;
        let reward = mul_div(v.collateral, u128::from(bps), 10_000, false).expect("bps <= 10_000");
        let token = self.token_of(v).expect("vault's token");
        let market = v.market;
        let collateral = v.collateral - reward;
        // Give the stake back, then draw it again for the new shortfall.
        self.markets.get_mut(&market).expect("market").stake += l.stake_left;
        self.vaults.get_mut(&vault).expect("checked").collateral = collateral;
        let drawn = self.shortfall_stake(&self.vaults[&vault], l.obligations, collateral, now);
        let stake = *drawn.as_ref().unwrap_or(&0);
        self.markets.get_mut(&market).expect("market").stake -= stake;
        if let VaultStatus::Liquidated(l) = &mut self.vaults.get_mut(&vault).expect("checked").status {
            l.reason = reason;
            l.collateral = collateral;
            l.cap_per_xmr = None;
            l.stake_drawn = stake;
            l.stake_left = stake;
            l.stake_pending = drawn.is_err();
            l.reporter = Some(reporter);
            l.quiet_since = now;
        }
        // As for any theft: the operator is no longer approved.
        let operator = self.vaults[&vault].operator;
        self.withdraw_approval(market, &operator);
        (reward, pay(market, token, reporter, reward))
    }

    /// Draw the first-loss stake for a slashed vault whose stake price was
    /// stale when it was slashed (anyone may call): the shortfall of its
    /// collateral at liquidation against what it owed then, at the current
    /// prices, up to its share. Claims settled before this got no share of
    /// it; what they leave goes back to the market at the sweep.
    pub fn draw_stake(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<Collateral>, Error> {
        let v = self.vault_ref(vault)?;
        let l = *v.liquidation().ok_or(Error::VaultNotLiquidated)?;
        if !l.stake_pending || l.swept {
            return Err(Error::WrongStatus);
        }
        self.check_payouts(v, ctx.now)?;
        let drawn = self.shortfall_stake(v, l.obligations, l.collateral, ctx.now)?;
        let market = v.market;
        self.markets.get_mut(&market).expect("market").stake -= drawn;
        if let VaultStatus::Liquidated(l) = &mut self.vaults.get_mut(&vault).expect("checked").status {
            l.stake_drawn = drawn;
            l.stake_left = drawn;
            l.stake_pending = false;
        }
        Ok(Outcome { value: drawn, effects: vec![] })
    }

    /// Flag a vault below its liquidation ratio, or clear its flag if it is
    /// above it again (anyone may call). Returns whether it is flagged.
    ///
    /// A flag lets anyone liquidate the vault from `liquidation_delay` after
    /// it to twice that, if a price set since the flag still shows the
    /// breach. The flag is dated at its `now` or at the price it used, if
    /// that is later (the sender's clock may trail the block's, and the price
    /// is then not "since the flag"), so a price set strictly after the
    /// flag's date is another print than the flag's own. Meanwhile the operator may add collateral, which clears the
    /// flag once the vault is healthy. So one price print cannot liquidate a
    /// vault. A lapsed flag is set again.
    pub fn flag_undercollateralized(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<bool>, Error> {
        let v = self.active_vault(vault)?;
        let under = self.below_liquidation_ratio(v, ctx.now)?;
        let delay = self.params_of(v)?.liquidation_delay;
        // The flag is dated no earlier than the price it used: a price that
        // is the flag's own must not also confirm it, whatever `now` the
        // flagger gave ([`Bridge::liquidate_undercollateralized`]).
        let flag = match v.flagged_at {
            Some(t) if under && ctx.now <= t.saturating_add(delay.saturating_mul(2)) => Some(t),
            _ if under => Some(ctx.now.max(self.last_vault_price(v)?.1)),
            _ => None,
        };
        self.vaults.get_mut(&vault).expect("checked").flagged_at = flag;
        Ok(Outcome { value: flag.is_some(), effects: vec![] })
    }

    /// Whether `v` owes something and its collateral is below its
    /// liquidation ratio, at a fresh price.
    pub(crate) fn below_liquidation_ratio(&self, v: &Vault, now: Time) -> Result<bool, Error> {
        let price = self.vault_price(v, now)?;
        let ratio = self.collateral_of(v)?.spec.liquidation_ratio_bps;
        Ok(v.liable() > 0 && v.collateral < required_collateral(v.liable(), ratio, price)?)
    }

    /// Liquidate a vault whose collateral is below its liquidation ratio (anyone may call).
    ///
    /// The vault must have been flagged ([`Bridge::flag_undercollateralized`])
    /// between `liquidation_delay` and twice that ago, and a price set since
    /// must still show the breach; with no delay, no flag is needed.
    /// Obligations are then settled at the pro-rata rate, but at most the
    /// current price plus the penalty per XMR; the operator gets the rest. If
    /// the collateral is worth less than the obligations, the market's stake
    /// makes up the difference, up to the vault's share of it.
    ///
    /// An open spend report does not stop it: its payouts wait until every
    /// report is settled, and a slash turns it into a theft liquidation.
    pub fn liquidate_undercollateralized(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        self.check_no_slash_pending(vault, ctx.now)?;
        let v = self.active_vault(vault)?;
        let delay = self.params_of(v)?.liquidation_delay;
        if delay > 0 {
            let t = v.flagged_at.ok_or(Error::NotFlagged)?;
            if ctx.now < t.saturating_add(delay) {
                return Err(Error::DeadlineNotPassed);
            }
            if ctx.now > t.saturating_add(delay.saturating_mul(2)) {
                return Err(Error::NotFlagged);
            }
            let (_, set) = self.last_vault_price(v)?;
            if set <= t {
                return Err(Error::BreachNotConfirmed);
            }
        }
        if !self.below_liquidation_ratio(v, ctx.now)? {
            return Err(Error::NotUndercollateralized);
        }
        let price = self.vault_price(v, ctx.now)?;
        let cap = penalised(price, self.params_of(v)?.penalty_bps)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(ctx.now, vault, LiquidationReason::Undercollateralized, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Refuse a liquidation that would pre-empt a slash: a handover paid to
    /// the vault is past its key image deadline. A liquidation caps what
    /// holders are paid and returns the rest to the operator, so a thief
    /// would otherwise liquidate its own vault first. (An open spend report
    /// does not block it: the liquidation's payouts wait for the report
    /// instead, and a slash converts it.)
    fn check_no_slash_pending(&self, vault: VaultId, now: Time) -> Result<(), Error> {
        let overdue = self.paid_handovers(vault).iter().any(|id| {
            self.handovers
                .get(id)
                .is_some_and(|h| matches!(h.status, HandoverStatus::Paid { deadline, .. } if now > deadline))
        });
        if overdue {
            return Err(Error::SlashPending);
        }
        Ok(())
    }

    /// Liquidate a vault winding down (left or removed) that still owes zXMR
    /// at its deadline (anyone may call; not while the market's attestation is
    /// behind, see `max_chain_lag`). What it owes is settled as for an
    /// under-collateralised vault, at most the price plus the penalty plus
    /// the removal penalty per XMR, under the rules frozen when it started to
    /// wind down. Refused while a handover paid to it is past its key image
    /// deadline.
    ///
    /// A vault whose operator announced its settlement is settled instead, by
    /// anyone ([`Bridge::settle_exit`]): both wait for a fresh price.
    pub fn liquidate_exited(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        self.check_no_slash_pending(vault, ctx.now)?;
        let v = self.active_vault(vault)?;
        let exit = v.exit.as_ref().ok_or(Error::WrongStatus)?;
        if exit.settling.is_some() {
            return Err(Error::WrongStatus);
        }
        self.check_deadline(ctx, v, exit.deadline)?;
        if v.liable() == 0 {
            return Err(Error::WrongStatus);
        }
        let params = self.params_of(v)?;
        let price = self.vault_price(v, ctx.now)?;
        let cap = penalised(price, params.penalty_bps + params.removal_penalty_bps)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(ctx.now, vault, LiquidationReason::Expired, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Announce that a vault winding down settles what it owes at the price
    /// (its operator only), as [`Bridge::settle_exit`] then does: in
    /// collateral, with no penalty. It cannot be taken back or repeated, and
    /// the price is one not known yet, so the operator does not pick it.
    ///
    /// This is how an operator leaves a market whose holders keep their
    /// zXMR, or whose curator is about to change its rules: [`Bridge::leave`]
    /// freezes the rules for its vault, and this settles. The removal penalty
    /// is for operators that let their deadline pass. Without this way out,
    /// a curator holding the market's zXMR could remove an operator, block
    /// every handover by lowering the other caps, and collect the penalty
    /// itself.
    ///
    /// Until it is settled the vault operates as before: holders may redeem,
    /// and it answers for its reserve.
    pub fn announce_settlement(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        let exit = v.exit.as_ref().ok_or(Error::WrongStatus)?;
        if exit.settling.is_some() || v.liable() == 0 {
            return Err(Error::WrongStatus);
        }
        self.vaults.get_mut(&vault).expect("checked").exit.as_mut().expect("checked").settling = Some(ctx.now);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Settle a vault whose operator announced it
    /// ([`Bridge::announce_settlement`]; anyone may call): what it owes is
    /// paid in collateral at the current price, with no penalty, and the
    /// operator keeps its reserve's XMR and gets the rest of its collateral
    /// back once everything is settled.
    ///
    /// The price must have been observed more than [`SETTLEMENT_DELAY_BLOCKS`]
    /// after the announcement (`StalePrice` otherwise): a sender's clock may trail by as
    /// much, so an earlier one could have been known. Anyone may call, so
    /// that the operator cannot wait for a price it likes while holders would
    /// take the one there is.
    ///
    /// Spends of the reserve may be reported for a while after this
    /// ([`Bridge::reports_open`]): the operator leaves it alone until then,
    /// or it is slashed.
    pub fn settle_exit(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        self.check_no_slash_pending(vault, ctx.now)?;
        let v = self.active_vault(vault)?;
        let announced = v.exit.as_ref().and_then(|e| e.settling).ok_or(Error::WrongStatus)?;
        if v.liable() == 0 {
            return Err(Error::WrongStatus);
        }
        let delay = SETTLEMENT_DELAY_BLOCKS.saturating_mul(self.market_ref(v.market)?.source.block_time);
        if self.last_vault_price(v)?.1 <= announced.saturating_add(delay) {
            return Err(Error::StalePrice);
        }
        let cap = self.vault_price(v, ctx.now)?;
        let drawn = self.stake_to_draw(vault, v.collateral, ctx.now)?;
        self.liquidate(ctx.now, vault, LiquidationReason::Settled, Some(cap), drawn, None);
        Ok(Outcome { value: (), effects: vec![] })
    }

    /// Burn `amount` of the vault's market's zXMR against a liquidated vault
    /// for its pro-rata collateral and stake.
    ///
    /// A market's zXMR is fungible, so any holder may do this, up to what the
    /// vault issued, less what is set aside for accepted handovers: such a
    /// handover may be paid already, and once that is justified the accepting
    /// vault owes it. Anyone may cancel one at once
    /// ([`Bridge::cancel_handover`]), which frees what it set aside. Returns the collateral paid; the share of the stake, in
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
        if amount > v.issued - v.handing_over {
            return Err(Error::ExceedsIssued);
        }
        self.check_payouts(v, ctx.now)?;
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
    pub fn sweep_liquidated(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<u128>, Error> {
        let v = self.vault_ref(vault)?;
        let l = *v.liquidation().ok_or(Error::VaultNotLiquidated)?;
        if v.obligations() > 0 || v.to_be_received > 0 {
            return Err(Error::ObligationsOutstanding);
        }
        self.check_payouts(v, ctx.now)?;
        let to = match l.reason {
            LiquidationReason::Undercollateralized | LiquidationReason::Expired | LiquidationReason::Settled => {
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
        Ok(Outcome { value: amount, effects: pay(market, token, to, amount) })
    }
}
