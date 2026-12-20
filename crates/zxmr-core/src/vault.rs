use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;

use monero_lightclient::{
    block::InclusionProof, chain::ChainView, key_image::KeyImageProof, keys::Address, message::MessageSignature,
    payment::OutputProof, tx::TxEvidence, Hash,
};

use crate::{
    market::{lock, pay},
    state::{done, required_collateral},
    AccountId, Bridge, Collateral, CollateralIndex, Context, DepositTerms, Error, Exit, ExitKind, MarketId, Outcome,
    OutputStatus, RegisteredOutput, Vault, VaultId, VaultStatus,
};

/// The text a reserve wallet signs, with its spend key, to open a vault in
/// `market` for `operator`.
/// `domain` is the market's ([`crate::Market::domain`]).
pub fn reserve_message(domain: &Hash, operator: &AccountId) -> String {
    let mut operator_hex = String::with_capacity(64);
    for b in operator {
        let _ = write!(operator_hex, "{b:02x}");
    }
    let mut domain_hex = String::with_capacity(64);
    for b in domain {
        let _ = write!(domain_hex, "{b:02x}");
    }
    format!("zXMR reserve of operator {operator_hex} in market {domain_hex}")
}

/// What a payment proof for a surplus output of `vault`'s reserve commits
/// to, in a market of domain `domain`.
pub fn surplus_message(domain: &Hash, vault: VaultId) -> Hash {
    let mut data = [0u8; 40];
    data[..32].copy_from_slice(domain);
    data[32..].copy_from_slice(&vault.to_le_bytes());
    monero_lightclient::payment::message(b"zXMR surplus", &data)
}

impl Bridge {
    /// Open a vault in `market` whose reserve receives XMR at
    /// `reserve_address` (a standard address), locking `collateral` of the
    /// market's collateral token `collateral_index` from the caller, who
    /// becomes its operator. The caller must have no other open vault there,
    /// and post at least the token's minimum
    /// ([`crate::CollateralSpec::min_collateral`], `BelowMinimumCollateral`).
    /// New deposits pay the bond and operator fee of `terms`.
    ///
    /// The caller need not be approved: a vault whose operator is not
    /// approved waits for the curator ([`Bridge::waiting_for_approval`]).
    /// It holds its collateral, reserve and terms but takes no deposit and
    /// accepts no handover (`NotApproved`), and its operator may close it at
    /// once ([`Bridge::close_vault`]); it opens to deposits as soon as the
    /// operator is approved, before or after the vault was registered.
    ///
    /// `ownership` is the reserve wallet's signature with its spend key of
    /// [`reserve_message`] for this market and caller (the wallet RPC's
    /// `sign` with `signature_type: "spend"`), so nobody can claim an address
    /// it does not control: a reserve's spend key is unique across markets,
    /// and a redemption may not be paid to one.
    #[allow(clippy::too_many_arguments)]
    pub fn register_vault(
        &mut self,
        ctx: &Context,
        market: MarketId,
        collateral_index: CollateralIndex,
        reserve_address: Address,
        ownership: &MessageSignature,
        collateral: Collateral,
        terms: DepositTerms,
    ) -> Result<Outcome<VaultId>, Error> {
        let m = self.market_ref(market)?;
        if self.operator_vault(market, &ctx.caller).is_some() {
            return Err(Error::AlreadyHasVault);
        }
        let c = m.collaterals.get(usize::from(collateral_index)).ok_or(Error::UnknownCollateral)?;
        if c.retired {
            return Err(Error::CollateralRetired);
        }
        if collateral < c.spec.min_collateral {
            return Err(Error::BelowMinimumCollateral);
        }
        let token = c.spec.token;
        self.check_terms(market, &terms)?;
        if reserve_address.subaddress {
            return Err(Error::SubaddressReserve);
        }
        reserve_address.decode()?;
        if self.reserve_spend_keys.contains(&reserve_address.spend) {
            return Err(Error::DuplicateReserveKey);
        }
        let domain = self.market_ref(market)?.domain;
        ownership.verify_to_checked(&reserve_address, reserve_message(&domain, &ctx.caller).as_bytes())?;
        let id = self.alloc_id();
        self.reserve_spend_keys.add(reserve_address.spend);
        self.operator_vaults.insert((market, ctx.caller), id);
        self.vaults.insert(
            id,
            Vault {
                id,
                market,
                operator: ctx.caller,
                collateral_index,
                reserve_address,
                collateral,
                issued: 0,
                to_be_issued: 0,
                unpaid: 0,
                to_be_redeemed: 0,
                to_be_received: 0,
                left_over: 0,
                handing_over: 0,
                exit: None,
                flagged_at: None,
                last_redemption_deadline: 0,
                held: 0,
                accepting_deposits: true,
                terms,
                open_challenges: 0,
                status: VaultStatus::Active,
                live_outputs: Vec::new(),
                paid_handovers: Vec::new(),
            },
        );
        Ok(Outcome { value: id, effects: lock(market, token, ctx.caller, collateral) })
    }

