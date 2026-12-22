//! Price feeds: the actors a market reads the price of XMR from.
//!
//! A feed is an actor of an oracle program that answers LEZ's standard price
//! read, `ReadPrice`, with a `PriceReply` holding a [`PriceAccount`]: LEZ's
//! standard price shape (`twap_oracle_core::OraclePrice`, lez-programs at
//! `90d121c`): the priced asset, the quote asset, a Q64.64 price in raw
//! units, the time of the observation, who produced it and a confidence
//! band. The feed's account holds it as `OracleState::Price(OraclePrice)`
//! ([`PriceAccount::to_state`]), which is what a client reads off-chain.
//! The bridge's program asks with `ReadPrice` and takes the price from the
//! reply of the actor the market pins, and from no one else. zXMR reads
//! the price under a profile
//! ([docs/oracle-feeds.md](../../docs/oracle-feeds.md)):
//!
//! * `base_asset` is [`XMR_ASSET_ID`] and `quote_asset` the collateral's
//!   token ([`crate::NATIVE_TOKEN`] for LEZ's native token). Assets are
//!   compared by id, never by symbol.
//! * `price` is quote raw units per **piconero**, Q64.64:
//!   [`collateral_per_xmr`] turns it into the collateral units per XMR the
//!   bridge computes with.
//! * `timestamp` is the observation's time on the bridge's clock
//!   (milliseconds on LEZ). At every read it is no older than the market's
//!   `max_price_age` and not after the message's `now` by more than
//!   [`PRICE_CLOCK_SKEW`] (the sender's clock may trail the block's), or
//!   [`PRICE_PROVING_SKEW`] for an instruction proved off the root.
//!
//! Each [`crate::CollateralSpec`] names its feed by account *and* by the
//! program that owns it, so the market pins the producer: a copy of the
//! account made by another program is not the feed.

use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use monero_lightclient::{wide::mul_div, PICONERO_PER_XMR};
use serde::{Deserialize, Serialize};

use crate::{AccountId, Time};

/// The asset id of XMR in price accounts: SHA-256 of `"logos:asset:XMR"`.
/// XMR is not a LEZ token, so it has no definition account; this constant
/// is its canonical id until the RFP-019/020 owners agree on a registry.
pub const XMR_ASSET_ID: AccountId = [
    0x93, 0xec, 0xf6, 0x43, 0x45, 0xdb, 0x74, 0xb8, 0xb6, 0x06, 0x8b, 0xad, 0xcf, 0x9e, 0x83, 0xa4, 0x96, 0x65, 0xd4,
    0x03, 0x1c, 0x59, 0xbc, 0x86, 0x31, 0xd7, 0xe5, 0x53, 0xb3, 0x62, 0xea, 0x99,
];

/// The fractional bits of [`PriceAccount::price`].
pub const PRICE_FRACTIONAL_BITS: u32 = 64;

/// How far after a message's `now` a price's timestamp may be: a price is
/// observed before the block that carries the message, and the message's
/// `now` is the sender's, up to this much behind the block's. It is the
/// program's `MAX_CLOCK_SKEW` (a test in `zxmr_program_types` pins that).
/// It holds for an instruction that runs in the root's own transaction.
pub const PRICE_CLOCK_SKEW: Time = 120_000;

/// [`PRICE_CLOCK_SKEW`] for an instruction proved off the root
/// ([`crate::Program::execute_checked`]): its `now` is the proof's time,
/// which may trail the block that carries the run by the program's
/// `MAX_PROVING_SKEW` (a test in `zxmr_program_types` pins that). A price
/// posted between the proof and the block is no reason to refuse it.
pub const PRICE_PROVING_SKEW: Time = 3_600_000;

/// The tag of `OracleState::Price` in `twap_oracle_core`'s `OracleState`
/// (`CurrentTick` 0, `PriceObservations` 1, `Price` 2): the first byte of
/// a price account's data.
pub const PRICE_STATE_TAG: u8 = 2;

/// LEZ's standard price, `twap_oracle_core::OraclePrice` (borsh, field for
/// field): the value of one raw unit of `base_asset` in raw units of
/// `quote_asset`. A price account holds it behind the tag byte
/// [`PRICE_STATE_TAG`] ([`PriceAccount::to_state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct PriceAccount {
    /// The priced asset ([`XMR_ASSET_ID`] for the feeds zXMR reads).
    pub base_asset: AccountId,
    /// The asset the price is in: a token's definition account, or
    /// [`crate::NATIVE_TOKEN`].
    pub quote_asset: AccountId,
    /// Quote raw units per base raw unit, Q64.64. Zero: no valid price.
    pub price: u128,
    /// When the price was observed (the clock's milliseconds on LEZ).
    pub timestamp: Time,
    /// Who produced it: for the manual feed, the account that posts.
    pub source_id: AccountId,
    /// Half-width of the band around `price`, in the same unit; zero when
    /// the source gives none.
    pub confidence_interval: u128,
}

/// A price account's data, as the bridge stores and loads it: the tag
/// [`PRICE_STATE_TAG`], then the price (`OracleState::Price`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PriceState(pub PriceAccount);

impl BorshSerialize for PriceState {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        writer.write_all(&[PRICE_STATE_TAG])?;
        BorshSerialize::serialize(&self.0, writer)
    }
}

