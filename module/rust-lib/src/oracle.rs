//! A testnet price oracle: the configured account posts prices (`SetPrice`)
//! for the collateral tokens whose price feed it is.
//!
//! **Testnet only.** The price is typed in by whoever runs the feed, not
//! taken from a market: there is no XMR price feed on LEZ yet, and a devnet
//! or testnet market needs something to price its collateral. A market with
//! real value needs a real oracle, which is an open question
//! (docs/curated-markets.md, "Price feeds").
//!
//! Where a feed's price comes from is a [`PriceSource`]. [`Manual`], the
//! prices typed into [`OracleConfig::prices`], is the only one so far; a
//! feed built from rules (several sources and a fallback, a median) would be
//! another, beside it. Whatever the source, the price goes on LEZ through
//! zXMR's existing `SetPrice`: there is no other format.
//!
//! It lives here, in `zxmr_module`, because `SetPrice` is a zXMR instruction
//! and `monero_attestation_module` must stay independent of zXMR. It is one
//! file with one config field ([`Config::oracle`](crate::Config)) and one
//! worker in the glue, so that it can be dropped or split out later.
//!
//! * [`Zxmr::oracle_status`]: for each market and collateral whose feed is
//!   the configured account, the price on LEZ, its age and the market's
//!   `max_price_age`;
//! * [`Zxmr::oracle_post`]: post a price;
//! * [`OracleConfig`] (`oracle` in the module's config): with `auto` on, the
//!   module posts a feed's configured price again before it goes stale
//!   ([`Zxmr::oracle_refresh`], which the glue's worker calls every few
//!   seconds). Each feed is kept fresh when it has a price in `prices`
//!   ([`Zxmr::oracle_keep_fresh`] sets and clears one).

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use zxmr_core::{AccountId, CollateralAsset, CollateralIndex, Instruction, Market, MarketId};

use crate::{Chain, Lez, Result, Wallet, Zxmr};

/// What the oracle posts and when: the module's `oracle` config, in JSON
/// `{ "auto": bool, "prices": { "<market>/<collateral>": "<price>" },
/// "refreshSecs": n }` (`refresh_secs` is read too).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OracleConfig {
    /// Keep the feeds in `prices` fresh: post each configured price again
    /// before it goes stale. Off by default: the module signs by itself
    /// while it is on, as a hot account does.
    pub auto: bool,
    /// The price of 1 XMR in each collateral's base units, by `"<market>/<collateral
    /// index>"`, as the feed's operator typed it. Decimal strings in JSON
    /// (numbers up to 2^64 are read too).
    #[serde(with = "price_map")]
    pub prices: BTreeMap<String, u128>,
    /// How old a price may get before it is posted again, in seconds. Zero
    /// (the default) is half the market's `max_price_age`, which is also the
    /// longest it is ever allowed to be: a price is never left to go stale.
    #[serde(alias = "refresh_secs")]
    pub refresh_secs: u64,
}

/// The key of a feed in [`OracleConfig::prices`].
pub fn feed_key(market: MarketId, collateral: CollateralIndex) -> String {
    format!("{market}/{collateral}")
}

/// The market and collateral a [`feed_key`] names.
pub fn parse_feed_key(key: &str) -> Result<(MarketId, CollateralIndex)> {
    let bad = || format!("{key:?} is not \"<market>/<collateral index>\"");
    let (m, c) = key.split_once('/').ok_or_else(bad)?;
    Ok((m.parse().map_err(|_| bad())?, c.parse().map_err(|_| bad())?))
}

/// Where the price a feed posts comes from.
pub trait PriceSource {
    /// What kind of source it is, as `oracle_status` names it (`manual`).
    fn kind(&self) -> &'static str;
    /// The price to post for `market`'s collateral `collateral` (base units
    /// per XMR), if this source has one for it.
    fn price(&self, market: MarketId, collateral: CollateralIndex) -> Option<u128>;
}

/// The testnet's manual feed: the price its operator typed in.
pub struct Manual<'a>(pub &'a OracleConfig);

