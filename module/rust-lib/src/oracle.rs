//! Price feeds: the manual testnet feed (create, post, keep fresh), the list
//! of feeds a market can name, and the checks the market wizard makes.
//!
//! A feed follows LEZ's oracle standard (lez-programs' `twap_oracle_core`,
//! pinned at 90d121c; `docs/oracle-feeds.md`): an account of a program that
//! holds `OracleState::Price(OraclePrice)`, the tag byte 2 and then the
//! price (`zxmr_core::PriceAccount`), and answers `ReadPrice` with it.
//! The price is XMR in one collateral token, as Q64.64 raw units per
//! piconero, with the time it was observed. A market's collateral listing
//! names the feed's account and its program, and the bridge asks that actor
//! at every use of the price. Any program's feed will do, `twap_oracle`'s or
//! the manual one's; [`Zxmr::feed_check_at`] reads either, and the Oracle
//! page lists the feeds the markets name besides the manual program's. The
//! manual feed exists before any market: create it, post a price, then name
//! it when opening a market.
//!
//! **The manual feed is testnet only.** Its program (`feed.bin`, this
//! repository's) takes prices typed in by the feed's poster: one person's
//! word, not a market's. A market moves to a TWAP or other standard feed
//! with `SetFeed` (the feed and its program, on the timelock); a TWAP over
//! a pool of the market's own zXMR would price zXMR, not XMR, and be
//! circular, so it needs a pool of XMR itself.
//!
//! * [`Zxmr::oracle_status`]: every feed of the configured feed program,
//!   with its pair, price, age and the markets naming it;
//! * [`Zxmr::feed_create`], [`Zxmr::feed_post`]: create the configured
//!   account's feed of XMR in a collateral token, and post to it;
//! * [`OracleConfig`] (`oracle` in the module's config): with `auto` on, the
//!   module posts a feed's configured price again before it goes stale
//!   ([`Zxmr::oracle_refresh`], which the service's worker queues as a job
//!   when a feed is due); [`Zxmr::oracle_keep_fresh`] sets and clears one;
//! * [`Zxmr::token_info`] and [`Zxmr::feed_check`]: what a token is, and
//!   whether a feed (of the configured program, or of any other) prices XMR
//!   in it, for the wizard's validation.
//!
//! Assets are compared by id (a token's definition account, or the native
//! token's), never by symbol: symbols are display only.

use std::collections::BTreeMap;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use zxmr_core::{AccountId, CollateralAsset, CollateralIndex, Market, MarketId, MarketParams, NATIVE_TOKEN};
use zxmr_program_types::feed::{self as feed_types, FeedMessage, FeedRoot, PriceAccount, XMR_ASSET_ID};

use crate::{hash, spending::Cost, state_account, Chain, Lez, Result, Role, TokenState, Wallet, Zxmr};

/// The kind of source the manual feed is.
pub const MANUAL: &str = "manual";
/// The kind of any other program's feed: a price account in LEZ's standard shape.
pub const STANDARD: &str = "standard";

/// The tag of `OracleState::Price` in `twap_oracle_core`'s `OracleState`.
const PRICE_STATE_TAG: u8 = 2;

/// The price a price account's data holds, `OracleState::Price(OraclePrice)`:
/// the tag byte, then the price. `None` for another kind of the oracle's
/// accounts and for anything else; bytes after the price are ignored, as the
/// bridge ignores them. (`zxmr_core::PriceAccount::from_state`, which this
/// module takes up when it pins a `zxmr-core` that has it.)
pub fn price_state(data: &[u8]) -> Option<PriceAccount> {
    match data.split_first() {
        Some((&PRICE_STATE_TAG, mut rest)) => <PriceAccount as borsh::BorshDeserialize>::deserialize(&mut rest).ok(),
        _ => None,
    }
}

/// What the oracle posts and when: the module's `oracle` config, in JSON
/// `{ "auto": bool, "prices": { "<feed account hex>": "<price>" },
/// "refreshSecs": n }` (`refresh_secs` is read too).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OracleConfig {
    /// Keep the feeds in `prices` fresh: post each configured price again
    /// before it goes stale. Off by default: the module signs by itself
    /// while it is on, as a hot account does.
    pub auto: bool,
    /// The price of 1 XMR in the feed's quote token's base units, by feed
    /// account (hex), as the feed's poster typed it. Decimal strings in JSON
    /// (numbers up to 2^64 are read too).
    #[serde(with = "price_map")]
    pub prices: BTreeMap<String, u128>,
    /// How old a price may get before it is posted again, in seconds. Zero
    /// (the default) is half the feed's `max_price_age` (the smallest of the
    /// markets naming it), which is also the longest it is ever allowed to
    /// be: a price is never left to go stale.
    #[serde(alias = "refresh_secs")]
    pub refresh_secs: u64,
}

impl OracleConfig {
    /// Refuse a price of zero (the program does) or a key that names no feed
    /// account.
    pub fn check(&self) -> Result<()> {
        for (key, price) in &self.prices {
            hash(key).map_err(|_| format!("oracle price key {key:?} is not a feed account (64 hex digits)"))?;
            if *price == 0 {
                return Err(format!("oracle price for {key} is zero"));
            }
        }
        Ok(())
    }

