#![allow(dead_code)]

use monero_lightclient::{
    attestation::{Attestation, AttestationConfig, PowMode, StallHistory},
    block::InclusionProof,
    chain::HeaderChain,
    keys::Address,
    payment::OutputProof,
    sim::{random_key_image, SimTx, SimTxBuilder, SimWallet},
    Hash,
};
use rand::{rngs::StdRng, SeedableRng};
pub use zxmr_core::reserve_message;
use zxmr_core::{
    deposit_message, ledger::Ledger, monero::sim::SimChain, spend_message, AccountId, AttestationChoice, Bridge,
    ChainClock, ChainSource, ChainView, Change, CollateralSpec, Context, DepositStatus, DepositTerms, Error, MarketId,
    MarketParams, Outcome, Piconero, RequestId, Time, VaultId,
};

/// The market parameters the mechanics tests run on: short periods they
/// count in days (a day to pay a redemption, 30 confirmations, a 2-hour
/// chain lag). Not the defaults (`MarketParams::with_defaults`: 5 days, 60
/// confirmations, 52 hours), which `tests/attestation.rs` and
/// `tests/timing.rs` check against the rules; these pass the same rules.
pub fn test_params() -> MarketParams {
    let hour: Time = 3600;
    MarketParams {
        min_confirmations: 30,
        payment_grace: 6 * hour,
        key_image_period: 24 * hour,
        redemption_period: 24 * hour,
        justification_period: 24 * hour,
        handover_period: 24 * hour,
        removal_notice: 96 * hour,
        max_chain_lag: 2 * hour,
        redemptions_per_period: 500,
        timelock: 72 * hour,
        ..MarketParams::with_defaults(1)
    }
}

pub const XMR: Piconero = 1_000_000_000_000;
/// Collateral has 6 decimals; 1 XMR = 300 collateral units.
pub const PRICE: u128 = 300_000_000;
pub const COLLATERAL: u128 = 10_000 * 1_000_000;
/// The least collateral the test markets ask a vault to register with: a tenth of `COLLATERAL`.
pub const MIN_COLLATERAL: u128 = 1_000 * 1_000_000;
/// Deposit terms of the test vaults: a 1% bond and no fee.
pub const TERMS: DepositTerms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };

/// Test account `n`. In the `native` test crate (`tests/native.rs`, which
/// runs the flows again), `TOKEN`, the market's first collateral and the
/// stake's, is LEZ's native token.
pub fn acct(n: u8) -> AccountId {
    if n == TOKEN && native() {
        zxmr_core::NATIVE_TOKEN
    } else {
        [n; 32]
    }
}

/// Whether this is the `native` test crate.
pub fn native() -> bool {
    module_path!().starts_with("native::")
}

/// The attestation a test market names for a test chain: the chain's
/// attestation id stands for its program's account.
pub fn choice(chain: &impl ChainView) -> AttestationChoice {
    AttestationChoice {
        program: chain.attestation(),
        config: chain.attestation(),
        image_id: [0; 32],
        exposure_cap: None,
    }
}

/// The market source a test chain is, on the tests' clock of seconds.
pub fn source(chain: &impl ChainView) -> ChainSource {
    ChainSource::of(&choice(chain), chain, 1).expect("the chain's own config")
}

/// What the bridge reads of a test chain for deadlines: its tip at `tip`
/// (now, if `None`) and its stalls.
pub fn clock(chain: &impl ChainView, tip: Time, stalls: &StallHistory) -> ChainClock {
    ChainClock { config: chain.attestation(), tip, stalls: stalls.clone() }
}
pub const CURATOR: u8 = 1;
pub const FEED: u8 = 2;
/// The collateral token.
pub const TOKEN: u8 = 20;
/// A second collateral token, with its own feed.
pub const TOKEN2: u8 = 21;
pub const FEED2: u8 = 22;
/// The oracle program that owns the test feeds.
pub const FEED_PROGRAM: u8 = 23;
/// The curator's first-loss stake: covers 10% of 33 XMR at `PRICE`.
pub const STAKE: u128 = 1_000 * 1_000_000;
/// The market's cap per operator (`MarketParams::with_defaults`).
pub const CAP: Piconero = 1_000 * XMR;
pub const DAY: Time = 24 * 3600;
pub const OPERATOR: u8 = 4;
pub const OPERATOR2: u8 = 5;
pub const ALICE: u8 = 10;
pub const BOB: u8 = 11;
pub const WATCHER: u8 = 12;

