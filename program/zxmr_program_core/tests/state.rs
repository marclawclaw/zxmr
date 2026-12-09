use lee_core::{account::AccountId, program::PdaSeed};
use zxmr_core::{Context, Effect, Program};
use zxmr_program_core::{
    devnet::{self, Relay},
    state_account, state_seed, Asset, Ledger, LedgerError, Message, State, TrustedRelay, CLOCK_UNITS_PER_SECOND,
};

fn fresh() -> State {
    State {
        program: Program::new(devnet::checkpoint().chain().unwrap(), CLOCK_UNITS_PER_SECOND),
        relayer: [1; 32],
        admin: [2; 32],
        ledger: Ledger::default(),
    }
}

#[test]
fn the_state_decodes_its_program_from_the_prefix() {
    let state = fresh();
    let bytes = borsh::to_vec(&state).unwrap();
    println!("checkpoint {} bytes, fresh state {} bytes", borsh::to_vec(&devnet::checkpoint()).unwrap().len(), bytes.len());
    let program: Program = borsh::BorshDeserialize::deserialize(&mut bytes.as_slice()).unwrap();
    assert_eq!(program.chain.tip().hash, state.program.chain.tip().hash);
}

#[test]
fn relay_headers_extend_the_program_chain() {
    let mut state = fresh();
    let before = borsh::to_vec(&state).unwrap().len();
    let mut relay = Relay::new();
    let ctx = Context { caller: [1; 32], now: 1, monero_tip: None };
    for _ in 0..10 {
        state.program.execute(&ctx, relay.next(&[]), &TrustedRelay).unwrap();
    }
    assert_eq!(state.program.chain.tip().hash, relay.chain.tip().hash);
    println!("{} bytes per header", (borsh::to_vec(&state).unwrap().len() - before) / 10);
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
    assert_eq!(l.apply(&[Effect::BurnZxmr { market: 0, from: alice, amount: 6 }]), Err(LedgerError::InsufficientBalance));
    assert_eq!(
        l.apply(&[Effect::PayCollateral { token, to: alice, amount: 61 }]),
        Err(LedgerError::InsufficientBalance)
    );
}

#[test]
fn the_state_account_is_lezs_public_pda() {
    let program = [9u8; 32];
    let lez = AccountId::for_public_pda(&AccountId::new(program), &PdaSeed::new(state_seed()));
    assert_eq!(state_account(&program), *lez.value());
}

/// The wire format: tag byte, then the fields in order.
#[test]
fn an_execute_message_is_tag_caller_now_and_length_prefixed_bytes() {
    let caller = AccountId::new([3; 32]);
    let m = Message::Execute { caller, now: 0x0102, ix: vec![0xaa, 0xbb] };
    let mut expected = vec![1u8];
    expected.extend([3u8; 32]);
    expected.extend(0x0102u64.to_le_bytes());
    expected.extend(2u32.to_le_bytes());
    expected.extend([0xaa, 0xbb]);
    assert_eq!(borsh::to_vec(&m).unwrap(), expected);
}
