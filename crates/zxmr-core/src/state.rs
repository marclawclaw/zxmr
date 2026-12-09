use alloc::collections::{BTreeMap, BTreeSet};

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};
use zxmr_monero::{
    block::InclusionProof,
    chain::{ChainView, Inclusion},
    tx::{Tx, TxEvidence},
    wide::mul_div,
    Hash, PICONERO_PER_XMR,
};

use crate::{
    AccountId, Challenge, Collateral, CollateralIndex, Context, Deposit, Effect, Error, Handover, HandoverId, Market,
    MarketCollateral, MarketId, MarketParams, Outcome, Piconero, Redemption, RegisteredOutput, RequestId, Time, Vault,
    VaultId, VaultStatus,
};

/// The bridge's whole state: every market, vault and request.
#[derive(Clone, Debug, Default, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Bridge {
    pub(crate) markets: BTreeMap<MarketId, Market>,
    pub(crate) vaults: BTreeMap<VaultId, Vault>,
    pub(crate) deposits: BTreeMap<RequestId, Deposit>,
    pub(crate) redemptions: BTreeMap<RequestId, Redemption>,
    pub(crate) handovers: BTreeMap<HandoverId, Handover>,
    /// Registered outputs, by key image.
    pub(crate) outputs: BTreeMap<Hash, RegisteredOutput>,
    /// One-time keys of every output counted as a deposit, change, surplus or
    /// handover. A one-time key identifies its transaction output, so this
    /// also stops a `(transaction, index)` from being counted twice; and two
    /// outputs sharing a one-time key share a key image, so only one of them
    /// is spendable.
    pub(crate) counted_output_keys: BTreeSet<Hash>,
    /// Spend keys of the reserves of vaults not closed.
    pub(crate) reserve_spend_keys: BTreeSet<Hash>,
    /// Key images spent by any transaction shown to the bridge: proven
    /// deposits, justified or reported spends. Such an output was spent, so
    /// registering its key image would count XMR the reserve no longer
    /// holds.
    pub(crate) spent_key_images: BTreeSet<Hash>,
    /// `(vault, transaction)` pairs whose spend of the vault's reserve outputs was justified.
    pub(crate) justified: BTreeSet<(VaultId, Hash)>,
    /// Reported spends, by vault and transaction.
    pub(crate) challenges: BTreeMap<(VaultId, Hash), Challenge>,
    /// Deposit bonds and handover bonds held, by token.
    pub(crate) bonds: BTreeMap<AccountId, Collateral>,
    pub(crate) next_id: u64,
}

impl Bridge {
    /// A bridge with no markets.
    pub fn new() -> Self {
        Bridge { next_id: 1, ..Default::default() }
    }

    /// A market.
    pub fn market(&self, id: MarketId) -> Option<&Market> {
        self.markets.get(&id)
    }
    /// All markets.
    pub fn markets(&self) -> impl Iterator<Item = &Market> {
        self.markets.values()
    }
    /// A vault.
    pub fn vault(&self, id: VaultId) -> Option<&Vault> {
        self.vaults.get(&id)
    }
    /// All vaults.
    pub fn vaults(&self) -> impl Iterator<Item = &Vault> {
        self.vaults.values()
    }
    /// A deposit.
    pub fn deposit(&self, id: RequestId) -> Option<&Deposit> {
        self.deposits.get(&id)
    }
    /// A redemption.
    pub fn redemption(&self, id: RequestId) -> Option<&Redemption> {
        self.redemptions.get(&id)
    }
    /// A handover.
    pub fn handover(&self, id: HandoverId) -> Option<&Handover> {
        self.handovers.get(&id)
    }
    /// A registered output, by key image.
    pub fn registered_output(&self, key_image: &Hash) -> Option<&RegisteredOutput> {
        self.outputs.get(key_image)
    }
    /// A reported spend of `vault`'s reserve outputs by `tx_hash`.
    pub fn challenge(&self, vault: VaultId, tx_hash: &Hash) -> Option<&Challenge> {
        self.challenges.get(&(vault, *tx_hash))
    }
    /// Whether an output with this one-time key was counted.
    pub fn is_counted(&self, one_time_key: &Hash) -> bool {
        self.counted_output_keys.contains(one_time_key)
    }

