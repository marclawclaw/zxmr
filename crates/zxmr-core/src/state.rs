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
    Challenge, Collateral, Context, Deposit, Error, Outcome, Params, Piconero, Price, Redemption, RegisteredOutput,
    RequestId, Time, Vault, VaultId, VaultStatus,
};

/// The bridge's whole state.
#[derive(Clone, Debug, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Bridge {
    pub(crate) params: Params,
    pub(crate) price: Option<Price>,
    pub(crate) vaults: BTreeMap<VaultId, Vault>,
    pub(crate) deposits: BTreeMap<RequestId, Deposit>,
    pub(crate) redemptions: BTreeMap<RequestId, Redemption>,
    /// Registered outputs, by key image.
    pub(crate) outputs: BTreeMap<Hash, RegisteredOutput>,
    /// One-time keys of every output counted as a deposit, change or surplus.
    /// A one-time key identifies its transaction output, so this also stops a
    /// `(transaction, index)` from being counted twice; and two outputs sharing
    /// a one-time key share a key image, so only one of them is spendable.
    pub(crate) counted_output_keys: BTreeSet<Hash>,
    pub(crate) reserve_spend_keys: BTreeSet<Hash>,
    /// Key images spent by transactions proven as deposits. Such an output
    /// was spent before its key image was registered, so registering it now
    /// would count XMR the reserve no longer holds.
    pub(crate) deposit_input_key_images: BTreeSet<Hash>,
    /// `(vault, transaction)` pairs whose spend of the vault's reserve outputs was justified.
    pub(crate) justified: BTreeSet<(VaultId, Hash)>,
    /// Reported spends, by vault and transaction.
    pub(crate) challenges: BTreeMap<(VaultId, Hash), Challenge>,
    /// Deposit bonds held.
    pub(crate) bonds: Collateral,
    pub(crate) next_id: u64,
}

impl Bridge {
    /// A bridge with no vaults.
    pub fn new(params: Params) -> Result<Self, Error> {
        params.validate()?;
        Ok(Bridge {
            params,
            price: None,
            vaults: BTreeMap::new(),
            deposits: BTreeMap::new(),
            redemptions: BTreeMap::new(),
            outputs: BTreeMap::new(),
            counted_output_keys: BTreeSet::new(),
            reserve_spend_keys: BTreeSet::new(),
            deposit_input_key_images: BTreeSet::new(),
            justified: BTreeSet::new(),
            challenges: BTreeMap::new(),
            bonds: 0,
            next_id: 1,
        })
    }

