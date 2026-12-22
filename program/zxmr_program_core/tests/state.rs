use std::collections::{BTreeMap, BTreeSet};

use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{PdaSeed, ReceiveInput, Response},
};
use monero_lightclient::{sim::SimWallet, store::Partial, store::StoredKey};
use rand::{rngs::StdRng, SeedableRng};
use twap_oracle_core::{OraclePrice, OracleState, PriceReply, ReadPrice};
use zxmr_actors::bridge;
use zxmr_core::{
    market_domain, monero::keys::Network, reserve_message, AttestationChoice, ChainSource, Change, CollateralSpec,
    DepositTerms, Effect, Instruction, MarketParams, Outcome, Returned, NATIVE_TOKEN,
};
use zxmr_program_core::{
    applies,
    attestation::{self, Attestation, AttestationHead, PowMode},
    devnet::{self, Header, Relay},
    dry_run,
    feed::{self, feed_account, is_feed_key, parse_feed_key, PriceAccount, XMR_ASSET_ID},
    is_chain_key, pda, record_account, record_seed, split_feed_claims, state_account, state_seed,
    tokens::{
        ata_seed, definition_seed, escrow, escrow_seed, zxmr_definition, zxmr_name, ActorId, AtaMessage, NativeMessage,
        TokenMessage, TokenPlan, TokenPrograms, NATIVE_TOKEN_PROGRAM,
    },
    AttestationClaims, AttestationMessage, Claim, Message, Root, State, Write,
};

const PROGRAM: [u8; 32] = [0x5a; 32];
const TOKENS: TokenPrograms = TokenPrograms { token: [0x70; 32], ata: [0xa7; 32] };
const COLLATERAL: [u8; 32] = [0xc0; 32];
/// The attestation program the markets name.
const ATT: [u8; 32] = [0xa5; 32];
/// Another attestation program, started from the same checkpoint.
const OTHER: [u8; 32] = [0xee; 32];
/// The price-feed program.
const FEEDS: [u8; 32] = [0xfe; 32];

/// A token actor's state in the emulated token program.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Definition { supply: u128, authority: Option<[u8; 32]> },
    Holding { definition: [u8; 32], balance: u128 },
}

/// LEZ's token, ATA and native token programs as this program uses them,
/// strict about declarations: a call that reaches an actor the plan does not
/// declare, lends a grant nobody gave, or names a seed that is not the
/// receiver's, fails, and the whole plan with it. A native credit, which LEZ
/// delivers asynchronously, also needs its account admitted: existing,
/// signing, or reached earlier in the transaction on a seed.
#[derive(Clone, Debug, Default)]
struct TokenWorld {
    state: BTreeMap<[u8; 32], Tok>,
    /// Native balances, by account.
    native: BTreeMap<[u8; 32], u128>,
    /// Accounts LEZ holds (besides those with token state).
    exists: BTreeSet<[u8; 32]>,
}

impl TokenWorld {
    fn balance(&self, holding: &[u8; 32]) -> u128 {
        match self.state.get(holding) {
            Some(Tok::Holding { balance, .. }) => *balance,
            _ => 0,
        }
    }

    fn supply(&self, definition: &[u8; 32]) -> u128 {
        match self.state.get(definition) {
            Some(Tok::Definition { supply, .. }) => *supply,
            _ => 0,
        }
    }

    fn native_balance(&self, account: &[u8; 32]) -> u128 {
        self.native.get(account).copied().unwrap_or(0)
    }

    /// Run `plan` for a transaction signed by `signed`, all or nothing.
    fn run(&mut self, plan: &TokenPlan, signed: &[[u8; 32]]) -> Result<(), String> {
        let declared: BTreeMap<ActorId, bool> = plan.actors().into_iter().map(|d| (d.actor, d.signer)).collect();
        let mut next = self.clone();
        let mut touched = BTreeSet::new();
        let mut admitted: BTreeSet<[u8; 32]> = signed.iter().copied().collect();
        for call in &plan.calls {
            touched.insert(call.to);
            if let Some(g) = call.grant {
                if !signed.contains(&g.account) || declared.get(&g) != Some(&true) {
                    return Err(format!("grant over {g:?} not given"));
                }
            }
            let seeded = call.seed.is_some_and(|s| pda(&PROGRAM, &s) == call.to.account);
            if call.seed.is_some() && !seeded {
                return Err("seed does not derive the receiver".into());
            }
            let authorized = seeded || call.grant == Some(call.to);
            if seeded {
                admitted.insert(call.to.account);
            }
            if call.to.program == NATIVE_TOKEN_PROGRAM {
                let NativeMessage::Transfer { to, amount } = borsh::from_slice(&call.message).unwrap();
                if !authorized {
                    return Err("native transfer not authorized".into());
                }
                let from = next.native.entry(call.to.account).or_default();
                *from = from.checked_sub(amount).ok_or("insufficient native balance")?;
                touched.insert(ActorId { account: to, program: NATIVE_TOKEN_PROGRAM });
                if !admitted.contains(&to) && !next.exists.contains(&to) {
                    return Err(format!("native credit to {to:02x?}, not admitted"));
                }
                *next.native.entry(to).or_default() += amount;
                next.exists.insert(to);
            } else if call.to.program == TOKENS.token {
                next.token(
                    call.to.account,
                    authorized,
                    call.grant,
                    borsh::from_slice(&call.message).unwrap(),
                    &mut touched,
                )?;
            } else if call.to.program == TOKENS.ata {
                next.ata(call.to.account, authorized, borsh::from_slice(&call.message).unwrap(), &mut touched)?;
            } else {
                return Err("call to another program".into());
            }
        }
        for a in &touched {
            if !declared.contains_key(a) {
                return Err(format!("{a:?} reached but not declared"));
            }
        }
        *self = next;
        Ok(())
    }

    fn token(
        &mut self,
        at: [u8; 32],
        authorized: bool,
        grant: Option<ActorId>,
        m: TokenMessage,
        touched: &mut BTreeSet<ActorId>,
    ) -> Result<(), String> {
        let t = TOKENS.token;
        let touch = |touched: &mut BTreeSet<ActorId>, account| touched.insert(ActorId { account, program: t });
        match m {
            TokenMessage::NewDefinition { total_supply, mint_authority, holding, .. } => {
                if !authorized || self.state.contains_key(&at) || self.state.contains_key(&holding) {
                    return Err("new definition refused".into());
                }
                if grant != Some(ActorId { account: holding, program: t }) {
                    return Err("first holding not authorized".into());
                }
                touch(touched, holding);
                self.state.insert(at, Tok::Definition { supply: total_supply, authority: mint_authority });
                self.state.insert(holding, Tok::Holding { definition: at, balance: total_supply });
                Ok(())
            }
            TokenMessage::InitializeHolding { definition } => {
                if !authorized {
                    return Err("holding not authorized".into());
                }
                self.init_holding(at, definition, touched)
            }
            TokenMessage::Transfer { to, amount } => {
                if !authorized {
                    return Err("transfer not authorized".into());
                }
                let definition = self.debit(at, amount)?;
                touch(touched, to);
                self.credit(to, definition, amount)
            }
            TokenMessage::Burn { .. } => Err("the program never burns its own holdings".into()),
            TokenMessage::Mint { definition, to, amount } => {
                let Some(Tok::Definition { supply, authority }) = self.state.get_mut(&at) else {
                    return Err("mint at a non-definition".into());
                };
                if !authorized || definition != at || *authority != Some(at) {
                    return Err("mint not authorized".into());
                }
                *supply += amount;
                touch(touched, to);
                self.credit(to, definition, amount)
            }
        }
    }

