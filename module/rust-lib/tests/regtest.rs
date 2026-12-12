//! The module end to end on a Monero regtest node: real `monerod` and
//! `monero-wallet-rpc` stand in for `monero_node_module` and the wallet calls
//! it is missing, and an in-memory LEZ stands in for the sequencer: it keeps
//! the roots and records of the bridge and of an attestation program as
//! accounts, and runs the messages the module sends as the programs would,
//! checking the accounts each declares.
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
use zxmr_module::{Config, Kind, Lez, Node, Payment, ReceivedOutput, Result, TokenState, Wallet, Zxmr};
use zxmr_program_types::{
    applies,
    attestation::{self, Attestation, AttestationHead, AttestationMessage, Checkpoint, PowMode},
    record_account, state_account,
    tokens::zxmr_definition,
    Claim, Message, Root, State, TokenPrograms, Write,
};

const XMR: u64 = 1_000_000_000_000;
const PROGRAM: AccountId = *b"zxmrprogramzxmrprogramzxmrprogra";
const ATTESTATION: AccountId = *b"attestationattestationattestatio";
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

    fn sign_with_spend_key(&self, _address: &str, message: &str) -> Result<String> {
        // The reserves here are the wallets' primary addresses.
        Ok(self.0.sign(message))
    }

    fn view_secret(&self) -> Result<[u8; 32]> {
        zxmr_module::hash(self.0.rpc("query_key", json!({ "key_type": "view_key" }))["key"].as_str().unwrap())
    }
}

/// No wallet: for the parts that need none (a curator, a price feed, a relayer).
struct NoWallet;

fn no_wallet<T>() -> Result<T> {
    Err("no wallet".into())
}

impl Wallet for NoWallet {
    fn tx_key(&self, _txid: &str) -> Result<Vec<u8>> {
        no_wallet()
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        no_wallet()
    }

    fn signed_key_images(&self) -> Result<Vec<([u8; 32], [u8; 64])>> {
        no_wallet()
    }

    fn sign_with_spend_key(&self, _address: &str, _message: &str) -> Result<String> {
        no_wallet()
    }

    fn view_secret(&self) -> Result<[u8; 32]> {
        no_wallet()
    }
}

/// LEZ with the bridge and attestation programs running in memory: each
/// keeps its root and one account per record. It decodes what the module
/// sends and runs it as the program would, refusing a message that leaves
/// out an account it uses or claims a value an account does not hold.
#[derive(Clone)]
struct MemoryLez(Rc<RefCell<Accounts>>);

/// A program's accounts: its root's bytes and its records.
#[derive(Default)]
struct Store {
    root: Vec<u8>,
    records: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Store {
    /// Check that `claims` hold what the store does and that each is
    /// declared, under `program`, among `declared`.
    fn check(&self, program: &AccountId, claims: &[Claim], declared: &[(String, String)]) -> Result<()> {
        for c in claims {
            let at = (hex::encode(record_account(program, &c.key)), hex::encode(program));
            if !declared.contains(&at) {
                return Err(format!("record {:02x?} not declared", c.key));
            }
            if c.value.as_ref() != self.records.get(&c.key) {
                return Err(format!("claim on {:02x?} is stale", c.key));
            }
        }
        Ok(())
    }

    fn write(&mut self, writes: Vec<(Vec<u8>, Option<Vec<u8>>, Write)>) {
        for (key, _, write) in writes {
            match write {
                Write::Keep => {}
                Write::Put(v) => {
                    self.records.insert(key, v);
                }
                Write::Delete => {
                    self.records.remove(&key);
                }
            }
        }
    }
}

struct Accounts {
    bridge: Store,
    attestation: Store,
    /// The token program's state, by account: what the test puts there.
    tokens: BTreeMap<AccountId, Vec<u8>>,
    /// Token actors the effects reached, over all messages.
    token_actors: usize,
    /// Executes that read the attestation.
    attested: usize,
    /// LEZ's time, in milliseconds: it moves only when [`MemoryLez::tick`]
    /// sets it to the wall clock, so a timelock of 0 can pass.
    clock: u64,
}

impl MemoryLez {
    /// The bridge, initialized, and an attestation program started from
    /// `checkpoint`, both at the wall clock.
    fn new(checkpoint: &Checkpoint) -> Self {
        let lez = MemoryLez(Rc::new(RefCell::new(Accounts {
            bridge: Store::default(),
            attestation: Store::default(),
            tokens: BTreeMap::new(),
            token_actors: 0,
            attested: 0,
            clock: 0,
        })));
        lez.tick();
        let mut a = lez.0.borrow_mut();
        let att = checkpoint.start(PowMode::Unchecked, a.clock).unwrap();
        a.attestation.root = borsh::to_vec(&att.head()).unwrap();
        a.attestation.records = att.records().into_iter().filter_map(|(k, v)| Some((k, v?))).collect();
        let root = Root { head: State::new().program.head(), admin: [0; 32], tokens: TOKENS };
        a.bridge.root = borsh::to_vec(&root).unwrap();
        drop(a);
        lez
    }

    /// Set LEZ's time to the wall clock.
    fn tick(&self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        self.0.borrow_mut().clock = now.as_millis() as u64;
    }

