# Price feeds: one format for every feed

Status: research note, for reference. Nothing here is built; the open questions at the end need decisions. Points marked "(check)" are from RFP-020 and memory, not confirmed against RedStone's docs.

zXMR needs a price of XMR in each collateral token, and today it takes it from
a `SetPrice` call signed by the feed (`collateral_per_xmr`, `updated_at`,
checked against `max_price_age`). The README says the program "would read an
oracle's account instead". This note says which account, and what the planned
feeds (manual, `twap_oracle`, RedStone with a TWAP fallback, an HTTP median,
custom rules) need to produce so that zXMR reads them all the same way.

## 1. What the Logos RFPs say

Two RFPs are about oracles. Both are merged and marked `status: closed` in the
RFP repository. No open pull request is
about oracles; open PR 57 (RFP-024, a CDP-backed synthetic XMR) and PR 252 only
cite them as the price source.

| RFP | Scope | What it fixes | Links |
|---|---|---|---|
| RFP-019, On-Chain TWAP Oracle (tier L) | A TWAP program fed by LEZ DEX pools, plus the **canonical price account standard** for the whole ecosystem | The account fields (below), per-block tick-delta truncation (Uniswap v4 style, `MAX_TICK_DELTA` 9,116), a `maxAge` on every read, no merging of sources | [RFP-019](https://github.com/logos-co/rfp/blob/master/RFPs/RFP-019-twap-oracle.md), PR [#37](https://github.com/logos-co/rfp/pull/37), PR [#101](https://github.com/logos-co/rfp/pull/101) |
| RFP-020, RedStone Off-Chain Oracle Adaptor (tier M) | A public-mode program that verifies RedStone's signed data packages (secp256k1 + keccak256, M-of-N, default 3), in two modes: push aggregator and public-mode pull. Day-one BTC, ETH, SOL, XMR, ZEC against USD. A relayer module and daemon | It writes the **same struct** as RFP-019, with a constant RedStone source id and confidence 0. The signature cost inside RISC0 is the open measurement | [RFP-020](https://github.com/logos-co/rfp/blob/master/RFPs/RFP-020-redstone-oracle-adaptor.md), PR [#107](https://github.com/logos-co/rfp/pull/107), [appendix](https://github.com/logos-co/rfp/blob/master/appendix/oracle-ecosystem.md) |

What RFP-019 requires of the account: at minimum `base_asset`, `quote_asset`,
price, timestamp, source identifier, and confidence interval (zero when the
source gives none). The value is how much `quote_asset` one unit of `base_asset`
is worth. Consumers must check the pair and the age before reading. The struct
is published as a standalone SPEL IDL so other programs import it without
depending on the TWAP program. The RFP says the struct can grow by appending
fields.

Other things the RFPs decide that matter to us:

* **Several sources coexist, none merged.** Two feeds for one pair each have
  their own account. Which is primary, which is fallback, and what to do when
  they disagree is the consumer's policy. RFP-019 argues at length against a
  shared divergence gate: it is a griefing surface on a thin pool, and the
  record (Compound's anchored view, Aave's sentinel and CAPO) is poor.
* **Composition is out of scope.** `XMR/USD` times `USD/LGS` is left to the
  consumer; the base and quote fields only make it checkable. This is the gap
  zXMR falls into (section 4).
* **Asset ids.** LEZ tokens are identified by their definition account. Assets
  outside LEZ (XMR, USD) get "agreed canonical IDs"; no registry exists yet.
* RFP-020 allows pull only in public execution: in a private transaction it
  takes minutes of proof time, so private consumers read the pushed account.

## 2. What exists in code today

`/home/fryorcraken/src/logos-blockchain/lez-programs-main/programs/twap_oracle`
(core crate `twap_oracle_core`). The RFP-019 struct is implemented:

```rust
pub struct OraclePriceAccount {      // borsh
    pub base_asset: AccountId,       // priced asset
    pub quote_asset: AccountId,      // denominates price
    pub price: u128,                 // Q64.64: quote per base, in smallest units
    pub timestamp: u64,              // clock ms (LEZ CLOCK_01)
    pub source_id: AccountId,        // who produced it
    pub confidence_interval: u128,   // 0 = the source gives none
}
```

* **Price:** a Q64.64 ratio of raw units (`price / 2^64`, constant
  `PRICE_FRACTIONAL_BITS`). Raw units means token decimals are folded in; the
  account has no `decimals` field. A consumer converts with
  `(amount * price) >> 64`. Zero is "no valid price".
* **Timestamp:** LEZ clock milliseconds, same unit as zXMR's `Time` on LEZ.
* **PDA:** `AccountId::for_public_pda(oracle_program_id, sha256(price_source_id
  || window_duration_le_u64 || "ORACLE_PRICE_ACCOUNT"))`: one account per
  (price source, window). The window is not in the account, only in the seed.
  Two more PDAs hold the live tick and the 2048-entry observation ring.
* **Who writes it:** `PublishPrice` is permissionless. It averages the ring over
  the window, converts the tick to Q64.64, and writes `timestamp = now`,
  `source_id = price_source_id` (the pool), `confidence_interval = 0`. The AMM
  program chains `UpdateCurrentTick` on swaps, liquidity changes and sync, so
  ticks need no keeper; `RecordTick` and `PublishPrice` do (anyone may call).
* **A consumer already exists:** the stablecoin program decodes an
  `OraclePriceAccount`, checks base and quote, and deliberately does not pin
  `program_owner`, so "any producer emitting a well-formed account works".
  That is the pattern to copy.
* No RedStone adaptor exists in `lez-programs-main` (searched; nothing).

Two gaps in the code against the RFP text:

1. `OraclePriceAccount::try_from(&Data)` uses `try_from_slice`, which rejects
   trailing bytes. Fields appended later would break every existing reader
   unless readers decode a prefix. "Append-friendly" is not true yet.
2. `confidence_interval` has no stated unit, and `source_id` is an account id
   with no kind (TWAP puts the pool there, not the program).

## 3. Proposed format

**Recommendation: do not invent a zXMR format. Every feed publishes
`OraclePriceAccount` as it is, and zXMR defines a profile of it** (conventions
for the fields it reads, written here and checked by the program). That keeps
the TWAP account usable as is, matches RFP-019/020, and matches the stablecoin
consumer.

| Field | Profile for zXMR |
|---|---|
| `base_asset` | The XMR canonical id (see open question 1). A market's zXMR is priced as XMR, at par |
| `quote_asset` | The collateral token's definition id, or the native-token id (`[0; 32]`) for LEZ's native token. Must equal the market's `CollateralSpec` token. **A feed quoted in USD is not readable by zXMR**; it must be composed first |
| `price` | Q64.64 of quote units per **piconero**. zXMR derives `collateral_per_xmr = mul_div(price, 10^12, 2^64)`, with a 256-bit intermediate (`price * 10^12` overflows `u128`). Zero rejected |
| decimals | None stored. They are implied by the raw units of both assets. For XMR the base unit is the piconero. A feed with a quote that has no raw unit (USD) must define one in its own docs, and is not readable until composed |
| `timestamp` | Clock milliseconds of the observation, not of the write. A feed that republishes an old observation must not refresh it. zXMR rejects `now - timestamp > max_price_age`, and a timestamp in the future beyond a small skew |
| `source_id` | Identifies the producer. zXMR does not interpret it. The UI shows it, and the curator's `SetFeed` pins the account, so the curator's choice is the trust decision |
| `confidence_interval` | Half-width of the band, **same Q64.64 unit as price**. Zero means unknown, not exact. zXMR may refuse to liquidate when a non-zero value exceeds a market parameter (a bps of price); zero never blocks |
| window / kind | Not in the account. Part of the PDA seed (TWAP) or the producer's own docs. zXMR needs neither |

How zXMR reads it: `CollateralSpec.feed` stops being "the account allowed to
call `set_price`" and becomes "the account to read". The same age check, the
same last-price fallback for default claims (a dead feed must not let an
operator ignore what it owes) and the same `SetFeed` timelock apply. zXMR
checks `base_asset`, `quote_asset`, age and non-zero price at read time, on
every read, as RFP-019 asks. It should not pin `program_owner`, as the
stablecoin does not; the curator pins the account.

Optional extension later: append `kind: u8`, `window_ms: u64` and
`sample_count: u16`. The upstream decoder must accept trailing bytes first, so
that is a request to the `twap_oracle` owners. The profile does not depend on it.

## 4. What it means for zXMR

**Can zXMR read the `twap_oracle` account as it is? Yes, for the form.**
The struct, the Q64.64 unit and the millisecond timestamp already match the
profile, and no adapter program is needed to republish it. The catch is not the
format but the content: a TWAP account quotes **a LEZ pool's pair**. There is
no XMR pool on LEZ, so no TWAP account has `base_asset` = XMR. A pool of a
market's zXMR against its collateral prices zXMR, not XMR, and it is circular
(the market's own users move it, at a thin pool's cost). So the TWAP is useful
for the collateral leg (for example LGS in a stable token) and for a sanity
cross-check, not as the XMR price on its own.

**The real gap is composition.** RedStone gives `XMR/USD`. A LEZ-native
collateral gives `LGS/stable` from a TWAP. zXMR needs `XMR/LGS`, that is
`(XMR/USD) / (LGS/USD)`. RFP-019 leaves this to a future RFP. So one more
component is needed: a **composer** that reads two `OraclePriceAccount`s and
writes a third in the common format (`base` and `quote` chained and checked,
`timestamp = min` of the legs, confidence combined, `source_id` = the composer).
zXMR keeps reading one account per collateral.

What each planned feed needs:

| Feed | On-chain program | Off-chain publisher | Notes |
|---|---|---|---|
| Manual, testnet | A tiny program with an admin-signed `SetPrice` that writes an `OraclePriceAccount` (an account is only writable by its owner program, so zXMR's own `SetPrice` cannot make one the profile reads without a program) | The module's `oracle.rs` and the Relay Oracle page | Testnet only; the admin is a single trusted signer, `source_id` = the admin. Not for a market holding real value |
| `twap_oracle` from an AMM pool | Exists | A crank calling `RecordTick` then `PublishPrice` (permissionless) on a cadence, since the account is only as fresh as the last publish | Gives the pool's pair, so only the collateral leg. Needs the pool to exist and be deep. Window and `MAX_TICK_DELTA` are set per pool |
| RedStone, push | RFP-020 adaptor (not built here) | Its relayer (heartbeat 1 h, deviation 0.5% suggested by the appendix), fetching from RedStone's HTTPS gateways | Gives `XMR/USD`, so needs the composer. Confidence 0 |
| RedStone, pull | Same verification library, called inline | The caller fetches the payload and attaches it to the zXMR transaction | Does **not** write an account, so it bypasses the common format; see section 5 |
| TWAP fallback | None extra | None extra | A policy, not a publisher. Either zXMR holds `[primary, fallback]` and takes the first fresh one, or a **selector program** reads both and writes one account. See below |
| HTTP median of several sources | A program with a signer set, or a single publisher key | A module that fetches N sources (exchanges, aggregators), takes the median, drops outliers, and signs or submits | Trust is the publisher key(s). Put the sources' count in `source_id` docs, and the spread in `confidence_interval` |
| Custom rules | A rules program (composer, selector, clamp, delay) | Usually none; it reads accounts and runs when cranked | Same output struct. Keep rules pure and cheap; the zkVM cycle budget is the limit (twap_oracle's ring is 2048 entries for that reason) |

On "RedStone with a TWAP fallback": RFP-019 advises against a protocol-wide
divergence gate. The safer shape for zXMR is the **selector as just another
feed**: it publishes the usual account, `source_id` = the selector, and takes
the fallback only when the primary is stale or invalid (never on mere
disagreement, which would hand an attacker of the thin pool a way to switch off
liquidations). The consumer stays simple and the curator changes it through
`SetFeed` and the timelock. Divergence can still be logged by the UI.

## 5. RedStone on LEZ, briefly

The page `docs.redstone.finance/docs/dapps/redstone-pull/` returned nothing
to the fetch tool, so this rests on the RFP-020 appendix (which cites
RedStone's docs and SDK) and on what I remember of the public docs; the
details marked "check" should be confirmed.

* **Model.** RedStone nodes sign **data packages**, each `(feedId, value,
  timestamp)` plus a secp256k1 signature over keccak256, and publish them to
  gateways over HTTPS. Nothing is on chain until someone brings it. A consumer
  chain's connector takes a payload of packages from several signers, recovers
  each signer, requires M unique signers from an authorised set (default 3),
  checks the timestamps against a maximum age (check: a few minutes on EVM),
  and takes the **median** of the signers' values (check). Values are integers
  with 8 decimals (check).
* **On LEZ.** There is no signature precompile, so recovery runs inside the
  RISC0 program (RFP-020's open cost measurement). Two ways:
  * **Push:** a relayer submits the payload to the adaptor, which verifies and
    writes an `OraclePriceAccount` (price = `value * 2^64 / 10^8`, USD per
    whole XMR, so a further conversion to per piconero and to the collateral).
    Paid once per update, read for free. This is the form that meets the
    common-format goal.
  * **Pull:** the zXMR caller attaches the payload to a liquidation or deposit
    and zXMR verifies it inline through the library. It is fresh at the moment of
    use, but zXMR then has two read paths (an account, and a verifier that
    returns price and timestamp), and every transaction pays for the verification.
    It can still feed the same internal check (`price`, `timestamp`) after
    verification. I would start with push and treat pull as a later option for
    liquidations, once the measured cost is known.
* **Trust and liveness.** Verification stops forged data, not withheld data. The
  gateways are a few hosts of one company under HTTPS; the relayer's IP and the
  Terms of Use bind whoever runs it (RFP-020 spells this out). RedStone's
  signer set is the trust assumption: the curator accepts it when naming the feed.

## 6. Open questions

1. **XMR's canonical asset id.** None is defined. Proposal: a fixed constant
   (for example the hash of `"logos:asset:XMR"`), agreed with the RFP-019/020
   owners, and the same for USD. Needed before the manual feed ships.
2. **Per-piconero or per-XMR.** The raw-unit convention gives per piconero. Do
   the RedStone adaptor and the HTTP feed agree, or does each define its own
   scale for off-chain assets? This is the likeliest source of a factor-of-10^12
   bug and wants a shared test vector.
3. **Does the composer exist?** It is out of RFP-019's scope. zXMR can ship
   without it only for a collateral that has an XMR price on its own (the
   manual feed on testnet). Who builds it: a new program in `lez-programs`, or
   zXMR's own module?
4. **Trailing-bytes decoding in `twap_oracle_core`.** Ask upstream to decode a
   prefix (or version the struct), so the optional extension in section 3 is
   possible.
5. **Confidence units and meaning.** Q64.64 half-width is proposed. Upstream has
   it unspecified.
6. **Pinning the producer.** Should zXMR check the account's `program_owner`
   against a market parameter, as an extra check beside the curator's
   pinned account? The stablecoin does not. Pinning makes a copied account
   with a forged `source_id` useless; not pinning allows swapping the producer
   program without a `SetFeed`.
7. **Future timestamps.** A feed that writes an observed time from outside the
   clock needs a skew limit. What value?
8. **Pull for liquidations.** Worth it once RFP-020's cost numbers exist?
9. **The TWAP pool for LEZ-native collateral.** If the only price of LGS is the
   LGS/zXMR pool, the market prices its own collateral from its own token.
   Does such a collateral need a different rule (higher ratio, stake in another
   token), or should it be refused until an independent pool exists?
10. **Delivery.** Is anyone delivering RFP-020? `lez-programs-main` has the TWAP
    and the struct only, so RedStone is an assumption for now; the manual feed
    and an HTTP median are what can be tested.
