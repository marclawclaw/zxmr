//! The zXMR program on LEZ: the bonded-vault bridge of `zxmr-core`, kept in a
//! root actor and one actor per record, moving zXMR and collateral with
//! LEZ's token program, and reading Monero chain state from each market's
//! attestation program (logos-monero-attestation's guest). See `zxmr_program_types` for the
//! messages, the state, the claims that carry records to the root, the
//! attestation reads, the token calls, and the prototype's trust assumptions
//! (no proof-of-work check).
//!
//! A refused message panics: the transaction fails and changes nothing.

use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};
use zxmr_core::monero::store::Partial;
use zxmr_core::Instruction;
use zxmr_program_types::tokens::{ActorId, TokenPlan};
use zxmr_program_types::{
    applies, attestation, feed::FeedMessage, feed_reads, record_account, record_seed, state_seed, AttestationClaims,
    AttestationMessage, Claim, Message, Root, State, Write, MAX_CLOCK_SKEW, MAX_PROVING_SKEW,
};

lee_core::actor_entrypoint!(handle_message);

fn handle_message(input: &ReceiveInput, message: Message) -> Response {
    let program = input.receiver.program_account_id;
    let root_actor = Actor::new(AccountId::for_public_pda(&program, &PdaSeed::new(state_seed())), program);
    let message = match message {
        Message::Apply { key, expect, write } => return apply(input, root_actor, &key, expect, write),
        Message::ProveChecks { checks, caller, now, ix, claims, attestation } => {
            // Off the root (the caller's private actor): the proof checks,
            // then the root's run with their results.
            assert_ne!(input.receiver, root_actor, "zxmr: checks are made off the root");
            let checked = zxmr_core::Checked::check(&checks).unwrap_or_else(|e| panic!("zxmr: {e:?}"));
            let party = Actor::new(AccountId::new(caller), program);
            let m = Message::ExecuteChecked { caller, now, ix, claims, attestation, checked };
            return Response::keep_state().send(SyncMessage::new(root_actor, &m).with_grants([party]));
        }
        m => m,
    };
    if let Message::Initialize { admin, .. } = &message {
        if input.receiver != root_actor {
            // The admin's own actor, a signer the transaction admits, hands
            // the message to the root by naming its seed: the root, with no
            // account yet, is admitted by that, as each record is, so a
            // sender that cannot attach the root's PDA evidence (the
            // module's generic send) initializes it.
            let admin = AccountId::new(*admin);
            assert_eq!(input.receiver, Actor::new(admin, program), "zxmr: initialize goes to the admin's actor");
            require_signer(input, admin);
            return Response::keep_state().send(
                SyncMessage::new(root_actor, &message)
                    .with_pda_seeds([PdaSeed::new(state_seed())])
                    .with_grants([input.receiver]),
            );
        }
    }
    assert_eq!(input.receiver, root_actor, "zxmr: messages go to the program's root actor");
    match message {
        Message::Initialize { admin, tokens } => {
            assert!(input.pre_state.is_empty(), "zxmr: already initialized");
            require_signer(input, AccountId::new(admin));
            let mut state = State::new();
            // Markets' messages commit to this deployment.
            state.program.set_bridge_id(*program.value());
            let root = Root { head: state.program.head(), admin, tokens };
            Response::set_state(borsh::to_vec(&root).expect("encodes"))
        }
        Message::Execute { caller, now, ix, claims, attestation } => {
            execute(input, program, caller, now, ix, claims, attestation, zxmr_core::Checked::default())
                .try_timestamp_window(now..now.saturating_add(MAX_CLOCK_SKEW))
                .expect("zxmr: time window")
        }
        Message::ExecuteChecked { caller, now, ix, claims, attestation, checked } => {
            // Only this program's code sends checked results, and only after
            // making the checks (`ProveChecks`): on any of its actors, a
            // private one included, whose run the transaction's proof
            // attests against the program's image.
            let sender = input.from.expect("zxmr: checked results come from an actor, not the author");
            assert!(
                sender.program_account_id == program && sender != root_actor,
                "zxmr: checked results come from another actor of this program"
            );
            execute(input, program, caller, now, ix, claims, attestation, checked)
                .try_timestamp_window(now..now.saturating_add(MAX_PROVING_SKEW))
                .expect("zxmr: time window")
        }
        Message::CreateToken { market, holding } => {
            assert!(!input.pre_state.is_empty(), "zxmr: not initialized");
            let root: Root = borsh::from_slice(&input.pre_state).expect("zxmr: root encoding");
            let plan = root.tokens.create_token(program.value(), market, holding);
            send_all(input, Response::keep_state(), plan)
        }
        Message::Apply { .. } | Message::ProveChecks { .. } => unreachable!("handled above"),
    }
}

