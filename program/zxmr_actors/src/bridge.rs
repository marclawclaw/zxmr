//! The zXMR program on LEZ: the bonded-vault bridge of `zxmr-core`, kept in a
//! root actor and one actor per record, moving zXMR and collateral with
//! LEZ's token program, and reading Monero chain state from each market's
//! attestation program (logos-monero-attestation's guest) and prices from
//! each market's price feed (LEZ's oracle standard, `ReadPrice`). See
//! `zxmr_program_types` for the messages, the state, the claims that carry
//! records to the root, the attestation reads, the price reads, the token
//! calls, and the prototype's trust assumptions (no proof-of-work check).
//!
//! A refused message panics: the transaction fails and changes nothing.

use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};
use twap_oracle_core::{PriceReply, ReadPrice};
use zxmr_core::monero::store::Partial;
use zxmr_core::Instruction;
use zxmr_program_types::tokens::{ActorId, TokenPlan};
use zxmr_program_types::{
    applies, attestation, record_account, record_seed, split_feed_claims, state_seed, AttestationClaims,
    AttestationMessage, Claim, Message, Root, State, Write, MAX_CLOCK_SKEW, MAX_PROVING_SKEW,
};

/// The guest's entry point: a price reply from the feed the root asked, else
/// a [`Message`].
pub fn handle_message(input: &ReceiveInput) -> Response {
    let program = input.receiver.program_account_id;
    let root_actor = root_of(program);
    // A reply of a price feed: only the root takes one, and only from an
    // actor of another program that it asked and is waiting for.
    if let Some(from) = input.from {
        if input.receiver == root_actor && from.program_account_id != program && !input.pre_state.is_empty() {
            let root: Root = borsh::from_slice(&input.pre_state).expect("zxmr: root encoding");
            if root.awaits(from.program_account_id.value(), from.account_id.value()) {
                return on_price(input, root, from);
            }
        }
    }
    let message: Message = borsh::from_slice(&input.message).expect("zxmr: message must decode");
    handle_typed(input, program, root_actor, message)
}

fn root_of(program: AccountId) -> Actor {
    Actor::new(AccountId::for_public_pda(&program, &PdaSeed::new(state_seed())), program)
}

