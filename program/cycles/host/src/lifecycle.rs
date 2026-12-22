//! A vault's lifecycle through `zxmr_core::Program`, and its attestation's
//! headers, recorded step by step so the guests can time each instruction
//! from the state just before it.
use monero_lightclient::{
    attestation::{Attestation, AttestationConfig, PowMode},
    sim::{random_key_image, SimChain, SimTxBuilder, SimWallet},
    store::{run_loading, Misses, Partial, StoreError, StoredChange},
    PICONERO_PER_XMR as XMR,
};
use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    deposit_message, monero::keys::Network, reserve_message, spend_message, AttestationChoice, Change, CollateralSpec,
    Context, DepositTerms, Instruction, MarketParams, OutputClaim, OutputUse, Program, Returned, SpendOutputUse,
};

/// The market's price feed and the program that owns it.
const FEED: [u8; 32] = [0xfe; 32];
const FEED_PROGRAM: [u8; 32] = [0xf0; 32];

pub use crate::Step;

/// The bridge with the attestation it reads, as one partial state for a dry
/// run: light-client keys (tags below 0x10) go to the attestation.
struct Both(Program, Attestation);

impl Partial for Both {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        if key.first().is_some_and(|t| *t < 0x10) {
            self.1.load(key, value)
        } else {
            self.0.load(key, value)
        }
    }
    fn misses(&self, out: &mut Misses) {
        self.0.misses(out);
        self.1.misses(out);
    }
    fn make_strict(&mut self) {
        self.0.make_strict();
        self.1.make_strict();
    }
    fn changes(&self, out: &mut Vec<StoredChange>) {
        self.0.changes(out);
    }
}

type Records = Vec<(Vec<u8>, Option<Vec<u8>>)>;

struct Run {
    program: Program,
    sim: SimChain,
    config: AttestationConfig,
    att: Attestation,
    now: u64,
    steps: Vec<Step>,
}

impl Run {
    /// The attestation as it follows the simulated chain.
    fn sync(&mut self) {
        self.att = Attestation::from_parts(self.config, self.att.stalls().clone(), self.sim.chain.clone());
    }

    /// Run `ix` as `caller`, recording it under `name` if given.
    fn run(&mut self, name: Option<&str>, caller: [u8; 32], ix: Instruction) -> Returned {
        let ctx = Context { caller, now: self.now };
        if let Some(name) = name {
            self.program.settle();
            let records: std::collections::BTreeMap<_, _> =
                self.program.records().into_iter().chain(self.att.records()).collect();
            let (head, att_head) = (self.program.head(), self.att.head());
            let (_, both, claims) = run_loading(
                || Both(Program::partial(head.clone()), Attestation::partial(att_head.clone())),
                |k| Ok::<_, ()>(records.get(k).cloned().flatten()),
                |b| b.0.execute(&ctx, ix.clone(), Some(&b.1)).map(drop),
            )
            .unwrap();
            let (read, claims): (Records, Records) = claims.into_iter().partition(|(k, _)| k[0] < 0x10);
            let attestation = both.0.consulted().map(|_| (borsh::to_vec(&att_head).unwrap(), read));
            self.steps.push(Step {
                name: name.into(),
                kind: 0,
                head: borsh::to_vec(&head).unwrap(),
                claims,
                attestation,
                caller,
                now: self.now,
                instruction: borsh::to_vec(&ix).unwrap(),
            });
        }
        self.program.execute(&ctx, ix, Some(&self.att)).unwrap_or_else(|e| panic!("{name:?}: {e:?}")).value
    }

    /// Run `f` on the attestation, recording it under `name` as a step of
    /// `kind` with `instruction`.
    fn attest(&mut self, name: &str, kind: u8, instruction: Vec<u8>, mut f: impl FnMut(&mut Attestation)) {
        self.att.settle();
        let records: std::collections::BTreeMap<_, _> = self.att.records().into_iter().collect();
        let head = self.att.head();
        let (_, _, claims) = run_loading(
            || Attestation::partial(head.clone()),
            |k| Ok::<_, ()>(records.get(k).cloned().flatten()),
            &mut f,
        )
        .unwrap();
        self.steps.push(Step {
            name: name.into(),
            kind,
            head: borsh::to_vec(&head).unwrap(),
            claims,
            attestation: None,
            caller: [0; 32],
            now: self.now,
            instruction,
        });
        f(&mut self.att);
    }

