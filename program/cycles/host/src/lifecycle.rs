//! A vault's lifecycle through `zxmr_core::Program`, recorded step by step so
//! the guests can time each instruction from the state just before it.
use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    deposit_message, monero::keys::Network, reserve_message, spend_message, Change, CollateralSpec, Context,
    DepositTerms, Instruction, MarketParams, OutputClaim, OutputUse, Program, Returned, SpendOutputUse,
};
use zxmr_monero::{
    sim::{random_key_image, SimChain, SimTxBuilder, SimWallet, UncheckedPow},
    store::run_loading,
    PICONERO_PER_XMR as XMR,
};

/// One instruction to time: the program's head and the records it uses (as
/// a client's dry run finds them), its caller and time, and the instruction
/// (all borsh).
#[derive(borsh::BorshSerialize)]
pub struct Step {
    pub name: String,
    pub head: Vec<u8>,
    pub claims: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    pub caller: [u8; 32],
    pub now: u64,
    pub instruction: Vec<u8>,
}

struct Run {
    program: Program,
    sim: SimChain,
    now: u64,
    steps: Vec<Step>,
}

impl Run {
    /// Run `ix` as `caller`, recording it under `name` if given.
    fn run(&mut self, name: Option<&str>, caller: [u8; 32], ix: Instruction) -> Returned {
        if let Some(name) = name {
            self.program.settle();
            let records: std::collections::BTreeMap<_, _> = self.program.records().into_iter().collect();
            let head = self.program.head();
            let ctx = Context { caller, now: self.now, monero_tip: None };
            let (_, _, claims) = run_loading(
                || Program::partial(head.clone()),
                |k| Ok::<_, ()>(records.get(k).cloned().flatten()),
                |p| p.execute(&ctx, ix.clone(), &UncheckedPow).map(drop),
            )
            .unwrap();
            self.steps.push(Step {
                name: name.into(),
                head: borsh::to_vec(&head).unwrap(),
                claims,
                caller,
                now: self.now,
                instruction: borsh::to_vec(&ix).unwrap(),
            });
        }
        let ctx = Context { caller, now: self.now, monero_tip: None };
        self.program.execute(&ctx, ix, &UncheckedPow).unwrap_or_else(|e| panic!("{name:?}: {e:?}")).value
    }

    /// Mine `txs`, confirm them, and hand the program the chain.
    fn confirm(&mut self, txs: &[[u8; 32]]) {
        self.sim.mine(txs);
        self.sim.mine_empty(30);
        self.program.chain = self.sim.chain.clone();
        self.now = self.sim.chain.tip().timestamp;
    }

    fn price(&mut self, feeder: [u8; 32]) {
        self.run(None, feeder, Instruction::SetPrice { market: 1, index: 0, collateral_per_xmr: 300_000_000 });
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
    let mut r = Run { program: Program::new(sim.chain.clone(), 1), sim, now, steps: Vec::new() };

    let block = r.sim.mine(&[]);
    let (header, tx_root, tx_count) = r.sim.submission(&block);
    r.run(Some("SubmitHeader"), operator, Instruction::SubmitHeader { header, tx_root, tx_count });

    // A three-block fork that ties the main chain, left behind until it is
    // past the fork bound, then pruned.
    r.sim.mine_empty(3);
    let mut parent = *r.sim.chain.main_hash(r.sim.chain.tip().height - 3).unwrap();
    let mut fork = Vec::new();
    for _ in 0..3 {
        parent = r.sim.mine_on(parent, &[]);
        fork.push(parent);
    }
    r.sim.mine_empty(zxmr_monero::chain::DEFAULT_MAX_FORK_DEPTH + 1);
    r.program.chain = r.sim.chain.clone();
    r.now = r.sim.chain.tip().timestamp;
    r.run(Some("PruneFork (3 blocks)"), holder, Instruction::PruneFork { blocks: fork });

    let mut params = MarketParams::with_defaults(1);
    params.timelock = 10;
    let spec =
        CollateralSpec { token: [9; 32], feed: operator, secure_ratio_bps: 15_000, liquidation_ratio_bps: 12_000 };
    let market = id(r.run(
        Some("OpenMarket"),
        operator,
        Instruction::OpenMarket {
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
        Instruction::Propose { market, change: Change::ApproveOperator { operator, cap: 1_000 * XMR } },
    ));
    r.now += 11;
    r.run(None, operator, Instruction::Execute { market, change });
    r.run(Some("SetPrice"), operator, Instruction::SetPrice { market: 1, index: 0, collateral_per_xmr: 300_000_000 });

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