    /// All of `token` in escrow: vaults' collateral, bonds, curators' stakes
    /// and stake drawn into liquidations. The program's holding of the token
    /// must hold at least this.
    pub fn total_collateral(&self, token: &AccountId) -> u128 {
        let in_vaults: u128 =
            self.vaults.values().filter(|v| self.token_of(v) == Some(*token)).map(|v| v.collateral).sum();
        let in_stakes: u128 = self
            .markets
            .values()
            .filter(|m| m.collaterals[usize::from(m.stake_index)].spec.token == *token)
            .map(|m| m.stake)
            .sum();
        let drawn: u128 = self
            .vaults
            .values()
            .filter_map(|v| {
                let m = self.markets.get(&v.market)?;
                let l = v.liquidation()?;
                (m.collaterals[usize::from(m.stake_index)].spec.token == *token).then_some(l.stake_left)
            })
            .sum();
        in_vaults + in_stakes + drawn + self.bonds.get(token).copied().unwrap_or(0)
    }

    /// A market's zXMR in circulation or about to be: issued plus deposits in
    /// progress, over all its vaults. Unpaid requests count: the stake bound
    /// is checked when a deposit is requested, and must still hold when it
    /// is paid. Holding capacity with requests never paid costs their bonds,
    /// which go to the operators.
    pub fn market_supply(&self, market: MarketId) -> u128 {
        self.vaults
            .values()
            .filter(|v| v.market == market)
            .map(|v| u128::from(v.issued) + u128::from(v.to_be_issued))
            .sum()
    }

    /// Whether the vault's collateral is below its liquidation ratio at the current price.
    pub fn is_undercollateralized(&self, vault: VaultId, now: Time) -> Result<bool, Error> {
        let v = self.vault_ref(vault)?;
        let c = self.collateral_of(v)?;
        let price = self.vault_price(v, now)?;
        Ok(v.collateral < required_collateral(v.liable(), c.spec.liquidation_ratio_bps, price)?)
    }

    /// Record that the light client's tip moved from timestamp `before` to
    /// `after` (in time units) at `now`. A market whose `max_chain_lag` it
    /// was behind, and no longer is, has caught up now: deadlines that wait
    /// for Monero evidence are pushed back to `payment_grace` after this.
    /// [`crate::Program`] calls it on each header.
    pub fn chain_advanced(&mut self, now: Time, before: Time, after: Time) {
        for m in self.markets.values_mut() {
            let lag = m.params.max_chain_lag;
            if now.saturating_sub(before) > lag && now.saturating_sub(after) <= lag {
                m.caught_up_since = now;
            }
        }
    }

    pub(crate) fn market_ref(&self, id: MarketId) -> Result<&Market, Error> {
        self.markets.get(&id).ok_or(Error::UnknownMarket)
    }

    /// The rules that apply to `v`: those frozen when it started to wind
    /// down, or the market's.
    pub(crate) fn params_of<'a>(&'a self, v: &'a Vault) -> Result<&'a MarketParams, Error> {
        match &v.exit {
            Some(e) => Ok(&e.params),
            None => Ok(&self.market_ref(v.market)?.params),
        }
    }

    /// Refuse unless `deadline`, a deadline that waits for Monero evidence
    /// about `v`, has passed. While the light client trails LEZ time by more
    /// than `max_chain_lag`, nobody could show that evidence, so no such
    /// deadline is enforced; once it catches up, each is pushed back to at
    /// least `payment_grace` after that moment.
    pub(crate) fn check_deadline(&self, ctx: &Context, v: &Vault, deadline: Time) -> Result<(), Error> {
        let p = self.params_of(v)?;
        let mut deadline = deadline;
        if let Some(tip) = ctx.monero_tip {
            if ctx.now.saturating_sub(tip) > p.max_chain_lag {
                return Err(Error::ChainBehind);
            }
            let resumed = self.market_ref(v.market)?.caught_up_since;
            deadline = deadline.max(resumed.saturating_add(p.payment_grace));
        }
        if ctx.now <= deadline {
            return Err(Error::DeadlineNotPassed);
        }
        Ok(())
    }