    fn ata(
        &mut self,
        owner: [u8; 32],
        authorized: bool,
        m: AtaMessage,
        touched: &mut BTreeSet<ActorId>,
    ) -> Result<(), String> {
        let t = TOKENS.token;
        let touch = |touched: &mut BTreeSet<ActorId>, account| touched.insert(ActorId { account, program: t });
        match m {
            AtaMessage::Create { token_program_id, owner, definition } => {
                assert_eq!(token_program_id, t);
                let holding = TOKENS.ata_holding(&owner, &definition);
                touch(touched, holding);
                self.init_holding(holding, definition, touched)
            }
            AtaMessage::Transfer { definition, to, amount, .. } => {
                if !authorized {
                    return Err("ATA owner did not authorize".into());
                }
                let holding = TOKENS.ata_holding(&owner, &definition);
                touch(touched, holding);
                let d = self.debit(holding, amount)?;
                touch(touched, to);
                self.credit(to, d, amount)
            }
            AtaMessage::Burn { definition, amount, .. } => {
                if !authorized {
                    return Err("ATA owner did not authorize".into());
                }
                let holding = TOKENS.ata_holding(&owner, &definition);
                touch(touched, holding);
                let d = self.debit(holding, amount)?;
                touch(touched, d);
                match self.state.get_mut(&d) {
                    Some(Tok::Definition { supply, .. }) => *supply -= amount,
                    _ => return Err("no definition".into()),
                }
                Ok(())
            }
        }
    }

    fn init_holding(
        &mut self,
        at: [u8; 32],
        definition: [u8; 32],
        touched: &mut BTreeSet<ActorId>,
    ) -> Result<(), String> {
        match self.state.get(&at) {
            None => {
                touched.insert(ActorId { account: definition, program: TOKENS.token });
                if !matches!(self.state.get(&definition), Some(Tok::Definition { .. })) {
                    return Err("no such definition".into());
                }
                self.state.insert(at, Tok::Holding { definition, balance: 0 });
                Ok(())
            }
            Some(Tok::Holding { definition: d, .. }) if *d == definition => Ok(()),
            Some(_) => Err("account holds another token state".into()),
        }
    }

    fn debit(&mut self, at: [u8; 32], amount: u128) -> Result<[u8; 32], String> {
        match self.state.get_mut(&at) {
            Some(Tok::Holding { definition, balance }) => {
                *balance = balance.checked_sub(amount).ok_or("insufficient balance")?;
                Ok(*definition)
            }
            _ => Err("not a holding".into()),
        }
    }

    fn credit(&mut self, at: [u8; 32], definition: [u8; 32], amount: u128) -> Result<(), String> {
        match self.state.get_mut(&at) {
            Some(Tok::Holding { definition: d, balance }) if *d == definition => {
                *balance += amount;
                Ok(())
            }
            _ => Err("recipient has no holding of the token".into()),
        }
    }
}

/// The bridge program and an attestation program as LEZ runs them, without
/// LEZ: each root's state, one entry per record account, and the token
/// programs.
struct Emulated {
    root: Root,
    records: BTreeMap<StoredKey, Vec<u8>>,
    attestations: BTreeMap<[u8; 32], Attested>,
    tokens: TokenWorld,
    /// Price feeds' accounts, by `(program, account)`.
    feeds: BTreeMap<([u8; 32], [u8; 32]), Vec<u8>>,
}

/// An attestation program's state.
#[derive(Clone)]
struct Attested {
    root: AttestationHead,
    records: BTreeMap<StoredKey, Vec<u8>>,
}

impl Attested {
    /// The program started from the devnet checkpoint at `now`.
    fn start(now: u64) -> Self {
        let att = devnet::checkpoint().start(PowMode::Unchecked, now).unwrap();
        Attested { root: att.head(), records: att.records().into_iter().map(|(k, v)| (k, v.unwrap())).collect() }
    }

    /// Dry-run `f` as a client, then run it as the attestation program on
    /// the claims alone and store its writes. Returns how many records it
    /// claimed.
    fn send<T: PartialEq + std::fmt::Debug>(
        &mut self,
        mut f: impl FnMut(&mut Attestation) -> Result<T, monero_lightclient::Error>,
    ) -> Result<usize, String> {
        let records = &self.records;
        let (out, _, claims) =
            attestation::dry_run(&self.root, |k| Ok::<_, ()>(records.get(k).cloned()), &mut f).unwrap();
        let out = out.map_err(|e| format!("{e:?}"))?;
        let mut att = Attestation::partial(self.root.clone());
        for c in &claims {
            att.load(&c.key, c.value.as_deref()).unwrap();
        }
        att.make_strict();
        assert_eq!(f(&mut att).map_err(|e| format!("{e:?}"))?, out, "the program runs as the dry run did");
        let mut changes = Vec::new();
        att.changes(&mut changes);
        for (key, expect, write) in attestation::applies(&claims, changes).unwrap() {
            assert_eq!(self.records.get(&key), expect.as_ref(), "the record holds what was claimed");
            write_record(&mut self.records, key, write);
        }
        self.root = att.head();
        Ok(claims.len())
    }

    /// What the program's `Expect` checks: the root, then each record.
    fn expect(&self, claims: &AttestationClaims) -> Result<(), String> {
        if claims.root != borsh::to_vec(&self.root).unwrap() {
            return Err("the attestation root does not hold what was claimed".into());
        }
        for c in &claims.claims {
            if self.records.get(&c.key) != c.value.as_ref() {
                return Err(format!("attestation record {:02x?} does not hold what was claimed", c.key));
            }
        }
        Ok(())
    }
}

fn write_record(records: &mut BTreeMap<StoredKey, Vec<u8>>, key: StoredKey, write: Write) {
    match write {
        Write::Keep => {}
        Write::Put(v) => {
            records.insert(key, v);
        }
        Write::Delete => {
            records.remove(&key);
        }
    }
}

impl Emulated {
    fn initialize() -> Self {
        let mut state = State::new();
        state.program.set_bridge_id(PROGRAM);
        let root = Root { head: state.program.head(), admin: [2; 32], tokens: TOKENS, reads: vec![] };
        let records = state.records().into_iter().map(|(k, v)| (k, v.unwrap())).collect();
        let mut tokens = TokenWorld::default();
        tokens.state.insert(COLLATERAL, Tok::Definition { supply: 0, authority: None });
        let attestations = [(ATT, Attested::start(0))].into_iter().collect();
        Emulated { root, records, attestations, tokens, feeds: BTreeMap::new() }
    }

    /// `poster`'s feed of XMR in `quote` on the feed program, at `per_xmr`
    /// units per XMR observed at `now`: its account.
    fn post(&mut self, poster: [u8; 32], quote: [u8; 32], per_xmr: u128, now: u64) -> [u8; 32] {
        let account = feed_account(&FEEDS, &poster, &XMR_ASSET_ID, &quote);
        let data = PriceAccount {
            price: feed::price_of(per_xmr).unwrap(),
            timestamp: now,
            ..PriceAccount::new_xmr(quote, poster)
        };
        self.feeds.insert((FEEDS, account), data.to_state());
        account
    }

    fn att(&mut self) -> &mut Attested {
        self.attestations.get_mut(&ATT).unwrap()
    }

    /// The market choice of attestation program `program`.
    fn choice(&self, program: [u8; 32]) -> AttestationChoice {
        let config = self.attestations[&program].root.chain.attestation;
        AttestationChoice { program, config, image_id: [0x1d; 32], exposure_cap: None }
    }

    /// Give `owner` `amount` of LEZ's native token.
    fn fund_native(&mut self, owner: [u8; 32], amount: u128) {
        self.tokens.native.insert(owner, amount);
        self.tokens.exists.insert(owner);
    }

    /// Give `owner` `amount` of collateral in their associated holding.
    fn fund(&mut self, owner: [u8; 32], amount: u128) {
        let holding = TOKENS.ata_holding(&owner, &COLLATERAL);
        self.tokens.state.insert(holding, Tok::Holding { definition: COLLATERAL, balance: amount });
    }

