//! The module end to end on a Monero regtest node. A real `monerod` behind
//! [`AttestationModule`] stands in for `monero_attestation_module`
//! (logos-monero-attestation v0.1.0), doing what it does: the checkpoint,
//! relaying the headers, and each transaction's evidence, which reaches this
//! module as that module's `evidence` call sends it (borsh, in hex).
//! `monero-wallet-rpc` stands in for the wallet calls, and an in-memory LEZ
//! for the sequencer: it keeps the roots and records of the bridge and of an
//! attestation program as accounts, and runs the messages both modules send
//! as the programs would, checking the accounts each declares.
//!
//! Needs `monerod` and `monero-wallet-rpc` on `PATH`:
//! `cargo test --no-default-features --test regtest -- --ignored`.

#[path = "../../../crates/zxmr-core/tests/node/mod.rs"]
mod node;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use node::{Regtest, Wallet as RpcWallet};
use serde_json::{json, Value};
use zxmr_core::{
    monero::{
        block::InclusionProof,
        chain::{seed_height, CheckpointEntry},
        difficulty::DIFFICULTY_BLOCKS_COUNT,
        keys::Network,
        merkle,
        store::Partial,
        tx::TxEvidence,
        Hash,
    },
    AccountId, Change, CollateralSpec, DepositTerms, Instruction, MarketParams, Program, RedemptionStatus, Returned,
};
use zxmr_module::oracle::{FeedState, OracleConfig};
use zxmr_module::roles::RoleAccounts;
use zxmr_module::{Chain, Config, Evidence, Kind, Lez, Payment, ReceivedOutput, Result, TokenState, Wallet, Zxmr};
use zxmr_program_types::feed::{self, FeedMessage, FeedRoot, PriceAccount, XMR_ASSET_ID};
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
const FEEDS: AccountId = *b"feedprogramfeedprogramfeedprogra";

fn account(n: u8) -> AccountId {
    [n; 32]
}

fn hex_account(n: u8) -> String {
    hex::encode(account(n))
}

/// `monero_attestation_module` on monerod, as the module does it from
/// `monero_node_module`'s replies, relaying to [`ATTESTATION`] on the
/// in-memory LEZ as [`RELAYER`].
struct AttestationModule {
    node: Rc<Regtest>,
    lez: Option<MemoryLez>,
}

impl AttestationModule {
    /// The node's height: its number of blocks.
    fn height(&self) -> u64 {
        self.node.rpc("get_block_count", json!({}))["count"].as_u64().unwrap()
    }

    /// The header of the block at `height` and its transactions' hashes,
    /// miner transaction first.
    fn block(&self, height: u64) -> (Vec<u8>, Vec<Hash>) {
        let r = self.node.rpc("get_block", json!({ "height": height }));
        let blob = hex::decode(r["blob"].as_str().unwrap()).unwrap();
        let block = monero_oxide::block::Block::read(&mut blob.as_slice()).unwrap();
        let mut leaves = vec![block.miner_transaction().hash()];
        leaves.extend_from_slice(&block.transactions);
        (block.header.serialize(), leaves)
    }

    /// `evidence(txid)`: the transaction, its inclusion proof, its block's
    /// height and hash, and its confirmations on the node.
    fn evidence(&self, txid: &str) -> Result<Evidence> {
        let r = self.node.endpoint("/get_transactions", json!({ "txs_hashes": [txid] }))?;
        let t = &r["txs"][0];
        if t["in_pool"].as_bool() != Some(false) {
            return Err(format!("transaction {txid} is not in a block"));
        }
        let tx = TxEvidence::from_full_tx(&hex::decode(t["as_hex"].as_str().unwrap()).unwrap()).unwrap();
        let height = t["block_height"].as_u64().unwrap();
        let (header, leaves) = self.block(height);
        let tx_hash = zxmr_module::hash(txid)?;
        let inclusion = InclusionProof::from_leaves(header, &leaves, &tx_hash).ok_or("not in its block")?;
        let block_hash = inclusion.block(&tx_hash).map_err(|e| format!("{e:?}"))?.hash;
        let confirmations = self.height() - height;
        Ok(Evidence { tx, inclusion, height, block_hash, confirmations })
    }