    /// The price configured for a feed.
    pub fn price_of(&self, feed: &AccountId) -> Option<u128> {
        self.prices.get(&hex::encode(feed)).copied()
    }

    /// Whether the module keeps a feed fresh: `auto` is on and it has a price.
    pub fn keeps(&self, feed: &AccountId) -> bool {
        self.auto && self.price_of(feed).is_some()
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
    /// Set, and no older than its `max_price_age`.
    Fresh,
    /// Older: deposits against collateral priced by it are refused until it
    /// is posted again.
    Stale,
    /// Never set.
    NoPrice,
}

/// A market collateral that names a feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedUse {
    /// The market.
    pub market: MarketId,
    /// The collateral's place in its list.
    pub collateral: CollateralIndex,
    /// The curator retired it: its price no longer matters to deposits.
    pub retired: bool,
}

/// A price feed, as LEZ has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    /// Its account.
    pub account: AccountId,
    /// The program that owns it.
    pub program: AccountId,
    /// The priced asset's id.
    pub base: AccountId,
    /// Whether that is XMR ([`XMR_ASSET_ID`]).
    pub base_is_xmr: bool,
    /// The quote asset's id: a token's definition, or the native token's.
    pub quote: AccountId,
    /// The quote asset, as a collateral is named.
    pub asset: CollateralAsset,
    /// Who posts to it (its `source_id`).
    pub source: AccountId,
    /// Whether that is the configured account: it may post.
    pub mine: bool,
    /// The kind of source: `manual` (typed in, testnet only), or `standard`
    /// (another program's price account, e.g. `twap_oracle`'s).
    pub kind: &'static str,
    /// The price of 1 XMR in the quote's base units, if it holds one.
    pub price: Option<u128>,
    /// The raw Q64.64 price per piconero.
    pub price_q64: u128,
    /// When the price was observed (LEZ milliseconds).
    pub timestamp: Option<u64>,
    /// How old it is now, in milliseconds.
    pub age_ms: Option<u64>,
    /// The age past which it is stale: the smallest `max_price_age` of the
    /// markets naming it, or the default one's when none does.
    pub max_price_age_ms: u64,
    /// Fresh, stale or never set.
    pub state: FeedState,
    /// The market collaterals that name it.
    pub used_by: Vec<FeedUse>,
    /// The price this module posts for it, if any.
    pub configured_price: Option<u128>,
    /// Whether the module posts it again by itself (`auto`, and a price).
    pub keep_fresh: bool,
    /// The age, in milliseconds, at which it does.
    pub refresh_after_ms: u64,
    /// The last time the module's own post of it failed, until one succeeds; the service fills it in
    /// ([`FeedError`]).
    pub error: Option<FeedError>,
    /// What the module posted of it on its own since it started; the service fills it in.
    pub auto_posted: Option<AutoPosted>,
}

/// A feed the module could not post, and when it tries again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedError {
    /// What the post said.
    pub message: String,
    /// How many posts in a row failed.
    pub failures: u32,
    /// When the last failed (wall clock, milliseconds).
    pub at: u64,
    /// How long until the next try, in milliseconds (0: the next look).
    pub retry_in_ms: u64,
    /// The sentence for the person.
    pub text: String,
}

impl FeedError {
    /// The error with its sentence: how many posts failed, what the last said, and when it tries again (`next`).
    /// The sentence gives the time of day, since the app keeps the one it has while only the wait changes.
    /// `next` is the earliest moment of the try, which the next look at the feeds makes: hence "after".
    pub fn new(message: String, failures: u32, at: u64, next: u64, now: u64) -> FeedError {
        let retry_in_ms = next.saturating_sub(now);
        let times = if failures == 1 {
            "The last post of this feed failed".to_owned()
        } else {
            format!("The last {failures} posts of this feed failed")
        };
        let again = if retry_in_ms == 0 {
            "Trying again at the next look.".to_owned()
        } else {
            format!("Trying again after {}.", crate::timefmt::clock(next))
        };
        let text = format!("{times}: {message} {again}");
        FeedError { message, failures, at, retry_in_ms, text }
    }
}

/// A feed's posts made by the module on its own since it started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoPosted {
    pub count: u64,
    /// When the last was made (wall clock, milliseconds).
    pub last_at: u64,
    /// The sentence for the person.
    pub text: String,
}

impl AutoPosted {
    pub fn new(count: u64, last_at: u64, cost: Option<Cost>, now: u64) -> AutoPosted {
        let last = crate::curate::fmt::relative(last_at.min(now.saturating_sub(1)), now);
        let mut text = if count == 1 {
            format!("Posted once since your node started, {last}.")
        } else {
            format!("Posted {} times since your node started, last {last}.", crate::curate::fmt::count(count.into()))
        };
        if let Some(cost) = cost {
            text += &format!(" Fees: {}.", cost.text());
        }
        AutoPosted { count, last_at, text }
    }
}

