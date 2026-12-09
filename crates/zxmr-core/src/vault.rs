use alloc::vec;

use zxmr_monero::{
    block::InclusionProof, chain::ChainView, key_image::KeyImageProof, keys::Address, payment::OutputProof,
    tx::TxEvidence, Hash,
};

use crate::{
    state::{done, required_collateral},
    Bridge, Collateral, Context, DepositTerms, Effect, Error, Outcome, OutputStatus, RegisteredOutput, Vault, VaultId,
    VaultStatus,
};

/// What a payment proof for a surplus output of `vault`'s reserve commits to.
pub fn surplus_message(vault: VaultId) -> Hash {
    zxmr_monero::payment::message(b"zXMR surplus", &vault.to_le_bytes())
}

impl Bridge {
    /// Open a vault whose reserve receives XMR at `reserve_address` (a
    /// standard address), locking `collateral` from the caller, who becomes
    /// its operator. New deposits pay the bond and fee of `terms`.
    pub fn register_vault(
        &mut self,
        ctx: &Context,
        reserve_address: Address,
        collateral: Collateral,
        terms: DepositTerms,
    ) -> Result<Outcome<VaultId>, Error> {
        self.check_terms(&terms)?;
        if reserve_address.subaddress {
            return Err(Error::SubaddressReserve);
        }
        reserve_address.decode()?;
        if self.reserve_spend_keys.contains(&reserve_address.spend) {
            return Err(Error::DuplicateReserveKey);
        }
        let id = self.alloc_id();
        self.reserve_spend_keys.insert(reserve_address.spend);
        self.vaults.insert(
            id,
            Vault {
                id,
                operator: ctx.caller,
                reserve_address,
                collateral,
                issued: 0,
                to_be_issued: 0,
                to_be_redeemed: 0,
                held: 0,
                accepting_deposits: true,
                terms,
                open_challenges: 0,
                status: VaultStatus::Active,
            },
        );
        Ok(Outcome { value: id, effects: vec![Effect::LockCollateral { from: ctx.caller, amount: collateral }] })
    }

    /// Change the bond and fee of new deposits (operator only). Deposits
    /// already requested keep the terms they were requested under.
    pub fn set_deposit_terms(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        terms: DepositTerms,
    ) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        self.check_terms(&terms)?;
        self.vaults.get_mut(&vault).expect("checked").terms = terms;
        Ok(done(()))
    }

    /// Terms are valid if the fee is at most the bond, and the bond at most
    /// `max_bond_bps`.
    pub(crate) fn check_terms(&self, terms: &DepositTerms) -> Result<(), Error> {
        if terms.fee_bps <= terms.bond_bps && terms.bond_bps <= self.params.max_bond_bps {
            Ok(())
        } else {
            Err(Error::InvalidTerms)
        }
    }

    /// Add collateral to an active vault (operator only).
    pub fn add_collateral(&mut self, ctx: &Context, vault: VaultId, amount: Collateral) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        let collateral = v.collateral.checked_add(amount).ok_or(Error::Overflow)?;
        self.vaults.get_mut(&vault).expect("checked").collateral = collateral;
        Ok(Outcome { value: (), effects: vec![Effect::LockCollateral { from: ctx.caller, amount }] })
    }

    /// Withdraw collateral (operator only), keeping the secure ratio over the
    /// vault's obligations. Refused while a spend report is open.
    pub fn withdraw_collateral(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Collateral,
    ) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        if v.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        let left = v.collateral.checked_sub(amount).ok_or(Error::InsufficientCollateral)?;
        if v.obligations() > 0 {
            let price = self.fresh_price(ctx.now)?;
            if left < required_collateral(v.obligations(), self.params.secure_ratio_bps, price)? {
                return Err(Error::InsufficientCollateral);
            }
        }
        self.vaults.get_mut(&vault).expect("checked").collateral = left;
        Ok(Outcome { value: (), effects: vec![Effect::PayCollateral { to: ctx.caller, amount }] })
    }

    /// Open or close a vault to new deposits (operator only).
    pub fn set_accepting_deposits(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        accepting: bool,
    ) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        self.vaults.get_mut(&vault).expect("checked").accepting_deposits = accepting;
        Ok(done(()))
    }

    /// Stop watching a registered reserve output the vault does not need (operator only).
    ///
    /// Allowed while the vault's other registered outputs still hold at least
    /// what it owes (issued plus to be redeemed): for instance the XMR left
    /// behind by a redemption the user took in collateral.
    pub fn release_output(&mut self, ctx: &Context, key_image: &Hash) -> Result<Outcome<()>, Error> {
        let out = *self.outputs.get(key_image).ok_or(Error::UnknownOutput)?;
        if out.status != OutputStatus::Live {
            return Err(Error::WrongStatus);
        }
        let v = self.active_vault(out.vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        if v.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        let held = v.held.checked_sub(out.amount).ok_or(Error::Overflow)?;
        if u128::from(held) < u128::from(v.issued) + u128::from(v.to_be_redeemed) {
            return Err(Error::WouldUnderback);
        }
        self.vaults.get_mut(&out.vault).expect("checked").held = held;
        self.outputs.get_mut(key_image).expect("checked").status = OutputStatus::Released;
        Ok(done(()))
    }

    /// Register an output paying the vault's reserve that is not a deposit, such as XMR
    /// the operator adds to cover fees (operator only). Nothing is minted.
    #[allow(clippy::too_many_arguments)]
    pub fn register_surplus_output(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        chain: &impl ChainView,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
        output: &OutputProof,
        key_image: &Hash,
        key_image_proof: &KeyImageProof,
    ) -> Result<Outcome<()>, Error> {
        let v = self.active_vault(vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        let (parsed, _) = self.confirmed_tx(chain, tx, inclusion)?;
        let paid = self.check_incoming(v, &parsed, output, &surplus_message(vault))?;
        self.check_key_image(&paid.one_time_key, key_image, key_image_proof)?;
        let held = v.held.checked_add(paid.amount).ok_or(Error::Overflow)?;
        self.counted_output_keys.insert(paid.one_time_key);
        self.outputs.insert(
            *key_image,
            RegisteredOutput {
                vault,
                one_time_key: paid.one_time_key,
                amount: paid.amount,
                status: OutputStatus::Live,
            },
        );
        self.vaults.get_mut(&vault).expect("checked").held = held;
        Ok(done(()))
    }
}
