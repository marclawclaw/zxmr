//! The module end to end on a Monero regtest node: real `monerod` and
//! `monero-wallet-rpc` stand in for `monero_node_module` and the wallet calls
//! it is missing, and an in-memory LEZ stands in for the sequencer: it keeps
//! the program's root and records as accounts, and runs the messages the
//! module sends as the program would, checking the accounts each declares.
//!
//! Needs `monerod` and `monero-wallet-rpc` on `PATH`:
//! `cargo test --no-default-features --test regtest -- --ignored`.

#[path = "../../../crates/zxmr-core/tests/node/mod.rs"]
mod node;

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use node::{Regtest, Wallet as RpcWallet};
use serde_json::{json, Value};
use zxmr_core::{
    monero::{keys::Network, store::Partial},
    AccountId, Change, CollateralSpec, DepositTerms, Instruction, MarketParams, Program, RedemptionStatus, Returned,
};
use zxmr_module::{wallet::Unsupported, Config, Lez, Node, Payment, ReceivedOutput, Result, Wallet, Zxmr};
use zxmr_program_types::{applies, record_account, state_account, Message, Root, State, TokenPrograms, Write};

const XMR: u64 = 1_000_000_000_000;
const PROGRAM: AccountId = *b"zxmrprogramzxmrprogramzxmrprogra";
const TOKENS: TokenPrograms = TokenPrograms { token: [0x70; 32], ata: [0x71; 32] };

fn account(n: u8) -> AccountId {
    [n; 32]
}

fn hex_account(n: u8) -> String {
    hex::encode(account(n))
}

/// monerod over RPC, as `monero_node_module` would reach it.
struct RpcNode(Rc<Regtest>);

impl Node for RpcNode {
    fn json_rpc(&self, method: &str, params: Value) -> Result<Value> {
        Ok(self.0.rpc(method, params))
    }

    fn endpoint(&self, path: &str, body: Value) -> Result<Value> {
        self.0.endpoint(path, body)
    }
}

/// `monero-wallet-rpc` doing what the wallet module will.
struct RpcWalletCalls(Rc<RpcWallet>);

impl Wallet for RpcWalletCalls {
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>> {
        let key = self.0.rpc("get_tx_key", json!({ "txid": txid }))["tx_key"].as_str().unwrap().to_owned();
        hex::decode(key).map_err(|e| e.to_string())
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        Ok(self
            .0
            .outputs()
            .into_iter()
            .map(|(one_time_key, key_image, amount, spent)| ReceivedOutput { one_time_key, key_image, amount, spent })
            .collect())
    }

    fn signed_key_images(&self) -> Result<Vec<([u8; 32], [u8; 64])>> {
        Ok(self.0.signed_key_images())
    }

    fn sign_with_spend_key(&self, message: &str) -> Result<String> {
        Ok(self.0.sign(message))
    }

    fn view_secret(&self) -> Result<[u8; 32]> {
        zxmr_module::hash(self.0.rpc("query_key", json!({ "key_type": "view_key" }))["key"].as_str().unwrap())
    }
}

/// LEZ with the program running in memory: its root and one account per
/// record. It decodes what the module sends and runs it as the program
/// would, refusing a message that leaves out an account it uses.
#[derive(Clone)]
struct MemoryLez(Rc<RefCell<Accounts>>);

struct Accounts {
    root: Root,
    records: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Token actors the effects reached, over all messages.
    token_actors: usize,
    /// LEZ's time, in milliseconds: it moves only when [`MemoryLez::tick`]
    /// sets it to the wall clock, so a timelock of 0 can pass.
    clock: u64,
}

impl MemoryLez {
    /// A program initialized with `state`.
    fn new(state: State) -> Self {
        let records = state.records().into_iter().filter_map(|(k, v)| Some((k, v?))).collect();
        let root = Root { head: state.program.head(), admin: [0; 32], tokens: TOKENS };
        let lez = MemoryLez(Rc::new(RefCell::new(Accounts { root, records, token_actors: 0, clock: 0 })));
        lez.tick();
        lez
    }

    /// Set LEZ's time to the wall clock.
    fn tick(&self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        self.0.borrow_mut().clock = now.as_millis() as u64;
    }

    /// Read the whole state with `f`.
    fn with<T>(&self, f: impl FnOnce(&Program) -> T) -> T {
        let a = self.0.borrow();
        let mut state = State::partial(a.root.head.clone());
        for (k, v) in &a.records {
            state.load(k, Some(v)).unwrap();
        }
        f(&state.program)
    }
}