    /// Read the whole bridge with `f`.
    fn with<T>(&self, f: impl FnOnce(&Program) -> T) -> T {
        let a = self.0.borrow();
        let root: Root = borsh::from_slice(&a.bridge.root).unwrap();
        let mut state = State::partial(root.head, None);
        for (k, v) in &a.bridge.records {
            state.load(k, Some(v)).unwrap();
        }
        f(&state.program)
    }

    /// The attestation's tip height.
    fn tip(&self) -> u64 {
        let head: AttestationHead = borsh::from_slice(&self.0.borrow().attestation.root).unwrap();
        head.chain.tip.height
    }

    fn execute(&self, a: &mut Accounts, declared: &[(String, String)], signers: &[bool], m: Message) -> Result<Value> {
        let Message::Execute { caller, now, ix, claims, attestation } = m else {
            return Err("the module sends only Execute to the bridge".into());
        };
        assert_eq!(declared[1], (hex::encode(caller), hex::encode(PROGRAM)));
        assert!(signers[1], "the caller signs");
        a.bridge.check(&PROGRAM, &claims, declared)?;
        // The attestation the bridge reads, checked as Expect does.
        let view = match &attestation {
            Some(read) => {
                let root = (hex::encode(state_account(&ATTESTATION)), hex::encode(ATTESTATION));
                if !declared.contains(&root) {
                    return Err("the attestation's root is not declared".into());
                }
                if read.root != a.attestation.root {
                    return Err("the attestation's root is stale".into());
                }
                a.attestation.check(&ATTESTATION, &read.claims, declared)?;
                Some(read.view()?)
            }
            None => None,
        };
        // Run on the claims alone, as the program does.
        let root: Root = borsh::from_slice(&a.bridge.root).unwrap();
        let mut state = State::partial(root.head.clone(), view);
        for c in &claims {
            state.load(&c.key, c.value.as_deref()).map_err(|e| format!("{e:?}"))?;
        }
        state.make_strict();
        let ix = borsh::from_slice(&ix).map_err(|e| e.to_string())?;
        let out = state.execute(caller, now, ix).map_err(|e| format!("{e:?}"))?;
        // The program checks the attestation it was given is the one consulted.
        match (state.program.consulted(), &attestation) {
            (Some(p), Some(_)) => assert_eq!(p, ATTESTATION),
            (None, _) => {}
            (Some(_), None) => return Err("consulted an attestation it was not given".into()),
        }
        a.attested += usize::from(attestation.is_some() && state.program.consulted().is_some());
        // Every token actor the effects reach is declared, with its signer flag.
        let plan = root.tokens.effects(&PROGRAM, &out.effects);
        for d in plan.actors() {
            let at = declared
                .iter()
                .position(|x| *x == (hex::encode(d.actor.account), hex::encode(d.actor.program)))
                .ok_or("a token actor is not declared")?;
            assert_eq!(signers[at], d.signer);
        }
        a.token_actors += plan.actors().len();
        a.bridge.write(applies(&claims, &state).map_err(|k| format!("unclaimed record {k:02x?}"))?);
        a.bridge.root = borsh::to_vec(&Root { head: state.program.head(), ..root }).unwrap();
        Ok(serde_json::to_value(out.value).unwrap())
    }

    fn submit_header(&self, a: &mut Accounts, declared: &[(String, String)], m: AttestationMessage) -> Result<Value> {
        let AttestationMessage::Submit { now, header, tx_root, tx_count, claims } = m else {
            return Err("the module sends only Submit to the attestation".into());
        };
        a.attestation.check(&ATTESTATION, &claims, declared)?;
        let mut att = Attestation::partial(borsh::from_slice(&a.attestation.root).unwrap());
        for c in &claims {
            att.load(&c.key, c.value.as_deref()).map_err(|e| format!("{e:?}"))?;
        }
        att.make_strict();
        att.submit_header(&header, &tx_root, tx_count, now).map_err(|e| format!("{e:?}"))?;
        let mut changes = Vec::new();
        att.changes(&mut changes);
        a.attestation.write(attestation::applies(&claims, changes).map_err(|k| format!("unclaimed {k:02x?}"))?);
        a.attestation.root = borsh::to_vec(&att.head()).unwrap();
        Ok(Value::Null)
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
        assert_eq!(root, 0);
        assert_eq!((accounts.len(), signers.len()), (actor_programs.len(), actor_programs.len()));
        let declared: Vec<(String, String)> = accounts.into_iter().zip(actor_programs).collect();
        let mut a = self.0.borrow_mut();
        if declared[0] == (hex::encode(state_account(&PROGRAM)), hex::encode(PROGRAM)) {
            self.execute(&mut a, &declared, &signers, borsh::from_slice(&message).map_err(|e| e.to_string())?)
        } else if declared[0] == (hex::encode(state_account(&ATTESTATION)), hex::encode(ATTESTATION)) {
            self.submit_header(&mut a, &declared, borsh::from_slice(&message).map_err(|e| e.to_string())?)
        } else {
            Err("no program at that root".into())
        }
    }