/// How long the module waits after `failures` failed posts of a feed before it tries it again: 30 s,
/// doubling, at most 15 min. A feed that cannot be posted (the account has no gas, the price is refused) is
/// not hammered every look of the worker.
pub fn backoff_ms(failures: u32) -> u64 {
    (30_000u64 << failures.saturating_sub(1).min(5)).min(15 * 60_000)
}

impl Feed {
    /// The price to post now, if the module is to post this feed on its own:
    /// the feed is kept fresh, is the configured account's, and has never
    /// been set or has reached [`Feed::refresh_after_ms`].
    pub fn due(&self) -> Option<u128> {
        if !self.keep_fresh || !self.mine {
            return None;
        }
        let price = self.configured_price?;
        match self.age_ms {
            None => Some(price),
            Some(age) => (age >= self.refresh_after_ms).then_some(price),
        }
    }
}

/// The feed `account` of `program` holding `data`, as `me` sees it at LEZ
/// time `now`, with the markets naming it.
pub fn feed_of(
    program: AccountId,
    account: AccountId,
    data: &PriceAccount,
    me: &AccountId,
    markets: &[Market],
    now: u64,
    config: &OracleConfig,
) -> Feed {
    let mut used_by = Vec::new();
    let mut max_age: Option<u64> = None;
    for m in markets {
        for (i, c) in m.collaterals.iter().enumerate() {
            if c.spec.feed != account || c.spec.feed_program != program {
                continue;
            }
            let Ok(collateral) = CollateralIndex::try_from(i) else { continue };
            used_by.push(FeedUse { market: m.id, collateral, retired: c.retired });
            if !c.retired {
                max_age = Some(max_age.map_or(m.params.max_price_age, |a| a.min(m.params.max_price_age)));
            }
        }
    }
    let max = max_age.unwrap_or_else(default_max_price_age);
    let price = data.collateral_per_xmr();
    let timestamp = price.map(|_| data.timestamp);
    let age_ms = timestamp.map(|t| now.saturating_sub(t));
    // The program refuses a price when `now - timestamp > max`.
    let state = match age_ms {
        None => FeedState::NoPrice,
        Some(age) if age <= max => FeedState::Fresh,
        Some(_) => FeedState::Stale,
    };
    Feed {
        account,
        program,
        base: data.base_asset,
        base_is_xmr: data.base_asset == XMR_ASSET_ID,
        quote: data.quote_asset,
        asset: CollateralAsset::of(&data.quote_asset),
        source: data.source_id,
        mine: data.source_id == *me,
        kind: MANUAL,
        price,
        price_q64: data.price,
        timestamp,
        age_ms,
        max_price_age_ms: max,
        state,
        used_by,
        configured_price: config.price_of(&account),
        keep_fresh: config.keeps(&account),
        refresh_after_ms: config.refresh_ms(max),
        error: None,
        auto_posted: None,
    }
}

/// The `max_price_age` of a market opened with the defaults (an hour).
pub fn default_max_price_age() -> u64 {
    MarketParams::with_defaults(1000).max_price_age
}

/// The oracle as `oracle_status` shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OracleStatus {
    /// The price-feed program, if one is configured or deployed.
    pub program: Option<AccountId>,
    /// The account that posts: the module's.
    pub account: AccountId,
    /// LEZ time the ages are counted to (milliseconds).
    pub now: u64,
    /// `oracle.auto`.
    pub auto: bool,
    /// `oracle.refreshSecs`: zero for half of each feed's `max_price_age`.
    pub refresh_secs: u64,
    /// XMR's asset id, every feed's base.
    pub xmr_asset_id: AccountId,
    /// Every feed of the program, in creation order.
    pub feeds: Vec<Feed>,
}

/// A price posted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Posted {
    /// The feed.
    pub feed: AccountId,
    /// The price, in the quote's base units per XMR.
    pub price: u128,
    /// What it cost, when that is known.
    #[serde(skip)]
    pub cost: Option<Cost>,
    /// The error, if the post failed (only in [`Zxmr::oracle_refresh`]'s list).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What a token is, for a collateral listing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenInfo {
    /// The token's id: its definition account, or the native token's.
    pub id: AccountId,
    /// As a collateral is named.
    pub asset: CollateralAsset,
    /// Whether it exists: the native token always does; a token when the
    /// account holds a token program definition.
    pub exists: bool,
    /// Its name (`LGO` for the native token), as its definition says. Not
    /// unique and not verified: display only.
    pub name: Option<String>,
    /// Base units per whole token, as a power of ten, when known: 9 for the
    /// native token. Token definitions carry none.
    pub decimals: Option<u8>,
    /// Its total supply in base units, for a token.
    pub total_supply: Option<u128>,
    /// Who may mint it, for a token.
    pub authority: Option<AccountId>,
    /// Why it is not usable, when it is not.
    pub error: Option<String>,
}

/// Whether a feed can price a collateral token in a market listing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedCheck {
    /// Usable: it exists, prices XMR, in that token.
    pub ok: bool,
    /// `ok`, `no_feed_program`, `not_found`, `not_a_price_account`,
    /// `not_xmr` or `wrong_quote`.
    pub code: &'static str,
    /// What is wrong, for a person.
    pub reason: String,
    /// The feed, when it could be read.
    pub feed: Option<Feed>,
}

