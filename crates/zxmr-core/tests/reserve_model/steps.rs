//! The steps anyone may take, each one call of the bridge's public operation.

use monero_lightclient::{attestation::StallHistory, block::InclusionProof, sim::SimWallet, Hash};
use zxmr_core::{
    AccountId, Bridge, ChainClock, Checked, Context, DepositStatus, DepositTerms, Error, HandoverStatus, Outcome,
    OutputClaim, OutputUse, Piconero, ProvenUse, RedemptionStatus, SpendOutputUse, Time,
};

use super::{
    chain::{Menu, ModelChain, Payee, Place},
    common::{
        acct, feed_data, World, ALICE, FEED, FEED_PROGRAM, OPERATOR, OPERATOR2, PRICE, TERMS, TOKEN, WATCHER, XMR,
    },
    properties::Tokens,
};

const HOUR: Time = 3600;
/// Past every deadline of `common::test_params` but a wind-down's.
const LONG: Time = 31 * HOUR;
/// XMR ten times dearer: 4 XMR is then worth more than vault 0's collateral,
/// so that a liquidation draws on the market's stake.
const HIGH: u128 = 10 * PRICE;

/// What a search may do: its bounds.
#[derive(Clone, Copy)]
pub struct Scenario {
    pub name: &'static str,
    /// The Monero transactions that may be mined ([`Menu::new`]).
    pub txs: &'static [&'static str],
    /// How many redemptions may be requested, of 1 XMR each.
    pub redemptions: u8,
    /// How many handovers may be requested, of 2 XMR each, to vault 1.
    pub handovers: u8,
    /// How many deposits may be requested, of 1 XMR each.
    pub deposits: u8,
    /// Whether spends may be justified over several calls too.
    pub in_steps: bool,
    /// Whether the operator may release outputs.
    pub release: bool,
    /// Whether the price may jump and vault 0 be liquidated under its ratio.
    pub price_jump: bool,
    /// Whether vault 0 may leave, settle, or be liquidated past its deadline.
    pub exit: bool,
    /// How many mined transactions a reorganisation may orphan.
    pub reorgs: u8,
    /// How often an hour may pass (a liquidation's delay).
    pub hours: u8,
    /// How often 31 hours may pass (a payment's, a justification's, a key image's deadline).
    pub days: u8,
    /// Whether backing must hold for the outputs that exist on Monero too.
    pub on_monero: bool,
    /// Whether the search must meet the known panic ([`State::known_panic`]).
    pub known_panic: bool,
}

impl Scenario {
    pub const NONE: Scenario = Scenario {
        name: "",
        txs: &[],
        redemptions: 0,
        handovers: 0,
        deposits: 0,
        in_steps: false,
        release: false,
        price_jump: false,
        exit: false,
        reorgs: 0,
        hours: 0,
        days: 0,
        on_monero: false,
        known_panic: false,
    };
}

/// One state: the real bridge, the modelled chain, and what is left of the bounds.
#[derive(Clone)]
pub struct State<'a> {
    pub bridge: Bridge,
    pub chain: ModelChain<'a>,
    pub tokens: Tokens,
    pub now: Time,
    pub price: u128,
    /// Requests, waits and reorganisations left.
    pub left: Left,
}

#[derive(Clone, Copy, Debug)]
pub struct Left {
    redemptions: u8,
    handovers: u8,
    deposits: u8,
    reorgs: u8,
    hours: u8,
    days: u8,
}

