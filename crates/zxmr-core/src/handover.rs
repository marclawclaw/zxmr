use zxmr_monero::{key_image::KeyImageProof, wide::mul_div, Hash};

use crate::{
    market::{lock, pay},
    state::{done, required_collateral, value},
    Bridge, Collateral, Context, Error, Handover, HandoverId, HandoverStatus, LiquidationReason, Outcome, OutputStatus,
    Piconero, RegisteredOutput, VaultId, VaultStatus,
};

impl Bridge {
    /// Ask to hand `amount` of the vault's zXMR obligations, and the XMR
    /// behind them, over to another vault of the market (operator only).
    ///
    /// The operator locks a griefing bond of `handover_bond_bps` of the
    /// amount's value, in the vault's collateral token: returned when the
    /// handover is paid, forfeit to the accepting vault if it never is. The
    /// amount is set aside: redemptions cannot take it until the handover is
    /// paid or cancelled.
    pub fn request_handover(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Piconero,
    ) -> Result<Outcome<HandoverId>, Error> {
        let v = self.operated(ctx, vault)?;
        let params = self.params_of(v)?;
        if amount < params.min_amount {
            return Err(Error::AmountTooSmall);
        }
        if amount > v.issued - v.handing_over {
            return Err(Error::ExceedsIssued);
        }
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let bond = mul_div(value(amount, price, true)?, u128::from(params.handover_bond_bps), 10_000, true)
            .ok_or(Error::Overflow)?;
        let token = self.token_of(v).expect("vault's token");
        self.add_bond(token, bond)?;
        let id = self.alloc_id();
        self.vaults.get_mut(&vault).expect("checked").handing_over += amount;
        self.handovers.insert(id, Handover { id, from: vault, amount, bond, status: HandoverStatus::Requested });
        Ok(Outcome { value: id, effects: lock(token, ctx.caller, bond) })
    }

    /// Take a requested handover into `vault` (its operator only).
    ///
    /// The vault must be in the same market, operating and not winding down,
    /// its operator approved with a cap that covers it, and its collateral
    /// must cover everything it is committed to plus the handover at the
    /// secure ratio. It holds that capacity until the old vault pays its
    /// reserve, within `handover_period`.
    pub fn accept_handover(
        &mut self,
        ctx: &Context,
        handover: HandoverId,
        vault: VaultId,
    ) -> Result<Outcome<()>, Error> {
        let h = *self.handovers.get(&handover).ok_or(Error::UnknownHandover)?;
        if h.status != HandoverStatus::Requested {
            return Err(Error::WrongStatus);
        }
        let from = self.active_vault(h.from)?;
        let v = self.operated(ctx, vault)?;
        if v.id == from.id || v.market != from.market {
            return Err(Error::WrongVault);
        }
        if v.exit.is_some() {
            return Err(Error::VaultExiting);
        }
        let m = self.market_ref(v.market)?;
        let cap = m.approvals.get(&v.operator).ok_or(Error::NotApproved)?.cap;
        let committed = v.committed() + u128::from(h.amount);
        if committed > u128::from(cap) {
            return Err(Error::OverCap);
        }
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let ratio = self.collateral_of(v)?.spec.secure_ratio_bps;
        if v.collateral < required_collateral(committed, ratio, price)? {
            return Err(Error::InsufficientCollateral);
        }
        let deadline = ctx.now.saturating_add(m.params.handover_period);
        self.vaults.get_mut(&vault).expect("checked").to_be_received += h.amount;
        self.handovers.get_mut(&handover).expect("checked").status = HandoverStatus::Accepted { to: vault, deadline };
        Ok(done(()))
    }

    /// Withdraw or cancel a handover that was not paid.
    ///
    /// The old vault's operator may withdraw one nobody accepted, and gets
    /// its bond back. Once accepted, anyone may cancel it after its deadline,
    /// or at once if either vault stopped operating: the bond then goes to the
    /// accepting vault's operator, unless that vault is the one that stopped.
    pub fn cancel_handover(&mut self, ctx: &Context, handover: HandoverId) -> Result<Outcome<Collateral>, Error> {
        let h = *self.handovers.get(&handover).ok_or(Error::UnknownHandover)?;
        let from = self.vault_ref(h.from)?;
        let token = self.token_of(from).expect("vault's token");
        let from_active = from.status == VaultStatus::Active;
        let to_bond = match h.status {
            HandoverStatus::Requested => {
                if from_active && ctx.caller != from.operator {
                    return Err(Error::Unauthorized);
                }
                None
            }
            HandoverStatus::Accepted { to, deadline } => {
                let dest = self.vault_ref(to)?;
                let to_active = dest.status == VaultStatus::Active;
                if from_active && to_active && ctx.now <= deadline {
                    return Err(Error::DeadlineNotPassed);
                }
                Some((to, to_active.then_some(dest.operator)))
            }
            _ => return Err(Error::WrongStatus),
        };
        let recipient = match to_bond {
            Some((_, Some(operator))) => operator,
            _ => from.operator,
        };
        if let Some((to, _)) = to_bond {
            let dest = self.vaults.get_mut(&to).expect("checked");
            dest.to_be_received -= h.amount;
        }
        let from = self.vaults.get_mut(&h.from).expect("checked");
        from.handing_over -= h.amount;
        self.take_bond(token, h.bond);
        self.handovers.get_mut(&handover).expect("checked").status = HandoverStatus::Cancelled;
        Ok(Outcome { value: h.bond, effects: pay(token, recipient, h.bond) })
    }

    /// Register the key image of the output that paid a handover into the
    /// accepting vault's reserve, which then counts it as held (anyone may
    /// submit it, but only that vault's operator can produce the proof).
    pub fn register_handover_key_image(
        &mut self,
        _ctx: &Context,
        handover: HandoverId,
        key_image: &Hash,
        proof: &KeyImageProof,
    ) -> Result<Outcome<()>, Error> {
        let h = *self.handovers.get(&handover).ok_or(Error::UnknownHandover)?;
        let HandoverStatus::Paid { to, output, .. } = h.status else {
            return Err(Error::WrongStatus);
        };
        let v = self.active_vault(to)?;
        self.check_key_image(&output.one_time_key, key_image, proof)?;
        let held = v.held.checked_add(output.amount).ok_or(Error::Overflow)?;
        self.outputs.insert(
            *key_image,
            RegisteredOutput {
                vault: to,
                one_time_key: output.one_time_key,
                amount: output.amount,
                status: OutputStatus::Live,
            },
        );
        self.vaults.get_mut(&to).expect("checked").held = held;
        self.handovers.get_mut(&handover).expect("checked").status = HandoverStatus::Done { to, key_image: *key_image };
        Ok(done(()))
    }

    /// The accepting vault did not register a paid handover's key image in
    /// time, so its reserve holds XMR the bridge cannot watch: forfeit its
    /// collateral as for a theft (anyone may call; the caller gets the
    /// reporter's reward).
    pub fn slash_handover(&mut self, ctx: &Context, handover: HandoverId) -> Result<Outcome<Collateral>, Error> {
        let h = *self.handovers.get(&handover).ok_or(Error::UnknownHandover)?;
        let HandoverStatus::Paid { to, deadline, .. } = h.status else {
            return Err(Error::WrongStatus);
        };
        if ctx.now <= deadline {
            return Err(Error::DeadlineNotPassed);
        }
        self.active_vault(to)?;
        let (reward, effects) =
            self.forfeit(to, LiquidationReason::UnregisteredHandover { handover }, ctx.caller, ctx.now);
        Ok(Outcome { value: reward, effects })
    }
}