/// The quote asset `s` names: `native` (or empty, or all zeros) for LEZ's
/// native token, else a token definition as hex.
pub fn parse_asset(s: &str) -> Result<AccountId> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("native") || s.eq_ignore_ascii_case("lgo") {
        return Ok(NATIVE_TOKEN);
    }
    crate::account_id(s)
        .map_err(|_| format!("{s:?} is neither \"native\" nor a token definition account (a LEZ address)"))
}

impl<C: Chain, W: Wallet, L: Lez> Zxmr<C, W, L> {
    /// The configured price-feed program.
    pub fn feed_program(&self) -> Result<AccountId> {
        if self.config.feed_program.is_empty() {
            return Err("no price-feed program: deploy it (Deploy page) or set feedProgram".into());
        }
        crate::account_id(&self.config.feed_program).map_err(|e| format!("feedProgram: {e}"))
    }

    /// The price account at `account` under `program`, if it holds one: LEZ's
    /// standard `OracleState::Price` ([`price_state`]).
    fn price_account(&self, program: &AccountId, account: &AccountId) -> Result<Option<PriceAccount>> {
        match self.actor_state(account, program)? {
            None => Ok(None),
            Some(data) if data.is_empty() => Ok(None),
            Some(data) => price_state(&data).map(Some).ok_or_else(|| {
                format!(
                    "{} does not hold a price in LEZ's standard shape (OracleState::Price)",
                    crate::address::encode(account)
                )
            }),
        }
    }

    /// The markets, for the feeds' uses; none when the bridge is not up.
    fn markets_or_none(&self) -> Vec<Market> {
        self.list_kind(crate::Kind::Market).map(|r| r.market).unwrap_or_default()
    }

    /// Every feed of the configured feed program, with what LEZ has for each.
    pub fn oracle_status(&self) -> Result<OracleStatus> {
        // With no oracle account chosen the feeds are still listed, none of them its own.
        let account = self.config.account_of(Role::Oracle).unwrap_or([0; 32]);
        let now = self.lez.now_ms()?;
        let oracle = &self.config.oracle;
        let program = self.feed_program().ok();
        let mut feeds = Vec::new();
        if let Some(p) = program {
            let list: FeedRoot = match self.actor_state(&state_account(&p), &p)? {
                Some(d) => borsh::from_slice(&d).map_err(|e| format!("feed program root: {e}"))?,
                None => FeedRoot::default(),
            };
            let markets = self.markets_or_none();
            for a in list.feeds {
                if let Some(data) = self.price_account(&p, &a)? {
                    feeds.push(feed_of(p, a, &data, &account, &markets, now, oracle));
                }
            }
        }
        // The standard feeds of other programs that markets name: a TWAP's
        // price account is not in the manual program's list. One that does
        // not read as a price account is left out, as a feed the page cannot
        // show; `feed_check` says why.
        let markets = self.markets_or_none();
        for (fp, a) in other_feeds(&markets, program.as_ref()) {
            if let Ok(Some(data)) = self.price_account(&fp, &a) {
                let mut f = feed_of(fp, a, &data, &account, &markets, now, oracle);
                f.kind = STANDARD;
                feeds.push(f);
            }
        }
        Ok(OracleStatus {
            program,
            account,
            now,
            auto: oracle.auto,
            refresh_secs: oracle.refresh_secs,
            xmr_asset_id: XMR_ASSET_ID,
            feeds,
        })
    }

    /// One feed of the configured program.
    pub fn feed(&self, account: &AccountId) -> Result<Feed> {
        self.oracle_status()?
            .feeds
            .into_iter()
            .find(|f| f.account == *account)
            .ok_or_else(|| format!("no feed {} on the price-feed program", crate::address::encode(account)))
    }

    /// Create the oracle account's feed of XMR in `quote` (a token's
    /// definition, or the native token) on the feed program: a testnet's
    /// manual feed, with no price until one is posted.
    pub fn feed_create(&self, quote: AccountId) -> Result<Feed> {
        let program = self.feed_program()?;
        let me = self.config.account_of(Role::Oracle)?;
        if quote != NATIVE_TOKEN {
            let t = self.token_info(quote)?;
            if !t.exists {
                return Err(t.error.unwrap_or_else(|| "no such token".into()));
            }
        }
        let account = feed_types::feed_account(&program, &me, &XMR_ASSET_ID, &quote);
        if self.price_account(&program, &account)?.is_some() {
            return Err(format!(
                "this account's feed of XMR in that token exists: {}",
                crate::address::encode(&account)
            ));
        }
        let root = state_account(&program);
        let create = FeedMessage::Create { creator: me, base: XMR_ASSET_ID, quote };
        self.send(vec![(me, program, true), (root, program, false), (account, program, false)], &create)?;
        self.feed(&account)
    }

