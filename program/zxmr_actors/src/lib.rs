//! The zXMR LEZ program's actors as a library, so that their handlers run in
//! tests: [`bridge`] (the guest `zxmr`) and [`feed`] (the guest `feed`, the
//! manual price feed). Each guest is `actor_entrypoint!(raw` the handler`)`.
//!
//! Both follow LEZ's oracle standard (`twap_oracle_core`, lez-programs at
//! `90d121c`): the feed keeps `OracleState::Price` and answers `ReadPrice`
//! with a `PriceReply`; the bridge asks a market's feed `ReadPrice` and takes
//! the price from the `PriceReply` of that actor alone.

pub mod bridge;
pub mod feed;

use lee_core::account::AccountId;
use twap_oracle_core::OraclePrice;
use zxmr_core::PriceAccount;

/// The standard price as the bridge's [`PriceAccount`]: the same fields.
pub fn from_oracle(p: &OraclePrice) -> PriceAccount {
    PriceAccount {
        base_asset: *p.base_asset.value(),
        quote_asset: *p.quote_asset.value(),
        price: p.price,
        timestamp: p.timestamp,
        source_id: *p.source_id.value(),
        confidence_interval: p.confidence_interval,
    }
}

/// A [`PriceAccount`] as the standard price: the same fields.
pub fn to_oracle(p: &PriceAccount) -> OraclePrice {
    OraclePrice {
        base_asset: AccountId::new(p.base_asset),
        quote_asset: AccountId::new(p.quote_asset),
        price: p.price,
        timestamp: p.timestamp,
        source_id: AccountId::new(p.source_id),
        confidence_interval: p.confidence_interval,
    }
}
