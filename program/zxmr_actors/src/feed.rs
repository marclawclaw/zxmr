//! The manual price-feed program on LEZ, following LEZ's oracle standard:
//! each feed's state is `OracleState::Price(OraclePrice)`
//! (`twap_oracle_core`), whose price its poster types in, and it answers
//! `ReadPrice` with a `PriceReply` as `twap_oracle` does. **Testnet only**: a
//! feed's price is one person's word. See `zxmr_program_types::feed` for the
//! messages, the actors and the standard.
//!
//! A refused message panics: the transaction fails and changes nothing.

use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};
use twap_oracle_core::{OraclePrice, OracleState, PriceReply, ReadPrice};
use zxmr_program_types::feed::{feed_account, feed_seed, FeedMessage, FeedRoot};
use zxmr_program_types::{state_account, state_seed, MAX_CLOCK_SKEW};

/// The guest's entry point: `ReadPrice` from any sender, else a
/// [`FeedMessage`].
pub fn handle_message(input: &ReceiveInput) -> Response {
    if ReadPrice::matches(&input.message) {
        return read_price(input);
    }
    let message: FeedMessage =
        borsh::from_slice(&input.message).unwrap_or_else(|e| panic!("feed: message encoding: {e}"));
    handle(input, message)
}

/// At a feed: reply with the price to the sender, as `twap_oracle` does.
fn read_price(input: &ReceiveInput) -> Response {
    let reader = input.from.expect("feed: ReadPrice needs a sender to reply to");
    let program = input.receiver.program_account_id;
    assert_ne!(
        input.receiver.account_id,
        AccountId::new(state_account(program.value())),
        "feed: read a feed, not the root"
    );
    let price = price_state(input).expect("feed: receiver is not a price actor");
    Response::keep_state().send_sync(reader, &PriceReply { price })
}

fn handle(input: &ReceiveInput, message: FeedMessage) -> Response {
    let program = input.receiver.program_account_id;
    let root = Actor::new(AccountId::new(state_account(program.value())), program);
    match message {
        FeedMessage::Create { creator, base, quote } if input.receiver != root => {
            // The creator's own actor, which the transaction signs for,
            // hands the message to the root by naming its seed: that
            // admits the root, which has no account before the first feed.
            assert_eq!(
                input.receiver,
                Actor::new(AccountId::new(creator), program),
                "feed: create goes to the creator"
            );
            require_signer(input, creator);
            Response::keep_state().send(
                SyncMessage::new(root, &FeedMessage::Create { creator, base, quote })
                    .with_pda_seeds([PdaSeed::new(state_seed())])
                    .with_grants([input.receiver]),
            )
        }
        FeedMessage::Create { creator, base, quote } => {
            assert_eq!(input.from, Some(Actor::new(AccountId::new(creator), program)), "feed: create from the creator");
            let mut list: FeedRoot =
                if input.pre_state.is_empty() { FeedRoot::default() } else { decode(&input.pre_state, "root") };
            let feed = feed_account(program.value(), &creator, &base, &quote);
            assert!(!list.feeds.contains(&feed), "feed: this feed exists");
            list.feeds.push(feed);
            let to = Actor::new(AccountId::new(feed), program);
            Response::set_state(borsh::to_vec(&list).expect("encodes")).send(
                SyncMessage::new(to, &FeedMessage::Init { creator, base, quote })
                    .with_pda_seeds([PdaSeed::new(feed_seed(&creator, &base, &quote))]),
            )
        }
        FeedMessage::Init { creator, base, quote } => {
            assert_eq!(input.from, Some(root), "feed: feeds are started by the root");
            assert!(input.pre_state.is_empty(), "feed: this feed exists");
            let price = OraclePrice {
                base_asset: AccountId::new(base),
                quote_asset: AccountId::new(quote),
                price: 0,
                timestamp: 0,
                source_id: AccountId::new(creator),
                confidence_interval: 0,
            };
            Response::set_state(OracleState::Price(price).encode())
        }
        FeedMessage::Post { poster, now, price, confidence } => {
            assert_ne!(input.receiver, root, "feed: post to a feed");
            assert!(!input.pre_state.is_empty(), "feed: no such feed");
            let mut account = price_state(input).expect("feed: not a price account");
            assert_eq!(account.source_id, AccountId::new(poster), "feed: only its poster posts to a feed");
            require_signer(input, poster);
            assert!(price > 0, "feed: a price is more than zero");
            assert!(now >= account.timestamp, "feed: older than the price it holds");
            account.price = price;
            account.timestamp = now;
            account.confidence_interval = confidence;
            Response::set_state(OracleState::Price(account).encode())
                .try_timestamp_window(now..now.saturating_add(MAX_CLOCK_SKEW))
                .expect("feed: time window")
        }
    }
}

/// The price a feed's state holds, if it holds one.
fn price_state(input: &ReceiveInput) -> Option<OraclePrice> {
    match borsh::from_slice::<OracleState>(&input.pre_state) {
        Ok(OracleState::Price(p)) => Some(p),
        _ => None,
    }
}

fn decode<T: borsh::BorshDeserialize>(data: &[u8], what: &str) -> T {
    borsh::from_slice(data).unwrap_or_else(|e| panic!("feed: {what} encoding: {e}"))
}

/// The transaction carries `who`'s signature over its actor under this program.
fn require_signer(input: &ReceiveInput, who: [u8; 32]) {
    let actor = Actor::new(AccountId::new(who), input.receiver.program_account_id);
    assert!(
        input.grants.contains(&actor),
        "feed: {} must sign and declare its actor under this program",
        actor.account_id
    );
}