    /// Dry-run `f` as a client, reading attestation program `att` if given,
    /// then run it as the program on the claims alone, with its token calls
    /// on the token accounts the client found from the dry run's effects,
    /// `signed` by the caller, and the attestation claims checked by the
    /// program the run consulted. Returns the outcome and how many bridge and
    /// attestation records it claimed.
    fn send(
        &mut self,
        signed: [u8; 32],
        att: Option<[u8; 32]>,
        mut f: impl FnMut(&mut State) -> Result<Outcome<Returned>, zxmr_core::Error>,
    ) -> Result<(Outcome<Returned>, usize, usize), String> {
        let dry = {
            let records = &self.records;
            let attested = att.map(|a| &self.attestations[&a]);
            let feeds = &self.feeds;
            let fetch = |k: &[u8]| {
                if let Some(id) = parse_feed_key(k) {
                    return Ok::<_, ()>(feeds.get(&id).cloned());
                }
                Ok::<_, ()>(match (is_chain_key(k), attested) {
                    (true, Some(a)) => a.records.get(k).cloned(),
                    (true, None) => None,
                    (false, _) => records.get(k).cloned(),
                })
            };
            dry_run(&self.root, attested.map(|a| &a.root), fetch, &mut f).unwrap()
        };
        let claims = dry.attestation.clone();
        self.deliver(signed, dry.claims, claims, f, dry.out)
    }

    /// Run `f` as the program on `claims` and `attestation`, as a client sent
    /// them; `expected` is what the client's dry run returned.
    fn deliver(
        &mut self,
        signed: [u8; 32],
        claims: Vec<Claim>,
        attestation: Option<AttestationClaims>,
        mut f: impl FnMut(&mut State) -> Result<Outcome<Returned>, zxmr_core::Error>,
        expected: Result<Outcome<Returned>, zxmr_core::Error>,
    ) -> Result<(Outcome<Returned>, usize, usize), String> {
        let out = expected.map_err(|e| format!("{e:?}"))?;
        let plan = TOKENS.effects(&PROGRAM, &out.effects);
        let view = attestation.as_ref().map(|a| a.view().unwrap());
        let mut state = State::partial(self.root.head.clone(), view);
        // The program takes the feed claims out: a price is what the feed's
        // actor replies to `ReadPrice`, as it is now, never the client's copy.
        let (records, feeds) = split_feed_claims(claims.clone());
        for c in &records {
            state.load(&c.key, c.value.as_deref()).unwrap();
        }
        for (program, account) in feeds {
            let held = self.feeds.get(&(program, account)).ok_or("feed: receiver is not a price actor")?;
            let price = PriceAccount::from_state(held).ok_or("feed: receiver is not a price actor")?;
            state.program.bridge.put_feed(program, account, price);
        }
        state.make_strict();
        let ran = f(&mut state).map_err(|e| format!("{e:?}"))?;
        assert_eq!(ran, out, "the program runs as the dry run did");
        assert_eq!(TOKENS.effects(&PROGRAM, &ran.effects), plan, "and makes the calls the client declared");
        let writes = applies(&claims, &state).unwrap();
        // The bridge sends the Expect to the program the market names.
        let checked = match (state.program.consulted(), &attestation) {
            (Some(program), Some(a)) => {
                self.attestations.get(&program).ok_or("no such attestation program")?.expect(a)?;
                a.claims.len()
            }
            (Some(_), None) => unreachable!("a run that consulted an attestation was given one"),
            (None, _) => 0,
        };
        self.tokens.run(&plan, &[signed])?;
        for (key, expect, write) in writes {
            assert_eq!(self.records.get(&key), expect.as_ref(), "the record holds what was claimed");
            write_record(&mut self.records, key, write);
        }
        self.root.head = state.program.head();
        Ok((ran, claims.len(), checked))
    }

    /// Run `ix` as `caller` at `now`, reading the attestation.
    fn execute(&mut self, caller: [u8; 32], now: u64, ix: Instruction) -> Result<Outcome<Returned>, String> {
        self.send(caller, Some(ATT), |s| s.execute(caller, now, ix.clone())).map(|(o, _, _)| o)
    }

    /// Submit `header` to the attestation at `now`; how many records it claimed.
    fn submit(&mut self, header: &Header, now: u64) -> Result<usize, String> {
        self.att().send(|a| a.submit_header(&header.header, &header.tx_root, header.tx_count, now))
    }
}

/// LEZ time (ms) well after the devnet blocks: headers from the future are refused.
const NOW: u64 = 4_000_000_000_000;

#[test]
fn anyone_extends_the_chain_with_a_few_records_a_header() {
    let mut lez = Emulated::initialize();
    println!(
        "{} records at start, {} bytes in all",
        lez.att().records.len(),
        lez.att().records.values().map(Vec::len).sum::<usize>()
    );
    let mut relay = Relay::new();
    for _ in 0..10u8 {
        let header = relay.next(&[]);
        let claimed = lez.submit(&header, NOW).unwrap();
        assert!(claimed <= 8, "a header claims {claimed} records");
    }
    assert_eq!(lez.att().root.chain.tip.hash, relay.chain.tip().hash);
    assert_eq!(lez.att().root.stalls.advanced_at, NOW);
}

/// A fork that falls past the deployment's fork bound is pruned by anyone,
/// claiming only its own records, which go.
#[test]
fn anyone_prunes_a_deep_fork() {
    let mut lez = Emulated::initialize();
    let mut relay = Relay::new();
    let depth = lez.att().root.chain.max_fork_depth;
    assert_eq!(depth, devnet::checkpoint().max_fork_depth);
    assert_eq!(lez.att().root.config.max_fork_depth, depth);
    let fork_point = relay.chain.tip().hash;
    for _ in 0..3 {
        let h = relay.next(&[]);
        lez.submit(&h, NOW).unwrap();
    }
    let mut fork = Vec::new();
    let mut parent = fork_point;
    for _ in 0..2 {
        let h = relay.next_on(parent, &[]);
        lez.submit(&h, NOW).unwrap();
        parent = relay.last;
        fork.push(parent);
    }
    assert_ne!(lez.att().root.chain.tip.hash, fork[1], "the fork stays lighter");
    let prune = |lez: &mut Emulated| lez.att().send(|a| a.prune_fork(&fork));
    let refused = prune(&mut lez).unwrap_err();
    assert!(refused.contains("NotPrunable"), "{refused}");
    for _ in 0..depth {
        let h = relay.next(&[]);
        lez.submit(&h, NOW).unwrap();
    }
    let fork_records =
        |lez: &mut Emulated| lez.att().records.keys().filter(|k| fork.iter().any(|h| k.ends_with(h))).count();
    assert_eq!(fork_records(&mut lez), 4);
    let claimed = prune(&mut lez).unwrap();
    // Each block leaves only its orphan marker.
    assert_eq!(fork_records(&mut lez), 2);
    assert!(claimed <= 8, "pruning two blocks claims {claimed} records");
}

/// Market parameters as short as `MarketParams::validate_for` allows, for tests that run a market's
/// steps one after another: no confirmations and no chain lag, so a redemption and a payment's grace
/// need one 2-minute block, and the timelock covers a redemption and its justification. A deposit
/// request lapses after 5 seconds and the grace.
fn short_params() -> MarketParams {
    MarketParams {
        min_confirmations: 0,
        deposit_period: 5_000,
        payment_grace: 120_000,
        redemption_period: 120_000,
        justification_period: 1_000,
        max_chain_lag: 0,
        timelock: 121_000,
        min_stake_bps: 0,
        ..MarketParams::with_defaults(1000)
    }
}