    /// Refuse to pay out of a liquidated vault while a spend report against
    /// it is open: if the spend turns out a theft, the liquidation becomes a
    /// slash and its rate changes.
    pub(crate) fn check_payouts(&self, v: &Vault) -> Result<(), Error> {
        if v.liquidation().is_some() && v.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        Ok(())
    }

    pub(crate) fn collateral_of(&self, v: &Vault) -> Result<&MarketCollateral, Error> {
        self.market_ref(v.market)?.collaterals.get(usize::from(v.collateral_index)).ok_or(Error::UnknownCollateral)
    }

    pub(crate) fn token_of(&self, v: &Vault) -> Option<AccountId> {
        let m = self.markets.get(&v.market)?;
        Some(m.collaterals.get(usize::from(v.collateral_index))?.spec.token)
    }

    /// The price of XMR in collateral token `index` of `market`, if fresh.
    pub(crate) fn fresh_price(&self, market: MarketId, index: CollateralIndex, now: Time) -> Result<u128, Error> {
        let max_age = self.market_ref(market)?.params.max_price_age;
        self.price_within(market, index, now, max_age)
    }

    /// The price of `v`'s collateral, if fresh under the rules that apply to it.
    pub(crate) fn vault_price(&self, v: &Vault, now: Time) -> Result<u128, Error> {
        self.price_within(v.market, v.collateral_index, now, self.params_of(v)?.max_price_age)
    }

    fn price_within(&self, market: MarketId, index: CollateralIndex, now: Time, max_age: Time) -> Result<u128, Error> {
        let m = self.market_ref(market)?;
        let c = m.collaterals.get(usize::from(index)).ok_or(Error::UnknownCollateral)?;
        let p = c.price.ok_or(Error::NoPrice)?;
        if now.saturating_sub(p.updated_at) > max_age {
            return Err(Error::StalePrice);
        }
        Ok(p.collateral_per_xmr)
    }

    pub(crate) fn vault_ref(&self, id: VaultId) -> Result<&Vault, Error> {
        self.vaults.get(&id).ok_or(Error::UnknownVault)
    }

    pub(crate) fn active_vault(&self, id: VaultId) -> Result<&Vault, Error> {
        let v = self.vault_ref(id)?;
        match v.status {
            VaultStatus::Active => Ok(v),
            _ => Err(Error::VaultNotActive),
        }
    }

    pub(crate) fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub(crate) fn add_bond(&mut self, token: AccountId, amount: Collateral) -> Result<(), Error> {
        let b = self.bonds.entry(token).or_default();
        *b = b.checked_add(amount).ok_or(Error::Overflow)?;
        Ok(())
    }

    pub(crate) fn take_bond(&mut self, token: AccountId, amount: Collateral) {
        *self.bonds.get_mut(&token).expect("bond held") -= amount;
    }

    /// Parse `tx` and check it is in the main chain with `min_confirmations`.
    pub(crate) fn confirmed_tx(
        &self,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
        min_confirmations: u64,
    ) -> Result<(Tx, Inclusion), Error> {
        let parsed = tx.parse()?;
        let at = chain.verify_inclusion(&parsed.hash, inclusion)?;
        if at.confirmations < min_confirmations {
            return Err(Error::NotEnoughConfirmations);
        }
        Ok((parsed, at))
    }

