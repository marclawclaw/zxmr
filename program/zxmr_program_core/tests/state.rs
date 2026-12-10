use std::collections::BTreeMap;

use lee_core::{account::AccountId, program::PdaSeed};
use zxmr_core::{Effect, Instruction};
use zxmr_monero::store::{Partial, StoredKey};
use zxmr_program_core::{
    applies,
    devnet::{self, Relay},
    dry_run, record_account, record_seed, state_account, state_seed, Asset, Claim, Ledger, LedgerError, Message,
    Refusal, Root, State, Write,
};

/// The program as LEZ runs it, without LEZ: the root's state and one entry
/// per record account, and the root's handling of a message.
struct Emulated {
    root: Root,
    records: BTreeMap<StoredKey, Vec<u8>>,
}

impl Emulated {
    fn initialize() -> Self {
        let state = State::new(devnet::checkpoint().chain().unwrap());
        let root = Root { head: state.program.head(), admin: [2; 32] };
        Emulated { root, records: state.records().into_iter().map(|(k, v)| (k, v.unwrap())).collect() }
    }

    /// Dry-run `f` as a client, then run it as the program on the claims
    /// alone. Returns how many records it claimed.
    fn send(&mut self, mut f: impl FnMut(&mut State) -> Result<(), Refusal>) -> Result<usize, Refusal> {
        let records = &self.records;
        let (out, claims) = dry_run(&self.root, |k| Ok::<_, ()>(records.get(k).cloned()), &mut f).unwrap();
        out?;
        let mut state = State::partial(self.root.head.clone());
        for c in &claims {
            state.load(&c.key, c.value.as_deref()).unwrap();
        }
        state.make_strict();
        f(&mut state)?;
        for (key, expect, write) in applies(&claims, &state).unwrap() {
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
        Ok(claims.len())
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
        let claimed = lez.send(|s| s.execute([i; 32], NOW, header.clone()).map(drop)).unwrap();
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
    let send = |lez: &mut Emulated, ix: Instruction| lez.send(|s| s.execute([3; 32], NOW, ix.clone()).map(drop));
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
    assert_eq!(
        send(&mut lez, prune.clone()),
        Err(Refusal::Bridge(zxmr_core::Error::Monero(zxmr_monero::Error::NotPrunable)))
    );
    for _ in 0..depth {
        let ix = relay.next(&[]);
        send(&mut lez, ix).unwrap();
    }
    let fork_records = |lez: &Emulated| lez.records.keys().filter(|k| fork.iter().any(|h| k.ends_with(h))).count();
    assert_eq!(fork_records(&lez), 4);
    let claimed = send(&mut lez, prune).unwrap();
    // Each block leaves only its orphan marker.
    assert_eq!(fork_records(&lez), 2);
    assert!(claimed <= 8, "pruning two blocks claims {claimed} records");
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
    state.fund([7; 32], [1; 32], 5).unwrap();
    assert!(applies(&[], &state).is_err());
    let key = {
        let mut changes = Vec::new();
        state.changes(&mut changes);
        changes[0].0.clone()
    };
    let claims = [Claim { key: key.clone(), value: None }];
    assert_eq!(applies(&claims, &state).unwrap()[0].0, key);
}

#[test]
fn the_ledger_moves_tokens_and_refuses_overdrafts() {
    let mut l = Ledger::default();
    let (token, alice) = ([7; 32], [1; 32]);
    l.fund(token, alice, 100).unwrap();
    l.apply(&[
        Effect::LockCollateral { token, from: alice, amount: 60 },
        Effect::MintZxmr { market: 0, to: alice, amount: 5 },
    ])
    .unwrap();
    assert_eq!(l.balance(Asset::Token(token), &alice), 40);
    assert_eq!(l.escrow[&token], 60);
    assert_eq!(l.supply[&0], 5);
    assert_eq!(
        l.apply(&[Effect::BurnZxmr { market: 0, from: alice, amount: 6 }]),
        Err(LedgerError::InsufficientBalance)
    );
    assert_eq!(
        l.apply(&[Effect::PayCollateral { token, to: alice, amount: 61 }]),
        Err(LedgerError::InsufficientBalance)
    );
}

#[test]
fn the_root_and_records_are_lezs_public_pdas() {
    let program = [9u8; 32];
    let lez = AccountId::for_public_pda(&AccountId::new(program), &PdaSeed::new(state_seed()));
    assert_eq!(state_account(&program), *lez.value());
    let key = [0x11, 1, 0, 0, 0, 0, 0, 0, 0];
    let lez = AccountId::for_public_pda(&AccountId::new(program), &PdaSeed::new(record_seed(&key)));
    assert_eq!(record_account(&program, &key), *lez.value());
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
    let _ = Instruction::Execute { market: 1, change: 2 };
}