/// The smoke flow's bridge steps, on the strict store: a stake, a vault's
/// collateral and a deposit's bond go into the market's escrow, and the
/// cancelled deposit's bond out to the operator, each through the token
/// calls the dry run's effects give, on exactly the accounts they declare.
#[test]
fn stakes_collateral_and_bonds_move_through_the_token_program() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    lez.fund(me, 1_000_000_000_000);
    let mine = TOKENS.ata_holding(&me, &COLLATERAL);
    let market = 1;
    let escrow = escrow(&PROGRAM, market, &COLLATERAL);

    let params = short_params();
    let spec = CollateralSpec {
        token: COLLATERAL,
        feed: feed_account(&FEEDS, &me, &XMR_ASSET_ID, &COLLATERAL),
        feed_program: FEEDS,
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: 0,
    };
    let stake = 1_000_000_000;
    let mut now = 1_000;
    let choice = lez.choice(ATT);
    let open = Instruction::OpenMarket {
        attestation: choice,
        network: Network::Mainnet,
        params: params.clone(),
        collaterals: vec![spec],
        stake_index: 0,
        stake,
    };
    // Opening reads the attestation's root, and nothing else of it.
    let (_, _, read) = lez.send(me, Some(ATT), |s| s.execute(me, now, open.clone())).unwrap();
    assert_eq!(read, 0);
    assert_eq!(lez.tokens.balance(&escrow), stake);
    assert_eq!(lez.tokens.balance(&mine), 1_000_000_000_000 - stake);

    let approve = Change::ApproveOperator { operator: me };
    lez.execute(me, now, Instruction::Propose { market, change: approve }).unwrap();
    lez.execute(me, now + params.timelock, Instruction::Execute { market, change: 2 }).unwrap();
    lez.post(me, COLLATERAL, 300_000_000, now);
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let source = ChainSource::of(&choice, &Attestation::partial(lez.att().root.clone()), 1000).unwrap();
    let domain = market_domain(&PROGRAM, &source, market);
    let ownership = reserve.sign(reserve_message(&domain, &me).as_bytes(), &mut StdRng::seed_from_u64(8));
    let collateral = 10_000_000_000;
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let register = Instruction::RegisterVault {
        market,
        collateral_index: 0,
        reserve_address: reserve.address(),
        ownership,
        collateral,
        terms,
    };
    lez.execute(me, now, register).unwrap();
    assert_eq!(lez.tokens.balance(&escrow), stake + collateral);

    let depositor = [8u8; 32];
    lez.fund(depositor, 100_000_000);
    let request = Instruction::RequestDeposit { vault: 3, amount: 1_000_000_000_000, terms, curator_fee_bps: 0 };
    lez.execute(depositor, now, request).unwrap();
    let bond = 100_000_000 - lez.tokens.balance(&TOKENS.ata_holding(&depositor, &COLLATERAL));
    assert!(bond > 0);
    assert_eq!(lez.tokens.balance(&escrow), stake + collateral + bond);

    // Anyone may cancel it once the deadline and the grace have passed: the
    // bond goes to the operator.
    now += params.deposit_period + params.payment_grace + 1;
    let before = lez.tokens.balance(&mine);
    lez.execute([9; 32], now, Instruction::CancelDeposit { deposit: 4 }).unwrap();
    assert_eq!(lez.tokens.balance(&mine), before + bond);
    assert_eq!(lez.tokens.balance(&escrow), stake + collateral);

    // A caller who did not sign cannot have its tokens taken: the stake's
    // transfer needs the grant the signature gives.
    let plan =
        TOKENS.effects(&PROGRAM, &[Effect::LockCollateral { market, token: COLLATERAL, from: depositor, amount: 1 }]);
    assert!(lez.tokens.run(&plan, &[me]).is_err());
}

/// zXMR is minted by the market's own definition on the program's seed, to
/// a holding the credit creates, and burned from the holder's ATA with its
/// grant.
#[test]
fn zxmr_is_minted_on_the_programs_seed_and_burned_by_its_holder() {
    let mut lez = Emulated::initialize();
    let (market, alice) = (1, [1u8; 32]);
    let definition = zxmr_definition(&PROGRAM, market);
    let mint = TOKENS.effects(&PROGRAM, &[Effect::MintZxmr { market, to: alice, amount: 5 }]);
    assert!(lez.tokens.run(&mint, &[]).is_err(), "no token before CreateToken");

    let first = [4u8; 32];
    let create = TOKENS.create_token(&PROGRAM, market, first);
    assert!(lez.tokens.run(&create, &[]).is_err(), "the first holding must sign");
    lez.tokens.run(&create, &[first]).unwrap();
    assert!(lez.tokens.run(&TOKENS.create_token(&PROGRAM, market, [6; 32]), &[[6; 32]]).is_err(), "once");

    lez.tokens.run(&mint, &[]).unwrap();
    let holding = TOKENS.ata_holding(&alice, &definition);
    assert_eq!((lez.tokens.balance(&holding), lez.tokens.supply(&definition)), (5, 5));

    let burn = TOKENS.effects(&PROGRAM, &[Effect::BurnZxmr { market, from: alice, amount: 3 }]);
    assert!(lez.tokens.run(&burn, &[]).is_err(), "the holder must sign");
    lez.tokens.run(&burn, &[alice]).unwrap();
    assert_eq!((lez.tokens.balance(&holding), lez.tokens.supply(&definition)), (2, 2));
    let overdraft = TOKENS.effects(&PROGRAM, &[Effect::BurnZxmr { market, from: alice, amount: 3 }]);
    assert!(lez.tokens.run(&overdraft, &[alice]).is_err());
}

/// A market pays only from its own escrow.
#[test]
fn a_market_cannot_pay_from_another_markets_escrow() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    lez.fund(me, 100);
    let lock =
        TOKENS.effects(&PROGRAM, &[Effect::LockCollateral { market: 1, token: COLLATERAL, from: me, amount: 60 }]);
    lez.tokens.run(&lock, &[me]).unwrap();
    let pay =
        |market| TOKENS.effects(&PROGRAM, &[Effect::PayCollateral { market, token: COLLATERAL, to: me, amount: 10 }]);
    assert!(lez.tokens.run(&pay(2), &[]).is_err());
    lez.tokens.run(&pay(1), &[]).unwrap();
    assert_eq!(lez.tokens.balance(&escrow(&PROGRAM, 1, &COLLATERAL)), 50);
}

/// A market reads only the attestation program it names: the bridge sends
/// the check to that program, whatever state the client claims. Another
/// program started from the same checkpoint has the same config, so the
/// bridge alone cannot tell their states apart; the check can.
#[test]
fn a_market_reads_only_its_own_attestation_program() {
    let mut lez = Emulated::initialize();
    lez.attestations.insert(OTHER, Attested::start(0));
    assert_eq!(lez.choice(OTHER).config, lez.choice(ATT).config);
    let me = [7u8; 32];
    lez.fund(me, 1_000_000_000_000);
    // LEZ time at the attestation's tip: it is current.
    let market = 1;
    let now = lez.att().root.chain.tip.timestamp * 1000;
    // A chain lag, so that the attestations trail the clock as the deposit lapses.
    let params = MarketParams {
        max_chain_lag: 600_000,
        payment_grace: 720_000,
        redemption_period: 720_000,
        timelock: 721_000,
        ..short_params()
    };
    let spec = CollateralSpec {
        token: COLLATERAL,
        feed: feed_account(&FEEDS, &me, &XMR_ASSET_ID, &COLLATERAL),
        feed_program: FEEDS,
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: 0,
    };
    let choice = lez.choice(ATT);
    let open = |attestation| Instruction::OpenMarket {
        attestation,
        network: Network::Mainnet,
        params: params.clone(),
        collaterals: vec![spec],
        stake_index: 0,
        stake: 0,
    };
    // Opening checks the program the curator names.
    let mut other = lez.choice(OTHER);
    // Both attestations' tips move on while the deposit lapses (the devnet's blocks are 2 minutes
    // apart).
    let mut other_relay = Relay::new();
    for _ in 0..2 {
        let header = other_relay.next(&[]);
        lez.attestations
            .get_mut(&OTHER)
            .unwrap()
            .send(|a| a.submit_header(&header.header, &header.tx_root, header.tx_count, now))
            .unwrap();
    }
    let open = open(choice);
    let refused = lez.send(me, Some(OTHER), |s| s.execute(me, now, open.clone())).unwrap_err();
    assert!(refused.contains("root does not hold"), "{refused}");
    other.config = lez.choice(OTHER).config;
    assert_eq!(other.config, choice.config, "the config is fixed; the tip moved");
    lez.execute(me, now, open).unwrap();

    let approve = Change::ApproveOperator { operator: me };
    lez.execute(me, now, Instruction::Propose { market, change: approve }).unwrap();
    lez.execute(me, now + params.timelock, Instruction::Execute { market, change: 2 }).unwrap();
    lez.post(me, COLLATERAL, 300_000_000, now);
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let source = ChainSource::of(&choice, &Attestation::partial(lez.att().root.clone()), 1000).unwrap();
    let ownership = reserve.sign(
        reserve_message(&market_domain(&PROGRAM, &source, market), &me).as_bytes(),
        &mut StdRng::seed_from_u64(8),
    );
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let register = Instruction::RegisterVault {
        market,
        collateral_index: 0,
        reserve_address: reserve.address(),
        ownership,
        collateral: 10_000_000_000,
        terms,
    };
    lez.execute(me, now, register).unwrap();
    let request = Instruction::RequestDeposit { vault: 3, amount: 1_000_000_000_000, terms, curator_fee_bps: 0 };
    lez.execute(me, now, request).unwrap();

    // (The market's own is a block ahead of the other: the two stay different.)
    let mut relay = Relay::new();
    for _ in 0..3 {
        lez.submit(&relay.next(&[]), now).unwrap();
    }

    // The cancellation waits on a deadline, so it reads the attestation:
    // the other program's state is checked against the market's, and fails.
    let cancel = Instruction::CancelDeposit { deposit: 4 };
    let later = now + params.deposit_period + params.payment_grace + 1;
    let refused = lez.send(me, Some(OTHER), |s| s.execute(me, later, cancel.clone())).unwrap_err();
    assert!(refused.contains("root does not hold"), "{refused}");
    // A doctored claim of the market's own program fails too.
    let mut doctored = lez.att().root.clone();
    doctored.stalls.stalls.push((later, 1));
    let claims = AttestationClaims { root: borsh::to_vec(&doctored).unwrap(), claims: vec![] };
    let bridge_claims = {
        let records = &lez.records;
        let a = &lez.attestations[&ATT];
        let fetch =
            |k: &[u8]| Ok::<_, ()>(if is_chain_key(k) { a.records.get(k).cloned() } else { records.get(k).cloned() });
        dry_run(&lez.root, Some(&a.root), fetch, |s| s.execute(me, later, cancel.clone())).unwrap()
    };
    let run = |s: &mut State| s.execute(me, later, cancel.clone());
    let refused = lez.deliver(me, bridge_claims.claims.clone(), Some(claims), run, bridge_claims.out).unwrap_err();
    assert!(refused.contains("root does not hold"), "{refused}");
    // Without the attestation, no deadline runs.
    let refused = lez.send(me, None, |s| s.execute(me, later, cancel.clone())).unwrap_err();
    assert!(refused.contains("AttestationMissing"), "{refused}");
    let (_, _, read) = lez.send(me, Some(ATT), |s| s.execute(me, later, cancel.clone())).unwrap();
    assert_eq!(read, 0, "a deadline reads the root alone");
}

