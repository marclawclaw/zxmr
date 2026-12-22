use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use crate::{
    market_domain,
    params::MAX_COLLATERALS,
    state::{done, value},
    AccountId, Bridge, ChainSource, Change, ChangeId, Collateral, CollateralIndex, CollateralSpec, Context, Effect,
    Error, Exit, ExitKind, Market, MarketCollateral, MarketId, MarketParams, Outcome, PendingChange, Piconero, Time,
    VaultStatus,
};

/// The changes a market may have pending at once: every instruction on the
/// market carries them.
pub const MAX_PENDING_CHANGES: usize = 16;

impl Bridge {
    /// Open a market (anyone may): its rules, the collateral tokens it
    /// accepts, and the curator's first-loss stake, locked from the caller in
    /// token `stake_index`. The caller becomes its curator. The market's
    /// id also names its zXMR token.
    ///
    /// `source` names the Monero chain state the market trusts and its
    /// network, for good: evidence from any other source or network is
    /// refused (see [`ChainSource`]), and the parameters must suit it
    /// ([`MarketParams::validate_for`]).
    ///
    /// An attestation that does not check proofs of work is refused unless
    /// the bridge is built for a devnet (feature `devnet`).
    pub fn open_market(
        &mut self,
        ctx: &Context,
        source: ChainSource,
        params: MarketParams,
        collaterals: Vec<CollateralSpec>,
        stake_index: CollateralIndex,
        stake: Collateral,
    ) -> Result<Outcome<MarketId>, Error> {
        if source.pow == monero_lightclient::attestation::PowMode::Unchecked && !cfg!(feature = "devnet") {
            return Err(Error::UncheckedPow);
        }
        params.validate_for(&source)?;
        if collaterals.is_empty() || collaterals.len() > MAX_COLLATERALS {
            return Err(Error::InvalidParams);
        }
        for (i, c) in collaterals.iter().enumerate() {
            c.validate()?;
            if collaterals[..i].iter().any(|d| d.token == c.token) {
                return Err(Error::DuplicateCollateral);
            }
        }
        let token = collaterals.get(usize::from(stake_index)).ok_or(Error::UnknownCollateral)?.token;
        let id = self.alloc_id();
        self.markets.insert(
            id,
            Market {
                id,
                source,
                domain: market_domain(&self.globals.bridge_id, &source, id),
                curator: ctx.caller,
                params,
                collaterals: collaterals.into_iter().map(|spec| MarketCollateral { spec, retired: false }).collect(),
                stake_index,
                stake,
                approvals: BTreeSet::new(),
                pending: BTreeMap::new(),
                supply: 0,
                operating_liable: 0,
            },
        );
        Ok(Outcome { value: id, effects: lock(id, token, ctx.caller, stake) })
    }

    /// Propose a change that waits for the market's timelock (curator only).
    /// It is checked now and again when executed. At most
    /// [`MAX_PENDING_CHANGES`] wait at once; expired ones are dropped.
    pub fn propose(&mut self, ctx: &Context, market: MarketId, change: Change) -> Result<Outcome<ChangeId>, Error> {
        let m = self.curated(ctx, market)?;
        match &change {
            Change::SetParams(p) => p.validate_for(&m.source)?,
            Change::ListCollateral(c) => c.validate()?,
            Change::SetFeed { index, .. } | Change::SetMinCollateral { index, .. }
                if usize::from(*index) >= m.collaterals.len() =>
            {
                return Err(Error::UnknownCollateral)
            }
            _ => {}
        }
        let timelock = m.params.timelock;
        let executable_at = ctx.now.saturating_add(timelock);
        let expired = |p: &PendingChange| ctx.now > p.executable_at.saturating_add(timelock);
        if m.pending.values().filter(|p| !expired(p)).count() >= MAX_PENDING_CHANGES {
            return Err(Error::TooManyChanges);
        }
        self.markets.get_mut(&market).expect("checked").pending.retain(|_, p| !expired(p));
        let id = self.alloc_id();
        self.markets.get_mut(&market).expect("checked").pending.insert(id, PendingChange { change, executable_at });
        Ok(done(id))
    }

    /// Withdraw a proposed change (curator only).
    pub fn cancel_change(&mut self, ctx: &Context, market: MarketId, change: ChangeId) -> Result<Outcome<()>, Error> {
        self.curated(ctx, market)?.pending.get(&change).ok_or(Error::UnknownChange)?;
        self.markets.get_mut(&market).expect("checked").pending.remove(&change);
        Ok(done(()))
    }