impl Lez for MemoryLez {
    fn send(
        &self,
        accounts: Vec<String>,
        root: u64,
        signers: Vec<bool>,
        message: Vec<u8>,
        actor_programs: Vec<String>,
    ) -> Result<Value> {
        let program = hex::encode(PROGRAM);
        assert_eq!(root, 0);
        assert_eq!((accounts.len(), signers.len()), (actor_programs.len(), actor_programs.len()));
        let Message::Execute { caller, now, ix, claims } = borsh::from_slice(&message).map_err(|e| e.to_string())?
        else {
            return Err("only Execute".into());
        };
        // The root, then the caller (signing), then each claimed record, all
        // acting under the program.
        assert_eq!(accounts[0], hex::encode(state_account(&PROGRAM)));
        assert_eq!((accounts[1].as_str(), signers[1]), (hex::encode(caller).as_str(), true));
        assert!(actor_programs[..2 + claims.len()].iter().all(|p| *p == program));
        let mut a = self.0.borrow_mut();
        for (i, c) in claims.iter().enumerate() {
            assert_eq!(accounts[2 + i], hex::encode(record_account(&PROGRAM, &c.key)), "record not declared");
            if c.value.as_ref() != a.records.get(&c.key) {
                return Err(format!("claim on {:?} is stale", c.key));
            }
        }
        // Run on the claims alone, as the program does.
        let mut state = State::partial(a.root.head.clone());
        for c in &claims {
            state.load(&c.key, c.value.as_deref()).map_err(|e| format!("{e:?}"))?;
        }
        state.make_strict();
        let ix = borsh::from_slice(&ix).map_err(|e| e.to_string())?;
        let out = state.execute(caller, now, ix).map_err(|e| format!("{e:?}"))?;
        // Every token actor the effects reach is declared, with its signer flag.
        let plan = a.root.tokens.effects(&PROGRAM, &out.effects);
        for d in plan.actors() {
            let at = (2 + claims.len()..accounts.len())
                .find(|&i| {
                    accounts[i] == hex::encode(d.actor.account) && actor_programs[i] == hex::encode(d.actor.program)
                })
                .ok_or("a token actor is not declared")?;
            assert_eq!(signers[at], d.signer);
        }
        a.token_actors += plan.actors().len();
        for (key, _, write) in applies(&claims, &state).map_err(|k| format!("unclaimed record {k:?}"))? {
            match write {
                Write::Keep => {}
                Write::Put(v) => {
                    a.records.insert(key, v);
                }
                Write::Delete => {
                    a.records.remove(&key);
                }
            }
        }
        a.root.head = state.program.head();
        Ok(serde_json::to_value(out.value).unwrap())
    }

    fn now_ms(&self) -> Result<u64> {
        Ok(self.0.borrow().clock)
    }

    fn account(&self, id: &str) -> Result<Value> {
        let a = self.0.borrow();
        let data = if id == hex::encode(state_account(&PROGRAM)) {
            Some(borsh::to_vec(&a.root).unwrap())
        } else {
            a.records.iter().find(|(k, _)| hex::encode(record_account(&PROGRAM, k)) == id).map(|(_, v)| v.clone())
        };
        Ok(match data {
            Some(d) => {
                json!({ "nonce": "0", "actor_states": [{ "program": hex::encode(PROGRAM), "data": hex::encode(d) }] })
            }
            None => Value::Null,
        })
    }
}

type Module = Zxmr<RpcNode, Box<dyn Wallet>, MemoryLez>;

fn module(node: &Rc<Regtest>, wallet: Box<dyn Wallet>, lez: &MemoryLez, who: u8) -> Module {
    Zxmr {
        node: RpcNode(node.clone()),
        wallet,
        lez: lez.clone(),
        config: Config {
            network: "regtest".into(),
            program_id: hex::encode(PROGRAM),
            state_account: String::new(),
            account: hex_account(who),
        },
    }
}

/// Submit every block the program's light client has not seen.
fn relay(m: &Module, lez: &MemoryLez) {
    lez.tick();
    let from = lez.0.borrow().root.head.chain.tip.height + 1;
    for height in from..m.height().unwrap() {
        m.submit(&m.header(height).unwrap()).unwrap();
    }
}

fn id(r: Returned) -> u64 {
    match r {
        Returned::Id(id) => id,
        other => panic!("expected an id, got {other:?}"),
    }
}