#[test]
fn a_record_not_claimed_cannot_be_used() {
    let lez = Emulated::initialize();
    let mut att = Attestation::partial(lez.attestations[&ATT].root.clone());
    att.make_strict();
    let header = Relay::new().next(&[]);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = att.submit_header(&header.header, &header.tx_root, header.tx_count, NOW);
    }));
    assert!(refused.is_err(), "a strict state panics on a record it lacks");
}

#[test]
fn a_change_to_a_record_not_claimed_is_refused() {
    let mut att = devnet::checkpoint().start(PowMode::Unchecked, 0).unwrap();
    att.settle();
    let header = Relay::new().next(&[]);
    // A complete attestation settles nothing until told: its changes are
    // the header's.
    let mut tracked = Attestation::partial(att.head());
    for (k, v) in att.records() {
        tracked.load(&k, v.as_deref()).unwrap();
    }
    tracked.submit_header(&header.header, &header.tx_root, header.tx_count, NOW).unwrap();
    let mut changes = Vec::new();
    tracked.changes(&mut changes);
    assert!(changes.len() > 1);
    assert!(attestation::applies(&[], changes.clone()).is_err());
    let claims: Vec<Claim> = changes.iter().map(|(k, _)| Claim { key: k.clone(), value: None }).collect();
    assert!(attestation::applies(&claims[..1], changes.clone()).is_err());
    assert_eq!(attestation::applies(&claims, changes.clone()).unwrap().len(), changes.len());
}

/// The token flow's bridge steps with LEZ's native token as the market's
/// collateral: the stake, the vault's collateral and the deposit's bond go
/// from the caller's native balance into the market's native escrow, and the
/// cancelled deposit's bond and the withdrawal out of it, through native
/// transfers alone (no token or ATA call).
#[test]
fn stakes_collateral_and_bonds_move_through_the_native_token_program() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    lez.fund_native(me, 1_000_000_000_000);
    let market = 1;
    let escrow = escrow(&PROGRAM, market, &NATIVE_TOKEN);

    let params = short_params();
    let spec = CollateralSpec {
        token: NATIVE_TOKEN,
        feed: feed_account(&FEEDS, &me, &XMR_ASSET_ID, &NATIVE_TOKEN),
        feed_program: FEEDS,
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: 0,
    };
    let stake = 50_000_000_000;
    let mut now = 1_000;
    let choice = lez.choice(ATT);
    let open = Instruction::OpenMarket {
        attestation: choice,
        network: Network::Mainnet,
        params: params.clone(),
        collaterals: vec![spec],
        stake_index: 0,
        stake,
    };
    let (out, _, _) = lez.send(me, Some(ATT), |s| s.execute(me, now, open.clone())).unwrap();
    let plan = TOKENS.effects(&PROGRAM, &out.effects);
    assert!(plan.calls.iter().all(|c| c.to.program == NATIVE_TOKEN_PROGRAM), "native calls only");
    assert_eq!(lez.tokens.native_balance(&escrow), stake);
    assert_eq!(lez.tokens.native_balance(&me), 1_000_000_000_000 - stake);

    let approve = Change::ApproveOperator { operator: me };
    lez.execute(me, now, Instruction::Propose { market, change: approve }).unwrap();
    lez.execute(me, now + params.timelock, Instruction::Execute { market, change: 2 }).unwrap();
    // 100 native units (10^9 each) per XMR.
    lez.post(me, NATIVE_TOKEN, 100_000_000_000, now);
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let source = ChainSource::of(&choice, &Attestation::partial(lez.att().root.clone()), 1000).unwrap();
    let domain = market_domain(&PROGRAM, &source, market);
    let ownership = reserve.sign(reserve_message(&domain, &me).as_bytes(), &mut StdRng::seed_from_u64(8));
    let collateral = 500_000_000_000;
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let register = Instruction::RegisterVault {
        market,
        collateral_index: 0,
        reserve_address: reserve.address(),
        ownership,
        collateral,
        terms,
    };
    lez.execute(me, now, register).unwrap();
    assert_eq!(lez.tokens.native_balance(&escrow), stake + collateral);

    let depositor = [8u8; 32];
    lez.fund_native(depositor, 10_000_000_000);
    let request = Instruction::RequestDeposit { vault: 3, amount: 1_000_000_000_000, terms, curator_fee_bps: 0 };
    lez.execute(depositor, now, request).unwrap();
    let bond = 10_000_000_000 - lez.tokens.native_balance(&depositor);
    assert_eq!(bond, 1_000_000_000, "1% of 1 XMR at 100 per XMR");
    assert_eq!(lez.tokens.native_balance(&escrow), stake + collateral + bond);

    // Cancelled once lapsed, by anyone: the bond to the operator.
    now += params.deposit_period + params.payment_grace + 1;
    let before = lez.tokens.native_balance(&me);
    lez.execute([9; 32], now, Instruction::CancelDeposit { deposit: 4 }).unwrap();
    assert_eq!(lez.tokens.native_balance(&me), before + bond);
    assert_eq!(lez.tokens.native_balance(&escrow), stake + collateral);
    lez.execute(me, now, Instruction::WithdrawCollateral { vault: 3, amount: 1_000 }).unwrap();
    assert_eq!(lez.tokens.native_balance(&me), before + bond + 1_000);
    assert_eq!(lez.tokens.native_balance(&escrow), stake + collateral - 1_000);

    // A caller who did not sign cannot have its native balance taken.
    let plan =
        TOKENS.effects(&PROGRAM, &[Effect::LockCollateral { market, token: NATIVE_TOKEN, from: depositor, amount: 1 }]);
    assert!(lez.tokens.run(&plan, &[me]).is_err());
}