/// One step. Vaults, transactions and outputs by index.
#[derive(Clone, Debug)]
pub enum Step {
    Mine(usize),
    Reorganise(usize),
    Wait(Time),
    PriceJumps,
    Justify(usize, Vec<Option<SpendOutputUse>>),
    Open(usize),
    Claim(usize, u32, SpendOutputUse),
    ChangeKeyImage(usize, u32),
    Settle(usize),
    Cancel(usize),
    Report(usize, usize),
    Slash(usize, usize),
    RequestRedemption(usize),
    RedemptionDefault(u64),
    RequestHandover,
    AcceptHandover(u64),
    CancelHandover(u64, u8),
    HandoverKeyImage(u64),
    SlashHandover(u64),
    RequestDeposit,
    ProveDeposit(u64),
    DepositKeyImage(u64),
    DepositDefault(u64),
    CancelDeposit(u64),
    Surplus(usize),
    Release(usize, Hash),
    Flag(usize),
    LiquidateUnder(usize),
    Leave(usize),
    AnnounceSettlement(usize),
    SettleExit(usize),
    LiquidateExited(usize),
    RedeemLiquidated(usize, Piconero),
    Sweep(usize),
    Close(usize),
}

/// The start of every scenario: `World`'s market, vault 0 (OPERATOR) with 4
/// XMR deposited and minted to ALICE, vault 1 (OPERATOR2) empty.
pub struct Start {
    world: World,
    pub menu: Menu,
}

impl Start {
    pub fn new(s: &Scenario) -> Start {
        let mut w = World::new();
        let (_, _, first) = w.deposit(ALICE, 4 * XMR);
        let (second, wallet): (_, SimWallet) = w.second_vault();
        let (vaults, wallets) = ([w.vault, second], [w.reserve_wallet.clone(), wallet]);
        let menu = Menu::new(&mut w, &wallets, vaults, first, s.txs);
        w.set_price(PRICE);
        Start { world: w, menu }
    }

    pub fn state(&self, s: &Scenario) -> State<'_> {
        let bridge = self.world.bridge.clone();
        State {
            chain: ModelChain {
                menu: &self.menu,
                at: vec![Place::Unmined; self.menu.txs.len()],
                attestation: self.world.config.hash(),
            },
            tokens: Tokens {
                escrow: self.world.ledger.bridge_collateral.clone(),
                supply: self.world.ledger.supply.clone(),
            },
            now: self.world.now,
            price: PRICE,
            left: Left {
                redemptions: s.redemptions,
                handovers: s.handovers,
                deposits: s.deposits,
                reorgs: s.reorgs,
                hours: s.hours,
                days: s.days,
            },
            bridge,
        }
    }
}

fn operator(vault: usize) -> u8 {
    [OPERATOR, OPERATOR2][vault]
}

