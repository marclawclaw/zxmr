//! The manual price-feed program (`methods/guest/src/bin/feed.rs`): price
//! accounts in the common format ([`PriceAccount`], RFP-019's
//! `OraclePriceAccount`) whose prices a person types in. **Testnet only**:
//! a feed's price is its poster's word.
//!
//! # Actors
//!
//! * the *root*, seed [`crate::STATE_SEED`] ([`crate::state_account`] of the
//!   feed program), holds [`FeedRoot`]: every feed created, so a client lists
//!   them without an indexer. It is created by the first [`FeedMessage::Create`].
//! * each *feed*, seed [`feed_seed`] ([`feed_account`]): one per poster and
//!   pair, its data exactly the borsh of a [`PriceAccount`] with
//!   `source_id` the poster. Only the poster's signature changes it
//!   ([`FeedMessage::Post`]).
//!
//! # How the bridge reads a feed
//!
//! An actor reads only its own state, so a bridge message carries a copy of
//! each feed it reads as a claim keyed [`feed_key`] (`zxmr_core::tags::FEED`,
//! the feed's program and account), which the bridge loads read-only. The
//! bridge's root then sends the feed's actor, under the program the market
//! names, a [`FeedMessage::Expect`] with that copy, in the same transaction:
//! the feed checks it holds exactly that, so a forged copy, or a copy of an
//! account held by another program, fails the transaction.

use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use sha2::{Digest, Sha256};
pub use zxmr_core::{feed::price_of, PriceAccount, XMR_ASSET_ID};

use crate::AccountId;

/// The messages of the feed program, borsh-encoded: the tag byte is the
/// variant index.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum FeedMessage {
    /// Create the feed of `base` in `quote` posted by `creator`, who signs.
    /// Sent to the creator's own actor under the feed program, which hands
    /// it to the root by naming the root's seed (admitting the root on the
    /// first create); the root adds the feed to its list and starts the
    /// feed's account ([`FeedMessage::Init`]). Refused if that feed exists.
    Create {
        /// The poster; it signs.
        creator: AccountId,
        /// The priced asset ([`XMR_ASSET_ID`] for zXMR).
        base: AccountId,
        /// The asset it is priced in: a token definition, or
        /// `zxmr_core::NATIVE_TOKEN`.
        quote: AccountId,
    },
    /// From the root to a new feed's actor: start it with no price.
    Init {
        /// The poster.
        creator: AccountId,
        /// The priced asset.
        base: AccountId,
        /// The quote asset.
        quote: AccountId,
    },
    /// Post a price to the feed actor the message is sent to: `poster`,
    /// the feed's `source_id`, signs. The price is observed at `now` (LEZ
    /// milliseconds): the transaction is valid only in blocks stamped in
    /// `[now, now + MAX_CLOCK_SKEW)`, as the bridge's messages are.
    Post {
        /// The feed's poster; it signs.
        poster: AccountId,
        /// The observation's time, the account's `timestamp`.
        now: u64,
        /// Quote raw units per base raw unit, Q64.64 ([`price_of`]); not zero.
        price: u128,
        /// The band's half-width, same unit; zero for none.
        confidence: u128,
    },
    /// From another program, in the same transaction: check this feed holds
    /// exactly `data` (`None`: nothing). Changes nothing.
    Expect {
        /// What the reader read.
        data: Option<Vec<u8>>,
    },
}

/// The feed program's root: every feed created, in creation order.
#[derive(Clone, Debug, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FeedRoot {
    /// The feeds' accounts.
    pub feeds: Vec<AccountId>,
}

/// The PDA seed of the feed of `base` in `quote` posted by `creator`.
pub fn feed_seed(creator: &AccountId, base: &AccountId, quote: &AccountId) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"zxmr/feed/v1");
    h.update(creator);
    h.update(base);
    h.update(quote);
    h.finalize().into()
}

/// The account of the feed of `base` in `quote` posted by `creator`, under
/// the feed program `program`.
pub fn feed_account(program: &AccountId, creator: &AccountId, base: &AccountId, quote: &AccountId) -> AccountId {
    crate::pda(program, &feed_seed(creator, base, quote))
}

/// The claim key under which a bridge message carries the feed `account`
/// of the oracle program `program`: `zxmr_core::tags::FEED`, then the borsh
/// of `(program, account)`.
pub fn feed_key(program: &AccountId, account: &AccountId) -> Vec<u8> {
    let mut k = Vec::with_capacity(65);
    k.push(zxmr_core::tags::FEED);
    k.extend_from_slice(program);
    k.extend_from_slice(account);
    k
}

/// The `(program, account)` a claim key names, if it is a feed's.
pub fn parse_feed_key(key: &[u8]) -> Option<(AccountId, AccountId)> {
    let (&tag, rest) = key.split_first()?;
    if tag != zxmr_core::tags::FEED || rest.len() != 64 {
        return None;
    }
    Some((rest[..32].try_into().ok()?, rest[32..].try_into().ok()?))
}

/// Whether a claim key names a feed's account rather than a bridge record.
pub fn is_feed_key(key: &[u8]) -> bool {
    parse_feed_key(key).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xmr_has_the_documented_asset_id() {
        let id: [u8; 32] = Sha256::digest(b"logos:asset:XMR").into();
        assert_eq!(id, XMR_ASSET_ID);
    }

    #[test]
    fn feed_keys_name_a_program_and_an_account() {
        let k = feed_key(&[1; 32], &[2; 32]);
        assert_eq!(parse_feed_key(&k), Some(([1; 32], [2; 32])));
        assert!(is_feed_key(&k));
        assert!(!is_feed_key(&k[..64]));
        assert!(!is_feed_key(&[zxmr_core::tags::MARKET; 65]));
        // As the bridge's table stores the key: the tag, then borsh of the pair.
        let mut stored = vec![zxmr_core::tags::FEED];
        stored.extend(borsh::to_vec(&([1u8; 32], [2u8; 32])).unwrap());
        assert_eq!(k, stored);
    }

    #[test]
    fn one_feed_per_poster_and_pair() {
        let p = [7; 32];
        let a = feed_account(&p, &[1; 32], &XMR_ASSET_ID, &[0; 32]);
        assert_ne!(a, feed_account(&p, &[1; 32], &XMR_ASSET_ID, &[3; 32]));
        assert_ne!(a, feed_account(&p, &[2; 32], &XMR_ASSET_ID, &[0; 32]));
        assert_ne!(a, feed_account(&[8; 32], &[1; 32], &XMR_ASSET_ID, &[0; 32]));
    }
}