/// A native credit lands only in an account the transaction admits: a new
/// escrow is admitted by its own transfer of nothing on its seed, which a
/// lock sends first.
#[test]
fn a_native_lock_admits_its_escrow_on_the_seed() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    lez.fund_native(me, 100);
    let lock =
        TOKENS.effects(&PROGRAM, &[Effect::LockCollateral { market: 1, token: NATIVE_TOKEN, from: me, amount: 60 }]);
    let mut unadmitted = lock.clone();
    unadmitted.calls.remove(0);
    let refused = lez.tokens.clone().run(&unadmitted, &[me]).unwrap_err();
    assert!(refused.contains("not admitted"), "{refused}");
    lez.tokens.run(&lock, &[me]).unwrap();
    assert_eq!(lez.tokens.native_balance(&escrow(&PROGRAM, 1, &NATIVE_TOKEN)), 60);
    assert_eq!(lez.tokens.native_balance(&me), 40);
    // The native token is no token: its "definition" holds no token state.
    assert!(!lez.tokens.state.contains_key(&NATIVE_TOKEN));
}

/// A market pays only from its own native escrow, as from its token escrows.
#[test]
fn a_market_cannot_pay_from_another_markets_native_escrow() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    lez.fund_native(me, 100);
    lez.fund(me, 100);
    let lock = |token| TOKENS.effects(&PROGRAM, &[Effect::LockCollateral { market: 1, token, from: me, amount: 60 }]);
    lez.tokens.run(&lock(NATIVE_TOKEN), &[me]).unwrap();
    lez.tokens.run(&lock(COLLATERAL), &[me]).unwrap();
    let pay = |market, token| TOKENS.effects(&PROGRAM, &[Effect::PayCollateral { market, token, to: me, amount: 10 }]);
    assert!(lez.tokens.run(&pay(2, NATIVE_TOKEN), &[]).is_err());
    lez.tokens.run(&pay(1, NATIVE_TOKEN), &[]).unwrap();
    lez.tokens.run(&pay(1, COLLATERAL), &[]).unwrap();
    // Each kind from its own escrow: the native one's native balance, the
    // token's holding.
    assert_eq!(lez.tokens.native_balance(&escrow(&PROGRAM, 1, &NATIVE_TOKEN)), 50);
    assert_eq!(lez.tokens.balance(&escrow(&PROGRAM, 1, &COLLATERAL)), 50);
    assert_eq!(lez.tokens.native_balance(&me), 50);
}

/// The native token program's account and message are LEZ v0.4.1's, and
/// the native escrow is the program's PDA.
#[test]
fn native_messages_and_escrows_match_lez() {
    use lee_core::native_token;
    assert_eq!(NATIVE_TOKEN_PROGRAM, *native_token::NATIVE_TOKEN_PROGRAM_ID.value());
    assert_eq!(NATIVE_TOKEN, NATIVE_TOKEN_PROGRAM);
    let ours = borsh::to_vec(&NativeMessage::Transfer { to: [4; 32], amount: 9 }).unwrap();
    let theirs = borsh::to_vec(&native_token::Message::Transfer { to: AccountId::new([4; 32]), amount: 9 }).unwrap();
    assert_eq!(ours, theirs);
    let program = AccountId::new([9u8; 32]);
    let lez = AccountId::for_public_pda(&program, &PdaSeed::new(escrow_seed(3, &NATIVE_TOKEN)));
    assert_eq!(escrow(program.value(), 3, &NATIVE_TOKEN), *lez.value());
}

#[test]
fn the_root_records_and_token_accounts_are_lezs_public_pdas() {
    let program = AccountId::new([9u8; 32]);
    let p = *program.value();
    let lez = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
    assert_eq!(state_account(&p), *lez.value());
    let key = [0x11, 1, 0, 0, 0, 0, 0, 0, 0];
    let lez = AccountId::for_public_pda(&program, &PdaSeed::new(record_seed(&key)));
    assert_eq!(record_account(&p, &key), *lez.value());
    let lez = AccountId::for_public_pda(&program, &PdaSeed::new(definition_seed(3)));
    assert_eq!(zxmr_definition(&p, 3), *lez.value());
    let lez = AccountId::for_public_pda(&program, &PdaSeed::new(escrow_seed(3, &COLLATERAL)));
    assert_eq!(escrow(&p, 3, &COLLATERAL), *lez.value());
}

/// The token and ATA messages and the ATA's holdings are those of
/// `lez-programs` at `tokens::LEZ_PROGRAMS_REV`.
#[test]
fn token_messages_and_holdings_match_lez_programs() {
    let a = |b: [u8; 32]| AccountId::new(b);
    let (t, owner, d, to) = ([1u8; 32], [2u8; 32], [3u8; 32], [4u8; 32]);
    let pairs: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (
            borsh::to_vec(&TokenMessage::NewDefinition {
                name: zxmr_name(7),
                total_supply: 0,
                mint_authority: Some(d),
                holding: to,
            })
            .unwrap(),
            borsh::to_vec(&token_core::Message::NewDefinition {
                name: zxmr_name(7),
                total_supply: 0,
                mint_authority: Some(a(d)),
                holding: a(to),
            })
            .unwrap(),
        ),
        (
            borsh::to_vec(&TokenMessage::InitializeHolding { definition: d }).unwrap(),
            borsh::to_vec(&token_core::Message::InitializeHolding { definition: a(d) }).unwrap(),
        ),
        (
            borsh::to_vec(&TokenMessage::Transfer { to, amount: 9 }).unwrap(),
            borsh::to_vec(&token_core::Message::Transfer { to: a(to), amount: 9 }).unwrap(),
        ),
        (
            borsh::to_vec(&TokenMessage::Burn { amount: 9 }).unwrap(),
            borsh::to_vec(&token_core::Message::Burn { amount: 9 }).unwrap(),
        ),
        (
            borsh::to_vec(&TokenMessage::Mint { definition: d, to, amount: 9 }).unwrap(),
            borsh::to_vec(&token_core::Message::Mint { definition: a(d), to: a(to), amount: 9 }).unwrap(),
        ),
        (
            borsh::to_vec(&AtaMessage::Create { token_program_id: t, owner, definition: d }).unwrap(),
            borsh::to_vec(&ata_core::Message::Create { token_program_id: a(t), owner: a(owner), definition: a(d) })
                .unwrap(),
        ),
        (
            borsh::to_vec(&AtaMessage::Transfer { token_program_id: t, definition: d, to, amount: 9 }).unwrap(),
            borsh::to_vec(&ata_core::Message::Transfer {
                token_program_id: a(t),
                definition: a(d),
                to: a(to),
                amount: 9,
            })
            .unwrap(),
        ),
        (
            borsh::to_vec(&AtaMessage::Burn { token_program_id: t, definition: d, amount: 9 }).unwrap(),
            borsh::to_vec(&ata_core::Message::Burn { token_program_id: a(t), definition: a(d), amount: 9 }).unwrap(),
        ),
    ];
    for (ours, theirs) in pairs {
        assert_eq!(ours, theirs);
    }
    let seed = ata_core::compute_ata_seed(a(t), a(owner), a(d));
    assert_eq!(PdaSeed::new(ata_seed(&t, &owner, &d)), seed);
    let tokens = TokenPrograms { token: t, ata: [5; 32] };
    assert_eq!(tokens.ata_holding(&owner, &d), *ata_core::get_associated_token_account_id(&a([5; 32]), &seed).value());
}