    /// Mine `txs`, confirm them, and hand the attestation the chain.
    fn confirm(&mut self, txs: &[[u8; 32]]) {
        self.sim.mine(txs);
        self.sim.mine_empty(30);
        self.now = self.sim.chain.tip().timestamp;
        self.sync();
    }

    /// Have the market's feed account hold a fresh price (the feed
    /// program's own `Post` is not the bridge's to time).
    fn price(&mut self, feeder: [u8; 32]) {
        let price = zxmr_core::PriceAccount {
            price: zxmr_core::feed::price_of(300_000_000).unwrap(),
            timestamp: self.now,
            ..zxmr_core::PriceAccount::new_xmr([9; 32], feeder)
        };
        self.program.bridge.put_feed(FEED_PROGRAM, FEED, price);
    }
}

fn id(r: Returned) -> u64 {
    match r {
        Returned::Id(id) => id,
        other => panic!("not an id: {other:?}"),
    }
}

pub fn steps() -> Vec<Step> {
    let mut rng = StdRng::seed_from_u64(11);
    let operator = [7u8; 32];
    let holder = [8u8; 32];
    let sim = SimChain::new();
    let now = sim.chain.tip().timestamp;
    let att = Attestation::from_chain(sim.chain.clone(), PowMode::Unchecked, 1, now);
    let config = *att.config();
    let mut r = Run { program: Program::new(1), sim, config, att, now, steps: Vec::new() };

    let block = r.sim.mine(&[]);
    let (header, tx_root, tx_count) = r.sim.submission(&block);
    r.now = r.sim.chain.tip().timestamp;
    let now = r.now;
    let submit = borsh::to_vec(&(header.clone(), tx_root, tx_count)).unwrap();
    r.attest("SubmitHeader (attestation)", 1, submit, |a| {
        a.submit_header(&header, &tx_root, tx_count, now).unwrap();
    });

    // A three-block fork that ties the main chain, left behind until it is
    // past the fork bound, then pruned.
    r.sim.mine_empty(3);
    let mut parent = *r.sim.chain.main_hash(r.sim.chain.tip().height - 3).unwrap();
    let mut fork = Vec::new();
    for _ in 0..3 {
        parent = r.sim.mine_on(parent, &[]);
        fork.push(parent);
    }
    r.sim.mine_empty(monero_lightclient::chain::DEFAULT_MAX_FORK_DEPTH + 1);
    r.now = r.sim.chain.tip().timestamp;
    r.sync();
    let _ = holder;
    r.attest("PruneFork (attestation, 3 blocks)", 2, borsh::to_vec(&fork).unwrap(), |a| {
        a.prune_fork(&fork).unwrap();
    });

    // The shortest periods `validate_for` allows for 30 confirmations of 120 s and a chain lag of 600 s
    // (the evidence delay, 4,320 s); the clock moves past the timelock by mining.
    let mut params = MarketParams::with_defaults(1);
    params.min_confirmations = 30;
    params.max_chain_lag = 600;
    params.redemption_period = 4_320;
    params.payment_grace = 4_320;
    params.justification_period = 1_000;
    params.timelock = params.redemption_period + params.justification_period;
    let timelock_blocks = params.timelock / 120 + 1;
    let spec = CollateralSpec {
        token: [9; 32],
        feed: FEED,
        feed_program: FEED_PROGRAM,
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: 0,
    };
    let market = id(r.run(
        Some("OpenMarket"),
        operator,
        Instruction::OpenMarket {
            attestation: AttestationChoice {
                program: [0xa5; 32],
                config: config.hash(),
                image_id: [0; 32],
                exposure_cap: None,
            },
            network: Network::Mainnet,
            params,
            collaterals: vec![spec],
            stake_index: 0,
            stake: 1_000_000_000,
        },
    ));
    let change = id(r.run(
        None,
        operator,
        Instruction::Propose { market, change: Change::ApproveOperator { operator } },
    ));
    r.sim.mine_empty(timelock_blocks);
    r.now = r.sim.chain.tip().timestamp;
    r.sync();
    r.run(None, operator, Instruction::Execute { market, change });
    r.price(operator);

    let reserve = SimWallet::random(&mut rng);
    let user = SimWallet::random(&mut rng);
    let domain = r.program.bridge.market(market).unwrap().domain;
    let ownership = reserve.sign(reserve_message(&domain, &operator).as_bytes(), &mut rng);
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let vault = id(r.run(
        Some("RegisterVault"),
        operator,
        Instruction::RegisterVault {
            market,
            collateral_index: 0,
            reserve_address: reserve.address(),
            ownership,
            collateral: 10_000_000_000,
            terms,
        },
    ));
    let deposit = id(r.run(
        Some("RequestDeposit"),
        holder,
        Instruction::RequestDeposit { vault, amount: XMR, terms, curator_fee_bps: 0 },
    ));

    let tx = SimTxBuilder::new().spend(random_key_image(&mut rng)).pay(reserve.address(), XMR).build(&mut rng);
    r.confirm(&[tx.hash]);
    r.price(operator);
    let output = tx.prove_output(0, &deposit_message(&domain, deposit), &mut rng);
    let inclusion = r.sim.prove(&tx.hash);
    r.run(
        Some("ProveDeposit"),
        holder,
        Instruction::ProveDeposit { deposit, tx: tx.evidence.clone(), inclusion, output },
    );
    let (key_image, proof) = reserve.key_image_proof(&tx, 0, &mut rng);
    r.run(
        Some("RegisterDepositKeyImage"),
        operator,
        Instruction::RegisterDepositKeyImage { deposit, key_image, proof },
    );

    let redemption = id(r.run(
        Some("RequestRedemption"),
        holder,
        Instruction::RequestRedemption { vault, amount: XMR / 2, address: user.address() },
    ));
    let fee = 30_000_000;
    let spend = SimTxBuilder::new()
        .spend(key_image)
        .pay(user.address(), XMR / 2)
        .change(&reserve, XMR - XMR / 2 - fee)
        .fee(fee)
        .build(&mut rng);
    r.confirm(&[spend.hash]);
    r.price(operator);
    let message = spend_message(&domain, vault, &spend.hash);
    let (change_image, change_proof) = reserve.key_image_proof(&spend, 1, &mut rng);
    let claims = vec![
        OutputClaim { output: spend.prove_output(0, &message, &mut rng), used_for: OutputUse::Redemption(redemption) },
        OutputClaim {
            output: spend.prove_received(1, &reserve, &message, &mut rng),
            used_for: OutputUse::Change { key_image: change_image, proof: change_proof },
        },
    ];
    let inclusion = r.sim.prove(&spend.hash);
    // The one-message form, timed and then set aside.
    let before = r.program.clone();
    r.run(
        Some("JustifySpend (payment + change)"),
        operator,
        Instruction::JustifySpend {
            vault,
            tx: spend.evidence.clone(),
            inclusion: inclusion.clone(),
            claims: claims.clone(),
        },
    );
    r.program = before;

    // The same, one output per message.
    let tx = spend.evidence.clone();
    r.run(Some("OpenJustification"), operator, Instruction::OpenJustification { vault, tx: tx.clone(), inclusion });
    r.run(
        Some("ClaimSpendOutput (payment)"),
        operator,
        Instruction::ClaimSpendOutput {
            vault,
            tx: tx.clone(),
            output: claims[0].output,
            used_for: SpendOutputUse::Redemption(redemption),
        },
    );
    r.run(
        Some("ClaimSpendOutput (change)"),
        operator,
        Instruction::ClaimSpendOutput { vault, tx, output: claims[1].output, used_for: SpendOutputUse::Change },
    );
    r.run(
        Some("RegisterChangeKeyImage"),
        operator,
        Instruction::RegisterChangeKeyImage {
            vault,
            tx_hash: spend.hash,
            index: 1,
            key_image: change_image,
            proof: change_proof,
        },
    );
    r.run(Some("SettleJustification"), operator, Instruction::SettleJustification { vault, tx_hash: spend.hash });
    r.steps
}