    /// Apply a proposed change once its timelock has passed (anyone may). A
    /// change not executed within one more timelock expires, so a stale
    /// proposal cannot be sprung at a chosen moment.
    pub fn execute(&mut self, ctx: &Context, market: MarketId, change: ChangeId) -> Result<Outcome<()>, Error> {
        let m = self.market_ref(market)?;
        let p = m.pending.get(&change).ok_or(Error::UnknownChange)?;
        if ctx.now < p.executable_at {
            return Err(Error::TimelockNotPassed);
        }
        if ctx.now > p.executable_at.saturating_add(m.params.timelock) {
            return Err(Error::ChangeExpired);
        }
        let mut effects = Vec::new();
        let mut next = m.clone();
        next.pending.remove(&change);
        match p.change.clone() {
            Change::ApproveOperator { operator } => {
                next.approvals.insert(operator);
            }
            Change::SetParams(params) => {
                params.validate_for(&next.source)?;
                next.params = params;
            }
            Change::ListCollateral(spec) => {
                spec.validate()?;
                if next.collaterals.len() >= MAX_COLLATERALS {
                    return Err(Error::InvalidParams);
                }
                if next.collaterals.iter().any(|c| !c.retired && c.spec.token == spec.token) {
                    return Err(Error::DuplicateCollateral);
                }
                next.collaterals.push(MarketCollateral { spec, retired: false });
            }
            Change::SetFeed { index, feed, feed_program } => {
                let c = next.collaterals.get_mut(usize::from(index)).ok_or(Error::UnknownCollateral)?;
                // The price is read from the new feed from now on.
                c.spec.feed = feed;
                c.spec.feed_program = feed_program;
            }
            Change::SetMinCollateral { index, amount } => {
                let c = next.collaterals.get_mut(usize::from(index)).ok_or(Error::UnknownCollateral)?;
                // Vaults already registered keep what they posted; the next
                // registration, and a withdrawal by an operator that is not
                // approved yet, are held to the new minimum.
                c.spec.min_collateral = amount;
            }
            Change::Unstake { amount } => {
                next.stake = next.stake.checked_sub(amount).ok_or(Error::InsufficientStake)?;
                self.check_stake(&next, 0, ctx.now)?;
                let token = next.collaterals[usize::from(next.stake_index)].spec.token;
                effects.extend(pay(market, token, next.curator, amount));
            }
        }
        self.markets.insert(market, next);
        Ok(Outcome { value: (), effects })
    }

    /// Raise the market's first-loss minimum at once (curator only); lowering
    /// it goes through [`Change::SetParams`].
    pub fn raise_min_stake(
        &mut self,
        ctx: &Context,
        market: MarketId,
        min_stake_bps: u32,
    ) -> Result<Outcome<()>, Error> {
        let m = self.curated(ctx, market)?;
        if min_stake_bps <= m.params.min_stake_bps {
            return Err(Error::InvalidParams);
        }
        let mut params = m.params.clone();
        params.min_stake_bps = min_stake_bps;
        params.validate_for(&m.source)?;
        let m = self.markets.get_mut(&market).expect("checked");
        m.params = params;
        // A pending replacement of the parameters must not quietly undo it.
        for p in m.pending.values_mut() {
            if let Change::SetParams(p) = &mut p.change {
                p.min_stake_bps = p.min_stake_bps.max(min_stake_bps);
            }
        }
        Ok(done(()))
    }

    /// Lower the market's cap per operator at once (curator only): it only
    /// lowers risk. A vault over the new cap keeps what it owes but takes no
    /// deposit or handover until it is under it. Raising it, or any other
    /// change of the parameters, goes through [`Change::SetParams`]. The value
    /// must be below the current one and at least `min_amount`
    /// (`InvalidParams`).
    pub fn lower_max_per_operator(
        &mut self,
        ctx: &Context,
        market: MarketId,
        max_per_operator: Piconero,
    ) -> Result<Outcome<()>, Error> {
        let m = self.curated(ctx, market)?;
        if max_per_operator >= m.params.max_per_operator {
            return Err(Error::InvalidParams);
        }
        let mut params = m.params.clone();
        params.max_per_operator = max_per_operator;
        params.validate_for(&m.source)?;
        let m = self.markets.get_mut(&market).expect("checked");
        m.params = params;
        // A pending replacement of the parameters must not quietly undo it.
        for p in m.pending.values_mut() {
            if let Change::SetParams(p) = &mut p.change {
                p.max_per_operator = p.max_per_operator.min(max_per_operator);
            }
        }
        Ok(done(()))
    }

    /// Take an operator's approval away, and with it every approval of it
    /// that waits on the timelock (nobody may execute one proposed before).
    pub(crate) fn withdraw_approval(&mut self, market: MarketId, operator: &AccountId) {
        let m = self.markets.get_mut(&market).expect("market");
        m.approvals.remove(operator);
        m.pending.retain(|_, p| !matches!(p.change, Change::ApproveOperator { operator: o } if o == *operator));
    }

    /// Add to a market's first-loss stake (anyone may; only the curator can
    /// withdraw it).
    pub fn add_stake(&mut self, ctx: &Context, market: MarketId, amount: Collateral) -> Result<Outcome<()>, Error> {
        let m = self.market_ref(market)?;
        let stake = m.stake.checked_add(amount).ok_or(Error::Overflow)?;
        let token = m.collaterals[usize::from(m.stake_index)].spec.token;
        self.markets.get_mut(&market).expect("checked").stake = stake;
        Ok(Outcome { value: (), effects: lock(market, token, ctx.caller, amount) })
    }