impl BorshDeserialize for PriceState {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        let mut tag = [0u8];
        reader.read_exact(&mut tag)?;
        if tag[0] != PRICE_STATE_TAG {
            return Err(borsh::io::Error::new(borsh::io::ErrorKind::InvalidData, "not a price account"));
        }
        PriceAccount::deserialize_reader(reader).map(PriceState)
    }
}

impl PriceAccount {
    /// What a price account holds: `OracleState::Price(self)`, that is the
    /// tag [`PRICE_STATE_TAG`] and the borsh of the price.
    pub fn to_state(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(1 + 136);
        v.push(PRICE_STATE_TAG);
        v.extend(borsh::to_vec(self).expect("borsh serialization is infallible"));
        v
    }

    /// The price a price account's data holds: `None` if it is not
    /// `OracleState::Price` (another kind of account of the oracle, or not
    /// the oracle's at all). Bytes after the price are ignored, so that
    /// fields can be appended to it later.
    pub fn from_state(data: &[u8]) -> Option<Self> {
        match data.split_first() {
            Some((&PRICE_STATE_TAG, mut rest)) => <Self as BorshDeserialize>::deserialize(&mut rest).ok(),
            _ => None,
        }
    }

    /// A feed of XMR in `quote` by `source`, with no price yet.
    pub fn new_xmr(quote: AccountId, source: AccountId) -> Self {
        PriceAccount {
            base_asset: XMR_ASSET_ID,
            quote_asset: quote,
            price: 0,
            timestamp: 0,
            source_id: source,
            confidence_interval: 0,
        }
    }

    /// The price as collateral units per XMR, if it is one.
    pub fn collateral_per_xmr(&self) -> Option<u128> {
        collateral_per_xmr(self.price).filter(|&p| p > 0)
    }
}

/// Collateral units per XMR from a Q64.64 price per piconero, rounded down.
pub fn collateral_per_xmr(price: u128) -> Option<u128> {
    mul_div(price, u128::from(PICONERO_PER_XMR), 1u128 << PRICE_FRACTIONAL_BITS, false)
}

/// The Q64.64 price per piconero of `per_xmr` collateral units per XMR,
/// rounded up, so that [`collateral_per_xmr`] gives `per_xmr` back.
pub fn price_of(per_xmr: u128) -> Option<u128> {
    mul_div(per_xmr, 1u128 << PRICE_FRACTIONAL_BITS, u128::from(PICONERO_PER_XMR), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_round_trip_between_per_xmr_and_q64_per_piconero() {
        // docs/oracle-feeds.md's test vector: 3 tokens of 8 decimals per XMR.
        assert_eq!(price_of(300_000_000), Some(5_534_023_222_112_866));
        for per_xmr in [1u128, 7, 300_000_000, 100_000_000_000, 165_800_000, 10u128.pow(30)] {
            let q = price_of(per_xmr).unwrap();
            assert_eq!(collateral_per_xmr(q), Some(per_xmr), "{per_xmr}");
        }
        // One collateral unit per piconero is 10^12 per XMR, and 2^64 in Q64.64.
        assert_eq!(price_of(10u128.pow(12)), Some(1 << 64));
        assert_eq!(collateral_per_xmr(1 << 64), Some(10u128.pow(12)));
        // Too large for a Q64.64 price.
        assert_eq!(price_of(u128::MAX), None);
    }

    #[test]
    fn a_price_account_holds_the_price_behind_the_tag_of_oracle_states_price_variant() {
        let a = PriceAccount {
            base_asset: XMR_ASSET_ID,
            quote_asset: [2; 32],
            price: 3,
            timestamp: 4,
            source_id: [5; 32],
            confidence_interval: 6,
        };
        let state = a.to_state();
        assert_eq!(state[0], 2);
        assert_eq!(&state[1..], borsh::to_vec(&a).unwrap());
        assert_eq!(PriceAccount::from_state(&state), Some(a));
        // Bytes appended after the price are ignored.
        let mut longer = state.clone();
        longer.extend([9, 9]);
        assert_eq!(PriceAccount::from_state(&longer), Some(a));
        // The oracle's other accounts, an empty one, and the untagged struct are not prices.
        for tag in [0u8, 1, 3] {
            let mut other = state.clone();
            other[0] = tag;
            assert_eq!(PriceAccount::from_state(&other), None, "tag {tag}");
        }
        assert_eq!(PriceAccount::from_state(&[]), None);
        assert_eq!(PriceAccount::from_state(&borsh::to_vec(&a).unwrap()), None);
        assert_eq!(PriceAccount::from_state(&state[..state.len() - 1]), None);
    }

    #[test]
    fn a_price_account_encodes_as_lezs_standard_price() {
        let a = PriceAccount {
            base_asset: XMR_ASSET_ID,
            quote_asset: [2; 32],
            price: 3,
            timestamp: 4,
            source_id: [5; 32],
            confidence_interval: 6,
        };
        let b = borsh::to_vec(&a).unwrap();
        assert_eq!(b.len(), 32 + 32 + 16 + 8 + 32 + 16);
        assert_eq!(&b[..32], &XMR_ASSET_ID);
        assert_eq!(&b[64..80], &3u128.to_le_bytes());
        assert_eq!(&b[80..88], &4u64.to_le_bytes());
        assert_eq!(PriceAccount::new_xmr([2; 32], [5; 32]).collateral_per_xmr(), None);
    }
}
