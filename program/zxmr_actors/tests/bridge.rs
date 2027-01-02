//! The bridge's handler around its price reads: what the root accepts as a
//! reply, a `Resume` and a read in flight. (A full run, through a market and
//! a feed of another program, is `zxmr_program_core`'s tests.)

use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};

use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{ReceiveInput, Response},
};
use twap_oracle_core::{OraclePrice, PriceReply, ReadPrice};
use zxmr_actors::{bridge::handle_message, from_oracle, to_oracle};
use zxmr_program_types::{
    feed::{feed_key, XMR_ASSET_ID},
    state_account, Claim, Message, PriceRead, Root, State, TokenPrograms,
};

const PROGRAM: AccountId = AccountId::new([0x5a; 32]);
const FEEDS: AccountId = AccountId::new([0xfe; 32]);
const FEED: AccountId = AccountId::new([0x55; 32]);
const CALLER: [u8; 32] = [7; 32];

fn root_actor() -> Actor {
    Actor::new(AccountId::new(state_account(PROGRAM.value())), PROGRAM)
}

fn feed_actor() -> Actor {
    Actor::new(FEED, FEEDS)
}

fn price() -> OraclePrice {
    OraclePrice {
        base_asset: AccountId::new(XMR_ASSET_ID),
        quote_asset: AccountId::new([0xc0; 32]),
        price: 5_534_023_222_112_866,
        timestamp: 1_000,
        source_id: AccountId::new([9; 32]),
        confidence_interval: 0,
    }
}

fn root(reads: Vec<PriceRead>) -> Root {
    Root {
        head: State::new().program.head(),
        admin: [1; 32],
        tokens: TokenPrograms { token: [2; 32], ata: [3; 32] },
        reads,
    }
}

fn run(from: Option<Actor>, grants: &[Actor], root: &Root, message: &impl borsh::BorshSerialize) -> Response {
    let input = ReceiveInput {
        receiver: root_actor(),
        from,
        grants: grants.iter().copied().collect::<BTreeSet<_>>(),
        pre_state: ActorState::from(borsh::to_vec(root).unwrap()),
        message: borsh::to_vec(message).unwrap(),
    };
    handle_message(&input)
}

fn panics(f: impl FnOnce() -> Response) -> String {
    let e = catch_unwind(AssertUnwindSafe(f)).expect_err("the message is refused");
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap()
}

fn asking() -> Root {
    root(vec![PriceRead { program: *FEEDS.value(), account: *FEED.value(), price: None }])
}

fn execute(claims: Vec<Claim>) -> Message {
    Message::Execute { caller: CALLER, now: 1_000, ix: vec![], claims, attestation: None }
}

#[test]
fn the_standard_price_and_the_bridges_are_the_same_fields() {
    assert_eq!(to_oracle(&from_oracle(&price())), price());
    assert_eq!(borsh::to_vec(&from_oracle(&price())).unwrap(), borsh::to_vec(&price()).unwrap());
}

#[test]
fn a_message_that_reads_a_feed_asks_it_read_price_and_resumes_itself_with_its_grants() {
    let signer = Actor::new(AccountId::new(CALLER), PROGRAM);
    let record = Claim { key: vec![0x10, 1], value: Some(vec![5]) };
    let claims = vec![record.clone(), Claim { key: feed_key(FEEDS.value(), FEED.value()), value: None }];
    let r = run(None, &[signer], &root(vec![]), &execute(claims));
    // The feed is asked, in the same transaction, with the standard's bytes.
    let asked = &r.sync_messages[0];
    assert_eq!(asked.to, feed_actor());
    assert_eq!(asked.message, ReadPrice::BYTES);
    assert!(asked.grants.is_empty() && asked.pda_seeds.is_empty(), "the feed is lent nothing");
    // Then the root resumes: the message without the feed claim, the caller's grant lent.
    let resume = r.sync_messages.last().unwrap();
    assert_eq!(r.sync_messages.len(), 2);
    assert_eq!(resume.to, root_actor());
    assert_eq!(resume.grants, [signer].into());
    let Message::Resume { message } = borsh::from_slice(&resume.message).unwrap() else { panic!("a resume") };
    assert_eq!(borsh::from_slice::<Message>(&message).unwrap(), execute(vec![record]));
    // The root keeps who it asked.
    let kept: Root = borsh::from_slice(r.post_state.as_ref().unwrap()).unwrap();
    assert_eq!(kept, asking());
}