    /// What a user gets from `vault` for `amount` of XMR the operator failed
    /// to deliver: `(collateral, stake)`, the second in the market's stake
    /// token.
    ///
    /// An active vault pays the XMR value plus the penalty, at the current
    /// price (or the last one, if its feed has gone quiet: a dead feed must
    /// not let an operator ignore what it owes), capped at its collateral; a
    /// liquidated one pays its fixed pro-rata rate.
    pub(crate) fn default_payout(
        &self,
        vault: &Vault,
        amount: Piconero,
        now: Time,
    ) -> Result<(Collateral, Collateral), Error> {
        match &vault.status {
            VaultStatus::Liquidated(l) => {
                self.check_payouts(vault)?;
                liquidation_share(l, amount, vault.collateral)
            }
            _ => {
                let price = match self.vault_price(vault, now) {
                    Err(Error::StalePrice) => self.collateral_of(vault)?.price.expect("stale").collateral_per_xmr,
                    p => p?,
                };
                let penalty = self.params_of(vault)?.penalty_bps;
                Ok((value(amount, penalised(price, penalty)?, false)?.min(vault.collateral), 0))
            }
        }
    }

    /// Take a payout `(collateral, stake)` out of `vault`.
    pub(crate) fn settle(&mut self, vault: VaultId, paid: (Collateral, Collateral)) {
        let v = self.vaults.get_mut(&vault).expect("vault");
        v.collateral -= paid.0;
        if let VaultStatus::Liquidated(l) = &mut v.status {
            l.stake_left -= paid.1;
        }
    }

    /// The effects paying `(collateral, stake)` from `vault` to `to`.
    pub(crate) fn pay_out(
        &self,
        vault: &Vault,
        to: AccountId,
        paid: (Collateral, Collateral),
    ) -> alloc::vec::Vec<Effect> {
        let mut effects = alloc::vec::Vec::new();
        if paid.0 > 0 {
            effects.push(Effect::PayCollateral {
                token: self.token_of(vault).expect("vault's token"),
                to,
                amount: paid.0,
            });
        }
        if paid.1 > 0 {
            let m = &self.markets[&vault.market];
            let token = m.collaterals[usize::from(m.stake_index)].spec.token;
            effects.push(Effect::PayCollateral { token, to, amount: paid.1 });
        }
        effects
    }
}

/// Collateral needed to back `obligations` at `ratio_bps`, rounded up.
pub(crate) fn required_collateral(obligations: u128, ratio_bps: u32, price: u128) -> Result<Collateral, Error> {
    mul_div(obligations * u128::from(ratio_bps), price, u128::from(PICONERO_PER_XMR) * 10_000, true)
        .ok_or(Error::Overflow)
}

/// The value of `amount` piconero at `price` collateral units per XMR.
pub(crate) fn value(amount: impl Into<u128>, price: u128, round_up: bool) -> Result<Collateral, Error> {
    mul_div(amount.into(), price, u128::from(PICONERO_PER_XMR), round_up).ok_or(Error::Overflow)
}

/// `price` increased by `bps`.
pub(crate) fn penalised(price: u128, bps: u32) -> Result<u128, Error> {
    mul_div(price, 10_000 + u128::from(bps), 10_000, false).ok_or(Error::Overflow)
}

/// A liquidated vault's payout for `amount`: its pro-rata share of the
/// collateral (capped after an under-collateralised or removal liquidation,
/// and at what is left) and of the stake drawn. Rounded down.
pub(crate) fn liquidation_share(
    l: &crate::Liquidation,
    amount: Piconero,
    collateral_left: Collateral,
) -> Result<(Collateral, Collateral), Error> {
    if l.obligations == 0 {
        return Ok((0, 0));
    }
    let share = mul_div(u128::from(amount), l.collateral, l.obligations, false).ok_or(Error::Overflow)?;
    let share = match l.cap_per_xmr {
        Some(cap) => share.min(value(amount, cap, false)?),
        None => share,
    };
    let stake = mul_div(u128::from(amount), l.stake_drawn, l.obligations, false).ok_or(Error::Overflow)?;
    Ok((share.min(collateral_left), stake.min(l.stake_left)))
}

/// `x` as a `u64`, at most `u64::MAX`.
pub(crate) fn saturating_u64(x: u128) -> u64 {
    u64::try_from(x).unwrap_or(u64::MAX)
}

pub(crate) fn done<T>(value: T) -> Outcome<T> {
    Outcome { value, effects: alloc::vec::Vec::new() }
}