impl PriceSource for Manual<'_> {
    fn kind(&self) -> &'static str {
        "manual"
    }

    fn price(&self, market: MarketId, collateral: CollateralIndex) -> Option<u128> {
        self.0.price_of(market, collateral)
    }
}

impl OracleConfig {
    /// Refuse a price of zero (the program does) or a key that names no
    /// feed's place.
    pub fn check(&self) -> Result<()> {
        for (key, price) in &self.prices {
            parse_feed_key(key)?;
            if *price == 0 {
                return Err(format!("oracle price for {key} is zero"));
            }
        }
        Ok(())
    }

    /// The price configured for a feed.
    pub fn price_of(&self, market: MarketId, collateral: CollateralIndex) -> Option<u128> {
        self.prices.get(&feed_key(market, collateral)).copied()
    }

    /// Whether the module keeps a feed fresh: `auto` is on and it has a price.
    pub fn keeps(&self, market: MarketId, collateral: CollateralIndex) -> bool {
        self.auto && self.price_of(market, collateral).is_some()
    }

    /// How old a feed's price may get before it is posted again, in
    /// milliseconds: [`refresh_secs`](Self::refresh_secs), or half of
    /// `max_price_age` (also its ceiling), at least one.
    pub fn refresh_ms(&self, max_price_age: u64) -> u64 {
        let half = max_price_age / 2;
        let wanted = if self.refresh_secs == 0 { half } else { self.refresh_secs.saturating_mul(1000) };
        wanted.min(half).max(1)
    }
}

/// Prices as decimal strings in JSON, numbers accepted.
mod price_map {
    use super::*;

    struct Price(u128);

    impl Serialize for Price {
        fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
            s.serialize_str(&self.0.to_string())
        }
    }

    impl<'de> Deserialize<'de> for Price {
        fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            struct V;
            impl de::Visitor<'_> for V {
                type Value = Price;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("a price, as a decimal string or a whole number")
                }
                fn visit_str<E: de::Error>(self, s: &str) -> std::result::Result<Price, E> {
                    s.trim().parse().map(Price).map_err(|_| E::invalid_value(de::Unexpected::Str(s), &self))
                }
                fn visit_u64<E: de::Error>(self, n: u64) -> std::result::Result<Price, E> {
                    Ok(Price(n.into()))
                }
            }
            d.deserialize_any(V)
        }
    }

    pub fn serialize<S: Serializer>(m: &BTreeMap<String, u128>, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_map(m.iter().map(|(k, v)| (k, Price(*v))))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<BTreeMap<String, u128>, D::Error> {
        Ok(BTreeMap::<String, Price>::deserialize(d)?.into_iter().map(|(k, v)| (k, v.0)).collect())
    }
}

/// Where a feed's price stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedState {
    /// Set, and no older than the market's `max_price_age`.
    Fresh,
    /// Older: deposits against this collateral are refused until it is set again.
    Stale,
    /// Never set.
    NoPrice,
}

/// One collateral of one market whose price feed is the configured account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    /// The market.
    pub market: MarketId,
    /// The collateral's place in the market's list.
    pub collateral: CollateralIndex,
    /// LEZ's native token, or a token.
    pub asset: CollateralAsset,
    /// The curator retired the collateral: it takes no more deposits, so its
    /// price no longer matters to them, and the module does not keep it fresh.
    pub retired: bool,
    /// The price of 1 XMR in the collateral's base units, as LEZ has it.
    pub price: Option<u128>,
    /// When it was set (LEZ time, milliseconds).
    pub updated_at: Option<u64>,
    /// How old it is now, in milliseconds.
    pub age_ms: Option<u64>,
    /// The market's `max_price_age`, in milliseconds.
    pub max_price_age_ms: u64,
    /// Fresh, stale or never set.
    pub state: FeedState,
    /// The kind of source its price comes from ([`PriceSource::kind`]).
    pub source: &'static str,
    /// The price this module posts for the feed, if its source has one.
    pub configured_price: Option<u128>,
    /// Whether the module posts it again by itself (`auto`, and a price).
    pub keep_fresh: bool,
    /// The age, in milliseconds, at which it does.
    pub refresh_after_ms: u64,
}