#[test]
fn the_message_must_be_signed_before_it_asks_anything() {
    let claims = vec![Claim { key: feed_key(FEEDS.value(), FEED.value()), value: None }];
    assert!(panics(|| run(None, &[], &root(vec![]), &execute(claims))).contains("must sign"));
}

#[test]
fn a_private_callers_run_is_lent_every_grant_its_message_came_with() {
    let own = |program| Actor::new(AccountId::new(CALLER), program);
    let me = own(PROGRAM);
    let signed: BTreeSet<_> = [me, own(AccountId::new([2; 32])), own(AccountId::new([3; 32]))].into();
    let message = Message::ProveChecks {
        checks: vec![],
        caller: CALLER,
        now: 1_000,
        ix: vec![9],
        claims: vec![],
        attestation: None,
    };
    let r = handle_message(&ReceiveInput {
        receiver: me,
        from: None,
        grants: signed.clone(),
        pre_state: ActorState::default(),
        message: borsh::to_vec(&message).unwrap(),
    });
    let [to_root] = &r.sync_messages[..] else { panic!("one message") };
    assert_eq!(to_root.to, root_actor());
    assert_eq!(to_root.grants, signed, "its token programs' too: the root spends its zXMR with them");
    let Message::ExecuteChecked { caller, .. } = borsh::from_slice(&to_root.message).unwrap() else { panic!("a run") };
    assert_eq!(caller, CALLER);
}

#[test]
fn one_message_reads_prices_at_a_time() {
    let signer = Actor::new(AccountId::new(CALLER), PROGRAM);
    let claims = vec![Claim { key: feed_key(FEEDS.value(), FEED.value()), value: None }];
    let busy = panics(|| run(None, &[signer], &asking(), &execute(claims)));
    assert!(busy.contains("already being read"), "{busy}");
}

#[test]
fn the_root_takes_the_reply_of_the_actor_it_asked() {
    let r = run(Some(feed_actor()), &[], &asking(), &PriceReply { price: price() });
    let kept: Root = borsh::from_slice(r.post_state.as_ref().unwrap()).unwrap();
    assert_eq!(kept.reads[0].price, Some(from_oracle(&price())));
    assert!(r.sync_messages.is_empty());
}

#[test]
fn a_reply_from_another_actor_than_the_one_asked_is_not_a_reply() {
    let reply = PriceReply { price: price() };
    // The same account of another program; another account of the same program.
    for from in [
        Actor::new(FEED, PROGRAM),
        Actor::new(FEED, AccountId::new([0xee; 32])),
        Actor::new(AccountId::new([1; 32]), FEEDS),
    ] {
        let refused = panics(|| run(Some(from), &[], &asking(), &reply));
        assert!(refused.contains("message must decode"), "{refused}");
    }
    // Nor one nobody asked, nor a second from the one that replied.
    assert!(panics(|| run(Some(feed_actor()), &[], &root(vec![]), &reply)).contains("message must decode"));
    let answered = root(vec![PriceRead { price: Some(from_oracle(&price())), ..asking().reads[0].clone() }]);
    assert!(panics(|| run(Some(feed_actor()), &[], &answered, &reply)).contains("message must decode"));
}

#[test]
fn only_the_root_resumes_a_message_and_not_before_the_feeds_replied() {
    let ix = borsh::to_vec(&zxmr_core::Instruction::Execute { market: 1, change: 2 }).unwrap();
    let run_it = Message::Execute { caller: CALLER, now: 1_000, ix, claims: vec![], attestation: None };
    let resume = Message::Resume { message: borsh::to_vec(&run_it).unwrap() };
    let signer = Actor::new(AccountId::new(CALLER), PROGRAM);
    // From the transaction or from a record: refused.
    for from in [None, Some(Actor::new(AccountId::new([1; 32]), PROGRAM))] {
        let refused = panics(|| run(from, &[signer], &asking(), &resume));
        assert!(refused.contains("only the root resumes"), "{refused}");
    }
    // From the root, with a feed still to reply: the transaction fails.
    let refused = panics(|| run(Some(root_actor()), &[signer], &asking(), &resume));
    assert!(refused.contains("a price feed did not reply"), "{refused}");
}
