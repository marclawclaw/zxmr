use std::collections::{BTreeMap, BTreeSet};

use lee_core::{account::AccountId, program::PdaSeed};
use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    market_domain, monero::keys::Network, reserve_message, Change, CollateralSpec, DepositTerms, Effect, Instruction,
    MarketParams, Outcome, Returned,
};
use zxmr_monero::{sim::SimWallet, store::Partial, store::StoredKey};
use zxmr_program_core::{
    applies,
    devnet::{self, Relay},
    dry_run, pda, record_account, record_seed, state_account, state_seed,
    tokens::{
        ata_seed, definition_seed, escrow, escrow_seed, zxmr_definition, zxmr_name, ActorId, AtaMessage, TokenMessage,
        TokenPlan, TokenPrograms,
    },
    Claim, Message, Root, State, Write,
};

const PROGRAM: [u8; 32] = [0x5a; 32];
const TOKENS: TokenPrograms = TokenPrograms { token: [0x70; 32], ata: [0xa7; 32] };
const COLLATERAL: [u8; 32] = [0xc0; 32];

/// A token actor's state in the emulated token program.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Definition { supply: u128, authority: Option<[u8; 32]> },
    Holding { definition: [u8; 32], balance: u128 },
}

/// LEZ's token and ATA programs as this program uses them, strict about
/// declarations: a call that reaches an actor the plan does not declare,
/// lends a grant nobody gave, or names a seed that is not the receiver's,
/// fails, and the whole plan with it.
#[derive(Clone, Debug, Default)]
struct TokenWorld {
    state: BTreeMap<[u8; 32], Tok>,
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

