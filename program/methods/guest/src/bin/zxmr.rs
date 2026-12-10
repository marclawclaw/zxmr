//! The zXMR program on LEZ: the bonded-vault bridge of `zxmr-core`, its Monero
//! light client, and an internal token ledger, kept in a root actor and one
//! actor per record. See `zxmr_program_types` for the messages, the state, the
//! claims that carry records to the root, and the prototype's trust
//! assumptions (no proof-of-work check, an internal ledger with a dev faucet).
//!
//! A refused message panics: the transaction fails and changes nothing.

use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};
use zxmr_core::monero::store::Partial;
use zxmr_core::Instruction;
use zxmr_program_types::{
    applies, record_account, record_seed, state_seed, Checkpoint, Claim, Message, Root, State, Write, MAX_CLOCK_SKEW,
};

lee_core::actor_entrypoint!(handle_message);

fn handle_message(input: &ReceiveInput, message: Message) -> Response {
    let program = input.receiver.program_account_id;
    let root_actor = Actor::new(AccountId::for_public_pda(&program, &PdaSeed::new(state_seed())), program);
    if let Message::Apply { key, expect, write } = message {
        return apply(input, root_actor, &key, expect, write);
    }
    assert_eq!(input.receiver, root_actor, "zxmr: messages go to the program's root actor");
    match message {
        Message::Initialize { checkpoint, admin } => {
            assert!(input.pre_state.is_empty(), "zxmr: already initialized");
            require_signer(input, AccountId::new(admin));
            let checkpoint: Checkpoint = borsh::from_slice(&checkpoint).expect("zxmr: checkpoint encoding");
            let chain = checkpoint.chain().unwrap_or_else(|e| panic!("zxmr: checkpoint: {e:?}"));
            let mut state = State::new(chain);
            // Markets' messages commit to this deployment.
            state.program.set_bridge_id(*program.value());
            let root = Root { head: state.program.head(), admin };
            let mut response = Response::set_state(borsh::to_vec(&root).expect("encodes"));
            for (key, value) in state.records() {
                let write = value.map_or(Write::Delete, Write::Put);
                response = response.send(apply_message(program, key, None, write));
            }
            response
        }
        Message::Execute { caller, now, ix, claims } => {
            require_signer(input, AccountId::new(caller));
            let ix: Instruction = borsh::from_slice(&ix).expect("zxmr: instruction encoding");
            let (root, mut state) = load(input, &claims);
            state.execute(caller, now, ix).unwrap_or_else(|e| panic!("zxmr: {e:?}"));
            finish(program, root, &state, claims)
                .try_timestamp_window(now..now.saturating_add(MAX_CLOCK_SKEW))
                .expect("zxmr: time window")
        }
        Message::Fund { caller, token, amount, claims } => {
            require_signer(input, AccountId::new(caller));
            let (root, mut state) = load(input, &claims);
            state.fund(token, caller, amount).unwrap_or_else(|e| panic!("zxmr: {e:?}"));
            finish(program, root, &state, claims)
        }
        Message::Apply { .. } => unreachable!("handled above"),
    }
}

/// The root and a strict partial state holding the claimed records.
fn load(input: &ReceiveInput, claims: &[Claim]) -> (Root, State) {
    assert!(!input.pre_state.is_empty(), "zxmr: not initialized");
    let root: Root = borsh::from_slice(&input.pre_state).expect("zxmr: root encoding");
    let mut state = State::partial(root.head.clone());
    for (i, c) in claims.iter().enumerate() {
        assert!(i == 0 || claims[i - 1].key < c.key, "zxmr: claims must be in strictly increasing key order");
        state.load(&c.key, c.value.as_deref()).unwrap_or_else(|e| panic!("zxmr: claim {i}: {e:?}"));
    }
    state.make_strict();
    (root, state)
}

/// The new root, and an `Apply` to every claimed record: each checks its
/// claim and stores what the run left.
fn finish(program: AccountId, mut root: Root, state: &State, claims: Vec<Claim>) -> Response {
    root.head = state.program.head();
    let mut response = Response::set_state(borsh::to_vec(&root).expect("encodes"));
    let writes = applies(&claims, state).unwrap_or_else(|k| panic!("zxmr: changed record {k:02x?} not claimed"));
    for (key, expect, write) in writes {
        response = response.send(apply_message(program, key, expect, write));
    }
    response
}

fn apply_message(program: AccountId, key: Vec<u8>, expect: Option<Vec<u8>>, write: Write) -> SyncMessage {
    let seed = PdaSeed::new(record_seed(&key));
    let to = Actor::new(AccountId::new(record_account(program.value(), &key)), program);
    SyncMessage::new(to, &Message::Apply { key, expect, write }).with_pda_seeds([seed])
}

/// A record checks its claim and stores its new value, on the root's word
/// alone.
fn apply(input: &ReceiveInput, root: Actor, key: &[u8], expect: Option<Vec<u8>>, write: Write) -> Response {
    assert_eq!(input.from, Some(root), "zxmr: records take writes from the root alone");
    assert!(input.is_authorized(), "zxmr: the root must name the record's seed");
    let program = input.receiver.program_account_id;
    assert_eq!(*input.receiver.account_id.value(), record_account(program.value(), key), "zxmr: wrong record");
    let held: &[u8] = &input.pre_state;
    assert_eq!(expect.as_deref().unwrap_or(&[]), held, "zxmr: record {key:02x?} does not hold what was claimed");
    match write {
        Write::Keep => Response::keep_state(),
        Write::Put(v) => Response::set_state(v),
        Write::Delete => Response::set_state(Vec::new()),
    }
}

/// The transaction carries `who`'s signature over its actor under this program.
fn require_signer(input: &ReceiveInput, who: AccountId) {
    let actor = Actor::new(who, input.receiver.program_account_id);
    assert!(input.grants.contains(&actor), "zxmr: {who} must sign and declare its actor under this program");
}