fn handle_typed(input: &ReceiveInput, program: AccountId, root_actor: Actor, message: Message) -> Response {
    let message = match message {
        Message::Apply { key, expect, write } => return apply(input, root_actor, &key, expect, write),
        Message::ProveChecks { checks, caller, now, ix, claims, attestation } => {
            // Off the root (the caller's private actor): the proof checks,
            // then the root's run with their results.
            assert_ne!(input.receiver, root_actor, "zxmr: checks are made off the root");
            let checked = zxmr_core::Checked::check(&checks).unwrap_or_else(|e| panic!("zxmr: {e:?}"));
            let m = Message::ExecuteChecked { caller, now, ix, claims, attestation, checked };
            // Every grant this message came with goes on, as `Resume`'s do: a private caller's reach the root
            // no other way, and the root lends the token programs only its caller's.
            return Response::keep_state()
                .send(SyncMessage::new(root_actor, &m).with_grants(input.grants.iter().copied()));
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
            let root = Root { head: state.program.head(), admin, tokens, reads: Vec::new() };
            Response::set_state(borsh::to_vec(&root).expect("encodes"))
        }
        message @ Message::Execute { .. } => start(input, program, root_actor, message),
        message @ Message::ExecuteChecked { .. } => {
            // Only this program's code sends checked results, and only after
            // making the checks (`ProveChecks`): on any of its actors, a
            // private one included, whose run the transaction's proof
            // attests against the program's image.
            let sender = input.from.expect("zxmr: checked results come from an actor, not the author");
            assert!(
                sender.program_account_id == program && sender != root_actor,
                "zxmr: checked results come from another actor of this program"
            );
            start(input, program, root_actor, message)
        }
        Message::Resume { message } => {
            // The root's own message, once the feeds it asked replied.
            assert_eq!(input.from, Some(root_actor), "zxmr: only the root resumes a message");
            let message: Message = borsh::from_slice(&message).expect("zxmr: resumed message encoding");
            run(input, program, message)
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

/// An `Execute` or `ExecuteChecked`, from the transaction or the caller's
/// actor. A run that reads no price feed runs now. One that does (its claims
/// name feeds, which the client's dry run found) is kept as it is, without
/// those claims, and the root asks each feed `ReadPrice`, then sends itself
/// [`Message::Resume`]: LEZ delivers the replies, and then the `Resume`,
/// before the transaction ends.
fn start(input: &ReceiveInput, program: AccountId, root_actor: Actor, message: Message) -> Response {
    let (message, feeds) = match message {
        Message::Execute { caller, now, ix, claims, attestation } => {
            let (claims, feeds) = split_feed_claims(claims);
            (Message::Execute { caller, now, ix, claims, attestation }, feeds)
        }
        Message::ExecuteChecked { caller, now, ix, claims, attestation, checked } => {
            let (claims, feeds) = split_feed_claims(claims);
            (Message::ExecuteChecked { caller, now, ix, claims, attestation, checked }, feeds)
        }
        _ => unreachable!("only runs start here"),
    };
    if feeds.is_empty() {
        return run(input, program, message);
    }
    let (caller, window) = window_of(&message);
    require_signer(input, AccountId::new(caller));
    assert!(!input.pre_state.is_empty(), "zxmr: not initialized");
    let mut root: Root = borsh::from_slice(&input.pre_state).expect("zxmr: root encoding");
    root.start_reads(&feeds).unwrap_or_else(|e| panic!("zxmr: {e}"));
    let mut response = Response::set_state(borsh::to_vec(&root).expect("encodes"));
    for (feed_program, feed) in feeds {
        let to = Actor::new(AccountId::new(feed), AccountId::new(feed_program));
        response = response.send(SyncMessage::new(to, &ReadPrice));
    }
    // The transaction's grants go with the message, as it had them.
    let resume = Message::Resume { message: borsh::to_vec(&message).expect("encodes") };
    response
        .send(SyncMessage::new(root_actor, &resume).with_grants(input.grants.iter().copied()))
        .try_timestamp_window(window)
        .expect("zxmr: time window")
}

/// The caller of an `Execute` or `ExecuteChecked`, and the blocks it is
/// valid in: stamped in `[now, now + skew)`.
fn window_of(message: &Message) -> ([u8; 32], core::ops::Range<u64>) {
    match message {
        Message::Execute { caller, now, .. } => (*caller, *now..now.saturating_add(MAX_CLOCK_SKEW)),
        Message::ExecuteChecked { caller, now, .. } => (*caller, *now..now.saturating_add(MAX_PROVING_SKEW)),
        _ => unreachable!("only runs have a window"),
    }
}

/// At the root, from the feed `from` that it asked: take its price.
fn on_price(input: &ReceiveInput, mut root: Root, from: Actor) -> Response {
    let reply: PriceReply = borsh::from_slice(&input.message).expect("zxmr: a price reply must decode");
    root.accept_reply(from.program_account_id.value(), from.account_id.value(), crate::from_oracle(&reply.price))
        .unwrap_or_else(|e| panic!("zxmr: {e}"));
    Response::set_state(borsh::to_vec(&root).expect("encodes"))
}

/// Run an `Execute` or `ExecuteChecked` whose feeds, if any, replied.
fn run(input: &ReceiveInput, program: AccountId, message: Message) -> Response {
    let (_, window) = window_of(&message);
    let response = match message {
        Message::Execute { caller, now, ix, claims, attestation } => {
            execute(input, program, caller, now, ix, claims, attestation, zxmr_core::Checked::default())
        }
        Message::ExecuteChecked { caller, now, ix, claims, attestation, checked } => {
            execute(input, program, caller, now, ix, claims, attestation, checked)
        }
        _ => panic!("zxmr: only an execute is resumed"),
    };
    response.try_timestamp_window(window).expect("zxmr: time window")
}

/// Run `ix` as `caller` (who signed) at `now` on the claimed records, taking
/// the proof checks `checked`: the new root, the records' writes, the
/// attestation read and the token calls. The prices are the replies of the
/// feeds the root asked, if it did.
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

/// The root (its price reads taken) and a strict partial state holding the
/// claimed records and the prices the feeds replied, reading the claimed
/// attestation state. The bridge looks a market's price up by its pinned
/// feed program and account, so the reply of any other actor prices nothing.
fn load(input: &ReceiveInput, claims: &[Claim], attestation: Option<&AttestationClaims>) -> (Root, State) {
    assert!(!input.pre_state.is_empty(), "zxmr: not initialized");
    let mut root: Root = borsh::from_slice(&input.pre_state).expect("zxmr: root encoding");
    let replies = root.take_reads().unwrap_or_else(|e| panic!("zxmr: {e}"));
    let view = attestation.map(|a| a.view().unwrap_or_else(|e| panic!("zxmr: {e}")));
    let mut state = State::partial(root.head.clone(), view);
    for (i, c) in claims.iter().enumerate() {
        assert!(i == 0 || claims[i - 1].key < c.key, "zxmr: claims must be in strictly increasing key order");
        assert!(!zxmr_program_types::is_chain_key(&c.key), "zxmr: claim {i} is an attestation record");
        // A price is a feed's reply, never a copy a client brings.
        assert!(!zxmr_program_types::feed::is_feed_key(&c.key), "zxmr: claim {i} is a price feed");
        state.load(&c.key, c.value.as_deref()).unwrap_or_else(|e| panic!("zxmr: claim {i}: {e:?}"));
    }
    for (feed_program, feed, price) in replies {
        state.program.bridge.put_feed(feed_program, feed, price);
    }
    state.make_strict();
    (root, state)
}

/// The new root (the price reads over), and an `Apply` to every claimed
/// record: each checks its claim and stores what the run left.
fn finish(program: AccountId, mut root: Root, state: &State, claims: Vec<Claim>) -> Response {
    root.head = state.program.head();
    let mut response = Response::set_state(borsh::to_vec(&root).expect("encodes"));
    let writes = applies(&claims, state).unwrap_or_else(|k| panic!("zxmr: changed record {k:02x?} not claimed"));
    for (key, expect, write) in writes {
        response = response.send(apply_message(program, key, expect, write));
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