pub struct World {
    pub bridge: Bridge,
    pub chain: SimChain,
    pub ledger: Ledger,
    pub rng: StdRng,
    pub now: Time,
    pub market: MarketId,
    pub vault: VaultId,
    pub reserve_wallet: SimWallet,
    /// The light client's tip time the bridge is told (now, if `None`).
    pub monero_tip: Option<Time>,
    /// The light client's stalls the bridge is told.
    pub stalls: StallHistory,
    /// The attestation config the chain runs under.
    pub config: AttestationConfig,
}

impl World {
    /// A bridge with one market, curated by `CURATOR` with `STAKE`, that
    /// accepts `TOKEN` and `TOKEN2` and has approved `OPERATOR` and
    /// `OPERATOR2`; one vault of `OPERATOR` holding `COLLATERAL` of `TOKEN`;
    /// fresh prices.
    pub fn new() -> Self {
        Self::with_params(test_params())
    }

    /// The same, with these market parameters.
    pub fn with_params(params: MarketParams) -> Self {
        let mut rng = StdRng::seed_from_u64(42);
        let mut ledger = Ledger::default();
        for who in [CURATOR, OPERATOR, OPERATOR2, ALICE, BOB, WATCHER] {
            for token in [TOKEN, TOKEN2] {
                ledger.collateral.insert((acct(token), acct(who)), 1_000_000 * 1_000_000);
            }
        }
        let reserve_wallet = SimWallet::random(&mut rng);
        // The chain, as an attestation started from its checkpoint would see it.
        let mut chain = SimChain::new();
        let config = *Attestation::from_chain(chain.chain.clone(), PowMode::Unchecked, 1, 0).config();
        chain.chain = chain.chain.clone().with_attestation(config.hash());
        let mut w = World {
            bridge: Bridge::new(),
            chain,
            config,
            ledger,
            rng,
            now: 1_000_000,
            market: 0,
            vault: 0,
            reserve_wallet,
            monero_tip: None,
            stalls: StallHistory::default(),
        };
        let collaterals = vec![spec(TOKEN, FEED), spec(TOKEN2, FEED2)];
        w.market = w.run(CURATOR, |b, ctx, c| b.open_market(ctx, source(c), params, collaterals, 0, STAKE)).unwrap();
        w.approve(OPERATOR);
        w.approve(OPERATOR2);
        w.set_price(PRICE);
        let address = w.reserve_wallet.address();
        let market = w.market;
        let sig = w.reserve_wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR)).as_bytes(), &mut w.rng);
        w.vault =
            w.run(OPERATOR, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
        w
    }

    /// The attestation's state: the chain, its config and stalls.
    pub fn attestation(&self) -> Attestation {
        Attestation::from_parts(self.config, self.stalls.clone(), self.chain.chain.clone())
    }

    /// What messages for `market` commit to.
    pub fn domain(&self, market: MarketId) -> Hash {
        self.bridge.market(market).expect("market").domain
    }

    /// What messages for `vault`'s market commit to.
    pub fn vault_domain(&self, vault: VaultId) -> Hash {
        self.domain(self.bridge.vault(vault).expect("vault").market)
    }

    pub fn params(&self) -> MarketParams {
        self.bridge.market(self.market).unwrap().params.clone()
    }

    /// Propose `change`, wait out the timelock, execute it, and refresh prices.
    pub fn timelocked(&mut self, change: Change) {
        let market = self.market;
        let id = self.run(CURATOR, |b, ctx, _| b.propose(ctx, market, change)).unwrap();
        self.advance(self.params().timelock);
        self.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)).unwrap();
        self.set_price(PRICE);
    }

    /// Approve `operator`, through the timelock.
    pub fn approve(&mut self, operator: u8) {
        self.timelocked(Change::ApproveOperator { operator: acct(operator) });
    }

    /// Set the market's cap per operator, through the timelock.
    pub fn set_max_per_operator(&mut self, max: Piconero) {
        let params = MarketParams { max_per_operator: max, ..self.params() };
        self.timelocked(Change::SetParams(params));
    }

    pub fn ctx(&self, who: u8) -> Context {
        Context { caller: acct(who), now: self.now }
    }

    /// Run an operation as `who`, executing its effects. A refused operation
    /// must leave the state exactly as it was.
    pub fn run<T>(
        &mut self,
        who: u8,
        f: impl FnOnce(&mut Bridge, &Context, &HeaderChain) -> Result<Outcome<T>, Error>,
    ) -> Result<T, Error> {
        let ctx = self.ctx(who);
        let before = borsh::to_vec(&self.bridge).unwrap();
        let tip = self.monero_tip.unwrap_or(self.now);
        self.bridge.set_clock(Some(clock(&self.chain.chain, tip, &self.stalls)));
        let result = f(&mut self.bridge, &ctx, &self.chain.chain);
        self.bridge.set_clock(None);
        match result {
            Ok(out) => {
                self.ledger.apply(&out.effects).expect("effects executable");
                // As the program does after each instruction, and check the
                // totals it keeps against the vaults.
                self.bridge.fold();
                self.bridge.forget_changes();
                for m in self.bridge.markets() {
                    let vaults = || self.bridge.vaults().filter(|v| v.market == m.id);
                    let supply: u128 = vaults().map(|v| u128::from(v.issued) + u128::from(v.to_be_issued)).sum();
                    let liable: u128 = vaults()
                        .filter(|v| v.status == zxmr_core::VaultStatus::Active)
                        .map(zxmr_core::Vault::liable)
                        .sum();
                    assert_eq!((m.supply, m.operating_liable), (supply, liable), "market {} totals", m.id);
                }
                Ok(out.value)
            }
            Err(e) => {
                assert_eq!(borsh::to_vec(&self.bridge).unwrap(), before, "refused {e:?} but changed state");
                Err(e)
            }
        }
    }

    /// Set both tokens' price: `price` for `TOKEN`, half of it for `TOKEN2`.
    pub fn set_price(&mut self, price: u128) {
        self.post(FEED, TOKEN, price);
        self.post(FEED2, TOKEN2, price / 2);
    }

    /// Have the feed account `feed` (of `FEED_PROGRAM`) price XMR at
    /// `per_xmr` units of `token`, observed now.
    pub fn post(&mut self, feed: u8, token: u8, per_xmr: u128) {
        let data = feed_data(acct(token), per_xmr, self.now);
        self.bridge.put_feed(acct(FEED_PROGRAM), acct(feed), data);
        self.bridge.forget_changes();
    }

    pub fn token(&self) -> AccountId {
        acct(TOKEN)
    }

    /// `who`'s balance of `TOKEN`.
    pub fn balance(&self, who: u8) -> u128 {
        self.ledger.collateral_of(&acct(TOKEN), &acct(who))
    }

    /// `who`'s balance of the market's zXMR.
    pub fn zxmr(&self, who: u8) -> Piconero {
        self.ledger.zxmr_of(self.market, &acct(who))
    }

    pub fn advance(&mut self, dt: Time) {
        self.now += dt;
    }

    /// Have `OPERATOR` announce that its vault, winding down, settles, and
    /// settle it at the first price that counts: `PRICE` again.
    pub fn settle_exit(&mut self, vault: VaultId) {
        self.run(OPERATOR, |b, ctx, _| b.announce_settlement(ctx, vault)).unwrap();
        self.advance(30 * 120 + 1);
        self.set_price(PRICE);
        self.run(WATCHER, |b, ctx, _| b.settle_exit(ctx, vault)).unwrap();
    }

    /// Wait until a vault just liquidated at a capped rate pays out: no more
    /// spends of its reserve can be reported. Prices are not refreshed.
    pub fn await_payouts(&mut self) {
        let p = self.params();
        self.advance(p.max_chain_lag + p.payment_grace + 1);
    }

    /// Liquidate an under-collateralised vault: flag it, wait out the
    /// market's `liquidation_delay`, confirm the price (both tokens, as
    /// `set_price` sets them, at `price`) and liquidate.
    pub fn liquidate(&mut self, vault: VaultId, price: u128) -> Result<(), Error> {
        let flagged = self.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault))?;
        assert!(flagged, "the vault is under its liquidation ratio");
        self.advance(self.params().liquidation_delay);
        self.set_price(price);
        self.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault))
    }

    /// Mine `tx` and enough blocks on top to confirm it.
    pub fn confirm(&mut self, tx: &SimTx) -> InclusionProof {
        self.chain.mine(&[tx.hash]);
        self.chain.mine_empty(self.params().min_confirmations.saturating_sub(1));
        self.chain.prove(&tx.hash)
    }

    /// A user's payment of `amount` to the reserve (output 0), with a decoy output.
    pub fn pay_vault(&mut self, amount: Piconero) -> SimTx {
        let to = self.reserve_wallet.address();
        self.pay(to, amount)
    }

    /// A payment of `amount` to `to` (output 0), with a decoy output.
    pub fn pay(&mut self, to: monero_lightclient::keys::Address, amount: Piconero) -> SimTx {
        let decoy = SimWallet::random(&mut self.rng).address();
        SimTxBuilder::new().spend(random_key_image(&mut self.rng)).pay(to, amount).pay(decoy, 1).build(&mut self.rng)
    }

    /// The payment proof for output `index` of `tx`, made for deposit `id`.
    pub fn deposit_proof(&mut self, tx: &SimTx, index: u32, id: RequestId) -> OutputProof {
        let vault = self.bridge.deposit(id).map_or(self.vault, |d| d.vault);
        tx.prove_output(index, &deposit_message(&self.vault_domain(vault), id), &mut self.rng)
    }

    /// The payment proof for output `index` of a spend from `vault`'s reserve.
    pub fn spend_proof(&mut self, tx: &SimTx, index: u32, vault: VaultId) -> OutputProof {
        tx.prove_output(index, &spend_message(&self.vault_domain(vault), vault, &tx.hash), &mut self.rng)
    }

    /// Open a second vault, run by `OPERATOR2`, posting `TOKEN`.
    pub fn second_vault(&mut self) -> (VaultId, SimWallet) {
        let wallet = SimWallet::random(&mut self.rng);
        let address = wallet.address();
        let market = self.market;
        let sig = wallet.sign(reserve_message(&self.domain(market), &acct(OPERATOR2)).as_bytes(), &mut self.rng);
        let id = self
            .run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS))
            .unwrap();
        (id, wallet)
    }

    /// The whole deposit flow up to minting. Returns the deposit id, the
    /// payment and the registered key image.
    pub fn deposit(&mut self, user: u8, amount: Piconero) -> (RequestId, SimTx, Hash) {
        let (vault, wallet) = (self.vault, self.reserve_wallet.clone());
        self.deposit_at(vault, &wallet, user, amount)
    }

    /// The whole deposit flow at `vault`, whose reserve keys `wallet` holds.
    pub fn deposit_at(
        &mut self,
        vault: VaultId,
        wallet: &SimWallet,
        user: u8,
        amount: Piconero,
    ) -> (RequestId, SimTx, Hash) {
        let terms = self.bridge.vault(vault).unwrap().terms;
        let curator_fee = self.params().curator_fee_bps;
        let id = self.run(user, |b, ctx, _| b.request_deposit(ctx, vault, amount, terms, curator_fee)).unwrap();
        let tx = self.pay(wallet.address(), amount);
        let proof = self.confirm(&tx);
        let out = self.deposit_proof(&tx, 0, id);
        self.run(user, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
        let (ki, ki_proof) = wallet.key_image_proof(&tx, 0, &mut self.rng);
        let who = self.bridge.vault(vault).unwrap().operator;
        let operator = [OPERATOR, OPERATOR2, BOB].into_iter().find(|&o| acct(o) == who).expect("a test operator");
        self.run(operator, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &ki_proof)).unwrap();
        assert!(matches!(self.bridge.deposit(id).unwrap().status, DepositStatus::Minted { .. }));
        (id, tx, ki)
    }

    pub fn user_address(&mut self) -> (SimWallet, Address) {
        let w = SimWallet::random(&mut self.rng);
        let a = w.address();
        (w, a)
    }

    /// The bridge's holding of each token matches what its state accounts
    /// for, and the zXMR supply matches what the vaults issued.
    pub fn check_books(&self) {
        for token in [TOKEN, TOKEN2] {
            assert_eq!(self.bridge.total_collateral(&acct(token)), self.ledger.held(&acct(token)), "token {token}");
        }
        let supply = u128::from(self.ledger.supply_of(self.market));
        let vaults = || self.bridge.vaults().filter(|v| v.market == self.market);
        let issued: u128 = vaults().map(|v| u128::from(v.issued)).sum();
        let to_be_redeemed: u128 = vaults().map(|v| u128::from(v.to_be_redeemed)).sum();
        // Burned-but-unpaid zXMR is outside the supply but still owed.
        assert!(supply <= issued + to_be_redeemed);
        let live: u128 = vaults().filter(|v| v.liquidation().is_none()).map(|v| u128::from(v.issued)).sum();
        assert!(live <= supply);
    }
}

/// A collateral token at a 150% secure ratio and a 120% liquidation ratio,
/// priced by the feed account `feed` of `FEED_PROGRAM`.
pub fn spec(token: u8, feed: u8) -> CollateralSpec {
    CollateralSpec {
        token: acct(token),
        feed: acct(feed),
        feed_program: acct(FEED_PROGRAM),
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: MIN_COLLATERAL,
    }
}

/// A price account of XMR in `token` at `per_xmr` units per XMR, observed at
/// `now`, posted by `FEED`.
pub fn feed_data(token: AccountId, per_xmr: u128, now: Time) -> zxmr_core::PriceAccount {
    zxmr_core::PriceAccount {
        price: zxmr_core::feed::price_of(per_xmr).expect("a price"),
        timestamp: now,
        ..zxmr_core::PriceAccount::new_xmr(token, acct(FEED))
    }
}