/// Run `ix` as `caller` (who signed) at `now` on the claimed records, taking
/// the proof checks `checked`: the new root, the records' writes, the
/// attestation read and the token calls.
#[allow(clippy::too_many_arguments)]
fn execute(
    input: &ReceiveInput,
    program: AccountId,
    caller: [u8; 32],
    now: u64,
    ix: Vec<u8>,
    claims: Vec<Claim>,
    attestation: Option<AttestationClaims>,
    checked: zxmr_core::Checked,
) -> Response {
    require_signer(input, AccountId::new(caller));
    let ix: Instruction = borsh::from_slice(&ix).expect("zxmr: instruction encoding");
    let (root, mut state) = load(input, &claims, attestation.as_ref());
    let out = state.execute_checked(caller, now, ix, checked).unwrap_or_else(|e| panic!("zxmr: {e:?}"));
    let plan = root.tokens.effects(program.value(), &out.effects);
    // The bridge takes tokens only from its caller: never lend
    // another signer's grant.
    assert!(
        plan.calls.iter().all(|c| c.grant.is_none_or(|g| g.account == caller)),
        "zxmr: an effect takes tokens from someone other than the caller"
    );
    let consulted = state.program.consulted();
    let mut response = finish(program, root, &state, claims);
    // The attestation state the run relied on must be that of the
    // program the market names, which the bridge picked: check it
    // there.
    if let Some(att) = consulted {
        let claims = attestation.expect("a run that consulted an attestation was given one");
        response = response.send(expect_message(att, claims));
    }
    send_all(input, response, plan)
}

/// The root and a strict partial state holding the claimed records, reading
/// the claimed attestation state.
fn load(input: &ReceiveInput, claims: &[Claim], attestation: Option<&AttestationClaims>) -> (Root, State) {
    assert!(!input.pre_state.is_empty(), "zxmr: not initialized");
    let root: Root = borsh::from_slice(&input.pre_state).expect("zxmr: root encoding");
    let view = attestation.map(|a| a.view().unwrap_or_else(|e| panic!("zxmr: {e}")));
    let mut state = State::partial(root.head.clone(), view);
    for (i, c) in claims.iter().enumerate() {
        assert!(i == 0 || claims[i - 1].key < c.key, "zxmr: claims must be in strictly increasing key order");
        assert!(!zxmr_program_types::is_chain_key(&c.key), "zxmr: claim {i} is an attestation record");
        state.load(&c.key, c.value.as_deref()).unwrap_or_else(|e| panic!("zxmr: claim {i}: {e:?}"));
    }
    state.make_strict();
    (root, state)
}

/// The new root, an `Apply` to every claimed record (each checks its claim
/// and stores what the run left), and an `Expect` to every price feed read:
/// the feed's actor under the oracle program the market names (the claim's
/// key, which the run looked up from the market) checks the copy.
fn finish(program: AccountId, mut root: Root, state: &State, claims: Vec<Claim>) -> Response {
    root.head = state.program.head();
    let mut response = Response::set_state(borsh::to_vec(&root).expect("encodes"));
    let writes = applies(&claims, state).unwrap_or_else(|k| panic!("zxmr: changed record {k:02x?} not claimed"));
    for (key, expect, write) in writes {
        response = response.send(apply_message(program, key, expect, write));
    }
    for (feed_program, feed, data) in feed_reads(&claims) {
        let to = Actor::new(AccountId::new(feed), AccountId::new(feed_program));
        response = response.send(SyncMessage::new(to, &FeedMessage::Expect { data }));
    }
    response
}

/// The read-only check of `claims` against the attestation program
/// `program`'s root, which checks its records in turn.
fn expect_message(program: [u8; 32], claims: AttestationClaims) -> SyncMessage {
    let to = Actor::new(AccountId::new(attestation::state_account(&program)), AccountId::new(program));
    SyncMessage::new(to, &AttestationMessage::Expect { root: claims.root, claims: claims.claims })
}

/// The token calls of `plan`, after what `response` sends. A call lending a
/// grant needs the transaction to have given it to the root.
fn send_all(input: &ReceiveInput, mut response: Response, plan: TokenPlan) -> Response {
    for call in plan.calls {
        let grants: Vec<Actor> = call.grant.iter().map(actor).collect();
        for g in &grants {
            assert!(
                input.grants.contains(g),
                "zxmr: {} must sign with its actor under {} marked",
                g.account_id,
                g.program_account_id
            );
        }
        response = response.send(SyncMessage {
            to: actor(&call.to),
            message: call.message,
            pda_seeds: call.seed.map(PdaSeed::new).into_iter().collect(),
            grants: grants.into_iter().collect(),
        });
    }
    response
}

fn actor(a: &ActorId) -> Actor {
    Actor::new(AccountId::new(a.account), AccountId::new(a.program))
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