    /// Post `price` (base units of the feed's quote per XMR) to a feed of the
    /// oracle account.
    pub fn feed_post(&self, feed: &AccountId, price: u128) -> Result<Posted> {
        if price == 0 {
            return Err("a price is more than zero".into());
        }
        let program = self.feed_program()?;
        let me = self.config.account_of(Role::Oracle)?;
        let data = self.price_account(&program, feed)?.ok_or("no such feed")?;
        if data.source_id != me {
            return Err("only the feed's poster posts to it; this account is not".into());
        }
        let q = feed_types::price_of(price).ok_or("the price is too large")?;
        let now = self.lez.now_ms()?;
        let post = FeedMessage::Post { poster: me, now, price: q, confidence: 0 };
        let sent = self.send(vec![(*feed, program, false), (me, program, true)], &post)?;
        Ok(Posted { feed: *feed, price, cost: crate::spending::cost(&sent), error: None })
    }

    /// The oracle config with a feed kept fresh (`keep`, at `price`: the one
    /// given, else the one configured, else the one LEZ has) or not. The
    /// caller saves it. Turning one on turns `auto` on; turning the last off
    /// turns it off.
    pub fn oracle_keep_fresh(&self, feed: &AccountId, keep: bool, price: Option<u128>) -> Result<OracleConfig> {
        let price = self.oracle_keep_price(feed, keep, price)?;
        Ok(keep_in(self.config.oracle.clone(), &hex::encode(feed), price))
    }

    /// What keeping `feed` fresh (`keep`) or not asks of the feed, read from LEZ: the price to keep it at
    /// (`Some`), or none when it is no longer kept. The config is changed apart, under its lock
    /// ([`keep_in`]), so that two changes at once both stay.
    pub fn oracle_keep_price(&self, feed: &AccountId, keep: bool, price: Option<u128>) -> Result<Option<u128>> {
        if !keep {
            return Ok(None);
        }
        let f = self.feed(feed)?;
        if !f.mine {
            return Err("only the feed's poster keeps it fresh; this account is not".into());
        }
        let price = price.or(f.configured_price).or(f.price).ok_or("give the price to keep fresh")?;
        if price == 0 {
            return Err("a price is more than zero".into());
        }
        Ok(Some(price))
    }

    /// The feeds that are due to be posted again ([`Feed::due`]) and the price
    /// each is due at; none unless `auto` is on. Only reads.
    pub fn oracle_due(&self) -> Result<Vec<(AccountId, u128)>> {
        if !self.config.oracle.auto {
            return Ok(Vec::new());
        }
        Ok(self.oracle_status()?.feeds.into_iter().filter_map(|f| f.due().map(|p| (f.account, p))).collect())
    }

    /// Post again every feed that is due ([`Feed::due`]); what each post
    /// came to. The service's worker looks every few seconds while `auto` is
    /// on, and queues this as a job when something is due.
    pub fn oracle_refresh(&self) -> Result<Vec<Posted>> {
        Ok(self.oracle_post(self.oracle_due()?))
    }

    /// Post each of `due` (feed, price); what each came to.
    pub fn oracle_post(&self, due: Vec<(AccountId, u128)>) -> Vec<Posted> {
        due.into_iter()
            .map(|(feed, price)| match self.feed_post(&feed, price) {
                Ok(p) => p,
                Err(e) => Posted { feed, price, cost: None, error: Some(e) },
            })
            .collect()
    }

    /// What the token `id` is: the native token, or a token program
    /// definition (its name and supply), or nothing usable.
    pub fn token_info(&self, id: AccountId) -> Result<TokenInfo> {
        let asset = CollateralAsset::of(&id);
        if id == NATIVE_TOKEN {
            return Ok(TokenInfo {
                id,
                asset,
                exists: true,
                name: Some("LGO".into()),
                decimals: Some(9),
                total_supply: None,
                authority: None,
                error: None,
            });
        }
        let token = self.root()?.tokens.token;
        let none = |error: String| TokenInfo {
            id,
            asset,
            exists: false,
            name: None,
            decimals: None,
            total_supply: None,
            authority: None,
            error: Some(error),
        };
        Ok(match self.actor_state(&id, &token)?.map(|d| borsh::from_slice::<TokenState>(&d)) {
            Some(Ok(TokenState::Definition { name, total_supply, authority })) => TokenInfo {
                id,
                asset,
                exists: true,
                name: Some(name),
                decimals: None,
                total_supply: Some(total_supply),
                authority,
                error: None,
            },
            Some(Ok(TokenState::Holding { .. })) => {
                none("this account is a token holding, not a token definition: give the token's definition".into())
            }
            Some(Err(_)) => none("this account holds no token program state that reads as a token".into()),
            None => none("no token definition at this address (the token program holds nothing there)".into()),
        })
    }

    /// Whether the feed `feed` of the configured feed program can price
    /// `token` in a market: it exists, is a price account, prices XMR, in
    /// that very token (by id). Its price may be missing or stale: that is
    /// shown, not refused, as a market can be opened before the feed posts.
    pub fn feed_check(&self, feed: &AccountId, token: &AccountId) -> Result<FeedCheck> {
        self.feed_check_at(None, feed, token)
    }

