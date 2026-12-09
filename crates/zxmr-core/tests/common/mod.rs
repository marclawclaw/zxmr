#![allow(dead_code)]

use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    deposit_message, ledger::Ledger, monero::sim::SimChain, spend_message, AccountId, Bridge, Context, DepositStatus,
    DepositTerms, Error, Outcome, Params, Piconero, RequestId, Time, VaultId,
};
use zxmr_monero::{
    block::InclusionProof,
    chain::HeaderChain,
    keys::Address,
    payment::OutputProof,
    sim::{random_key_image, SimTx, SimTxBuilder, SimWallet},
    Hash,
};

pub const XMR: Piconero = 1_000_000_000_000;
/// Collateral has 6 decimals; 1 XMR = 300 collateral units.
pub const PRICE: u128 = 300_000_000;
pub const COLLATERAL: u128 = 10_000 * 1_000_000;
/// Deposit terms of the test vaults: a 1% bond and no fee.
pub const TERMS: DepositTerms = DepositTerms { bond_bps: 100, fee_bps: 0 };

pub fn acct(n: u8) -> AccountId {
    [n; 32]
}
pub const ADMIN: u8 = 1;
pub const ORACLE: u8 = 2;
pub const TREASURY: u8 = 3;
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
    pub vault: VaultId,
    pub reserve_wallet: SimWallet,
}

impl World {
    /// A bridge with one vault holding `COLLATERAL` and a fresh price.
    pub fn new() -> Self {
        let mut rng = StdRng::seed_from_u64(42);
        let params = Params::with_defaults(acct(ADMIN), acct(ORACLE), acct(TREASURY), 1);
        let mut ledger = Ledger::default();
        for who in [OPERATOR, OPERATOR2, ALICE, BOB] {
            ledger.collateral.insert(acct(who), 1_000_000 * 1_000_000);
        }
        let reserve_wallet = SimWallet::random(&mut rng);
        let mut w = World {
            bridge: Bridge::new(params).unwrap(),
            chain: SimChain::new(),
            ledger,
            rng,
            now: 1_000_000,
            vault: 0,
            reserve_wallet,
        };
        w.set_price(PRICE);
        let address = w.reserve_wallet.address();
        w.vault = w.run(OPERATOR, |b, ctx, _| b.register_vault(ctx, address, COLLATERAL, TERMS)).unwrap();
        w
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
        match f(&mut self.bridge, &ctx, &self.chain.chain) {
            Ok(out) => {
                self.ledger.apply(&out.effects).expect("effects executable");
                Ok(out.value)
            }
            Err(e) => {
                assert_eq!(borsh::to_vec(&self.bridge).unwrap(), before, "refused {e:?} but changed state");
                Err(e)
            }
        }
    }

    pub fn set_price(&mut self, price: u128) {
        self.run(ORACLE, |b, ctx, _| b.set_price(ctx, price)).unwrap();
    }

    pub fn advance(&mut self, dt: Time) {
        self.now += dt;
    }

    /// Mine `tx` and enough blocks on top to confirm it.
    pub fn confirm(&mut self, tx: &SimTx) -> InclusionProof {
        self.chain.mine(&[tx.hash]);
        self.chain.mine_empty(self.bridge.params().min_confirmations - 1);
        self.chain.prove(&tx.hash)
    }

    /// A user's payment of `amount` to the reserve (output 0), with a decoy output.
    pub fn pay_vault(&mut self, amount: Piconero) -> SimTx {
        let to = self.reserve_wallet.address();
        self.pay(to, amount)
    }

    /// A payment of `amount` to `to` (output 0), with a decoy output.
    pub fn pay(&mut self, to: zxmr_monero::keys::Address, amount: Piconero) -> SimTx {
        let decoy = SimWallet::random(&mut self.rng).address();
        SimTxBuilder::new().spend(random_key_image(&mut self.rng)).pay(to, amount).pay(decoy, 1).build(&mut self.rng)
    }

    /// The payment proof for output `index` of `tx`, made for deposit `id`.
    pub fn deposit_proof(&mut self, tx: &SimTx, index: u32, id: RequestId) -> OutputProof {
        tx.prove_output(index, &deposit_message(id), &mut self.rng)
    }

    /// The payment proof for output `index` of a spend from `vault`'s reserve.
    pub fn spend_proof(&mut self, tx: &SimTx, index: u32, vault: VaultId) -> OutputProof {
        tx.prove_output(index, &spend_message(vault, &tx.hash), &mut self.rng)
    }

    /// Open a second vault, run by `OPERATOR2`.
    pub fn second_vault(&mut self) -> (VaultId, SimWallet) {
        let wallet = SimWallet::random(&mut self.rng);
        let address = wallet.address();
        let id = self.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, address, COLLATERAL, TERMS)).unwrap();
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
        let id = self.run(user, |b, ctx, _| b.request_deposit(ctx, vault, amount, TERMS)).unwrap();
        let tx = self.pay(wallet.address(), amount);
        let proof = self.confirm(&tx);
        let out = self.deposit_proof(&tx, 0, id);
        self.run(user, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
        let (ki, ki_proof) = wallet.key_image_proof(&tx, 0, &mut self.rng);
        let operator = if vault == self.vault { OPERATOR } else { OPERATOR2 };
        self.run(operator, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &ki_proof)).unwrap();
        assert!(matches!(self.bridge.deposit(id).unwrap().status, DepositStatus::Minted { .. }));
        (id, tx, ki)
    }

    pub fn user_address(&mut self) -> (SimWallet, Address) {
        let w = SimWallet::random(&mut self.rng);
        let a = w.address();
        (w, a)
    }

    /// Bridge-held collateral matches the sum of vault collateral.
    pub fn check_books(&self) {
        assert_eq!(self.bridge.total_collateral(), self.ledger.bridge_collateral);
        let issued = self.bridge.total_issued();
        let to_be_redeemed: u128 = self.bridge.vaults().map(|v| u128::from(v.to_be_redeemed)).sum();
        // Burned-but-unpaid zXMR is outside the supply but still owed.
        assert!(u128::from(self.ledger.supply) <= issued + to_be_redeemed);
        let live: u128 = self.bridge.vaults().filter(|v| v.liquidation().is_none()).map(|v| u128::from(v.issued)).sum();
        assert!(live <= u128::from(self.ledger.supply));
    }
}