    /// Change the bond and operator fee of new deposits (operator only). Deposits
    /// already requested keep the terms they were requested under.
    pub fn set_deposit_terms(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        terms: DepositTerms,
    ) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        self.check_terms(v.market, &terms)?;
        self.vaults.get_mut(&vault).expect("checked").terms = terms;
        Ok(done(()))
    }

    /// Terms are valid if the bond covers the operator's and the curator's
    /// fees, and is at most the market's `max_bond_bps`.
    pub(crate) fn check_terms(&self, market: MarketId, terms: &DepositTerms) -> Result<(), Error> {
        let p = &self.market_ref(market)?.params;
        let fees = u64::from(terms.operator_fee_bps) + u64::from(p.curator_fee_bps);
        if fees <= u64::from(terms.bond_bps) && terms.bond_bps <= p.max_bond_bps {
            Ok(())
        } else {
            Err(Error::InvalidTerms)
        }
    }

    /// Add collateral to an active vault (operator only). A vault flagged
    /// under its liquidation ratio that this makes healthy, at a fresh price,
    /// is no longer flagged.
    pub fn add_collateral(&mut self, ctx: &Context, vault: VaultId, amount: Collateral) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        let collateral = v.collateral.checked_add(amount).ok_or(Error::Overflow)?;
        let (market, token) = (v.market, self.token_of(v).expect("vault's token"));
        let mut after = v.clone();
        after.collateral = collateral;
        let healthy = after.flagged_at.is_some() && self.below_liquidation_ratio(&after, ctx.now) == Ok(false);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.collateral = collateral;
        if healthy {
            v.flagged_at = None;
        }
        Ok(Outcome { value: (), effects: lock(market, token, ctx.caller, amount) })
    }

    /// Withdraw collateral (operator only), keeping the secure ratio over what
    /// the vault owes and the handovers it accepted. Refused while a spend
    /// report is open.
    pub fn withdraw_collateral(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Collateral,
    ) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        if v.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        let left = v.collateral.checked_sub(amount).ok_or(Error::InsufficientCollateral)?;
        // An operator the curator has not approved has issued nothing: it
        // leaves with all of it by closing the vault, and withdraws no
        // further than the minimum it registered with otherwise.
        if self.is_waiting(v) && left < self.collateral_of(v)?.spec.min_collateral {
            return Err(Error::BelowMinimumCollateral);
        }
        if v.committed() > 0 {
            let price = self.vault_price(v, ctx.now)?;
            let ratio = self.collateral_of(v)?.spec.secure_ratio_bps;
            if left < required_collateral(v.committed(), ratio, price)? {
                return Err(Error::InsufficientCollateral);
            }
        }
        let (market, token) = (v.market, self.token_of(v).expect("vault's token"));
        self.vaults.get_mut(&vault).expect("checked").collateral = left;
        Ok(Outcome { value: (), effects: pay(market, token, ctx.caller, amount) })
    }

    /// Open or close a vault to new deposits (operator only). A vault that is
    /// winding down cannot reopen.
    pub fn set_accepting_deposits(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        accepting: bool,
    ) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        if accepting && v.exit.is_some() {
            return Err(Error::VaultExiting);
        }
        self.vaults.get_mut(&vault).expect("checked").accepting_deposits = accepting;
        Ok(done(()))
    }

    /// Start winding the vault down (operator only): it takes no more
    /// deposits and accepts no handovers, and the market's rules are frozen
    /// for it as they are now, so a curator's change executed later, even
    /// one already proposed, does not reach it. Like a removed vault it must
    /// owe nothing within `removal_notice`: holders redeem, the operator
    /// hands its obligations over, or announces that it settles them with
    /// [`Bridge::announce_settlement`]; otherwise anyone may liquidate it with
    /// [`Bridge::liquidate_exited`]. Its operator closes it with
    /// [`Bridge::close_vault`] once it owes nothing.
    pub fn leave(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<()>, Error> {
        let v = self.operated(ctx, vault)?;
        if v.exit.is_some() {
            return Err(Error::VaultExiting);
        }
        let params = self.market_ref(v.market)?.params.clone();
        let deadline = ctx.now.saturating_add(params.removal_notice);
        let v = self.vaults.get_mut(&vault).expect("checked");
        v.exit = Some(Exit { kind: ExitKind::Leaving, deadline, params, settling: None });
        v.accepting_deposits = false;
        Ok(done(()))
    }

    /// Close a vault that owes nothing (operator only): no zXMR issued, no
    /// deposit, redemption or handover in progress, no open spend report. All
    /// its collateral comes back, its registered outputs are released, and its
    /// reserve's spend key is freed, with the operator's place in the market:
    /// it may register again. There is no delay: a vault still waiting for
    /// approval ([`Bridge::waiting_for_approval`]) has issued nothing, and
    /// closes in one transaction, whatever it posted.
    pub fn close_vault(&mut self, ctx: &Context, vault: VaultId) -> Result<Outcome<Collateral>, Error> {
        let v = self.operated(ctx, vault)?;
        if v.committed() > 0 || v.handing_over > 0 {
            return Err(Error::ObligationsOutstanding);
        }
        if v.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        let (market, token) = (v.market, self.token_of(v).expect("vault's token"));
        let spend_key = v.reserve_address.spend;
        let operator = v.operator;
        self.release_all(vault);
        self.reserve_spend_keys.remove(&spend_key);
        self.operator_vaults.remove(&(market, operator));
        let v = self.vaults.get_mut(&vault).expect("checked");
        let amount = core::mem::take(&mut v.collateral);
        v.held = 0;
        v.accepting_deposits = false;
        v.status = VaultStatus::Closed;
        Ok(Outcome { value: amount, effects: pay(market, token, ctx.caller, amount) })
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
        let v = self.operated(ctx, out.vault)?;
        if v.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        let held = v.held.checked_sub(out.amount).ok_or(Error::Overflow)?;
        if u128::from(held) < u128::from(v.issued) + u128::from(v.to_be_redeemed) {
            return Err(Error::WouldUnderback);
        }
        let spare = held - v.issued - v.to_be_redeemed;
        let v = self.vaults.get_mut(&out.vault).expect("checked");
        v.held = held;
        v.left_over = v.left_over.min(spare);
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
        let v = self.operated(ctx, vault)?;
        let (parsed, _) = self.confirmed_tx(chain, v, tx, inclusion)?;
        let paid = self.check_incoming(v, &parsed, output, &surplus_message(&self.domain_of(v), vault))?;
        self.check_key_image(v, &paid.one_time_key, key_image, key_image_proof)?;
        let held = v.held.checked_add(paid.amount).ok_or(Error::Overflow)?;
        self.counted_output_keys.add((self.attestation_of(v), paid.one_time_key));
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

    /// Release every live registered output of `vault`.
    pub(crate) fn release_all(&mut self, vault: VaultId) {
        for ki in self.live_outputs(vault) {
            self.outputs.get_mut(&ki).expect("found").status = OutputStatus::Released;
        }
    }

    /// Whether `vault` waits for its operator's approval: it is operating,
    /// not winding down, and its operator has no approval in the market. It
    /// has taken no deposit and accepted no handover, since both need the
    /// approval (`NotApproved`), and a curator's removal of an operator
    /// starts the vault's wind-down, so it is no longer waiting. Approving
    /// the operator, before or after it registers, ends the wait with no
    /// further step.
    pub(crate) fn is_waiting(&self, v: &Vault) -> bool {
        v.status == VaultStatus::Active
            && v.exit.is_none()
            && self.markets.get(&v.market).is_some_and(|m| !m.approvals.contains_key(&v.operator))
    }

    /// Whether the vault `vault` waits for its operator's approval; false for an
    /// unknown one.
    pub fn waiting_for_approval(&self, vault: VaultId) -> bool {
        self.vaults.get(&vault).is_some_and(|v| self.is_waiting(v))
    }

    /// The active vault `vault`, if the caller operates it.
    pub(crate) fn operated(&self, ctx: &Context, vault: VaultId) -> Result<&Vault, Error> {
        let v = self.active_vault(vault)?;
        if v.operator != ctx.caller {
            return Err(Error::Unauthorized);
        }
        Ok(v)
    }
}
