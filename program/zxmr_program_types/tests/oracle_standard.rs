//! The bytes of LEZ's oracle standard, against its own types: lez-programs'
//! `twap_oracle_core` (rev 90d121c). What a price account holds, the price a
//! reply carries and the request that asks for it must be what `twap_oracle`
//! writes, replies with and answers, so that a program that reads the one
//! reads the other.

use lee_core::account::AccountId;
use sha2::{Digest, Sha256};
use twap_oracle_core::{OraclePrice, OracleState, PriceReply, ReadPrice};
use zxmr_program_types::{
    feed::{feed_key, price_of, PriceAccount, READ_PRICE, XMR_ASSET_ID},
    split_feed_claims, Claim, Message, PriceRead, ReadError, Root, State, TokenPrograms, MAX_CLOCK_SKEW,
    MAX_PROVING_SKEW,
};

fn oracle_price() -> OraclePrice {
    OraclePrice {
        base_asset: AccountId::new(XMR_ASSET_ID),
        quote_asset: AccountId::new([2; 32]),
        price: price_of(300_000_000).unwrap(),
        timestamp: 1_700_000_000_123,
        source_id: AccountId::new([5; 32]),
        confidence_interval: 77,
    }
}

fn ours() -> PriceAccount {
    let p = oracle_price();
    PriceAccount {
        base_asset: *p.base_asset.value(),
        quote_asset: *p.quote_asset.value(),
        price: p.price,
        timestamp: p.timestamp,
        source_id: *p.source_id.value(),
        confidence_interval: p.confidence_interval,
    }
}

#[test]
fn a_price_account_is_what_twap_oracle_writes_for_its_price_actor() {
    let theirs = OracleState::Price(oracle_price()).encode();
    assert_eq!(ours().to_state(), theirs);
    assert_eq!(theirs[0], 2, "the Price variant's tag");
    // And reads what it writes, field for field.
    assert_eq!(PriceAccount::from_state(&theirs), Some(ours()));
    let OracleState::Price(back) = borsh::from_slice(&ours().to_state()).unwrap() else { panic!("a price") };
    assert_eq!(back, oracle_price());
}

#[test]
fn the_other_accounts_of_the_oracle_are_not_prices() {
    // A current-tick actor's and an observations actor's states carry tags 0
    // and 1; we do not read them as prices, however they continue.
    let theirs = OracleState::Price(oracle_price()).encode();
    for tag in [0u8, 1] {
        let mut other = theirs.clone();
        other[0] = tag;
        assert_eq!(PriceAccount::from_state(&other), None);
    }
}

#[test]
fn the_reply_is_the_price_and_the_request_is_the_standards_eight_bytes() {
    let reply = borsh::to_vec(&PriceReply { price: oracle_price() }).unwrap();
    assert_eq!(reply, borsh::to_vec(&ours()).unwrap(), "a PriceReply is the bare price");
    assert_eq!(READ_PRICE, ReadPrice::BYTES);
    assert_eq!(borsh::to_vec(&ReadPrice).unwrap(), READ_PRICE);
    let hash: [u8; 32] = Sha256::digest(b"lez_oracle::ReadPrice").into();
    assert_eq!(hash[..8], READ_PRICE);
}

#[test]
fn the_clock_skew_a_price_may_be_dated_ahead_follows_the_message_kind() {
    // Execute: the sender's `now` may trail the block by MAX_CLOCK_SKEW; ExecuteChecked: by MAX_PROVING_SKEW.
    assert_eq!(zxmr_core::PRICE_CLOCK_SKEW, MAX_CLOCK_SKEW);
    assert_eq!(zxmr_core::PRICE_PROVING_SKEW, MAX_PROVING_SKEW);
    assert_eq!(zxmr_core::PRICE_STATE_TAG, 2);
}

fn root() -> Root {
    Root {
        head: State::new().program.head(),
        admin: [1; 32],
        tokens: TokenPrograms { token: [2; 32], ata: [3; 32] },
        reads: vec![],
    }
}

#[test]
fn the_root_takes_a_reply_only_from_an_actor_it_asked_and_only_once() {
    let (p, a) = ([7; 32], [8; 32]);
    let mut root = root();
    root.start_reads(&[(p, a)]).unwrap();
    assert!(root.awaits(&p, &a));
    // Not the same account under another program, nor another account.
    assert_eq!(root.accept_reply(&[9; 32], &a, ours()), Err(ReadError::NotAsked));
    assert_eq!(root.accept_reply(&p, &[9; 32], ours()), Err(ReadError::NotAsked));
    assert_eq!(root.take_reads(), Err(ReadError::Unanswered));
    root.accept_reply(&p, &a, ours()).unwrap();
    assert!(!root.awaits(&p, &a), "it answered");
    assert_eq!(root.accept_reply(&p, &a, ours()), Err(ReadError::Answered));
    assert_eq!(root.take_reads(), Ok(vec![(p, a, ours())]));
    assert!(root.reads.is_empty(), "the reads are over");
    assert_eq!(root.take_reads(), Ok(vec![]));
}

#[test]
fn the_reads_of_one_message_at_a_time_and_each_feed_once() {
    let mut root = root();
    assert_eq!(root.start_reads(&[([1; 32], [2; 32]), ([1; 32], [2; 32])]), Err(ReadError::Twice));
    assert!(root.reads.is_empty());
    root.start_reads(&[([1; 32], [2; 32]), ([1; 32], [3; 32])]).unwrap();
    assert_eq!(root.start_reads(&[([4; 32], [5; 32])]), Err(ReadError::Busy));
    assert_eq!(
        root.reads,
        vec![
            PriceRead { program: [1; 32], account: [2; 32], price: None },
            PriceRead { program: [1; 32], account: [3; 32], price: None },
        ]
    );
}

#[test]
fn feed_claims_name_the_actors_to_ask_and_leave_the_records() {
    let record = Claim { key: vec![0x10, 1], value: Some(vec![5]) };
    let feed = Claim { key: feed_key(&[7; 32], &[8; 32]), value: Some(vec![9, 9, 9]) };
    let (records, feeds) = split_feed_claims(vec![record.clone(), feed]);
    assert_eq!(records, vec![record]);
    assert_eq!(feeds, vec![([7; 32], [8; 32])]);
}

#[test]
fn a_resume_message_is_the_seventh_variant_with_its_bytes() {
    let m = Message::Resume { message: vec![0xaa, 0xbb] };
    let mut expected = vec![6u8];
    expected.extend(2u32.to_le_bytes());
    expected.extend([0xaa, 0xbb]);
    assert_eq!(borsh::to_vec(&m).unwrap(), expected);
}
