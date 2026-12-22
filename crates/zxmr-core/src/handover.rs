use monero_lightclient::{key_image::KeyImageProof, wide::mul_div, Hash};

use crate::{
    market::{lock, pay},
    state::{done, required_collateral},
    Bridge, Collateral, Context, Error, Handover, HandoverId, HandoverStatus, LiquidationReason, Outcome, OutputStatus,
    Piconero, RegisteredOutput, VaultId, VaultStatus,
};

impl Bridge {
    /// Ask to hand `amount` of the vault's zXMR obligations, and the XMR
    /// behind them, over to another vault of the market (operator only).
    ///
    /// The operator locks a griefing bond of `handover_bond_bps` of the
    /// collateral backing the amount (its share of what the vault owes), in
    /// the vault's collateral token. It needs no price, so a vault whose feed
    /// has stopped can still hand its obligations over. It is returned when the
    /// handover is paid, paid to the accepting operator if it never is (see
    /// [`Bridge::cancel_handover`]). The amount is at least `min_amount`,
    /// unless it is everything the vault has left to hand over. Nothing is set
    /// aside until a vault accepts it.
    pub fn request_handover(
        &mut self,
        ctx: &Context,
        vault: VaultId,
        amount: Piconero,
    ) -> Result<Outcome<HandoverId>, Error> {
        let v = self.operated(ctx, vault)?;
        let params = self.params_of(v)?;
        let available = v.issued - v.handing_over;
        if amount > available {
            return Err(Error::ExceedsIssued);
        }
        if amount == 0 || (amount < params.min_amount && amount != available) {
            return Err(Error::AmountTooSmall);
        }
        // `amount` is part of `issued`, so `liable` is not zero.
        let backing = mul_div(v.collateral, u128::from(amount), v.liable(), true).ok_or(Error::Overflow)?;
        let bond = mul_div(backing, u128::from(params.handover_bond_bps), 10_000, true).ok_or(Error::Overflow)?;
        let (market, token) = (v.market, self.token_of(v).expect("vault's token"));
        self.add_bond(token, bond)?;
        let id = self.alloc_id();
        self.handovers.insert(id, Handover { id, from: vault, amount, bond, status: HandoverStatus::Requested });
        Ok(Outcome { value: id, effects: lock(market, token, ctx.caller, bond) })
    }