    /// `checkpoint(top, max_fork_depth)`.
    fn checkpoint(&self, top: u64, max_fork_depth: u64) -> Checkpoint {
        let start = top + 1 - DIFFICULTY_BLOCKS_COUNT as u64;
        let r = self.node.rpc("get_block_headers_range", json!({ "start_height": start, "end_height": top }));
        let entries = r["headers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| CheckpointEntry {
                height: h["height"].as_u64().unwrap(),
                hash: zxmr_module::hash(h["hash"].as_str().unwrap()).unwrap(),
                timestamp: h["timestamp"].as_u64().unwrap(),
                cumulative_difficulty: u128::from(h["cumulative_difficulty"].as_u64().unwrap()),
            })
            .collect();
        let heights: BTreeSet<u64> =
            [top + 1, top + 1 + 2048].iter().map(|&h| seed_height(h)).filter(|&h| h < start).collect();
        let seeds = heights
            .into_iter()
            .map(|h| {
                let r = self.node.rpc("get_block_header_by_height", json!({ "height": h }));
                (h, zxmr_module::hash(r["block_header"]["hash"].as_str().unwrap()).unwrap())
            })
            .collect();
        Checkpoint { entries, seeds, max_fork_depth, network: Network::Mainnet }
    }

    /// `relay(max_blocks)`, unbounded: a `Submit` for every block the
    /// attestation lacks, each dry-run on its records for its claims.
    fn relay(&self) -> (u64, u64) {
        let lez = self.lez.as_ref().expect("a LEZ to relay to");
        let from = lez.tip() + 1;
        let to = self.height();
        for height in from..to {
            let (header, leaves) = self.block(height);
            let tx_root = merkle::root(&leaves).unwrap();
            let now = Lez::now_ms(lez).unwrap();
            let head: AttestationHead = borsh::from_slice(&lez.0.borrow().attestation.root).unwrap();
            let records = lez.0.borrow().attestation.records.clone();
            let (out, _, claims) = attestation::dry_run(
                &head,
                |key| Ok::<_, String>(records.get(key).cloned()),
                |a| a.submit_header(&header, &tx_root, leaves.len() as u64, now),
            )
            .unwrap();
            out.unwrap();
            let mut actors =
                vec![(state_account(&ATTESTATION), ATTESTATION, false), (account(RELAYER), ATTESTATION, true)];
            actors.extend(claims.iter().map(|c| (record_account(&ATTESTATION, &c.key), ATTESTATION, false)));
            let m = AttestationMessage::Submit { now, header, tx_root, tx_count: leaves.len() as u64, claims };
            lez.send(
                actors.iter().map(|a| hex::encode(a.0)).collect(),
                0,
                actors.iter().map(|a| a.2).collect(),
                borsh::to_vec(&m).unwrap(),
                actors.iter().map(|a| hex::encode(a.1)).collect(),
            )
            .unwrap();
        }
        (from, to)
    }
}