    /// Run `plan` for a transaction signed by `signed`, all or nothing.
    fn run(&mut self, plan: &TokenPlan, signed: &[[u8; 32]]) -> Result<(), String> {
        let declared: BTreeMap<ActorId, bool> = plan.actors().into_iter().map(|d| (d.actor, d.signer)).collect();
        let mut next = self.clone();
        let mut touched = BTreeSet::new();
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
            if call.to.program == TOKENS.token {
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

/// The program as LEZ runs it, without LEZ: the root's state, one entry per
/// record account, and the token programs.
struct Emulated {
    root: Root,
    records: BTreeMap<StoredKey, Vec<u8>>,
    tokens: TokenWorld,
}

impl Emulated {
    fn initialize() -> Self {
        let mut state = State::new(devnet::checkpoint().chain().unwrap());
        state.program.set_bridge_id(PROGRAM);
        let root = Root { head: state.program.head(), admin: [2; 32], tokens: TOKENS };
        let records = state.records().into_iter().map(|(k, v)| (k, v.unwrap())).collect();
        let mut tokens = TokenWorld::default();
        tokens.state.insert(COLLATERAL, Tok::Definition { supply: 0, authority: None });
        Emulated { root, records, tokens }
    }

    /// Give `owner` `amount` of collateral in their associated holding.
    fn fund(&mut self, owner: [u8; 32], amount: u128) {
        let holding = TOKENS.ata_holding(&owner, &COLLATERAL);
        self.tokens.state.insert(holding, Tok::Holding { definition: COLLATERAL, balance: amount });
    }

    /// Dry-run `f` as a client, then run it as the program on the claims
    /// alone, with its token calls on the token accounts the client found
    /// from the dry run's effects, `signed` by the caller. Returns the
    /// outcome and how many records it claimed.
    fn send(
        &mut self,
        signed: [u8; 32],
        mut f: impl FnMut(&mut State) -> Result<Outcome<Returned>, zxmr_core::Error>,
    ) -> Result<(Outcome<Returned>, usize), String> {
        let records = &self.records;
        let (out, claims) = dry_run(&self.root, |k| Ok::<_, ()>(records.get(k).cloned()), &mut f).unwrap();
        let out = out.map_err(|e| format!("{e:?}"))?;
        let plan = TOKENS.effects(&PROGRAM, &out.effects);

        let mut state = State::partial(self.root.head.clone());
        for c in &claims {
            state.load(&c.key, c.value.as_deref()).unwrap();
        }
        state.make_strict();
        let ran = f(&mut state).map_err(|e| format!("{e:?}"))?;
        assert_eq!(ran, out, "the program runs as the dry run did");
        assert_eq!(TOKENS.effects(&PROGRAM, &ran.effects), plan, "and makes the calls the client declared");
        let writes = applies(&claims, &state).unwrap();
        self.tokens.run(&plan, &[signed])?;
        for (key, expect, write) in writes {
            assert_eq!(self.records.get(&key), expect.as_ref(), "the record holds what was claimed");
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
        self.root.head = state.program.head();
        Ok((ran, claims.len()))
    }

    fn execute(&mut self, caller: [u8; 32], now: u64, ix: Instruction) -> Result<Outcome<Returned>, String> {
        self.send(caller, |s| s.execute(caller, now, ix.clone())).map(|(o, _)| o)
    }
}

/// LEZ time (ms) well after the devnet blocks: headers from the future are refused.
const NOW: u64 = 4_000_000_000_000;

#[test]
fn anyone_extends_the_chain_with_a_few_records_a_header() {
    let mut lez = Emulated::initialize();
    println!(
        "{} records at start, {} bytes in all",
        lez.records.len(),
        lez.records.values().map(Vec::len).sum::<usize>()
    );
    let mut relay = Relay::new();
    for i in 0..10u8 {
        let header = relay.next(&[]);
        let (_, claimed) = lez.send([i; 32], |s| s.execute([i; 32], NOW, header.clone())).unwrap();
        assert!(claimed <= 8, "a header claims {claimed} records");
    }
    assert_eq!(lez.root.head.chain.tip.hash, relay.chain.tip().hash);
}

/// A fork that falls past the deployment's fork bound is pruned by anyone,
/// claiming only its own records, which go.
#[test]
fn anyone_prunes_a_deep_fork() {
    let mut lez = Emulated::initialize();
    let mut relay = Relay::new();
    let depth = lez.root.head.chain.max_fork_depth;
    assert_eq!(depth, devnet::checkpoint().max_fork_depth);
    let send = |lez: &mut Emulated, ix: Instruction| lez.send([3; 32], |s| s.execute([3; 32], NOW, ix.clone()));
    let fork_point = relay.chain.tip().hash;
    for _ in 0..3 {
        let ix = relay.next(&[]);
        send(&mut lez, ix).unwrap();
    }
    let mut fork = Vec::new();
    let mut parent = fork_point;
    for _ in 0..2 {
        let ix = relay.next_on(parent, &[]);
        send(&mut lez, ix).unwrap();
        parent = relay.last;
        fork.push(parent);
    }
    assert_ne!(lez.root.head.chain.tip.hash, fork[1], "the fork stays lighter");
    let prune = Instruction::PruneFork { blocks: fork.clone() };
    let refused = send(&mut lez, prune.clone()).unwrap_err();
    assert!(refused.contains("NotPrunable"), "{refused}");
    for _ in 0..depth {
        let ix = relay.next(&[]);
        send(&mut lez, ix).unwrap();
    }
    let fork_records = |lez: &Emulated| lez.records.keys().filter(|k| fork.iter().any(|h| k.ends_with(h))).count();
    assert_eq!(fork_records(&lez), 4);
    let (_, claimed) = send(&mut lez, prune).unwrap();
    // Each block leaves only its orphan marker.
    assert_eq!(fork_records(&lez), 2);
    assert!(claimed <= 8, "pruning two blocks claims {claimed} records");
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

    let mut params = MarketParams::with_defaults(1000);
    params.timelock = 0;
    params.deposit_period = 5_000;
    params.payment_grace = 5_000;
    let spec = CollateralSpec { token: COLLATERAL, feed: me, secure_ratio_bps: 15_000, liquidation_ratio_bps: 12_000 };
    let stake = 1_000_000_000;
    let mut now = 1_000;
    let open =
        Instruction::OpenMarket { network: Network::Mainnet, params, collaterals: vec![spec], stake_index: 0, stake };
    lez.execute(me, now, open).unwrap();
    assert_eq!(lez.tokens.balance(&escrow), stake);
    assert_eq!(lez.tokens.balance(&mine), 1_000_000_000_000 - stake);

    let approve = Change::ApproveOperator { operator: me, cap: 1_000 * 1_000_000_000_000 };
    lez.execute(me, now, Instruction::Propose { market, change: approve }).unwrap();
    lez.execute(me, now, Instruction::Execute { market, change: 2 }).unwrap();
    lez.execute(me, now, Instruction::SetPrice { market, index: 0, collateral_per_xmr: 300_000_000 }).unwrap();
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let domain = market_domain(&PROGRAM, Network::Mainnet, market);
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
    now += 10_001;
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

#[test]
fn a_record_not_claimed_cannot_be_used() {
    let lez = Emulated::initialize();
    let mut state = State::partial(lez.root.head.clone());
    state.make_strict();
    let header = Relay::new().next(&[]);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = state.execute([1; 32], 1, header);
    }));
    assert!(refused.is_err(), "a strict state panics on a record it lacks");
}

#[test]
fn a_change_to_a_record_not_claimed_is_refused() {
    let mut state = State::new(devnet::checkpoint().chain().unwrap());
    state.program.track_changes();
    state.execute([1; 32], NOW, Relay::new().next(&[])).unwrap();
    assert!(applies(&[], &state).is_err());
    let mut changes = Vec::new();
    state.changes(&mut changes);
    let claims: Vec<Claim> = changes.iter().map(|(k, _)| Claim { key: k.clone(), value: None }).collect();
    assert!(changes.len() > 1);
    assert!(applies(&claims[..1], &state).is_err());
    assert_eq!(applies(&claims, &state).unwrap().len(), changes.len());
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
fn an_execute_message_is_tag_caller_now_ix_and_claims() {
    let caller = [3; 32];
    let claims = vec![Claim { key: vec![0x10, 1], value: Some(vec![5]) }];
    let m = Message::Execute { caller, now: 0x0102, ix: vec![0xaa, 0xbb], claims };
    let mut expected = vec![1u8];
    expected.extend([3u8; 32]);
    expected.extend(0x0102u64.to_le_bytes());
    expected.extend(2u32.to_le_bytes());
    expected.extend([0xaa, 0xbb]);
    expected.extend(1u32.to_le_bytes());
    expected.extend(2u32.to_le_bytes());
    expected.extend([0x10, 1]);
    expected.extend([1, 1, 0, 0, 0, 5]);
    assert_eq!(borsh::to_vec(&m).unwrap(), expected);
    let create = Message::CreateToken { market: 7, holding: [4; 32] };
    let mut expected = vec![2u8];
    expected.extend(7u64.to_le_bytes());
    expected.extend([4u8; 32]);
    assert_eq!(borsh::to_vec(&create).unwrap(), expected);
}
