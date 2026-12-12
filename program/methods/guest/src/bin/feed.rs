//! The manual price-feed program on LEZ: price accounts in the common format
//! (RFP-019's `OraclePriceAccount`, `zxmr_core::PriceAccount`) whose prices
//! their poster types in. **Testnet only**: a feed's price is one person's
//! word. A TWAP or RedStone feed writes the same account, and a market reads
//! it the same way. See `zxmr_program_types::feed` for the messages and the
//! actors.
//!
//! A refused message panics: the transaction fails and changes nothing.

use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};
use zxmr_program_types::feed::{feed_account, feed_seed, FeedMessage, FeedRoot, PriceAccount};
use zxmr_program_types::{state_seed, MAX_CLOCK_SKEW};

lee_core::actor_entrypoint!(handle_message);

fn handle_message(input: &ReceiveInput, message: FeedMessage) -> Response {
    let program = input.receiver.program_account_id;
    let root = Actor::new(AccountId::new(zxmr_program_types::state_account(program.value())), program);
    match message {
        FeedMessage::Create { creator, base, quote } if input.receiver != root => {
            // The creator's own actor, which the transaction signs for,
            // hands the message to the root by naming its seed: that
            // admits the root, which has no account before the first feed.
            assert_eq!(input.receiver, Actor::new(AccountId::new(creator), program), "feed: create goes to the creator");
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
            let account = PriceAccount {
                base_asset: base,
                quote_asset: quote,
                price: 0,
                timestamp: 0,
                source_id: creator,
                confidence_interval: 0,
            };
            Response::set_state(borsh::to_vec(&account).expect("encodes"))
        }
        FeedMessage::Post { poster, now, price, confidence } => {
            assert_ne!(input.receiver, root, "feed: post to a feed");
            assert!(!input.pre_state.is_empty(), "feed: no such feed");
            let mut account: PriceAccount = decode(&input.pre_state, "feed");
            assert_eq!(account.source_id, poster, "feed: only its poster posts to a feed");
            require_signer(input, poster);
            assert!(price > 0, "feed: a price is more than zero");
            assert!(now >= account.timestamp, "feed: older than the price it holds");
            account.price = price;
            account.timestamp = now;
            account.confidence_interval = confidence;
            Response::set_state(borsh::to_vec(&account).expect("encodes"))
                .try_timestamp_window(now..now.saturating_add(MAX_CLOCK_SKEW))
                .expect("feed: time window")
        }
        FeedMessage::Expect { data } => {
            let held: &[u8] = &input.pre_state;
            assert_eq!(data.as_deref().unwrap_or(&[]), held, "feed: the account does not hold what was read");
            Response::keep_state()
        }
    }
}

fn decode<T: borsh::BorshDeserialize>(data: &[u8], what: &str) -> T {
    borsh::from_slice(data).unwrap_or_else(|e| panic!("feed: {what} encoding: {e}"))
}

/// The transaction carries `who`'s signature over its actor under this program.
fn require_signer(input: &ReceiveInput, who: [u8; 32]) {
    let actor = Actor::new(AccountId::new(who), input.receiver.program_account_id);
    assert!(input.grants.contains(&actor), "feed: {} must sign and declare its actor under this program", actor.account_id);
}