#[test]
#[ignore = "needs monerod and monero-wallet-rpc; run with --ignored"]
fn the_module_runs_a_deposit_and_a_redemption() {
    const CURATOR: u8 = 1;
    const FEED: u8 = 2;
    const TOKEN: u8 = 20;
    const OPERATOR: u8 = 4;
    const ALICE: u8 = 10;

    let mut regtest = Regtest::start("module");
    let user = Rc::new(regtest.wallet("user"));
    let reserve = Rc::new(regtest.wallet("reserve"));
    let miner = regtest.wallet("miner");
    regtest.mine(100, &user.address);
    regtest.mine(700, &miner.address);
    let node = Rc::new(regtest);

    // The program starts from a checkpoint the module reads from the node.
    let config = Config { network: "regtest".into(), ..Config::default() };
    let anyone = Zxmr { node: RpcNode(node.clone()), wallet: Unsupported, lez: NoLez, config };
    let cp = anyone.checkpoint(anyone.height().unwrap() - 1, 50).unwrap();
    let lez = MemoryLez::new(State::new(cp.chain().unwrap()));

    let curator = module(&node, Box::new(Unsupported), &lez, CURATOR);
    let operator = module(&node, Box::new(RpcWalletCalls(reserve.clone())), &lez, OPERATOR);
    let alice = module(&node, Box::new(RpcWalletCalls(user.clone())), &lez, ALICE);
    let feed = module(&node, Box::new(Unsupported), &lez, FEED);

    // A market with no timelock or stake, and an approved operator.
    let mut params = MarketParams::with_defaults(1);
    params.min_confirmations = 10;
    params.timelock = 0;
    params.min_stake_bps = 0;
    let spec = CollateralSpec {
        token: account(TOKEN),
        feed: account(FEED),
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
    };
    let market = id(curator
        .submit(&Instruction::OpenMarket {
            network: Network::Mainnet,
            params,
            collaterals: vec![spec],
            stake_index: 0,
            stake: 0,
        })
        .unwrap());
    let change = id(curator
        .submit(&Instruction::Propose {
            market,
            change: Change::ApproveOperator { operator: account(OPERATOR), cap: 1_000 * XMR },
        })
        .unwrap());
    curator.submit(&Instruction::Execute { market, change }).unwrap();
    feed.submit(&Instruction::SetPrice { market, index: 0, collateral_per_xmr: 300_000_000 }).unwrap();

    // The operator opens a vault; its wallet signs for the reserve.
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let vault = id(operator
        .submit(&operator.register_vault(market, 0, &reserve.address, 10_000 * 1_000_000, terms, None).unwrap())
        .unwrap());
    // Without the wallet call, a stub explains what is missing.
    let stub = module(&node, Box::new(Unsupported), &lez, OPERATOR);
    let refused = stub.register_vault(market, 0, &reserve.address, 1, terms, None).unwrap_err();
    assert!(refused.contains("issues/25"), "{refused}");

    // Alice deposits 1.5 XMR from a stock wallet.
    let amount = 3 * XMR / 2;
    let deposit = id(alice.submit(&Instruction::RequestDeposit { vault, amount, terms, curator_fee_bps: 0 }).unwrap());
    let (txid, _) = user.transfer(&[(&reserve.address, amount)]);
    node.mine(12, &miner.address);
    relay(&alice, &lez);
    alice.submit(&alice.prove_deposit(deposit, &txid, &reserve.address, None).unwrap()).unwrap();
    operator.submit(&operator.register_deposit_key_image(deposit).unwrap()).unwrap();
    assert_eq!(lez.with(|p| p.bridge.vault(vault).unwrap().issued), amount);
    // The module reads records through LEZ, fetching only those it needs.
    assert_eq!(alice.read(|p| p.bridge.vault(vault).map(|v| v.issued)).unwrap(), Some(amount));

    // She redeems 1 XMR; the operator pays from the reserve and justifies.
    let to = user.subaddress();
    let address = zxmr_core::monero::keys::Address::parse(zxmr_core::monero::keys::Network::Mainnet, &to).unwrap();
    let redemption = id(alice.submit(&Instruction::RequestRedemption { vault, amount: XMR, address }).unwrap());
    let (spend, _) = reserve.transfer(&[(&to, XMR)]);
    node.mine(12, &miner.address);
    relay(&operator, &lez);
    let justify = operator.justify_spend(vault, &spend, &[Payment::Redemption(redemption)], None).unwrap();
    // Open, one claim per output (the payment and the change), the change's
    // key image, settle.
    assert!(matches!(justify.first(), Some(Instruction::OpenJustification { .. })));
    assert!(matches!(justify.last(), Some(Instruction::SettleJustification { .. })));
    assert_eq!(justify.iter().filter(|i| matches!(i, Instruction::ClaimSpendOutput { .. })).count(), 2);
    assert_eq!(justify.iter().filter(|i| matches!(i, Instruction::RegisterChangeKeyImage { .. })).count(), 1);
    operator.submit_all(&justify).unwrap();
    lez.with(|p| {
        assert!(matches!(p.bridge.redemption(redemption).unwrap().status, RedemptionStatus::Paid { .. }));
        assert_eq!(p.bridge.vault(vault).unwrap().issued, amount - XMR);
    });
    // Collateral was locked, zXMR minted and burned: token calls were made.
    assert!(lez.0.borrow().token_actors > 0);

    // A watcher reporting the justified spend is refused.
    let watcher = module(&node, Box::new(Unsupported), &lez, 12);
    assert!(watcher.submit(&watcher.report_spend(vault, &spend).unwrap()).is_err());
}

/// No LEZ: for reads from the node only.
struct NoLez;

impl Lez for NoLez {
    fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
        unreachable!("reads only")
    }

    fn account(&self, _: &str) -> Result<Value> {
        unreachable!("reads only")
    }
}