impl State<'_> {
    /// Every step worth trying here. The bridge refuses the ones it should:
    /// this leaves out only what could never be accepted, so that a check
    /// dropped from the bridge shows.
    pub fn steps(&self, s: &Scenario) -> Vec<Step> {
        let (b, left, menu) = (&self.bridge, &self.left, self.chain.menu);
        let mut out = Vec::new();
        let ids = 1..b.globals().next_id;
        if left.redemptions > 0 {
            out.extend([0, 1].map(Step::RequestRedemption));
        }
        if left.handovers > 0 {
            out.push(Step::RequestHandover);
        }
        if left.deposits > 0 {
            out.push(Step::RequestDeposit);
        }
        if left.hours > 0 {
            out.push(Step::Wait(HOUR));
        }
        if left.days > 0 {
            out.push(Step::Wait(LONG));
        }
        for id in ids {
            if b.redemption(id).is_some_and(|r| matches!(r.status, RedemptionStatus::Pending { .. })) {
                out.push(Step::RedemptionDefault(id));
            }
            match b.handover(id).map(|h| h.status) {
                Some(HandoverStatus::Requested) => {
                    out.extend([Step::AcceptHandover(id), Step::CancelHandover(id, OPERATOR)]);
                }
                Some(HandoverStatus::Accepted { .. }) => {
                    out.extend([Step::CancelHandover(id, OPERATOR), Step::CancelHandover(id, WATCHER)]);
                }
                Some(HandoverStatus::Paid { .. }) => {
                    out.extend([Step::HandoverKeyImage(id), Step::SlashHandover(id)]);
                }
                _ => {}
            }
            match b.deposit(id).map(|d| d.status) {
                Some(DepositStatus::AwaitingPayment { .. }) => {
                    out.extend([Step::ProveDeposit(id), Step::CancelDeposit(id)]);
                }
                Some(DepositStatus::AwaitingKeyImage { .. }) => {
                    out.extend([Step::DepositKeyImage(id), Step::DepositDefault(id)]);
                }
                _ => {}
            }
        }
        for (t, tx) in menu.txs.iter().enumerate() {
            if self.chain.can_mine(t) {
                out.push(Step::Mine(t));
            }
            let vault = menu.vaults[tx.vault];
            for (v, id) in menu.vaults.iter().enumerate() {
                if b.challenge(*id, &tx.sim.hash).is_some() {
                    out.push(Step::Slash(v, t));
                }
            }
            if let Some(p) = b.pending_justification(vault, &tx.sim.hash) {
                for (i, uses) in self.uses(t).into_iter().enumerate() {
                    match p.proven.iter().find(|p| p.index == i as u32) {
                        Some(_) if tx.outs[i].key_image.is_some() => out.push(Step::ChangeKeyImage(t, i as u32)),
                        Some(_) => {}
                        None => out.extend(uses.into_iter().map(|u| Step::Claim(t, i as u32, u))),
                    }
                }
                out.extend([Step::Settle(t), Step::Cancel(t)]);
            }
            if !self.chain.mined(t) {
                continue;
            }
            if left.reorgs > 0 && self.chain.is_leaf(t) {
                out.push(Step::Reorganise(t));
            }
            if tx.surplus_proof.is_some() {
                out.push(Step::Surplus(t));
                continue;
            }
            if !tx.deposit_proofs.is_empty() {
                continue;
            }
            out.push(Step::Report(tx.vault, t));
            // Every way to claim each output, or to leave it out.
            let mut ways: Vec<Vec<Option<SpendOutputUse>>> = vec![vec![]];
            for uses in self.uses(t) {
                let uses: Vec<_> = uses.into_iter().map(Some).chain([None]).collect();
                ways = ways.iter().flat_map(|w| uses.iter().map(|u| [w.clone(), vec![*u]].concat())).collect();
            }
            out.extend(ways.into_iter().filter(|w| w.iter().any(Option::is_some)).map(|w| Step::Justify(t, w)));
            if s.in_steps {
                out.push(Step::Open(t));
            }
        }
        if s.release {
            for (ki, _, _) in menu.reserve_outputs() {
                if let Some(o) = b.registered_output(&ki) {
                    out.push(Step::Release(usize::from(o.vault != menu.vaults[0]), ki));
                }
            }
        }
        if s.price_jump {
            if self.price != HIGH {
                out.push(Step::PriceJumps);
            }
            out.extend([Step::Flag(0), Step::LiquidateUnder(0)]);
        }
        if s.exit {
            out.extend([Step::Leave(0), Step::AnnounceSettlement(0), Step::SettleExit(0), Step::LiquidateExited(0)]);
        }
        for (v, id) in menu.vaults.iter().enumerate() {
            // Vault 1 does nothing but take handovers.
            if v == 0 || s.handovers > 0 {
                out.push(Step::Close(v));
            }
            let vault = b.vault(*id).expect("vault");
            if vault.liquidation().is_some() {
                out.extend([Step::RedeemLiquidated(v, vault.issued), Step::Sweep(v)]);
                // What is left may then be less than a handover under way.
                if s.handovers > 0 && vault.issued > 2 * XMR {
                    out.push(Step::RedeemLiquidated(v, 2 * XMR));
                }
            }
        }
        out
    }

    /// What each output of transaction `t` could be claimed for.
    fn uses(&self, t: usize) -> Vec<Vec<SpendOutputUse>> {
        let tx = &self.chain.menu.txs[t];
        let ids = 1..self.bridge.globals().next_id;
        let of = |p: Payee| -> Vec<SpendOutputUse> {
            match p {
                Payee::Redeemer => ids
                    .clone()
                    .filter(|i| self.bridge.redemption(*i).is_some())
                    .map(SpendOutputUse::Redemption)
                    .collect(),
                Payee::Reserve(v) if v == tx.vault => vec![SpendOutputUse::Change],
                Payee::Reserve(_) => {
                    ids.clone().filter(|i| self.bridge.handover(*i).is_some()).map(SpendOutputUse::Handover).collect()
                }
                // No proof shows it pays anyone the bridge knows.
                Payee::Thief => vec![],
            }
        };
        tx.outs.iter().map(|o| of(o.to)).collect()
    }

    /// Take `step`. `Ok(false)` if the bridge refused it.
    pub fn take(&mut self, step: &Step) -> Result<bool, String> {
        match *step {
            Step::Mine(t) => {
                self.chain.at[t] = match self.chain.at[t] {
                    Place::Orphaned(n) => Place::Mined(n + 1),
                    _ => Place::Mined(1),
                };
                return Ok(true);
            }
            Step::Reorganise(t) => {
                let Place::Mined(n) = self.chain.at[t] else { unreachable!("mined") };
                self.chain.at[t] = Place::Orphaned(n);
                self.left.reorgs -= 1;
                return Ok(true);
            }
            Step::Wait(d) => {
                self.now += d;
                *(if d == HOUR { &mut self.left.hours } else { &mut self.left.days }) -= 1;
                self.post_price();
                return Ok(true);
            }
            Step::PriceJumps => {
                self.price = HIGH;
                self.post_price();
                return Ok(true);
            }
            _ => {}
        }
        let clock = ChainClock { config: self.chain.attestation, tip: self.now, stalls: StallHistory::default() };
        self.bridge.set_clock(Some(clock));
        // The proofs were checked once, when the menu was made.
        self.bridge.set_checked(self.chain.menu.checked.clone());
        let result = self.call(step);
        self.bridge.set_checked(Checked::default());
        self.bridge.set_clock(None);
        let Ok(effects) = result else { return Ok(false) };
        self.tokens.apply(&effects)?;
        // As the program does after each instruction.
        self.bridge.fold();
        self.bridge.forget_changes();
        match step {
            Step::RequestRedemption(_) => self.left.redemptions -= 1,
            Step::RequestHandover => self.left.handovers -= 1,
            Step::RequestDeposit => self.left.deposits -= 1,
            _ => {}
        }
        Ok(true)
    }

    fn post_price(&mut self) {
        self.bridge.put_feed(acct(FEED_PROGRAM), acct(FEED), feed_data(acct(TOKEN), self.price, self.now));
        self.bridge.forget_changes();
    }

    fn call(&mut self, step: &Step) -> Result<Vec<zxmr_core::Effect>, Error> {
        fn effects<T>(r: Result<Outcome<T>, Error>) -> Result<Vec<zxmr_core::Effect>, Error> {
            r.map(|o| o.effects)
        }
        let now = self.now;
        let by = |who: u8| Context { caller: acct(who) as AccountId, now };
        let (b, chain, menu) = (&mut self.bridge, &self.chain, self.chain.menu);
        let (vaults, txs) = (menu.vaults, &menu.txs);
        // `ModelChain` knows what is mined: it needs no Merkle branch.
        let no_branch = InclusionProof { header: vec![], tx_count: 0, tx_index: 0, branch: vec![] };
        let anyone = by(WATCHER);
        match *step {
            Step::Mine(_) | Step::Reorganise(_) | Step::Wait(_) | Step::PriceJumps => unreachable!("taken above"),
            Step::Justify(t, ref ways) => {
                let tx = &txs[t];
                let claims: Vec<OutputClaim> = ways
                    .iter()
                    .zip(&tx.outs)
                    .filter_map(|(way, out)| {
                        let used_for = match (*way)? {
                            SpendOutputUse::Redemption(id) => OutputUse::Redemption(id),
                            SpendOutputUse::Handover(id) => OutputUse::Handover(id),
                            SpendOutputUse::Change => {
                                let (key_image, proof) = out.key_image.expect("change");
                                OutputUse::Change { key_image, proof }
                            }
                        };
                        Some(OutputClaim { output: out.proof, used_for })
                    })
                    .collect();
                let ctx = by(operator(tx.vault));
                effects(b.justify_spend(&ctx, vaults[tx.vault], chain, &tx.sim.evidence, &no_branch, &claims))
            }
            Step::Open(t) => {
                let tx = &txs[t];
                let ctx = by(operator(tx.vault));
                effects(b.open_justification(&ctx, vaults[tx.vault], chain, &tx.sim.evidence, &no_branch))
            }
            Step::Claim(t, i, used_for) => {
                let tx = &txs[t];
                let ctx = by(operator(tx.vault));
                let proof = &tx.outs[i as usize].proof;
                effects(b.claim_spend_output(&ctx, vaults[tx.vault], &tx.sim.evidence, proof, used_for))
            }
            Step::ChangeKeyImage(t, i) => {
                let tx = &txs[t];
                let (ki, proof) = tx.outs[i as usize].key_image.expect("change");
                effects(b.register_change_key_image(&anyone, vaults[tx.vault], &tx.sim.hash, i, &ki, &proof))
            }
            Step::Settle(t) => {
                let tx = &txs[t];
                effects(b.settle_justification(&by(operator(tx.vault)), vaults[tx.vault], chain, &tx.sim.hash))
            }
            Step::Cancel(t) => {
                let tx = &txs[t];
                effects(b.cancel_justification(&by(operator(tx.vault)), vaults[tx.vault], &tx.sim.hash))
            }
            Step::Report(v, t) => effects(b.report_spend(&anyone, vaults[v], chain, &txs[t].sim.evidence, &no_branch)),
            Step::Slash(v, t) => effects(b.slash(&anyone, vaults[v], &txs[t].sim.hash)),
            Step::RequestRedemption(v) => effects(b.request_redemption(&by(ALICE), vaults[v], XMR, menu.redeemer)),
            Step::RedemptionDefault(id) => effects(b.claim_redemption_default(&anyone, id)),
            Step::RequestHandover => effects(b.request_handover(&by(OPERATOR), vaults[0], 2 * XMR)),
            Step::AcceptHandover(id) => effects(b.accept_handover(&by(OPERATOR2), id, vaults[1])),
            Step::CancelHandover(id, who) => effects(b.cancel_handover(&by(who), id)),
            Step::HandoverKeyImage(id) => {
                let Some(HandoverStatus::Paid { output, .. }) = b.handover(id).map(|h| h.status) else {
                    unreachable!("paid")
                };
                let paid = txs.iter().find(|t| t.sim.hash == output.tx_hash).expect("on the menu");
                let (ki, proof) = paid.outs[output.index as usize].key_image.expect("to a reserve");
                effects(b.register_handover_key_image(&anyone, id, &ki, &proof))
            }
            Step::SlashHandover(id) => effects(b.slash_handover(&anyone, id)),
            Step::RequestDeposit => {
                let terms: DepositTerms = TERMS;
                effects(b.request_deposit(&by(ALICE), vaults[0], XMR, terms, 0))
            }
            Step::ProveDeposit(id) => {
                let tx = menu.tx("deposit 1");
                let proof = tx.deposit_proofs.iter().find(|p| p.0 == id).expect("a proof for each id").1;
                effects(b.prove_deposit(&anyone, id, chain, &tx.sim.evidence, &no_branch, &proof))
            }
            Step::DepositKeyImage(id) => {
                let (ki, proof) = menu.tx("deposit 1").outs[0].key_image.expect("to a reserve");
                effects(b.register_deposit_key_image(&anyone, id, &ki, &proof))
            }
            Step::DepositDefault(id) => effects(b.claim_deposit_default(&anyone, id)),
            Step::CancelDeposit(id) => effects(b.cancel_deposit(&anyone, id)),
            Step::Surplus(t) => {
                let (tx, ctx) = (&txs[t], by(OPERATOR));
                let (proof, (ki, ki_proof)) = (tx.surplus_proof.expect("surplus"), tx.outs[0].key_image.expect("ours"));
                let evidence = &tx.sim.evidence;
                effects(b.register_surplus_output(&ctx, vaults[0], chain, evidence, &no_branch, &proof, &ki, &ki_proof))
            }
            Step::Release(v, ref ki) => effects(b.release_output(&by(operator(v)), ki)),
            Step::Flag(v) => effects(b.flag_undercollateralized(&anyone, vaults[v])),
            Step::LiquidateUnder(v) => effects(b.liquidate_undercollateralized(&anyone, vaults[v])),
            Step::Leave(v) => effects(b.leave(&by(operator(v)), vaults[v])),
            Step::AnnounceSettlement(v) => effects(b.announce_settlement(&by(operator(v)), vaults[v])),
            Step::SettleExit(v) => effects(b.settle_exit(&anyone, vaults[v])),
            Step::LiquidateExited(v) => effects(b.liquidate_exited(&anyone, vaults[v])),
            Step::RedeemLiquidated(v, amount) => effects(b.redeem_liquidated(&by(ALICE), vaults[v], amount)),
            Step::Sweep(v) => effects(b.sweep_liquidated(&anyone, vaults[v])),
            Step::Close(v) => effects(b.close_vault(&by(operator(v)), vaults[v])),
        }
    }

    /// The finding that `step` panicking here is, if it is one already known.
    /// Anything else that panics is new.
    ///
    /// `apply_spend` takes a paid handover off the paying vault's `issued`. In
    /// a liquidated vault, holders may have burned that zXMR already
    /// (`redeem_liquidated` does not look at `handing_over`), and the
    /// subtraction underflows.
    pub fn known_panic(&self, step: &Step) -> Option<&'static str> {
        let (t, uses): (usize, Vec<ProvenUse>) = match step {
            Step::Justify(t, ways) => {
                let handover = |w: &SpendOutputUse| match *w {
                    SpendOutputUse::Handover(id) => Some(ProvenUse::Handover { id, to: self.chain.menu.vaults[1] }),
                    _ => None,
                };
                (*t, ways.iter().flatten().filter_map(handover).collect())
            }
            Step::Settle(t) => {
                let tx = &self.chain.menu.txs[*t];
                let p = self.bridge.pending_justification(self.chain.menu.vaults[tx.vault], &tx.sim.hash)?;
                (*t, p.proven.iter().map(|p| p.used_for).collect())
            }
            _ => return None,
        };
        let handed: Piconero = uses
            .iter()
            .filter_map(|u| match u {
                ProvenUse::Handover { id, .. } => self.bridge.handover(*id).map(|h| h.amount),
                _ => None,
            })
            .sum();
        let v = self.bridge.vault(self.chain.menu.vaults[self.chain.menu.txs[t].vault])?;
        (v.liquidation().is_some() && handed > v.issued)
            .then_some("justifying a paid handover panics once holders burned the liquidated payer's zXMR")
    }

    /// What tells this state from others. The tokens follow from the records
    /// ([`super::properties`] checks it), so they are left out.
    pub fn key(&self) -> Vec<u8> {
        let mut key = borsh::to_vec(&self.bridge).expect("serializes");
        key.extend(self.now.to_le_bytes());
        key.extend(self.price.to_le_bytes());
        key.extend(format!("{:?}{:?}", self.chain.at, self.left).bytes());
        key
    }

    /// `step` in words, with the operation it calls.
    pub fn tell(&self, step: &Step) -> String {
        let menu = self.chain.menu;
        let tx = |t: usize| format!("{:?}", menu.txs[t].name);
        let output = |ki: &Hash| menu.reserve_outputs().find(|(k, _, _)| k == ki).expect("a reserve output").2;
        match step {
            Step::Mine(t) => format!("Monero mines {}", tx(*t)),
            Step::Reorganise(t) => format!("a Monero reorganisation orphans {}", tx(*t)),
            Step::Wait(d) => format!("{} h pass", d / HOUR),
            Step::PriceJumps => "XMR gets ten times dearer".into(),
            Step::Justify(t, ways) => {
                let ways: Vec<String> = ways
                    .iter()
                    .enumerate()
                    .map(|(i, w)| w.map_or(format!("output {i} not claimed"), |w| format!("output {i} as {w:?}")))
                    .collect();
                format!(
                    "vault {}'s operator justifies {} (justify_spend): {}",
                    menu.txs[*t].vault,
                    tx(*t),
                    ways.join(", ")
                )
            }
            Step::Open(t) => format!("the operator starts justifying {} (open_justification)", tx(*t)),
            Step::Claim(t, i, u) => {
                format!("the operator claims output {i} of {} as {u:?} (claim_spend_output)", tx(*t))
            }
            Step::ChangeKeyImage(t, i) => {
                format!("the key image of output {i} of {} is registered (register_change_key_image)", tx(*t))
            }
            Step::Settle(t) => format!("the operator settles the justification of {} (settle_justification)", tx(*t)),
            Step::Cancel(t) => format!("the operator drops the justification of {} (cancel_justification)", tx(*t)),
            Step::Report(v, t) => format!("a watcher reports {} against vault {v} (report_spend)", tx(*t)),
            Step::Slash(v, t) => format!("anyone slashes vault {v} for {} (slash)", tx(*t)),
            Step::RequestRedemption(v) => format!("a holder asks vault {v} for 1 XMR (request_redemption)"),
            Step::Release(v, ki) => format!("vault {v}'s operator releases {} (release_output)", output(ki)),
            Step::Surplus(t) => format!("the operator registers {} (register_surplus_output)", tx(*t)),
            Step::RequestHandover => "vault 0's operator asks to hand 2 XMR over (request_handover)".into(),
            Step::AcceptHandover(id) => format!("vault 1 accepts handover {id} (accept_handover)"),
            Step::RedeemLiquidated(v, amount) => {
                format!("holders burn {amount} piconero against liquidated vault {v} (redeem_liquidated)")
            }
            Step::RedemptionDefault(id) => {
                format!("redemption {id} was not paid: collateral pays it (claim_redemption_default)")
            }
            Step::CancelHandover(id, OPERATOR) => format!("vault 0's operator cancels handover {id} (cancel_handover)"),
            Step::CancelHandover(id, _) => format!("anyone cancels handover {id} (cancel_handover)"),
            Step::HandoverKeyImage(id) => {
                format!("vault 1 registers handover {id}'s key image (register_handover_key_image)")
            }
            Step::SlashHandover(id) => format!("anyone slashes vault 1 for handover {id} (slash_handover)"),
            Step::RequestDeposit => "a user asks to deposit 1 XMR at vault 0 (request_deposit)".into(),
            Step::ProveDeposit(id) => format!("the payment of deposit {id} is proven (prove_deposit)"),
            Step::DepositKeyImage(id) => {
                format!("deposit {id}'s key image is registered, zXMR minted (register_deposit_key_image)")
            }
            Step::DepositDefault(id) => {
                format!("deposit {id} was not registered: collateral pays it (claim_deposit_default)")
            }
            Step::CancelDeposit(id) => format!("anyone cancels deposit {id} (cancel_deposit)"),
            Step::Flag(v) => format!("anyone flags vault {v} (flag_undercollateralized)"),
            Step::LiquidateUnder(v) => format!("anyone liquidates vault {v} (liquidate_undercollateralized)"),
            Step::Leave(v) => format!("vault {v}'s operator leaves (leave)"),
            Step::AnnounceSettlement(v) => format!("vault {v}'s operator announces it settles (announce_settlement)"),
            Step::SettleExit(v) => format!("anyone settles vault {v} (settle_exit)"),
            Step::LiquidateExited(v) => format!("anyone liquidates vault {v}, past its deadline (liquidate_exited)"),
            Step::Sweep(v) => format!("anyone sweeps vault {v} (sweep_liquidated)"),
            Step::Close(v) => format!("vault {v}'s operator closes it (close_vault)"),
        }
    }
}