impl Feed {
    /// The price to post now, if the module is to post this feed on its own:
    /// the feed is kept fresh, is not retired, and has never been set or has
    /// reached [`Feed::refresh_after_ms`].
    pub fn due(&self) -> Option<u128> {
        if !self.keep_fresh || self.retired {
            return None;
        }
        let price = self.configured_price?;
        match self.age_ms {
            None => Some(price),
            Some(age) => (age >= self.refresh_after_ms).then_some(price),
        }
    }
}

/// The feeds of `markets` that `account` posts for, in market and collateral
/// order, at LEZ time `now`.
pub fn feeds_of(markets: &[Market], account: &AccountId, now: u64, config: &OracleConfig) -> Vec<Feed> {
    let source = Manual(config);
    let mut out = Vec::new();
    for m in markets {
        let max = m.params.max_price_age;
        for (i, c) in m.collaterals.iter().enumerate() {
            if c.spec.feed != *account {
                continue;
            }
            let Ok(index) = CollateralIndex::try_from(i) else { continue };
            let age_ms = c.price.map(|p| now.saturating_sub(p.updated_at));
            // The program refuses a deposit when `now - updated_at > max`.
            let state = match age_ms {
                None => FeedState::NoPrice,
                Some(age) if age <= max => FeedState::Fresh,
                Some(_) => FeedState::Stale,
            };
            out.push(Feed {
                market: m.id,
                collateral: index,
                asset: c.spec.asset(),
                retired: c.retired,
                price: c.price.map(|p| p.collateral_per_xmr),
                updated_at: c.price.map(|p| p.updated_at),
                age_ms,
                max_price_age_ms: max,
                state,
                source: source.kind(),
                configured_price: source.price(m.id, index),
                keep_fresh: config.keeps(m.id, index),
                refresh_after_ms: config.refresh_ms(max),
            });
        }
    }
    out
}

/// The oracle as `oracle_status` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OracleStatus {
    /// The account that posts: the module's.
    pub account: AccountId,
    /// LEZ time the ages are counted to (milliseconds).
    pub now: u64,
    /// `oracle.auto`.
    pub auto: bool,
    /// `oracle.refreshSecs`: zero for half of each market's `max_price_age`.
    pub refresh_secs: u64,
    /// The feeds this account posts for; none when it is no market's feed.
    pub feeds: Vec<Feed>,
}

/// A price posted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Posted {
    /// The market.
    pub market: MarketId,
    /// The collateral's place in its list.
    pub collateral: CollateralIndex,
    /// The price, in base units per XMR.
    pub price: u128,
    /// The error, if the post failed (only in [`Zxmr::oracle_refresh`]'s list).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One post at a time, whether it comes from a person or the worker.
static SEND: Mutex<()> = Mutex::new(());

impl<C: Chain, W: Wallet, L: Lez> Zxmr<C, W, L> {
    /// The feeds the configured account posts for, with what LEZ has for each.
    pub fn oracle_status(&self) -> Result<OracleStatus> {
        let account = self.config.account_id()?;
        let now = self.lez.now_ms()?;
        let markets = self.list_kind(crate::Kind::Market)?.market;
        let oracle = &self.config.oracle;
        Ok(OracleStatus {
            account,
            now,
            auto: oracle.auto,
            refresh_secs: oracle.refresh_secs,
            feeds: feeds_of(&markets, &account, now, oracle),
        })
    }

    /// The feed of `market`'s collateral `collateral`, if the configured
    /// account is its price feed.
    fn oracle_feed(&self, market: MarketId, collateral: CollateralIndex) -> Result<Feed> {
        self.oracle_status()?
            .feeds
            .into_iter()
            .find(|f| f.market == market && f.collateral == collateral)
            .ok_or_else(|| format!("this account is not the price feed of market {market}'s collateral {collateral}"))
    }

