//! The zXMR program on LEZ: the bonded-vault bridge of `zxmr-core`, its Monero
//! light client, and an internal token ledger, kept in one actor (the
//! program's PDA with seed "state"). See `zxmr_program_core` for the messages,
//! the state and the prototype's trust assumptions (a trusted header relay,
//! an internal ledger with a dev faucet).
//!
//! A refused message panics: the transaction fails and changes nothing.

use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ReceiveInput, Response},
};
use zxmr_core::{Context, Instruction, Program};
use zxmr_program_core::{
    state_seed, Checkpoint, Ledger, Message, State, TrustedRelay, CLOCK_UNITS_PER_SECOND, MAX_CLOCK_SKEW,
};

lee_core::actor_entrypoint!(handle_message);

fn handle_message(input: &ReceiveInput, message: Message) -> Response {
    let state_actor = AccountId::for_public_pda(&input.receiver.program_account_id, &PdaSeed::new(state_seed()));
    assert_eq!(input.receiver.account_id, state_actor, "zxmr: messages go to the program's state actor");
    match message {
        Message::Initialize { checkpoint, relayer, admin } => {
            assert!(input.pre_state.is_empty(), "zxmr: already initialized");
            require_signer(input, admin);
            let checkpoint: Checkpoint = borsh::from_slice(&checkpoint).expect("zxmr: checkpoint encoding");
            let chain = checkpoint.chain().unwrap_or_else(|e| panic!("zxmr: checkpoint: {e:?}"));
            let state = State {
                program: Program::new(chain, CLOCK_UNITS_PER_SECOND),
                relayer: *relayer.value(),
                admin: *admin.value(),
                ledger: Ledger::default(),
            };
            Response::set_state(borsh::to_vec(&state).expect("encodes"))
        }
        Message::Execute { caller, now, ix } => {
            require_signer(input, caller);
            let mut state = load(input);
            let ix: Instruction = borsh::from_slice(&ix).expect("zxmr: instruction encoding");
            // `Program` fills in `monero_tip` from its light client.
            let ctx = Context { caller: *caller.value(), now, monero_tip: None };
            if matches!(ix, Instruction::SubmitHeader { .. }) {
                assert_eq!(ctx.caller, state.relayer, "zxmr: only the relayer submits headers");
            }
            let out = state.program.execute(&ctx, ix, &TrustedRelay).unwrap_or_else(|e| panic!("zxmr: {e:?}"));
            state.ledger.apply(&out.effects).unwrap_or_else(|e| panic!("zxmr: ledger: {e:?}"));
            Response::set_state(borsh::to_vec(&state).expect("encodes"))
                .try_timestamp_window(now..now.saturating_add(MAX_CLOCK_SKEW))
                .expect("zxmr: time window")
        }
        Message::Fund { caller, token, amount } => {
            require_signer(input, caller);
            let mut state = load(input);
            state.ledger.fund(*token.value(), *caller.value(), amount).unwrap_or_else(|e| panic!("zxmr: ledger: {e:?}"));
            Response::set_state(borsh::to_vec(&state).expect("encodes"))
        }
    }
}

fn load(input: &ReceiveInput) -> State {
    assert!(!input.pre_state.is_empty(), "zxmr: not initialized");
    borsh::from_slice(&input.pre_state).expect("zxmr: state encoding")
}

/// The transaction carries `who`'s signature over its actor under this program.
fn require_signer(input: &ReceiveInput, who: AccountId) {
    let actor = Actor::new(who, input.receiver.program_account_id);
    assert!(input.grants.contains(&actor), "zxmr: {who} must sign and declare its actor under this program");
}