    fn now_ms(&self) -> Result<u64> {
        Ok(self.0.borrow().clock)
    }

    fn account(&self, id: &str) -> Result<Value> {
        let a = self.0.borrow();
        let mut states = Vec::new();
        for (program, store) in [(PROGRAM, &a.bridge), (ATTESTATION, &a.attestation)] {
            let data = if id == hex::encode(state_account(&program)) {
                Some(store.root.clone())
            } else {
                store
                    .records
                    .iter()
                    .find(|(k, _)| hex::encode(record_account(&program, k)) == id)
                    .map(|(_, v)| v.clone())
            };
            if let Some(d) = data {
                states.push(json!({ "program": hex::encode(program), "data": hex::encode(d) }));
            }
        }
        if let Some((_, d)) = a.tokens.iter().find(|(k, _)| hex::encode(k) == id) {
            states.push(json!({ "program": hex::encode(TOKENS.token), "data": hex::encode(d) }));
        }
        Ok(if states.is_empty() { Value::Null } else { json!({ "nonce": "0", "actor_states": states }) })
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
            attestation: hex::encode(ATTESTATION),
        },
    }
}

/// Submit every block the attestation has not seen.
fn relay(m: &Module, lez: &MemoryLez) {
    lez.tick();
    let (from, to) = m.relay(u64::MAX).unwrap();
    assert_eq!((lez.tip() + 1, m.height().unwrap()), (to, to));
    assert!(from < to);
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

    // The attestation starts from a checkpoint the module reads from the node.
    let config = Config { network: "regtest".into(), ..Config::default() };
    let anyone = Zxmr { node: RpcNode(node.clone()), wallet: NoWallet, lez: NoLez, config };
    let cp = anyone.checkpoint(anyone.height().unwrap() - 1, 50).unwrap();
    let lez = MemoryLez::new(&cp);

    let curator = module(&node, Box::new(NoWallet), &lez, CURATOR);
    let operator = module(&node, Box::new(RpcWalletCalls(reserve.clone())), &lez, OPERATOR);
    let alice = module(&node, Box::new(RpcWalletCalls(user.clone())), &lez, ALICE);
    let feed = module(&node, Box::new(NoWallet), &lez, FEED);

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
    // The curator names the attestation, by its published config.
    let choice = curator.attestation_choice(&ATTESTATION, [0x1d; 32], None).unwrap();
    let market = id(curator
        .submit(&Instruction::OpenMarket {
            attestation: choice,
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
        .submit(&operator.register_vault(market, 0, &reserve.address, 10_000 * 1_000_000, terms).unwrap())
        .unwrap());
    // Without the reserve's wallet, no vault.
    let stranger = module(&node, Box::new(NoWallet), &lez, OPERATOR);
    assert!(stranger.register_vault(market, 0, &reserve.address, 1, terms).is_err());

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
    // Lists: every record of a kind, or of every kind.
    let all = alice.records().unwrap();
    assert_eq!(all.market.iter().map(|m| m.id).collect::<Vec<_>>(), [market]);
    assert_eq!(all.vault.iter().map(|v| v.id).collect::<Vec<_>>(), [vault]);
    assert_eq!(all.deposit.iter().map(|d| d.id).collect::<Vec<_>>(), [deposit]);
    assert!(all.redemption.is_empty() && all.handover.is_empty());
    assert_eq!(alice.list_kind(Kind::Vault).unwrap().vault, all.vault);
    // As the module writes them: amounts as strings, accounts in hex, the
    // reserve as the address the depositor paid.
    let v = zxmr_module::view::to_json(&all, Some(Network::Mainnet)).unwrap();
    assert_eq!(v["vault"][0]["reserve_address"], reserve.address.as_str());
    assert_eq!(v["vault"][0]["operator"], hex_account(OPERATOR));
    assert!(v["vault"][0]["collateral"].is_string());
    assert_eq!(v["market"][0]["approvals"][hex_account(OPERATOR)]["cap"], 1_000 * XMR);
    // The market's token: its id and Alice's holding, and her balance once
    // the token program holds it.
    let token = alice.token(market, None).unwrap();
    let definition = zxmr_definition(&PROGRAM, market);
    assert_eq!((token.definition, token.token_program, token.ata_program), (definition, TOKENS.token, TOKENS.ata));
    assert_eq!(token.holding, TOKENS.ata_holding(&account(ALICE), &definition));
    assert_eq!((token.holding_exists, token.balance, token.supply), (false, 0, None));
    lez.0.borrow_mut().tokens.insert(
        token.holding,
        borsh::to_vec(&TokenState::Holding { definition_id: definition, balance: amount.into() }).unwrap(),
    );
    let token = alice.token(market, None).unwrap();
    assert_eq!((token.holding_exists, token.balance), (true, u128::from(amount)));
    assert_eq!(curator.token(market, Some(account(ALICE))).unwrap().balance, u128::from(amount));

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
    // The deposit's and the spend's evidence was read from the attestation.
    assert!(lez.0.borrow().attested >= 3);

    // A watcher reporting the justified spend is refused.
    let watcher = module(&node, Box::new(NoWallet), &lez, 12);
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