    /// Take a requested handover into `vault` (its operator only).
    ///
    /// The vault must be in the same market, operating and not winding down,
    /// with no spend report open and a collateral token not retired; its
    /// operator approved and the market's cap per operator covering it; and its collateral must
    /// cover everything it is committed to plus the handover at the secure
    /// ratio. The old vault must still have the amount to hand over: from now
    /// on redemptions cannot take it. The new vault holds that capacity until
    /// the old vault pays its reserve, within `handover_period` (and
    /// `payment_grace` more for the payment to confirm).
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
        if v.open_challenges > 0 {
            return Err(Error::OpenChallenge);
        }
        if h.amount > from.issued - from.handing_over {
            return Err(Error::ExceedsIssued);
        }
        if self.collateral_of(v)?.retired {
            return Err(Error::CollateralRetired);
        }
        let m = self.market_ref(v.market)?;
        if !m.approvals.contains(&v.operator) {
            return Err(Error::NotApproved);
        }
        let committed = v.committed() + u128::from(h.amount);
        if committed > u128::from(m.params.max_per_operator) {
            return Err(Error::OverCap);
        }
        let price = self.fresh_price(v.market, v.collateral_index, ctx.now)?;
        let ratio = self.collateral_of(v)?.spec.secure_ratio_bps;
        if v.collateral < required_collateral(committed, ratio, price)? {
            return Err(Error::InsufficientCollateral);
        }
        let deadline = ctx.now.saturating_add(self.params_of(from)?.handover_period);
        self.vaults.get_mut(&vault).expect("checked").to_be_received += h.amount;
        self.vaults.get_mut(&h.from).expect("checked").handing_over += h.amount;
        self.handovers.get_mut(&handover).expect("checked").status = HandoverStatus::Accepted { to: vault, deadline };
        Ok(done(()))
    }

    /// Withdraw or cancel a handover that was not paid. Returns the bond.
    ///
    /// * Not yet accepted: the old operator may withdraw it at any time, and
    ///   anyone once the old vault stopped operating. The bond goes back to
    ///   the old operator.
    /// * Accepted: anyone may cancel it `payment_grace` after its deadline
    ///   (and not while the market's attestation is behind: see `max_chain_lag`),
    ///   or at once if the old vault stopped operating; the bond then goes to
    ///   the accepting operator, for the capacity it held (or back to the old
    ///   operator if the accepting vault stopped operating too). The old
    ///   operator may cancel it at once if the accepting vault stopped
    ///   operating or has a spend report open, and gets the bond back: it
    ///   should not pay a vault that may be slashed.
    pub fn cancel_handover(&mut self, ctx: &Context, handover: HandoverId) -> Result<Outcome<Collateral>, Error> {
        let h = *self.handovers.get(&handover).ok_or(Error::UnknownHandover)?;
        let from = self.vault_ref(h.from)?;
        let (market, token) = (from.market, self.token_of(from).expect("vault's token"));
        let from_active = from.status == VaultStatus::Active;
        let (accepted_by, recipient) = match h.status {
            HandoverStatus::Requested => {
                if from_active && ctx.caller != from.operator {
                    return Err(Error::Unauthorized);
                }
                (None, from.operator)
            }
            HandoverStatus::Accepted { to, deadline } => {
                let dest = self.vault_ref(to)?;
                let to_active = dest.status == VaultStatus::Active;
                let grace = self.params_of(from)?.payment_grace;
                let unsafe_to_pay = !to_active || dest.open_challenges > 0;
                let recipient = if ctx.caller == from.operator && unsafe_to_pay {
                    from.operator
                } else {
                    if from_active {
                        self.check_deadline(ctx, from, deadline.saturating_add(grace))?;
                    }
                    if to_active {
                        dest.operator
                    } else {
                        from.operator
                    }
                };
                (Some(to), recipient)
            }
            _ => return Err(Error::WrongStatus),
        };
        if let Some(to) = accepted_by {
            let dest = self.vaults.get_mut(&to).expect("checked");
            dest.to_be_received -= h.amount;
            // A liquidated acceptor counted the handover; its holders share
            // the collateral without it.
            if let VaultStatus::Liquidated(l) = &mut dest.status {
                l.obligations -= u128::from(h.amount);
            }
            self.vaults.get_mut(&h.from).expect("checked").handing_over -= h.amount;
        }
        self.take_bond(token, h.bond);
        self.handovers.get_mut(&handover).expect("checked").status = HandoverStatus::Cancelled;
        Ok(Outcome { value: h.bond, effects: pay(market, token, recipient, h.bond) })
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
        self.check_key_image(v, &output.one_time_key, key_image, proof)?;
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
    /// collateral as for a theft (anyone may call). Unlike [`Bridge::slash`],
    /// which rewards whoever reported the spend, there is no report here: the
    /// caller gets the reporter's reward. Returns the reward.
    pub fn slash_handover(&mut self, ctx: &Context, handover: HandoverId) -> Result<Outcome<Collateral>, Error> {
        let h = *self.handovers.get(&handover).ok_or(Error::UnknownHandover)?;
        let HandoverStatus::Paid { to, deadline, .. } = h.status else {
            return Err(Error::WrongStatus);
        };
        self.check_deadline(ctx, self.active_vault(to)?, deadline)?;
        let (reward, effects) =
            self.forfeit(to, LiquidationReason::UnregisteredHandover { handover }, ctx.caller, ctx.now);
        Ok(Outcome { value: reward, effects })
    }
}