    /// [`Zxmr::feed_check`] for the feed `feed` of `program`, which may be any
    /// program's (a `twap_oracle` price account, say) as long as its account
    /// holds LEZ's standard price; `None` is the configured price-feed
    /// program.
    pub fn feed_check_at(&self, program: Option<AccountId>, feed: &AccountId, token: &AccountId) -> Result<FeedCheck> {
        let no = |code: &'static str, reason: String| FeedCheck { ok: false, code, reason, feed: None };
        let manual = self.feed_program().ok();
        let Some(program) = program.or(manual) else {
            return Ok(no("no_feed_program", "no price-feed program is deployed or configured".into()));
        };
        let data = match self.price_account(&program, feed) {
            Ok(Some(d)) => d,
            Ok(None) => return Ok(no("not_found", "no price account at this account of the feed's program".into())),
            Err(e) => return Ok(no("not_a_price_account", e)),
        };
        let me = self.config.account_of(Role::Oracle).unwrap_or([0; 32]);
        let mut f =
            feed_of(program, *feed, &data, &me, &self.markets_or_none(), self.lez.now_ms()?, &self.config.oracle);
        if Some(program) != manual {
            f.kind = STANDARD;
        }
        Ok(judge(f, token))
    }
}

/// Whether `f` can price `token`: it prices XMR, in that very token (by id).
/// Its price may be missing or stale: that is shown, not refused.
fn judge(f: Feed, token: &AccountId) -> FeedCheck {
    let no = |code: &'static str, reason: String, feed: Feed| FeedCheck { ok: false, code, reason, feed: Some(feed) };
    if !f.base_is_xmr {
        return no("not_xmr", "this feed does not price XMR".into(), f);
    }
    if f.quote != *token {
        let reason = format!(
            "this feed prices XMR in {}, not in this collateral",
            if f.quote == NATIVE_TOKEN { "LGO (native)".to_owned() } else { short(&f.quote) }
        );
        return no("wrong_quote", reason, f);
    }
    FeedCheck { ok: true, code: "ok", reason: String::new(), feed: Some(f) }
}

/// The `(program, account)` of every feed the markets name that is not of
/// `manual`, the manual price-feed program, once each, in market order.
fn other_feeds(markets: &[Market], manual: Option<&AccountId>) -> Vec<(AccountId, AccountId)> {
    let mut out: Vec<(AccountId, AccountId)> = Vec::new();
    for m in markets {
        for c in &m.collaterals {
            let key = (c.spec.feed_program, c.spec.feed);
            if Some(&key.0) != manual && !out.contains(&key) {
                out.push(key);
            }
        }
    }
    out
}

/// An account as `abcd…wxyz`.
fn short(a: &AccountId) -> String {
    crate::account_short(&hex::encode(a))
}