/// The wire format: tag byte, then the fields in order.
#[test]
fn an_execute_message_is_tag_caller_now_ix_claims_and_attestation() {
    let caller = [3; 32];
    let claims = vec![Claim { key: vec![0x10, 1], value: Some(vec![5]) }];
    let m = Message::Execute { caller, now: 0x0102, ix: vec![0xaa, 0xbb], claims: claims.clone(), attestation: None };
    let mut expected = vec![1u8];
    expected.extend([3u8; 32]);
    expected.extend(0x0102u64.to_le_bytes());
    expected.extend(2u32.to_le_bytes());
    expected.extend([0xaa, 0xbb]);
    expected.extend(1u32.to_le_bytes());
    expected.extend(2u32.to_le_bytes());
    expected.extend([0x10, 1]);
    expected.extend([1, 1, 0, 0, 0, 5]);
    expected.push(0);
    assert_eq!(borsh::to_vec(&m).unwrap(), expected);
    // With an attestation: its root's bytes and its claims.
    let a = AttestationClaims { root: vec![9], claims: claims.clone() };
    let with = Message::Execute { caller, now: 0x0102, ix: vec![0xaa, 0xbb], claims, attestation: Some(a.clone()) };
    let mut tail = vec![1u8];
    tail.extend(borsh::to_vec(&a).unwrap());
    expected.pop();
    expected.extend(&tail);
    assert_eq!(borsh::to_vec(&with).unwrap(), expected);
    // The attestation program's read: tag 3, the root's bytes, the claims.
    let expect = AttestationMessage::Expect { root: a.root.clone(), claims: a.claims.clone() };
    let mut expected = vec![3u8];
    expected.extend(borsh::to_vec(&a).unwrap());
    assert_eq!(borsh::to_vec(&expect).unwrap(), expected);
    let create = Message::CreateToken { market: 7, holding: [4; 32] };
    let mut expected = vec![2u8];
    expected.extend(7u64.to_le_bytes());
    expected.extend([4u8; 32]);
    assert_eq!(borsh::to_vec(&create).unwrap(), expected);
    // The private proof checks: tag 4, the checks, then `Execute`'s fields;
    // the root's run of their results: tag 5, `Execute`'s fields, then the
    // results.
    let fields = borsh::to_vec(&with).unwrap()[1..].to_vec();
    let checks = vec![zxmr_core::CheckRequest::KeyImage {
        one_time_key: [1; 32],
        key_image: [2; 32],
        proof: monero_lightclient::key_image::KeyImageProof { c: [3; 32], r: [4; 32] },
    }];
    let Message::Execute { caller, now, ix, claims, attestation } = with else { unreachable!() };
    let prove = Message::ProveChecks {
        checks: checks.clone(),
        caller,
        now,
        ix: ix.clone(),
        claims: claims.clone(),
        attestation: attestation.clone(),
    };
    let mut expected = vec![4u8];
    expected.extend(borsh::to_vec(&checks).unwrap());
    expected.extend(&fields);
    assert_eq!(borsh::to_vec(&prove).unwrap(), expected);
    let checked = zxmr_core::Checked {
        payments: vec![],
        key_images: vec![zxmr_core::CheckedKeyImage { one_time_key: [1; 32], key_image: [2; 32] }],
    };
    let run = Message::ExecuteChecked { caller, now, ix, claims, attestation, checked: checked.clone() };
    let mut expected = vec![5u8];
    expected.extend(&fields);
    expected.extend(borsh::to_vec(&checked).unwrap());
    assert_eq!(borsh::to_vec(&run).unwrap(), expected);
}

/// A market of `feed_program`'s `feed` for COLLATERAL, with an operator `me`
/// holding vault 3 whose collateral the feed prices at `now`: what a deposit
/// request, which reads the price, needs. `post` puts the feed's account.
fn priced_market(
    lez: &mut Emulated,
    me: [u8; 32],
    feed: [u8; 32],
    feed_program: [u8; 32],
    now: u64,
    post: impl FnOnce(&mut Emulated),
) -> Instruction {
    lez.fund(me, 1_000_000_000_000);
    let params = short_params();
    let spec = CollateralSpec {
        token: COLLATERAL,
        feed,
        feed_program,
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: 0,
    };
    let open = Instruction::OpenMarket {
        attestation: lez.choice(ATT),
        network: Network::Mainnet,
        params: params.clone(),
        collaterals: vec![spec],
        stake_index: 0,
        stake: 1_000_000_000,
    };
    lez.execute(me, now, open).unwrap();
    let approve = Change::ApproveOperator { operator: me };
    lez.execute(me, now, Instruction::Propose { market: 1, change: approve }).unwrap();
    lez.execute(me, now + params.timelock, Instruction::Execute { market: 1, change: 2 }).unwrap();
    post(lez);
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let source = ChainSource::of(&lez.choice(ATT), &Attestation::partial(lez.att().root.clone()), 1000).unwrap();
    let ownership = reserve
        .sign(reserve_message(&market_domain(&PROGRAM, &source, 1), &me).as_bytes(), &mut StdRng::seed_from_u64(8));
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let register = Instruction::RegisterVault {
        market: 1,
        collateral_index: 0,
        reserve_address: reserve.address(),
        ownership,
        collateral: 10_000_000_000,
        terms,
    };
    lez.execute(me, now, register).unwrap();
    // A deposit request reads the vault's collateral price.
    Instruction::RequestDeposit { vault: 3, amount: 1_000_000_000_000, terms, curator_fee_bps: 0 }
}

/// A run that needs a price takes it from the market's feed: the feed that
/// prices XMR in another token is refused by the bridge, and a missing one
/// prices nothing.
#[test]
fn prices_are_read_from_the_named_feed() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    let feed = feed_account(&FEEDS, &me, &XMR_ASSET_ID, &COLLATERAL);
    let now = 1_000;
    let raise = priced_market(&mut lez, me, feed, FEEDS, now, |lez| {
        lez.post(me, COLLATERAL, 300_000_000, now);
    });
    let held = lez.feeds.remove(&(FEEDS, feed)).unwrap();
    assert!(lez.execute(me, now, raise.clone()).unwrap_err().contains("NoPrice"), "no feed account");
    lez.feeds.insert((FEEDS, feed), held);
    lez.execute(me, now, raise.clone()).unwrap();
    // The feed now prices XMR in another token: the bridge refuses it.
    let wrong =
        PriceAccount { quote_asset: NATIVE_TOKEN, ..PriceAccount::from_state(&lez.feeds[&(FEEDS, feed)]).unwrap() };
    lez.feeds.insert((FEEDS, feed), wrong.to_state());
    assert!(lez.execute(me, now, raise).unwrap_err().contains("WrongFeed"));
}

const TWAP: [u8; 32] = [0x7a; 32];

/// What a `twap_oracle` price account holds for XMR in COLLATERAL: built with
/// lez-programs' own types (`OracleState::Price(OraclePrice)`).
fn twap_price_account(per_xmr: u128, at: u64) -> Vec<u8> {
    OracleState::Price(OraclePrice {
        base_asset: AccountId::new(XMR_ASSET_ID),
        quote_asset: AccountId::new(COLLATERAL),
        price: feed::price_of(per_xmr).unwrap(),
        timestamp: at,
        source_id: AccountId::new([0x99; 32]),
        confidence_interval: 0,
    })
    .encode()
}

/// How the program's handler (`zxmr_actors::bridge`) runs a message, as LEZ
/// delivers it: the root's message, the `ReadPrice` it sends and the replies
/// `replies` gives to each (a list of `(sender, price)`), then the root's
/// `Resume`. What the handler panicked with is the error.
#[derive(Debug)]
struct Handled {
    /// The actors the root asked.
    asked: Vec<Actor>,
    /// The root's state after the message.
    root: Root,
    /// What the last message sent.
    resumed: Response,
}

