//! LEZ's standard price read, and the manual price-feed program
//! (`methods/guest/src/bin/feed.rs`) that follows it.
//!
//! # The standard
//!
//! LEZ's oracle standard is defined in lez-programs, `twap_oracle_core`
//! (pinned here at `90d121c`, `programs/twap_oracle/core/src/lib.rs`) and used
//! by its stablecoin (`programs/stablecoin/src/oracle.rs`):
//!
//! * a price is an `OraclePrice`: `base_asset`, `quote_asset`, a Q64.64
//!   `price`, a `timestamp`, a `source_id` and a `confidence_interval`
//!   ([`PriceAccount`] is the same, field for field);
//! * a price actor's state is `OracleState::Price(OraclePrice)`: the tag
//!   byte 2, then the price ([`PriceAccount::to_state`]);
//! * a program cannot read another's account, so it sends the price actor
//!   `ReadPrice` (the fixed 8 bytes `sha256("lez_oracle::ReadPrice")[..8]`),
//!   and the actor replies, in the same transaction, with a `PriceReply {
//!   price }` (the borsh of the `OraclePrice`) to the sender. A consumer
//!   takes the reply only from the actor it pinned, account and program.
//!
//! Any program that answers `ReadPrice` so is a feed, `twap_oracle` and this
//! one alike. The bridge pins a market's feed by account and program
//! (`zxmr_core::CollateralSpec`) and reads it with `ReadPrice`.
//!
//! # The manual feed
//!
//! Price accounts whose prices their poster types in. **Testnet only**:
//! a feed's price is its poster's word. It answers `ReadPrice` as
//! `twap_oracle` does, and keeps its prices as `OracleState::Price`.
//!
//! * the *root*, seed [`crate::STATE_SEED`] ([`crate::state_account`] of the
//!   feed program), holds [`FeedRoot`]: every feed created, so a client lists
//!   them without an indexer. It is created by the first [`FeedMessage::Create`].
//! * each *feed*, seed [`feed_seed`] ([`feed_account`]): one per poster and
//!   pair, holding a [`PriceAccount`] (as [`PriceAccount::to_state`]) with
//!   `source_id` the poster. Only the poster's signature changes it
//!   ([`FeedMessage::Post`]). The seed is the program's own: the standard
//!   fixes none, as a consumer pins the account.
//!
//! # How the bridge reads a feed
//!
//! The bridge's root sends the feed's actor `ReadPrice` and takes the
//! `PriceReply`, from that actor only (see the crate's docs). A client reads
//! the feed's account only to dry-run: its claims carry the feed under
//! [`feed_key`] (`zxmr_core::tags::FEED`, the feed's program and account),
//! which names the actor to ask.

use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use sha2::{Digest, Sha256};
pub use zxmr_core::{feed::price_of, PriceAccount, XMR_ASSET_ID};

/// `ReadPrice`, LEZ's standard price request
/// (`twap_oracle_core::ReadPrice::BYTES`): `sha256("lez_oracle::ReadPrice")[..8]`.
pub const READ_PRICE: [u8; 8] = [79, 122, 236, 94, 108, 240, 101, 249];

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

/// The claim key under which a bridge message names the feed `account` of
/// the oracle program `program`, which its run read: `zxmr_core::tags::FEED`,
/// then the borsh of `(program, account)`.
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