    /// Post `price` (base units of the collateral per XMR) for a feed of the
    /// configured account.
    pub fn oracle_post(&self, market: MarketId, collateral: CollateralIndex, price: u128) -> Result<Posted> {
        if price == 0 {
            return Err("a price is more than zero".into());
        }
        self.oracle_feed(market, collateral)?;
        let _one = SEND.lock().unwrap_or_else(|e| e.into_inner());
        self.submit(&Instruction::SetPrice { market, index: collateral, collateral_per_xmr: price })?;
        Ok(Posted { market, collateral, price, error: None })
    }

    /// The oracle config with a feed kept fresh (`keep`, at `price`: the one
    /// given, else the one configured, else the one LEZ has) or not. The
    /// caller saves it. Turning one on turns `auto` on; turning the last off
    /// turns it off.
    pub fn oracle_keep_fresh(
        &self,
        market: MarketId,
        collateral: CollateralIndex,
        keep: bool,
        price: Option<u128>,
    ) -> Result<OracleConfig> {
        let mut config = self.config.oracle.clone();
        let key = feed_key(market, collateral);
        if keep {
            let feed = self.oracle_feed(market, collateral)?;
            let price = price.or(feed.configured_price).or(feed.price).ok_or("give the price to keep fresh")?;
            if price == 0 {
                return Err("a price is more than zero".into());
            }
            config.prices.insert(key, price);
            config.auto = true;
        } else {
            config.prices.remove(&key);
            if config.prices.is_empty() {
                config.auto = false;
            }
        }
        Ok(config)
    }