    /// Stop accepting a collateral token at once (curator only): its vaults
    /// take no more deposits, and no new vault may post it. The stake's token
    /// cannot be retired.
    pub fn retire_collateral(
        &mut self,
        ctx: &Context,
        market: MarketId,
        index: CollateralIndex,
    ) -> Result<Outcome<()>, Error> {
        let m = self.curated(ctx, market)?;
        m.collaterals.get(usize::from(index)).ok_or(Error::UnknownCollateral)?;
        if index == m.stake_index {
            return Err(Error::StakeCollateral);
        }
        self.markets.get_mut(&market).expect("checked").collaterals[usize::from(index)].retired = true;
        Ok(done(()))
    }

    /// Remove an operator from the market at once (curator only). Its
    /// approval goes, and its vault, if it has one, stops taking deposits and
    /// must owe nothing by the removal deadline, `removal_notice` from now:
    /// it winds down as if its operator had left, under the rules in force
    /// now. A vault already winding down keeps its deadline and rules.
    pub fn remove_operator(
        &mut self,
        ctx: &Context,
        market: MarketId,
        operator: AccountId,
    ) -> Result<Outcome<()>, Error> {
        let m = self.curated(ctx, market)?;
        let exit = Exit {
            kind: ExitKind::Removed,
            deadline: ctx.now.saturating_add(m.params.removal_notice),
            params: m.params.clone(),
            settling: None,
        };
        let vault = self.operator_vault(market, &operator);
        if !m.approvals.contains(&operator) && vault.is_none() {
            return Err(Error::NotApproved);
        }
        let m = self.markets.get_mut(&market).expect("checked");
        m.approvals.remove(&operator);
        // Nobody may execute an approval proposed before.
        m.pending.retain(|_, p| !matches!(p.change, Change::ApproveOperator { operator: o, .. } if o == operator));
        if let Some(id) = vault {
            let v = self.vaults.get_mut(&id).expect("found");
            if v.status == VaultStatus::Active {
                match &mut v.exit {
                    Some(e) => e.kind = ExitKind::Removed,
                    None => v.exit = Some(exit),
                }
                v.accepting_deposits = false;
            }
        }
        Ok(done(()))
    }

    /// The operator's vault in `market` that is not closed, if any.
    pub(crate) fn operator_vault(&self, market: MarketId, operator: &AccountId) -> Option<u64> {
        let id = *self.operator_vaults.get(&(market, *operator))?;
        self.vaults.get(&id).filter(|v| !v.is_finished()).map(|v| v.id)
    }

    /// Check the market's stake covers its supply plus `extra` at
    /// `min_stake_bps`. A market with nothing to cover needs no price.
    /// Check the zXMR backed by `m`'s attestation, plus `extra`, stays within
    /// `m`'s exposure cap.
    pub(crate) fn check_exposure(&self, m: &Market, extra: Piconero) -> Result<(), Error> {
        if let Some(cap) = m.source.exposure_cap {
            if self.exposure(&m.source.program).saturating_add(u128::from(extra)) > cap {
                return Err(Error::OverExposure);
            }
        }
        Ok(())
    }

    pub(crate) fn check_stake(&self, m: &Market, extra: Piconero, now: Time) -> Result<(), Error> {
        let supply = self.market_supply(m.id) + u128::from(extra);
        if supply == 0 || m.params.min_stake_bps == 0 {
            return Ok(());
        }
        let price = self.fresh_price(m.id, m.stake_index, now)?;
        let needed = value(
            crate::monero::wide::mul_div(supply, u128::from(m.params.min_stake_bps), 10_000, true)
                .ok_or(Error::Overflow)?,
            price,
            true,
        )?;
        if m.stake < needed {
            return Err(Error::InsufficientStake);
        }
        Ok(())
    }

    fn curated(&self, ctx: &Context, market: MarketId) -> Result<&Market, Error> {
        let m = self.market_ref(market)?;
        if m.curator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        Ok(m)
    }
}

/// Lock `amount` of `token` from `from` into `market`'s escrow, if any.
pub(crate) fn lock(market: MarketId, token: AccountId, from: AccountId, amount: Collateral) -> Vec<Effect> {
    if amount == 0 {
        Vec::new()
    } else {
        vec![Effect::LockCollateral { market, token, from, amount }]
    }
}

/// Pay `amount` of `token` from `market`'s escrow to `to`, if any.
pub(crate) fn pay(market: MarketId, token: AccountId, to: AccountId, amount: Collateral) -> Vec<Effect> {
    if amount == 0 {
        Vec::new()
    } else {
        vec![Effect::PayCollateral { market, token, to, amount }]
    }
}