    /// The parameters.
    pub fn params(&self) -> &Params {
        &self.params
    }
    /// The last price set.
    pub fn price(&self) -> Option<&Price> {
        self.price.as_ref()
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
    /// A registered output, by key image.
    pub fn registered_output(&self, key_image: &Hash) -> Option<&RegisteredOutput> {
        self.outputs.get(key_image)
    }
    /// A reported spend of `vault`'s reserve outputs by `tx_hash`.
    pub fn challenge(&self, vault: VaultId, tx_hash: &Hash) -> Option<&Challenge> {
        self.challenges.get(&(vault, *tx_hash))
    }
    /// All collateral in escrow: every vault's plus deposit bonds.
    /// The program's collateral holding must hold at least this.
    pub fn total_collateral(&self) -> u128 {
        self.vaults.values().map(|v| v.collateral).sum::<u128>() + self.bonds
    }
    /// Whether an output with this one-time key was counted.
    pub fn is_counted(&self, one_time_key: &Hash) -> bool {
        self.counted_output_keys.contains(one_time_key)
    }
    /// Total zXMR issued by all vaults.
    pub fn total_issued(&self) -> u128 {
        self.vaults.values().map(|v| u128::from(v.issued)).sum()
    }

    /// Replace the parameters (administrator only).
    pub fn set_params(&mut self, ctx: &Context, params: Params) -> Result<Outcome<()>, Error> {
        if ctx.caller != self.params.admin {
            return Err(Error::Unauthorized);
        }
        params.validate()?;
        self.params = params;
        Ok(done(()))
    }

    /// Set the price of 1 XMR in collateral units (oracle only).
    pub fn set_price(&mut self, ctx: &Context, collateral_per_xmr: u128) -> Result<Outcome<()>, Error> {
        if ctx.caller != self.params.oracle {
            return Err(Error::Unauthorized);
        }
        if collateral_per_xmr == 0 {
            return Err(Error::InvalidParams);
        }
        self.price = Some(Price { collateral_per_xmr, updated_at: ctx.now });
        Ok(done(()))
    }

    /// Whether the vault's collateral is below the liquidation ratio at the current price.
    pub fn is_undercollateralized(&self, vault: VaultId, now: Time) -> Result<bool, Error> {
        let v = self.vault_ref(vault)?;
        let price = self.fresh_price(now)?;
        Ok(v.collateral < required_collateral(v.obligations(), self.params.liquidation_ratio_bps, price)?)
    }

    pub(crate) fn fresh_price(&self, now: Time) -> Result<u128, Error> {
        let p = self.price.ok_or(Error::NoPrice)?;
        if now.saturating_sub(p.updated_at) > self.params.max_price_age {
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
            VaultStatus::Liquidated(_) => Err(Error::VaultNotActive),
        }
    }

    pub(crate) fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Parse `tx` and check it is in the main chain with enough confirmations.
    pub(crate) fn confirmed_tx(
        &self,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
    ) -> Result<(Tx, Inclusion), Error> {
        let parsed = tx.parse()?;
        let at = chain.verify_inclusion(&parsed.hash, inclusion)?;
        if at.confirmations < self.params.min_confirmations {
            return Err(Error::NotEnoughConfirmations);
        }
        Ok((parsed, at))
    }

    /// What a user gets from `vault` for `amount` of XMR the operator failed to deliver.
    ///
    /// An active vault pays the XMR value plus the penalty, at the current
    /// price; a liquidated one pays its fixed pro-rata rate. Either way capped
    /// at the vault's collateral.
    pub(crate) fn default_payout(&self, vault: &Vault, amount: Piconero, now: Time) -> Result<Collateral, Error> {
        let pay = match &vault.status {
            VaultStatus::Liquidated(l) => liquidation_share(l, amount)?,
            VaultStatus::Active => {
                let price = self.fresh_price(now)?;
                value(amount, penalised(price, self.params.penalty_bps)?, false)?
            }
        };
        Ok(pay.min(vault.collateral))
    }
}

/// Collateral needed to back `obligations` at `ratio_bps`, rounded up.
pub(crate) fn required_collateral(obligations: u128, ratio_bps: u32, price: u128) -> Result<Collateral, Error> {
    mul_div(obligations * u128::from(ratio_bps), price, u128::from(PICONERO_PER_XMR) * 10_000, true)
        .ok_or(Error::Overflow)
}

/// The value of `amount` piconero at `price` collateral units per XMR.
pub(crate) fn value(amount: Piconero, price: u128, round_up: bool) -> Result<Collateral, Error> {
    mul_div(u128::from(amount), price, u128::from(PICONERO_PER_XMR), round_up).ok_or(Error::Overflow)
}

/// `price` increased by `penalty_bps`.
pub(crate) fn penalised(price: u128, penalty_bps: u32) -> Result<u128, Error> {
    mul_div(price, 10_000 + u128::from(penalty_bps), 10_000, false).ok_or(Error::Overflow)
}

/// A liquidated vault's payout for `amount`: its pro-rata share, capped after
/// an under-collateralised liquidation. Rounded down.
pub(crate) fn liquidation_share(l: &crate::Liquidation, amount: Piconero) -> Result<Collateral, Error> {
    if l.obligations == 0 {
        return Ok(0);
    }
    let share = mul_div(u128::from(amount), l.collateral, l.obligations, false).ok_or(Error::Overflow)?;
    match l.cap_per_xmr {
        Some(cap) => Ok(share.min(value(amount, cap, false)?)),
        None => Ok(share),
    }
}

pub(crate) fn done<T>(value: T) -> Outcome<T> {
    Outcome { value, effects: alloc::vec::Vec::new() }
}