/// `config` with the feed `key` (hex) kept at `price`, or not kept (`None`). Turning one on turns `auto` on;
/// turning the last off turns it off.
pub fn keep_in(mut config: OracleConfig, key: &str, price: Option<u128>) -> OracleConfig {
    match price {
        Some(price) => {
            config.prices.insert(key.to_owned(), price);
            config.auto = true;
        }
        None => {
            config.prices.remove(key);
            if config.prices.is_empty() {
                config.auto = false;
            }
        }
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;
    use zxmr_core::{feed::price_of, CollateralSpec};
    use zxmr_program_types::attestation::PowMode;

    const HOUR: u64 = 3_600_000;
    const ME: AccountId = [7; 32];
    const OTHER: AccountId = [8; 32];
    const PROGRAM: AccountId = [6; 32];
    const FEED: AccountId = [10; 32];

    /// 14:04:55 UTC: the try comes at or after it, so the sentence never promises it by then.
    #[test]
    fn a_failed_feed_says_after_when_it_is_tried_again() {
        let next = 1_799_762_695_000;
        let e = FeedError::new("no gas.".into(), 1, next - 60_000, next, next - 20_000);
        assert_eq!(e.retry_in_ms, 20_000);
        assert_eq!(e.text, "The last post of this feed failed: no gas. Trying again after 14:04 UTC.");
        let due = FeedError::new("no gas.".into(), 2, next - 60_000, next, next);
        assert_eq!(due.text, "The last 2 posts of this feed failed: no gas. Trying again at the next look.");
    }

    fn market(id: MarketId, feeds: Vec<(AccountId, bool)>, max_price_age: u64) -> Market {
        let mut params = MarketParams::with_defaults(1000);
        params.max_price_age = max_price_age;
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
            params,
            params_version: 0,
            collaterals: feeds
                .into_iter()
                .enumerate()
                .map(|(i, (feed, retired))| zxmr_core::MarketCollateral {
                    spec: CollateralSpec {
                        token: if i == 0 { NATIVE_TOKEN } else { [9; 32] },
                        feed,
                        feed_program: PROGRAM,
                        secure_ratio_bps: 15_000,
                        liquidation_ratio_bps: 12_000,
                        min_collateral: 0,
                    },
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

    fn data(per_xmr: Option<u128>, at: u64, source: AccountId) -> PriceAccount {
        PriceAccount {
            price: per_xmr.map_or(0, |p| price_of(p).unwrap()),
            timestamp: at,
            ..PriceAccount::new_xmr(NATIVE_TOKEN, source)
        }
    }

    fn config(auto: bool, prices: &[(AccountId, u128)], refresh_secs: u64) -> OracleConfig {
        OracleConfig { auto, prices: prices.iter().map(|(k, v)| (hex::encode(k), *v)).collect(), refresh_secs }
    }

    #[test]
    fn a_failing_feed_is_tried_again_later_each_time_and_never_less_than_every_15_minutes() {
        let waits: Vec<u64> = (1..=9).map(|n| backoff_ms(n) / 1000).collect();
        assert_eq!(waits, [30, 60, 120, 240, 480, 900, 900, 900, 900]);
        assert_eq!(backoff_ms(0), 30_000);
        assert_eq!(backoff_ms(u32::MAX), 900_000);
    }

    #[test]
    fn a_feed_lists_the_markets_naming_it_and_takes_their_smallest_max_age() {
        let now = 10 * HOUR;
        let markets = [
            market(1, vec![(FEED, false), (OTHER, false)], HOUR),
            market(2, vec![(FEED, false)], HOUR / 2),
            // Retired: listed, but its max age does not count.
            market(3, vec![(OTHER, false), (FEED, true)], 60_000),
        ];
        let f = feed_of(PROGRAM, FEED, &data(Some(100), now - 1000, ME), &ME, &markets, now, &OracleConfig::default());
        let uses: Vec<_> = f.used_by.iter().map(|u| (u.market, u.collateral, u.retired)).collect();
        assert_eq!(uses, vec![(1, 0, false), (2, 0, false), (3, 1, true)]);
        assert_eq!(f.max_price_age_ms, HOUR / 2);
        assert!(f.mine && f.base_is_xmr);
        assert_eq!(
            (f.asset, f.price, f.age_ms, f.state),
            (CollateralAsset::Native, Some(100), Some(1000), FeedState::Fresh)
        );
        // Another program's account of the same id is not this feed.
        let other = feed_of([0; 32], FEED, &data(Some(1), now, ME), &ME, &markets, now, &OracleConfig::default());
        assert!(other.used_by.is_empty());
        assert_eq!(other.max_price_age_ms, default_max_price_age());
        assert!(!feed_of(PROGRAM, FEED, &data(None, 0, OTHER), &ME, &[], now, &OracleConfig::default()).mine);
    }

    #[test]
    fn a_price_is_stale_after_max_price_age_as_the_program_has_it() {
        let now = 100 * HOUR;
        let state = |at: Option<u64>| {
            let d = data(at.map(|_| 100), at.unwrap_or(0), ME);
            feed_of(PROGRAM, FEED, &d, &ME, &[market(1, vec![(FEED, false)], HOUR)], now, &OracleConfig::default())
        };
        assert_eq!(state(Some(now - HOUR)).state, FeedState::Fresh);
        assert_eq!(state(Some(now - HOUR - 1)).state, FeedState::Stale);
        let never = state(None);
        assert_eq!((never.state, never.price, never.age_ms, never.timestamp), (FeedState::NoPrice, None, None, None));
        assert_eq!(state(Some(now + 1_000)).age_ms, Some(0));
    }

    #[test]
    fn a_feed_is_re_posted_at_half_its_max_age_and_only_its_poster_does() {
        let now = 100 * HOUR;
        let cfg = config(true, &[(FEED, 777)], 0);
        let at = |age: u64, source: AccountId| {
            let m = [market(1, vec![(FEED, false)], HOUR)];
            feed_of(PROGRAM, FEED, &data(Some(100), now - age, source), &ME, &m, now, &cfg)
        };
        assert_eq!(at(0, ME).refresh_after_ms, HOUR / 2);
        assert_eq!(at(HOUR / 2 - 1, ME).due(), None);
        assert_eq!(at(HOUR / 2, ME).due(), Some(777));
        assert_eq!(at(3 * HOUR, ME).due(), Some(777));
        assert_eq!(at(3 * HOUR, OTHER).due(), None, "another poster's feed is not ours to post");
        let never = feed_of(PROGRAM, FEED, &data(None, 0, ME), &ME, &[], now, &cfg);
        assert_eq!(never.due(), Some(777));
        let off = feed_of(PROGRAM, FEED, &data(None, 0, ME), &ME, &[], now, &config(false, &[(FEED, 5)], 0));
        assert_eq!((off.due(), off.configured_price), (None, Some(5)));
    }

    #[test]
    fn refresh_secs_never_lets_a_price_go_stale() {
        let cfg = |secs| config(true, &[], secs);
        assert_eq!(cfg(0).refresh_ms(HOUR), 1_800_000);
        assert_eq!(cfg(600).refresh_ms(HOUR), 600_000);
        assert_eq!(cfg(7_200).refresh_ms(HOUR), 1_800_000);
        assert_eq!(cfg(0).refresh_ms(0), 1);
    }

    #[test]
    fn the_config_reads_writes_and_checks_json() {
        let cfg = config(true, &[(FEED, 165_800_000), (OTHER, u128::MAX)], 900);
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["prices"][hex::encode(OTHER)], u128::MAX.to_string());
        assert_eq!(serde_json::from_value::<OracleConfig>(json).unwrap(), cfg);
        assert!(cfg.check().is_ok());
        // Keys are feed accounts; the old "<market>/<collateral>" keys are refused.
        assert!(config(true, &[], 0).check().is_ok());
        let old: OracleConfig = serde_json::from_str(r#"{"auto":true,"prices":{"1/0":"5"}}"#).unwrap();
        assert!(old.check().is_err());
        assert!(config(true, &[(FEED, 0)], 0).check().is_err());
        assert_eq!(serde_json::from_str::<OracleConfig>("{}").unwrap(), OracleConfig::default());
    }

    #[test]
    fn assets_are_named_native_or_by_definition() {
        assert_eq!(parse_asset("native"), Ok(NATIVE_TOKEN));
        assert_eq!(parse_asset(""), Ok(NATIVE_TOKEN));
        assert_eq!(parse_asset(&"00".repeat(32)), Ok(NATIVE_TOKEN));
        assert_eq!(parse_asset(&"ab".repeat(32)), Ok([0xab; 32]));
        // The address LEZ shows names it too, and the all-zero one is the native token.
        assert_eq!(parse_asset(&crate::address::encode(&[0xab; 32])), Ok([0xab; 32]));
        assert_eq!(parse_asset("11111111111111111111111111111111"), Ok(NATIVE_TOKEN));
        assert!(parse_asset("LGS").is_err());
    }

    #[test]
    fn a_price_account_is_oracle_states_price_and_nothing_else() {
        let a = data(Some(165_800_000), 5_000, ME);
        let mut state = vec![2u8];
        state.extend(borsh::to_vec(&a).unwrap());
        assert_eq!(price_state(&state), Some(a));
        // Bytes appended after the price are ignored.
        state.extend([1, 2, 3]);
        assert_eq!(price_state(&state), Some(a));
        // The untagged struct (what the manual feed kept before it followed the standard),
        // another account of the oracle (tags 0 and 1), a cut one, and none.
        assert_eq!(price_state(&borsh::to_vec(&a).unwrap()), None);
        for tag in [0u8, 1, 3] {
            state[0] = tag;
            assert_eq!(price_state(&state), None);
        }
        state[0] = 2;
        assert_eq!(price_state(&state[..state.len() - 4]), None);
        assert_eq!(price_state(&[]), None);
    }

    #[test]
    fn a_feed_of_any_program_is_judged_by_its_pair_alone() {
        let now = 10 * HOUR;
        let mine = |program: AccountId| {
            feed_of(program, FEED, &data(Some(165_800_000), now, OTHER), &ME, &[], now, &OracleConfig::default())
        };
        for program in [PROGRAM, [0x77; 32]] {
            let ok = judge(mine(program), &NATIVE_TOKEN);
            assert!(ok.ok && ok.code == "ok", "{}", ok.reason);
            assert_eq!(ok.feed.unwrap().program, program);
        }
        assert_eq!(judge(mine([0x77; 32]), &[9; 32]).code, "wrong_quote");
        let mut not_xmr = mine([0x77; 32]);
        not_xmr.base_is_xmr = false;
        assert_eq!(judge(not_xmr, &NATIVE_TOKEN).code, "not_xmr");
    }

    #[test]
    fn the_feeds_markets_name_besides_the_manual_programs_are_found_once() {
        let twap = [0x77; 32];
        let mut m1 = market(1, vec![(FEED, false), (OTHER, false)], HOUR);
        m1.collaterals[1].spec.feed_program = twap;
        let mut m2 = market(2, vec![(OTHER, false)], HOUR);
        m2.collaterals[0].spec.feed_program = twap;
        assert_eq!(other_feeds(&[m1.clone(), m2.clone()], Some(&PROGRAM)), vec![(twap, OTHER)]);
        // With no manual program configured, every named feed is another's.
        assert_eq!(other_feeds(&[m1, m2], None), vec![(PROGRAM, FEED), (twap, OTHER)]);
        assert!(other_feeds(&[], None).is_empty());
    }

    #[test]
    fn a_feed_is_shown_as_the_view_reads_it() {
        let now = 100 * HOUR;
        let m = [market(1, vec![(FEED, false)], HOUR)];
        let f = feed_of(
            PROGRAM,
            FEED,
            &data(Some(165_800_000), now - 60_000, ME),
            &ME,
            &m,
            now,
            &config(true, &[(FEED, 165_800_000)], 0),
        );
        let json = crate::view::to_json(&f, None).unwrap();
        assert_eq!(json["account"], hex::encode(FEED));
        assert_eq!(json["price"], "165800000");
        assert_eq!(json["ageMs"], 60_000);
        assert_eq!(json["state"], "fresh");
        assert_eq!(json["keepFresh"], true);
        assert_eq!(json["asset"], serde_json::json!({ "kind": "native" }));
        assert_eq!(json["kind"], "manual");
        assert_eq!(json["usedBy"][0]["market"], 1);
    }
}
