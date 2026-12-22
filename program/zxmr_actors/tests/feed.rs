//! The manual feed's handler against `twap_oracle`'s standard: the state it
//! keeps is `OracleState::Price`, and it answers `ReadPrice` as `twap_oracle`
//! does (`programs/twap_oracle/src/read_price.rs`).

use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};

use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{ReceiveInput, Response},
};
use twap_oracle_core::{OraclePrice, OracleState, PriceReply, ReadPrice};
use zxmr_actors::feed::handle_message;
use zxmr_program_types::feed::{feed_account, feed_seed, FeedMessage, FeedRoot, XMR_ASSET_ID};
use zxmr_program_types::state_account;

const PROGRAM: AccountId = AccountId::new([0xfe; 32]);
const POSTER: [u8; 32] = [7; 32];
const QUOTE: [u8; 32] = [0xc0; 32];
const READER: Actor = Actor::new(AccountId::new([0x11; 32]), AccountId::new([0x22; 32]));

fn feed() -> AccountId {
    AccountId::new(feed_account(PROGRAM.value(), &POSTER, &XMR_ASSET_ID, &QUOTE))
}

fn root() -> AccountId {
    AccountId::new(state_account(PROGRAM.value()))
}

fn run(
    receiver: AccountId,
    from: Option<Actor>,
    grants: &[Actor],
    pre: Vec<u8>,
    message: &impl borsh::BorshSerialize,
) -> Response {
    let input = ReceiveInput {
        receiver: Actor::new(receiver, PROGRAM),
        from,
        grants: grants.iter().copied().collect::<BTreeSet<_>>(),
        pre_state: ActorState::from(pre),
        message: borsh::to_vec(message).unwrap(),
    };
    handle_message(&input)
}

fn poster_actor() -> Actor {
    Actor::new(AccountId::new(POSTER), PROGRAM)
}

fn started() -> OraclePrice {
    OraclePrice {
        base_asset: AccountId::new(XMR_ASSET_ID),
        quote_asset: AccountId::new(QUOTE),
        price: 0,
        timestamp: 0,
        source_id: AccountId::new(POSTER),
        confidence_interval: 0,
    }
}

fn posted(price: u128, at: u64) -> OraclePrice {
    OraclePrice { price, timestamp: at, confidence_interval: 5, ..started() }
}

fn init() -> Response {
    run(
        feed(),
        Some(Actor::new(root(), PROGRAM)),
        &[],
        vec![],
        &FeedMessage::Init { creator: POSTER, base: XMR_ASSET_ID, quote: QUOTE },
    )
}

fn panics(f: impl FnOnce() -> Response) -> String {
    let e = catch_unwind(AssertUnwindSafe(f)).expect_err("the message is refused");
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap()
}

#[test]
fn a_new_feed_holds_oracle_states_price_with_no_price() {
    assert_eq!(init(), Response::set_state(OracleState::Price(started()).encode()));
    // The bytes twap_oracle's own reader takes: the tag, then the fields.
    assert_eq!(init().post_state.unwrap().as_ref()[0], 2);
}

#[test]
fn a_post_by_its_poster_keeps_the_standard_state() {
    let held = OracleState::Price(started()).encode();
    let post = FeedMessage::Post { poster: POSTER, now: 1_000, price: 33, confidence: 5 };
    let r = run(feed(), None, &[poster_actor()], held.clone(), &post);
    assert_eq!(r.post_state, Some(ActorState::from(OracleState::Price(posted(33, 1_000)).encode())));
    assert!(r.validity.timestamps.is_valid_for(1_000) && !r.validity.timestamps.is_valid_for(999));
    // Not another's, not unsigned, not zero, not older than what it holds.
    let other = FeedMessage::Post { poster: [8; 32], now: 1_000, price: 33, confidence: 0 };
    assert!(panics(|| run(feed(), None, &[Actor::new(AccountId::new([8; 32]), PROGRAM)], held.clone(), &other))
        .contains("only its poster"));
    assert!(panics(|| run(feed(), None, &[], held.clone(), &post)).contains("must sign"));
    let zero = FeedMessage::Post { poster: POSTER, now: 1_000, price: 0, confidence: 0 };
    assert!(panics(|| run(feed(), None, &[poster_actor()], held.clone(), &zero)).contains("more than zero"));
    let later = OracleState::Price(posted(33, 2_000)).encode();
    assert!(panics(|| run(feed(), None, &[poster_actor()], later, &post)).contains("older"));
}

#[test]
fn it_answers_read_price_with_the_price_to_the_sender_as_twap_oracle_does() {
    let held = OracleState::Price(posted(33, 1_000)).encode();
    let r = run(feed(), Some(READER), &[], held, &ReadPrice);
    // `read_price.rs`: `Response::keep_state().send_sync(reader, &PriceReply { price })`.
    assert_eq!(r, Response::keep_state().send_sync(READER, &PriceReply { price: posted(33, 1_000) }));
    // A feed that holds no price yet answers with the zero price, which the consumer refuses.
    let r = run(feed(), Some(READER), &[], OracleState::Price(started()).encode(), &ReadPrice);
    assert_eq!(r, Response::keep_state().send_sync(READER, &PriceReply { price: started() }));
}

#[test]
fn a_read_that_is_not_of_a_price_actor_or_has_no_sender_is_refused() {
    let held = OracleState::Price(posted(33, 1_000)).encode();
    assert!(panics(|| run(feed(), None, &[], held.clone(), &ReadPrice)).contains("needs a sender"));
    assert!(panics(|| run(feed(), Some(READER), &[], vec![], &ReadPrice)).contains("not a price actor"));
    // The root holds the list of feeds, not a price.
    let list = borsh::to_vec(&FeedRoot { feeds: vec![feed().into_value()] }).unwrap();
    assert!(panics(|| run(root(), Some(READER), &[], list, &ReadPrice)).contains("not the root"));
    // Another actor of the oracle: a tick actor's state is not a price.
    let tick = vec![0u8; 40];
    assert!(panics(|| run(feed(), Some(READER), &[], tick, &ReadPrice)).contains("not a price actor"));
}

#[test]
fn read_price_is_not_a_feed_message() {
    assert!(borsh::from_slice::<FeedMessage>(&ReadPrice::BYTES).is_err());
    assert_eq!(ReadPrice::BYTES.len(), 8);
}

#[test]
fn a_feeds_account_is_the_programs_own_pda_of_its_poster_and_pair() {
    // Our seeds, not twap_oracle's: the standard fixes none, a consumer pins the account.
    let seed = feed_seed(&POSTER, &XMR_ASSET_ID, &QUOTE);
    assert_eq!(
        feed(),
        AccountId::for_public_pda(&PROGRAM, &lee_core::program::PdaSeed::new(seed)),
        "the PDA LEZ derives"
    );
}