fn through_the_handler(
    lez: &Emulated,
    caller: [u8; 32],
    now: u64,
    ix: &Instruction,
    tamper: impl FnOnce(Vec<Claim>) -> Vec<Claim>,
    replies: impl Fn(&Actor) -> Vec<(Actor, PriceReply)>,
) -> Result<Handled, String> {
    let att = Some(ATT);
    let dry = {
        let records = &lez.records;
        let attested = att.map(|a| &lez.attestations[&a]);
        let feeds = &lez.feeds;
        let fetch = |k: &[u8]| {
            if let Some(id) = parse_feed_key(k) {
                return Ok::<_, ()>(feeds.get(&id).cloned());
            }
            Ok::<_, ()>(match (is_chain_key(k), attested) {
                (true, Some(a)) => a.records.get(k).cloned(),
                (true, None) => None,
                (false, _) => records.get(k).cloned(),
            })
        };
        dry_run(&lez.root, attested.map(|a| &a.root), fetch, |s| s.execute(caller, now, ix.clone())).unwrap()
    };
    dry.out.as_ref().map_err(|e| format!("{e:?}"))?;
    let plan = TOKENS.effects(&PROGRAM, &dry.out.as_ref().unwrap().effects);
    let message = Message::Execute {
        caller,
        now,
        ix: borsh::to_vec(ix).unwrap(),
        claims: tamper(dry.claims),
        attestation: dry.attestation,
    };
    let program = AccountId::new(PROGRAM);
    let root = Actor::new(AccountId::new(state_account(&PROGRAM)), program);
    let signer = Actor::new(AccountId::new(caller), program);
    // The grants the transaction gives the root: the caller's, and those the
    // token calls lend (the client marks those actors as signers).
    let grants: BTreeSet<Actor> = std::iter::once(signer)
        .chain(
            plan.calls
                .iter()
                .filter_map(|c| c.grant)
                .map(|g| Actor::new(AccountId::new(g.account), AccountId::new(g.program))),
        )
        .collect();
    let input = |from: Option<Actor>, grants: BTreeSet<Actor>, root_bytes: &Root, msg: Vec<u8>| ReceiveInput {
        receiver: root,
        from,
        grants,
        pre_state: ActorState::from(borsh::to_vec(root_bytes).unwrap()),
        message: msg,
    };
    // A panic is the transaction failing.
    let deliver = |input: ReceiveInput| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bridge::handle_message(&input))).map_err(|e| {
            e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap()
        })
    };
    let first = deliver(input(None, grants.clone(), &lez.root, borsh::to_vec(&message).unwrap()))?;
    let mut held: Root = borsh::from_slice(first.post_state.as_ref().expect("the root keeps the reads")).unwrap();
    let (resume, reads) = first.sync_messages.split_last().expect("the root resumes itself");
    assert_eq!(resume.to, root, "the last message is the root's own");
    assert_eq!(resume.grants, grants, "with the grants the message had");
    let asked: Vec<Actor> = reads.iter().map(|m| m.to).collect();
    assert!(reads.iter().all(|m| ReadPrice::matches(&m.message)), "each of the others is a ReadPrice");
    for to in &asked {
        for (from, reply) in replies(to) {
            let r = deliver(input(Some(from), BTreeSet::new(), &held, borsh::to_vec(&reply).unwrap()))?;
            held = borsh::from_slice(r.post_state.as_ref().unwrap()).unwrap();
        }
    }
    let resumed = deliver(input(Some(root), resume.grants.clone(), &held, resume.message.clone()))?;
    let root_after: Root = borsh::from_slice(resumed.post_state.as_ref().unwrap()).unwrap();
    Ok(Handled { asked, root: root_after, resumed })
}

/// The reply a price account holds, from the actor `feed` asked.
fn reply_of(lez: &Emulated, asked: &Actor) -> Vec<(Actor, PriceReply)> {
    let key = (*asked.program_account_id.value(), *asked.account_id.value());
    lez.feeds
        .get(&key)
        .and_then(|bytes| match borsh::from_slice::<OracleState>(bytes) {
            Ok(OracleState::Price(price)) => Some((*asked, PriceReply { price })),
            _ => None,
        })
        .into_iter()
        .collect()
}

/// A market may name any program's price account in LEZ's standard shape: a
/// `twap_oracle` account the bridge's program has nothing to do with. The
/// program sends it `ReadPrice` and prices from its reply, whatever the
/// client's claim says.
#[test]
fn the_bridge_reads_a_twap_price_account_of_another_program_through_read_price() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    let account = [0x55; 32];
    let now = 1_000;
    let raise = priced_market(&mut lez, me, account, TWAP, now, |lez| {
        lez.feeds.insert((TWAP, account), twap_price_account(300_000_000, now));
    });
    let handled = through_the_handler(&lez, me, now, &raise, |c| c, |asked| reply_of(&lez, asked)).unwrap();
    assert_eq!(
        handled.asked,
        vec![Actor::new(AccountId::new(account), AccountId::new(TWAP))],
        "the market's feed, under its program"
    );
    assert!(handled.root.reads.is_empty(), "the reads are over");
    assert!(
        handled.resumed.sync_messages.iter().any(|m| m.to.program_account_id == AccountId::new(PROGRAM)),
        "the run applies the records it changed"
    );
    // The same run on the bridge's state: what the handler ends in.
    lez.execute(me, now, raise.clone()).unwrap();
    assert_eq!(handled.root.head, lez.root.head, "the handler ends in the state the run gives");
    // The client's claim is not the price: whatever it holds, the reply decides.
    let junk = |claims: Vec<Claim>| {
        claims
            .into_iter()
            .map(|c| if is_feed_key(&c.key) { Claim { value: Some(vec![9; 3]), ..c } } else { c })
            .collect()
    };
    let again = through_the_handler(&lez, me, now, &raise, junk, |asked| reply_of(&lez, asked)).unwrap();
    assert_eq!(again.asked, handled.asked);
    // A price nobody replied with is no price: the message does not run.
    let silent = through_the_handler(&lez, me, now, &raise, |c| c, |_| vec![]).unwrap_err();
    assert!(silent.contains("a price feed did not reply"), "{silent}");
    // A reply that is not XMR in the market's token is refused by the bridge.
    let other_token = OracleState::Price(OraclePrice {
        quote_asset: AccountId::new(NATIVE_TOKEN),
        ..match OracleState::decode(&twap_price_account(300_000_000, now)).unwrap() {
            OracleState::Price(p) => p,
            _ => unreachable!(),
        }
    })
    .encode();
    lez.feeds.insert((TWAP, account), other_token);
    let wrong = through_the_handler(&lez, me, now, &raise, |c| c, |asked| reply_of(&lez, asked)).unwrap_err();
    assert!(wrong.contains("WrongFeed"), "{wrong}");
}

/// Only the actor the market pins prices it: the reply of the same account
/// under another program is refused, and a client that names another feed
/// than the market's gets no price from it.
#[test]
fn a_reply_from_a_program_that_is_not_the_markets_is_refused() {
    let mut lez = Emulated::initialize();
    let me = [7u8; 32];
    let account = [0x55; 32];
    let now = 1_000;
    let raise = priced_market(&mut lez, me, account, TWAP, now, |lez| {
        lez.feeds.insert((TWAP, account), twap_price_account(300_000_000, now));
    });
    // The same account under another program, at a price that would let
    // anyone's deposit through.
    let cheap = twap_price_account(1, now);
    lez.feeds.insert((FEEDS, account), cheap.clone());
    let impostor = Actor::new(AccountId::new(account), AccountId::new(FEEDS));
    let cheap = reply_of(&lez, &impostor).remove(0).1;
    // It replies in place of the market's feed, which stays unanswered.
    let refused = through_the_handler(&lez, me, now, &raise, |c| c, |_| vec![(impostor, cheap.clone())]).unwrap_err();
    assert!(refused.contains("zxmr: message must decode"), "{refused}");
    // It replies besides the market's feed: still refused, the run does not happen.
    let refused = through_the_handler(
        &lez,
        me,
        now,
        &raise,
        |c| c,
        |asked| {
            let mut r = vec![(impostor, cheap.clone())];
            r.extend(reply_of(&lez, asked));
            r
        },
    )
    .unwrap_err();
    assert!(refused.contains("zxmr: message must decode"), "{refused}");
    // The market's feed replies twice: the second is refused too.
    let refused = through_the_handler(
        &lez,
        me,
        now,
        &raise,
        |c| c,
        |asked| {
            let mut r = reply_of(&lez, asked);
            r.extend(reply_of(&lez, asked));
            r
        },
    )
    .unwrap_err();
    assert!(refused.contains("zxmr: message must decode"), "{refused}");
    // The client names the impostor as the feed to read, and it replies at
    // its price: the market pins the other, whose price was not supplied.
    let name_the_impostor = |claims: Vec<Claim>| {
        let mut claims: Vec<Claim> = claims.into_iter().filter(|c| !is_feed_key(&c.key)).collect();
        claims.push(Claim { key: feed::feed_key(&FEEDS, &account), value: None });
        claims.sort_by(|a, b| a.key.cmp(&b.key));
        claims
    };
    let refused =
        through_the_handler(&lez, me, now, &raise, name_the_impostor, |asked| reply_of(&lez, asked)).unwrap_err();
    assert!(
        refused.contains("0x1f") && refused.contains("was not supplied"),
        "the market's feed has no price: {refused}"
    );
}