/// zxmr_module's [`Chain`]: [`AttestationModule::evidence`], as the module's
/// `evidence` call replies (`{ …, borsh }`).
impl Chain for AttestationModule {
    fn evidence(&self, txid: &str) -> Result<Evidence> {
        let e = AttestationModule::evidence(self, txid)?;
        let reply = json!({ "height": e.height, "borsh": hex::encode(borsh::to_vec(&e).unwrap()) });
        Evidence::from_reply(&reply, txid)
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
        for c in claims.iter().filter(|c| !feed::is_feed_key(&c.key)) {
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
    /// The price-feed program: its root's list, and each feed's account.
    feed_root: FeedRoot,
    feeds: BTreeMap<AccountId, Vec<u8>>,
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
            feed_root: FeedRoot::default(),
            feeds: BTreeMap::new(),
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
        let root = Root { head: State::new().program.head(), admin: [0; 32], tokens: TOKENS, reads: vec![] };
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
        // Each price feed read, declared under its program and holding what
        // the feed's account does (the standard `OracleState::Price`).
        for (program, account, data) in zxmr_program_types::feed_reads(&claims) {
            if !declared.contains(&(hex::encode(account), hex::encode(program))) {
                return Err("a feed read is not declared under its program".into());
            }
            let held = if program == FEEDS { a.feeds.get(&account) } else { None };
            if held != data.as_ref() {
                return Err("feed: the account does not hold what was read".into());
            }
        }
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

    /// The feed program, as `feed.rs` runs it.
    fn feed(&self, a: &mut Accounts, declared: &[(String, String)], signers: &[bool], m: FeedMessage) -> Result<Value> {
        match m {
            FeedMessage::Create { creator, base, quote } => {
                assert_eq!(declared[0], (hex::encode(creator), hex::encode(FEEDS)), "create goes to the creator");
                assert!(signers[0], "the creator signs");
                let account = feed::feed_account(&FEEDS, &creator, &base, &quote);
                for at in [state_account(&FEEDS), account] {
                    if !declared.contains(&(hex::encode(at), hex::encode(FEEDS))) {
                        return Err("the feed's root or account is not declared".into());
                    }
                }
                if a.feeds.contains_key(&account) {
                    return Err("feed: this feed exists".into());
                }
                a.feed_root.feeds.push(account);
                let data = PriceAccount { base_asset: base, ..PriceAccount::new_xmr(quote, creator) };
                a.feeds.insert(account, data.to_state());
            }
            FeedMessage::Post { poster, now, price, confidence } => {
                let account: AccountId = hex::decode(&declared[0].0).unwrap().try_into().unwrap();
                assert_eq!(declared[1], (hex::encode(poster), hex::encode(FEEDS)));
                assert!(signers[1], "the poster signs");
                let mut data = PriceAccount::from_state(a.feeds.get(&account).ok_or("feed: no such feed")?)
                    .ok_or("feed: not a price account")?;
                if data.source_id != poster || price == 0 || now < data.timestamp {
                    return Err("feed: refused".into());
                }
                (data.price, data.timestamp, data.confidence_interval) = (price, now, confidence);
                a.feeds.insert(account, data.to_state());
            }
            _ => return Err("the module sends only Create and Post to the feed program".into()),
        }
        Ok(Value::Null)
    }

    fn submit_header(&self, a: &mut Accounts, declared: &[(String, String)], m: AttestationMessage) -> Result<Value> {
        let AttestationMessage::Submit { now, header, tx_root, tx_count, claims } = m else {
            return Err("the attestation module sends only Submit to the attestation".into());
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
        } else if declared[0].1 == hex::encode(FEEDS) {
            self.feed(&mut a, &declared, &signers, borsh::from_slice(&message).map_err(|e| e.to_string())?)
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
        if id == hex::encode(state_account(&FEEDS)) {
            states.push(
                json!({ "program": hex::encode(FEEDS), "data": hex::encode(borsh::to_vec(&a.feed_root).unwrap()) }),
            );
        }
        if let Some((_, d)) = a.feeds.iter().find(|(k, _)| hex::encode(k) == id) {
            states.push(json!({ "program": hex::encode(FEEDS), "data": hex::encode(d) }));
        }
        if let Some((_, d)) = a.tokens.iter().find(|(k, _)| hex::encode(k) == id) {
            states.push(json!({ "program": hex::encode(TOKENS.token), "data": hex::encode(d) }));
        }
        Ok(if states.is_empty() { Value::Null } else { json!({ "nonce": "0", "actor_states": states }) })
    }
}

type Module = Zxmr<AttestationModule, Box<dyn Wallet>, MemoryLez>;

fn module(node: &Rc<Regtest>, wallet: Box<dyn Wallet>, lez: &MemoryLez, who: u8) -> Module {
    Zxmr {
        chain: AttestationModule { node: node.clone(), lez: Some(lez.clone()) },
        wallet,
        lez: lez.clone(),
        config: Config {
            network: "regtest".into(),
            program_id: hex::encode(PROGRAM),
            state_account: String::new(),
            account: hex_account(who),
            // Each test module acts as one account in every role.
            accounts: RoleAccounts {
                curator: hex_account(who),
                operator: hex_account(who),
                oracle: hex_account(who),
                user: hex_account(who),
            },
            feed_program: hex::encode(FEEDS),
            ..Config::default()
        },
    }
}

/// Submit every block the attestation has not seen, as a relayer's
/// `monero_attestation_module` does.
fn relay(node: &Rc<Regtest>, lez: &MemoryLez) {
    lez.tick();
    let relayer = AttestationModule { node: node.clone(), lez: Some(lez.clone()) };
    let (from, to) = relayer.relay();
    assert_eq!((lez.tip() + 1, relayer.height()), (to, to));
    assert!(from < to);
}

/// The account `monero_attestation_module` relays headers as.
const RELAYER: u8 = 30;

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

    // The attestation starts from a checkpoint the attestation module reads
    // from the node, carried as borsh (the `Initialize` message's).
    let anyone = AttestationModule { node: node.clone(), lez: None };
    let lez = MemoryLez::new(&anyone.checkpoint(anyone.height() - 1, 50));

    let curator = module(&node, Box::new(NoWallet), &lez, CURATOR);
    let operator = module(&node, Box::new(RpcWalletCalls(reserve.clone())), &lez, OPERATOR);
    let alice = module(&node, Box::new(RpcWalletCalls(user.clone())), &lez, ALICE);
    let feed = module(&node, Box::new(NoWallet), &lez, FEED);

    // A market with no stake, the shortest periods `validate_for` allows (a redemption and a grace of
    // 10 confirmations' time, no chain lag) and an approved operator; the clock below moves past its
    // timelock before the approval executes.
    let mut params = MarketParams::with_defaults(1);
    params.min_confirmations = 10;
    params.max_chain_lag = 0;
    // The attestation counts milliseconds: a Monero block is 120,000 of them.
    params.redemption_period = 11 * 120_000;
    params.payment_grace = 11 * 120_000;
    params.justification_period = 1;
    params.timelock = params.redemption_period + params.justification_period;
    params.removal_notice = params.timelock;
    params.min_stake_bps = 0;
    let timelock = params.timelock;
    // LEZ's clock starts one timelock behind the wall clock, so that moving it past the timelock below
    // lands on the wall clock the relay sets it to (the chain is not ahead of it, nor it of the chain).
    lez.tick();
    lez.0.borrow_mut().clock -= timelock;
    // The feed first: XMR in the token, posted by FEED, before any market.
    lez.0.borrow_mut().tokens.insert(
        account(TOKEN),
        borsh::to_vec(&TokenState::Definition { name: "TST".into(), total_supply: 1, authority: None }).unwrap(),
    );
    let made = feed.feed_create(account(TOKEN)).unwrap();
    assert_eq!((made.base_is_xmr, made.quote, made.mine, made.state), (true, account(TOKEN), true, FeedState::NoPrice));
    assert!(feed.feed_create(account(TOKEN)).is_err(), "one feed per poster and pair");
    feed.feed_post(&made.account, 300_000_000).unwrap();
    // The wizard's checks: the token is a definition, the feed prices XMR in it.
    assert!(curator.token_info(account(TOKEN)).unwrap().exists);
    assert!(!curator.token_info(account(OPERATOR)).unwrap().exists);
    assert!(curator.feed_check(&made.account, &account(TOKEN)).unwrap().ok);
    assert_eq!(curator.feed_check(&made.account, &zxmr_core::NATIVE_TOKEN).unwrap().code, "wrong_quote");
    assert_eq!(curator.feed_check(&account(TOKEN), &account(TOKEN)).unwrap().code, "not_found");
    let spec = CollateralSpec {
        token: account(TOKEN),
        feed: made.account,
        feed_program: FEEDS,
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: 0,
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
    // The operator opens a vault; its wallet signs for the reserve.
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let vault = id(operator
        .submit(&operator.register_vault(market, 0, &reserve.address, 10_000 * 1_000_000, terms).unwrap())
        .unwrap());
    // Without the reserve's wallet, no vault.
    let stranger = module(&node, Box::new(NoWallet), &lez, OPERATOR);
    assert!(stranger.register_vault(market, 0, &reserve.address, 1, terms).is_err());

    // The operator registered first: its vault waits for the curator, and takes no deposit.
    assert!(lez.with(|p| p.bridge.waiting_for_approval(vault)));
    let early = Instruction::RequestDeposit { vault, amount: XMR, terms, curator_fee_bps: 0 };
    assert!(alice.submit(&early).is_err(), "no deposit before the curator approves");
    // The curator approves it after.
    let change = id(curator
        .submit(&Instruction::Propose { market, change: Change::ApproveOperator { operator: account(OPERATOR) } })
        .unwrap());
    lez.0.borrow_mut().clock += timelock;
    feed.feed_post(&made.account, 300_000_000).unwrap(); // the price from before is past its age now
    curator.submit(&Instruction::Execute { market, change }).unwrap();
    assert!(!lez.with(|p| p.bridge.waiting_for_approval(vault)));

    // Alice deposits 1.5 XMR from a stock wallet.
    let amount = 3 * XMR / 2;
    let deposit = id(alice.submit(&Instruction::RequestDeposit { vault, amount, terms, curator_fee_bps: 0 }).unwrap());
    let (txid, _) = user.transfer(&[(&reserve.address, amount)]);
    node.mine(12, &miner.address);
    relay(&node, &lez);
    alice.submit(&alice.prove_deposit(deposit, &txid, &reserve.address, None).unwrap()).unwrap();
    // What the operator's node registers on its own: its vaults' deposits, and nobody else's.
    let mut closed = Default::default();
    assert_eq!(operator.key_images_due(&mut closed).unwrap(), [deposit]);
    assert!(!closed.contains(&deposit) && closed.contains(&vault), "{closed:?}");
    assert!(alice.key_images_due(&mut Default::default()).unwrap().is_empty());
    operator.submit(&operator.register_deposit_key_image(deposit).unwrap()).unwrap();
    assert!(operator.key_images_due(&mut closed).unwrap().is_empty());
    assert!(closed.contains(&deposit), "minted: never read again");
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
    assert_eq!(v["market"][0]["approvals"], serde_json::json!([hex_account(OPERATOR)]));
    assert_eq!(v["market"][0]["params"]["max_per_operator"], 1_000 * XMR);
    // The market's token: its id and Alice's holding, and her balance once
    // the token program holds it.
    let token = alice.token(market, None).unwrap();
    let definition = zxmr_definition(&PROGRAM, market);
    assert_eq!((token.definition, token.token_program, token.ata_program), (definition, TOKENS.token, TOKENS.ata));
    let holding = TOKENS.ata_holding(&account(ALICE), &definition);
    assert_eq!((token.holder, token.holding), (Some(account(ALICE)), Some(holding)));
    assert_eq!((token.holding_exists, token.balance, token.supply), (false, Some(0), None));
    lez.0.borrow_mut().tokens.insert(
        holding,
        borsh::to_vec(&TokenState::Holding { definition_id: definition, balance: amount.into() }).unwrap(),
    );
    let token = alice.token(market, None).unwrap();
    assert_eq!((token.holding_exists, token.balance), (true, Some(u128::from(amount))));
    assert_eq!(curator.token(market, Some(account(ALICE))).unwrap().balance, Some(u128::from(amount)));
    // With no depositor's account chosen and no holder named, the token is read all the same.
    let mut roleless = module(&node, Box::new(NoWallet), &lez, CURATOR);
    roleless.config.accounts.user = String::new();
    let token = roleless.token(market, None).unwrap();
    assert_eq!((token.definition, token.holder, token.holding), (definition, None, None));
    assert_eq!((token.holding_exists, token.balance), (false, None));

    // She redeems 1 XMR; the operator pays from the reserve and justifies.
    let to = user.subaddress();
    let address = zxmr_core::monero::keys::Address::parse(zxmr_core::monero::keys::Network::Mainnet, &to).unwrap();
    let redemption = id(alice.submit(&Instruction::RequestRedemption { vault, amount: XMR, address }).unwrap());
    let (spend, _) = reserve.transfer(&[(&to, XMR)]);
    node.mine(12, &miner.address);
    relay(&node, &lez);
    let justify = operator.justify_spend(vault, &spend, &[Payment::Redemption(redemption)], None).unwrap();
    // Open, one claim per output (the payment and the change), the change's
    // key image, settle.
    assert!(matches!(justify.first(), Some(Instruction::OpenJustification { .. })));
    assert!(matches!(justify.last(), Some(Instruction::SettleJustification { .. })));
    assert_eq!(justify.iter().filter(|i| matches!(i, Instruction::ClaimSpendOutput { .. })).count(), 2);
    assert_eq!(justify.iter().filter(|i| matches!(i, Instruction::RegisterChangeKeyImage { .. })).count(), 1);
    // Stopped after the first claim, it goes on from there: no second opening, no second claim.
    operator.submit_all(&justify[..2]).unwrap();
    let rest = operator.justify_spend(vault, &spend, &[Payment::Redemption(redemption)], None).unwrap();
    assert!(!rest.iter().any(|i| matches!(i, Instruction::OpenJustification { .. })));
    assert_eq!(rest.len(), justify.len() - 2);
    // And after the change's key image, only the settling is left.
    operator.submit_all(&rest[..rest.len() - 1]).unwrap();
    let last = operator.justify_spend(vault, &spend, &[Payment::Redemption(redemption)], None).unwrap();
    assert!(matches!(last[..], [Instruction::SettleJustification { .. }]));
    operator.submit_all(&last).unwrap();
    lez.with(|p| {
        assert!(matches!(p.bridge.redemption(redemption).unwrap().status, RedemptionStatus::Paid { .. }));
        assert_eq!(p.bridge.vault(vault).unwrap().issued, amount - XMR);
    });
    // A payment that spends none of the vault's registered outputs claims the payment alone: its change
    // is not the reserve's to register.
    let part = XMR / 4;
    let small = id(alice.submit(&Instruction::RequestRedemption { vault, amount: part, address }).unwrap());
    let (other, other_key) = user.transfer(&[(&to, part)]);
    node.mine(12, &miner.address);
    relay(&node, &lez);
    let steps =
        operator.justify_spend(vault, &other, &[Payment::Redemption(small)], Some(&hex::encode(&other_key))).unwrap();
    assert_eq!(steps.len(), 3, "open, the payment, settle");
    operator.submit_all(&steps).unwrap();
    assert!(lez.with(|p| matches!(p.bridge.redemption(small).unwrap().status, RedemptionStatus::Paid { .. })));

    // Collateral was locked, zXMR minted and burned: token calls were made.
    assert!(lez.0.borrow().token_actors > 0);
    // The deposit's and the spend's evidence was read from the attestation.
    assert!(lez.0.borrow().attested >= 3);

    // A watcher reporting the justified spend is refused.
    let watcher = module(&node, Box::new(NoWallet), &lez, 12);
    assert!(watcher.submit(&watcher.report_spend(vault, &spend).unwrap()).is_err());

    // The testnet oracle: the feed's poster posts its price and, with
    // `auto` on, again once it is half as old as the market allows (this
    // market's max_price_age is 3600 clock units). The clock is LEZ's.
    let mut oracle = module(&node, Box::new(NoWallet), &lez, FEED);
    let key = hex::encode(made.account);
    oracle.config.oracle = OracleConfig { auto: true, prices: [(key.clone(), 310_000_000)].into(), refresh_secs: 0 };
    let on_lez = || {
        let d = PriceAccount::from_state(&lez.0.borrow().feeds[&made.account]).unwrap();
        zxmr_core::feed::collateral_per_xmr(d.price).unwrap()
    };
    // Everyone sees the feed; only its poster posts.
    let seen = alice.oracle_status().unwrap();
    assert_eq!((seen.feeds.len(), seen.feeds[0].mine, seen.xmr_asset_id), (1, false, XMR_ASSET_ID));
    assert!(alice.feed_post(&made.account, 5).is_err());
    assert!(oracle.feed_post(&account(1), 5).is_err(), "no such feed");
    assert!(oracle.feed_post(&made.account, 0).is_err());
    lez.tick();
    oracle.feed_post(&made.account, 305_000_000).unwrap();
    assert_eq!(on_lez(), 305_000_000);
    let status = oracle.oracle_status().unwrap();
    let f = &status.feeds[0];
    assert_eq!((f.used_by[0].market, f.used_by[0].collateral, f.state), (market, 0, FeedState::Fresh));
    assert_eq!((f.price, f.max_price_age_ms, f.configured_price), (Some(305_000_000), 3_600, Some(310_000_000)));
    // Fresh: nothing to post. Past half of its max age: the configured price.
    assert!(oracle.oracle_refresh().unwrap().is_empty());
    lez.0.borrow_mut().clock += 2_000;
    let posted = oracle.oracle_refresh().unwrap();
    assert_eq!((posted.len(), posted[0].price, posted[0].error.clone()), (1, 310_000_000, None));
    assert_eq!(on_lez(), 310_000_000);
    // Left alone past its max age, a price is stale and deposits wait; the
    // next refresh sets it.
    lez.0.borrow_mut().clock += 4_000;
    assert_eq!(oracle.oracle_status().unwrap().feeds[0].state, FeedState::Stale);
    let stale = alice.submit(&Instruction::RequestDeposit { vault, amount: XMR, terms, curator_fee_bps: 0 });
    assert!(stale.unwrap_err().contains("The price is too old"));
    assert_eq!(oracle.oracle_refresh().unwrap().len(), 1);
    assert_eq!(oracle.oracle_status().unwrap().feeds[0].state, FeedState::Fresh);
    // Turning it off: no more posts, and the last feed off turns auto off.
    let off = oracle.oracle_keep_fresh(&made.account, false, None).unwrap();
    assert!(!off.auto && off.prices.is_empty());
    let on = oracle.oracle_keep_fresh(&made.account, true, Some(7)).unwrap();
    assert!(on.auto);
    assert_eq!(on.prices.get(&key), Some(&7));
    assert!(alice.oracle_keep_fresh(&made.account, true, Some(7)).is_err(), "not her feed");
    oracle.config.oracle = OracleConfig { auto: false, ..on };
    lez.0.borrow_mut().clock += 8_000;
    assert!(oracle.oracle_refresh().unwrap().is_empty());
}