    /// Post again every feed that is due ([`Feed::due`]); what each post
    /// came to. The glue's worker calls it every few seconds while `auto` is
    /// on.
    pub fn oracle_refresh(&self) -> Result<Vec<Posted>> {
        if !self.config.oracle.auto {
            return Ok(Vec::new());
        }
        let due: Vec<(Feed, u128)> =
            self.oracle_status()?.feeds.into_iter().filter_map(|f| f.due().map(|p| (f, p))).collect();
        Ok(due
            .into_iter()
            .map(|(f, price)| match self.oracle_post(f.market, f.collateral, price) {
                Ok(p) => p,
                Err(e) => Posted { market: f.market, collateral: f.collateral, price, error: Some(e) },
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zxmr_core::{CollateralSpec, MarketParams, Price};
    use zxmr_program_types::attestation::PowMode;

    const HOUR: u64 = 3_600_000;
    const ME: AccountId = [7; 32];
    const OTHER: AccountId = [8; 32];

    fn market(id: MarketId, collaterals: Vec<(AccountId, Option<Price>, bool)>) -> Market {
        Market {
            id,
            source: zxmr_core::ChainSource {
                program: [1; 32],
                config: [2; 32],
                image_id: [3; 32],
                exposure_cap: None,
                network: zxmr_core::monero::keys::Network::Mainnet,
                max_fork_depth: 60,
                retention: 20_000,
                block_time: 120_000,
                pow: PowMode::Unchecked,
            },
            domain: [4; 32],
            curator: [5; 32],
            params: MarketParams::with_defaults(1000),
            collaterals: collaterals
                .into_iter()
                .enumerate()
                .map(|(i, (feed, price, retired))| zxmr_core::MarketCollateral {
                    spec: CollateralSpec {
                        token: if i == 0 { zxmr_core::NATIVE_TOKEN } else { [9; 32] },
                        feed,
                        secure_ratio_bps: 15_000,
                        liquidation_ratio_bps: 12_000,
                    },
                    price,
                    retired,
                })
                .collect(),
            stake_index: 0,
            stake: 0,
            approvals: Default::default(),
            pending: Default::default(),
            supply: 0,
            operating_liable: 0,
        }
    }

    fn price(p: u128, updated_at: u64) -> Option<Price> {
        Some(Price { collateral_per_xmr: p, updated_at })
    }

    fn config(auto: bool, prices: &[(&str, u128)], refresh_secs: u64) -> OracleConfig {
        OracleConfig { auto, prices: prices.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(), refresh_secs }
    }

    #[test]
    fn only_the_feeds_of_the_account_are_listed() {
        let now = 10 * HOUR;
        let markets = [
            market(1, vec![(ME, price(100, now - 1000), false), (OTHER, price(5, now), false)]),
            market(2, vec![(OTHER, None, false)]),
            market(3, vec![(OTHER, None, false), (ME, None, false)]),
        ];
        let feeds = feeds_of(&markets, &ME, now, &OracleConfig::default());
        assert_eq!(feeds.iter().map(|f| (f.market, f.collateral)).collect::<Vec<_>>(), vec![(1, 0), (3, 1)]);
        assert_eq!(feeds[0].asset, CollateralAsset::Native);
        assert_eq!(feeds[1].asset, CollateralAsset::Token { definition: [9; 32] });
        // An account that is no market's feed has none.
        assert!(feeds_of(&markets, &[1; 32], now, &OracleConfig::default()).is_empty());
        assert!(feeds_of(&[], &ME, now, &OracleConfig::default()).is_empty());
    }

    #[test]
    fn a_price_is_stale_after_max_price_age_as_the_program_has_it() {
        let max = MarketParams::with_defaults(1000).max_price_age;
        assert_eq!(max, HOUR, "the default is an hour");
        let now = 100 * HOUR;
        let state = |updated_at: Option<u64>| {
            let m = market(1, vec![(ME, updated_at.and_then(|t| price(100, t)), false)]);
            feeds_of(&[m], &ME, now, &OracleConfig::default()).remove(0)
        };
        let fresh = state(Some(now - 5_000));
        assert_eq!(
            (fresh.state, fresh.price, fresh.age_ms, fresh.max_price_age_ms),
            (FeedState::Fresh, Some(100), Some(5_000), HOUR)
        );
        // Exactly max_price_age old still takes deposits; one millisecond more does not.
        assert_eq!(state(Some(now - HOUR)).state, FeedState::Fresh);
        assert_eq!(state(Some(now - HOUR - 1)).state, FeedState::Stale);
        let never = state(None);
        assert_eq!((never.state, never.price, never.age_ms, never.updated_at), (FeedState::NoPrice, None, None, None));
        // A price dated after "now" (clock skew) is not negative age.
        assert_eq!(state(Some(now + 1_000)).age_ms, Some(0));
    }

    #[test]
    fn a_feed_is_re_posted_at_half_its_max_age() {
        let now = 100 * HOUR;
        let cfg = config(true, &[("1/0", 777)], 0);
        let at = |age: u64| {
            let m = market(1, vec![(ME, price(100, now - age), false)]);
            feeds_of(&[m], &ME, now, &cfg).remove(0)
        };
        let f = at(0);
        assert!(f.keep_fresh);
        assert_eq!(f.configured_price, Some(777));
        assert_eq!(f.refresh_after_ms, HOUR / 2);
        assert_eq!(f.due(), None);
        assert_eq!(at(HOUR / 2 - 1).due(), None);
        assert_eq!(at(HOUR / 2).due(), Some(777));
        // A stale one is posted too; the price posted is the configured one, not LEZ's.
        assert_eq!(at(3 * HOUR).due(), Some(777));
        assert_eq!(at(3 * HOUR).price, Some(100));
    }

    #[test]
    fn a_feed_never_set_is_posted_at_once() {
        let m = market(1, vec![(ME, None, false)]);
        let f = feeds_of(&[m], &ME, HOUR, &config(true, &[("1/0", 5)], 0)).remove(0);
        assert_eq!(f.due(), Some(5));
    }

    #[test]
    fn nothing_is_posted_unless_it_is_kept_fresh() {
        let now = 100 * HOUR;
        let old = price(100, now - 5 * HOUR);
        let m = [market(1, vec![(ME, old, false), (ME, old, false)])];
        // auto off: even with a price configured.
        let off = feeds_of(&m, &ME, now, &config(false, &[("1/0", 5)], 0));
        assert!(off.iter().all(|f| f.due().is_none() && !f.keep_fresh));
        assert_eq!(off[0].configured_price, Some(5), "the price is kept for when auto is turned on");
        // auto on, but only feed 0 has a price.
        let on = feeds_of(&m, &ME, now, &config(true, &[("1/0", 5)], 0));
        assert_eq!((on[0].due(), on[1].due()), (Some(5), None));
        // A retired collateral takes no deposits: left alone.
        let retired = [market(1, vec![(ME, old, true)])];
        assert_eq!(feeds_of(&retired, &ME, now, &config(true, &[("1/0", 5)], 0))[0].due(), None);
    }

    #[test]
    fn refresh_secs_never_lets_a_price_go_stale() {
        let cfg = |secs| config(true, &[], secs);
        assert_eq!(cfg(0).refresh_ms(HOUR), 1_800_000);
        assert_eq!(cfg(600).refresh_ms(HOUR), 600_000);
        // Longer than half the max age: held to half, so a price is posted before it goes stale.
        assert_eq!(cfg(7_200).refresh_ms(HOUR), 1_800_000);
        assert_eq!(cfg(u64::MAX).refresh_ms(HOUR), 1_800_000);
        // A market with no room: at least a millisecond.
        assert_eq!(cfg(0).refresh_ms(0), 1);
    }

    #[test]
    fn the_config_reads_and_writes_json() {
        let cfg = config(true, &[("1/0", 165_800_000), ("2/1", u128::MAX)], 900);
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["auto"], true);
        assert_eq!(json["refreshSecs"], 900);
        // u128 as decimal strings, exact.
        assert_eq!(json["prices"]["2/1"], u128::MAX.to_string());
        assert_eq!(serde_json::from_value::<OracleConfig>(json).unwrap(), cfg);
        // Numbers and strings, and the snake_case name.
        let read: OracleConfig =
            serde_json::from_str(r#"{ "auto": true, "prices": { "1/0": 42, "1/1": "43" }, "refresh_secs": 60 }"#)
                .unwrap();
        assert_eq!(read, config(true, &[("1/0", 42), ("1/1", 43)], 60));
        // Missing: off, no prices.
        assert_eq!(serde_json::from_str::<OracleConfig>("{}").unwrap(), OracleConfig::default());
        assert!(!OracleConfig::default().auto);
        assert!(serde_json::from_str::<OracleConfig>(r#"{"prices":{"1/0":"x"}}"#).is_err());
        assert!(serde_json::from_str::<OracleConfig>(r#"{"prices":{"1/0":-1}}"#).is_err());
    }

    #[test]
    fn the_config_checks_keys_and_prices() {
        assert!(config(true, &[("1/0", 5), ("12/3", 1)], 0).check().is_ok());
        for key in ["1", "a/0", "1/b", "1/0/2", "1/70000", "-1/0", ""] {
            assert!(config(true, &[(key, 5)], 0).check().is_err(), "{key}");
        }
        assert!(config(true, &[("1/0", 0)], 0).check().is_err());
        assert_eq!(parse_feed_key(&feed_key(18, 2)), Ok((18, 2)));
    }

    #[test]
    fn a_feed_is_shown_as_the_view_reads_it() {
        let now = 100 * HOUR;
        let m = market(1, vec![(ME, price(165_800_000, now - 60_000), false)]);
        let status = OracleStatus {
            account: ME,
            now,
            auto: true,
            refresh_secs: 0,
            feeds: feeds_of(&[m], &ME, now, &config(true, &[("1/0", 165_800_000)], 0)),
        };
        let json = crate::view::to_json(&status, None).unwrap();
        assert_eq!(json["account"], "07".repeat(32));
        let f = &json["feeds"][0];
        assert_eq!(f["price"], "165800000");
        assert_eq!(f["ageMs"], 60_000);
        assert_eq!(f["maxPriceAgeMs"], HOUR);
        assert_eq!(f["state"], "fresh");
        assert_eq!(f["keepFresh"], true);
        assert_eq!(f["asset"], serde_json::json!({ "kind": "native" }));
        assert_eq!(f["configuredPrice"], "165800000");
        assert_eq!(f["source"], "manual");
    }
}
