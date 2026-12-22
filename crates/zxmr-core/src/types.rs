use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use monero_lightclient::{
    chain::ChainView,
    difficulty::TARGET_SECONDS,
    keys::{Address, Network},
    Hash,
};
use serde::{Deserialize, Serialize};

/// A LEZ account.
pub type AccountId = [u8; 32];
/// A market's identifier.
pub type MarketId = u64;
/// A vault's identifier.
pub type VaultId = u64;
/// A handover's identifier.
pub type HandoverId = u64;
/// A pending curator change's identifier.
pub type ChangeId = u64;
/// A collateral token's place in its market's list.
pub type CollateralIndex = u16;

/// LEZ's native token, as a collateral `token` ([`crate::CollateralSpec::token`],
/// [`Effect::LockCollateral`], [`Effect::PayCollateral`]): the account of
/// LEZ's native token program (`lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID`,
/// all zeros), which no token definition can be.
///
/// The bridge treats it as it treats any token: a market lists it with a feed
/// and ratios, its vaults post it, its curator stakes it, and every rule
/// (prices, ratios, caps, retirement, liquidation) is the same. Only the
/// program that carries the effects out tells the two apart
/// ([`CollateralAsset::of`]): a token moves through LEZ's token program, the
/// native token through the native token program, as an account's own
/// balance, with no token program and no associated holding.
pub const NATIVE_TOKEN: AccountId = [0; 32];

/// What a collateral `token` id stands for: LEZ's native token
/// ([`NATIVE_TOKEN`]) or a token of LEZ's token program, by its definition.
/// Not stored: the id is ([`CollateralAsset::id`]), so markets, vaults and
/// effects keep the layout they had. Its JSON is `{ "kind": "native" }` or
/// `{ "kind": "token", "definition": … }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CollateralAsset {
    /// LEZ's native token.
    Native,
    /// A token of LEZ's token program.
    Token {
        /// Its definition account.
        definition: AccountId,
    },
}

impl CollateralAsset {
    /// What the collateral id `token` stands for.
    pub fn of(token: &AccountId) -> Self {
        if *token == NATIVE_TOKEN {
            CollateralAsset::Native
        } else {
            CollateralAsset::Token { definition: *token }
        }
    }

    /// Its collateral id: [`NATIVE_TOKEN`] or the token's definition.
    pub fn id(&self) -> AccountId {
        match self {
            CollateralAsset::Native => NATIVE_TOKEN,
            CollateralAsset::Token { definition } => *definition,
        }
    }

    /// LEZ's native token.
    pub fn is_native(&self) -> bool {
        matches!(self, CollateralAsset::Native)
    }
}
/// A deposit or redemption request's identifier.
pub type RequestId = u64;
/// An amount of XMR or zXMR, in piconero.
pub type Piconero = u64;
/// An amount of a collateral token, in its smallest unit.
pub type Collateral = u128;
/// LEZ time, in the unit the deployment chooses. [`crate::MarketParams::with_defaults`]
/// takes the number of units per second (1000 for LEZ's millisecond clock).
pub type Time = u64;

/// Who calls an operation, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    /// The calling account.
    pub caller: AccountId,
    /// The current time.
    pub now: Time,
}

/// A token movement the surrounding program must perform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum Effect {
    /// Mint a market's zXMR to an account.
    MintZxmr {
        /// The market whose token it is.
        market: MarketId,
        /// The recipient.
        to: AccountId,
        /// The amount.
        amount: Piconero,
    },
    /// Burn a market's zXMR from an account (which must hold it).
    BurnZxmr {
        /// The market whose token it is.
        market: MarketId,
        /// The holder.
        from: AccountId,
        /// The amount.
        amount: Piconero,
    },
    /// Move a collateral token from an account into the market's escrow.
    LockCollateral {
        /// The market whose escrow takes it.
        market: MarketId,
        /// The token ([`NATIVE_TOKEN`] for LEZ's native token).
        token: AccountId,
        /// The payer.
        from: AccountId,
        /// The amount.
        amount: Collateral,
    },
    /// Move a collateral token out of the market's escrow to an account.
    PayCollateral {
        /// The market whose escrow pays it.
        market: MarketId,
        /// The token ([`NATIVE_TOKEN`] for LEZ's native token).
        token: AccountId,
        /// The recipient.
        to: AccountId,
        /// The amount.
        amount: Collateral,
    },
}

/// The result of an operation: a value and the effects to execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome<T> {
    /// The operation's result.
    pub value: T,
    /// The token movements to execute, in order.
    pub effects: Vec<Effect>,
}

/// A collateral token as a market holds it. Its price is not kept here: it
/// is read from its feed's account at every use ([`crate::feed`]).
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct MarketCollateral {
    /// The token, feed and ratios.
    pub spec: crate::CollateralSpec,
    /// Retired by the curator: its vaults take no more deposits, and no new
    /// vault may post it.
    pub retired: bool,
}

/// A change a curator proposes that waits for the market's timelock.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum Change {
    /// Approve an operator: yes or no. How much its vault may owe is the
    /// market's `max_per_operator` ([`crate::MarketParams::max_per_operator`]),
    /// the same for every operator.
    ApproveOperator {
        /// The operator's account.
        operator: AccountId,
    },
    /// Replace the market's parameters.
    SetParams(crate::MarketParams),
    /// Accept another collateral token.
    ListCollateral(crate::CollateralSpec),
    /// Point a listed collateral token (the stake's too) at another price
    /// feed, for instance when its feed has stopped.
    SetFeed {
        /// The token's place in the market's list.
        index: CollateralIndex,
        /// The new feed's account.
        feed: AccountId,
        /// The oracle program that owns it.
        feed_program: AccountId,
    },
    /// Withdraw first-loss stake.
    Unstake {
        /// The amount, in the stake token.
        #[serde(with = "crate::amount")]
        amount: Collateral,
    },
    /// Change the least collateral a vault of a listed collateral token must
    /// post to register ([`crate::CollateralSpec::min_collateral`]).
    SetMinCollateral {
        /// The token's place in the market's list.
        index: CollateralIndex,
        /// The new minimum, in the token's smallest unit.
        #[serde(with = "crate::amount")]
        amount: Collateral,
    },
}

/// A proposed change and when it may be executed.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct PendingChange {
    /// The change.
    pub change: Change,
    /// Anyone may execute it from then on, however long after: a pending
    /// change stays until it is executed or cancelled.
    pub executable_at: Time,
    /// The market's [`Market::params_version`] when it was proposed. Only a
    /// [`Change::SetParams`] looks at it: it carries the whole parameters as
    /// they were then, so it executes only while they have not changed since
    /// ([`crate::Error::StaleParams`]).
    #[serde(default)]
    pub params_version: u64,
}

/// The attestation a curator names when opening a market (see
/// [`ChainSource`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct AttestationChoice {
    /// The attestation program's account: on LEZ, where its state is read.
    pub program: AccountId,
    /// The hash of the config the curator checked
    /// ([`monero_lightclient::attestation::AttestationConfig::hash`]): the market
    /// opens only if the program's config has this hash.
    pub config: Hash,
    /// The image id of the attestation program's code, as the curator
    /// checked it on the program's (immutable) deployment. Recorded for
    /// disclosure: a program cannot read another's image id, so the bridge
    /// cannot check it.
    pub image_id: Hash,
    /// The most zXMR all markets on this attestation may have in circulation
    /// or in progress ([`crate::Bridge::exposure`]) for this market to take
    /// a new deposit; `None`: no cap.
    #[serde(with = "crate::amount::option")]
    pub exposure_cap: Option<u128>,
}

/// The source of Monero chain state a market trusts (its attestation), and
/// the Monero network it is on, fixed when the market opens.
///
/// Evidence for the market must come from a chain view of this attestation
/// program, with this config and network. What the bridge records from
/// Monero evidence (key images seen spent, outputs counted) is kept per
/// attestation program, so a market only ever consults what its own source
/// attested: a market trusting a weaker source cannot affect one that does
/// not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct ChainSource {
    /// The attestation program's account ([`AttestationChoice::program`]).
    pub program: AccountId,
    /// Its config's hash ([`ChainView::attestation`]).
    pub config: Hash,
    /// Its code's image id, as declared ([`AttestationChoice::image_id`]).
    pub image_id: Hash,
    /// The cap on the zXMR the attestation backs ([`AttestationChoice::exposure_cap`]).
    #[serde(with = "crate::amount::option")]
    pub exposure_cap: Option<u128>,
    /// The Monero network of the market's reserves and users.
    pub network: Network,
    /// How deep a reorganisation the source follows ([`ChainView::max_fork_depth`]).
    pub max_fork_depth: u64,
    /// Main-chain blocks below its tip whose transactions it can still place
    /// ([`ChainView::retention`]).
    pub retention: u64,
    /// One Monero block's target time (two minutes), in LEZ time units.
    pub block_time: Time,
    /// How the attestation checks proofs of work ([`ChainView::pow`]).
    pub pow: monero_lightclient::attestation::PowMode,
}

impl ChainSource {
    /// The source `choice` names, whose state is `chain`, on a clock of
    /// `second` units per second. The config must be the one chosen.
    pub fn of(choice: &AttestationChoice, chain: &impl ChainView, second: Time) -> Result<Self, crate::Error> {
        if chain.attestation() != choice.config {
            return Err(crate::Error::WrongAttestation);
        }
        Ok(ChainSource {
            program: choice.program,
            config: choice.config,
            image_id: choice.image_id,
            exposure_cap: choice.exposure_cap,
            network: chain.network(),
            max_fork_depth: chain.max_fork_depth(),
            retention: chain.retention(),
            block_time: (TARGET_SECONDS as Time).saturating_mul(second),
            pow: chain.pow(),
        })
    }

    /// Whether this is a regtest devnet, which is the one place the rules of
    /// [`crate::MarketParams::validate_for`] that keep a holder's exit possible
    /// (`TimelockUnderExit`, `RemovalNoticeUnderExit`) are not applied, so a demo's
    /// changes take effect in minutes.
    ///
    /// Monero's regtest has no network of its own: `monerod --regtest` uses
    /// mainnet's address format, so its attestation says `Mainnet`. Three things
    /// must all hold for a source to be taken for regtest:
    ///
    /// * the build is for devnets (feature `devnet`). The guest that is built
    ///   today has it on, so this alone does not keep a mainnet market safe;
    /// * its network says `Mainnet` (a source that says testnet or stagenet is a
    ///   real network in any build: both keep every rule);
    /// * its attestation is not production-grade: it does not check proofs of
    ///   work ([`PowMode::Unchecked`]), or it is a fraud-proof one whose challenge
    ///   window is under an hour (a real mainnet one is 48 hours, `docs/timing.md`).
    ///   The window is in the same units as [`ChainSource::block_time`]
    ///   (two minutes a block), so the hour is 30 blocks of it.
    ///
    /// So a market on a real mainnet attestation keeps every rule, even in a
    /// build with `devnet`. **A mainnet release must still build the guest
    /// without `devnet`** (`docs/timing.md`).
    pub fn is_regtest(&self) -> bool {
        Self::regtest_in(self.network, &self.pow, self.block_time, cfg!(feature = "devnet"))
    }

    /// [`ChainSource::is_regtest`] for a source of `network`, attested by `pow` at `block_time` per block,
    /// in a build that is, or is not, for devnets.
    pub fn regtest_in(
        network: Network,
        pow: &monero_lightclient::attestation::PowMode,
        block_time: Time,
        devnet_build: bool,
    ) -> bool {
        use monero_lightclient::attestation::PowMode;
        if !devnet_build || network != Network::Mainnet {
            return false;
        }
        match pow {
            PowMode::Unchecked => true,
            // An hour is 3600 s, and a block is TARGET_SECONDS of block_time: the window, per block, under 30.
            PowMode::FraudProof(fraud) => {
                fraud.challenge_window.saturating_mul(TARGET_SECONDS as Time) < block_time.saturating_mul(3600)
            }
        }
    }

    /// How long the source keeps evidence placeable, at the target block time.
    pub fn retention_time(&self) -> Time {
        self.retention.saturating_mul(self.block_time)
    }
}

/// What the bridge reads of a market's attestation to run deadlines that
/// wait for Monero evidence: how far its chain has come, and its stalls.
/// [`crate::Program`] takes it from the attestation's state; the bridge
/// refuses such a deadline without it ([`crate::Error::AttestationMissing`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainClock {
    /// The attestation's config hash.
    pub config: Hash,
    /// Its tip's timestamp, in LEZ time units.
    pub tip: Time,
    /// Its stalls, in LEZ time units.
    pub stalls: monero_lightclient::attestation::StallHistory,
}

/// What everything signed or proven for market `market` of the bridge
/// `bridge` ([`crate::BridgeGlobals::bridge_id`]) trusting `source` commits
/// to (its network, attestation program and config):
/// [`crate::reserve_message`], [`crate::deposit_message`],
/// [`crate::spend_message`] and [`crate::surplus_message`] take it, so a
/// signature or proof made for one market, deployment, network or
/// attestation is good for no other: an operator registering a vault commits
/// to the attestation that will judge its reserve.
pub fn market_domain(bridge: &Hash, source: &ChainSource, market: MarketId) -> Hash {
    let mut data = [0u8; 105];
    data[..32].copy_from_slice(bridge);
    data[32] = source.network as u8;
    data[33..41].copy_from_slice(&market.to_le_bytes());
    data[41..73].copy_from_slice(&source.program);
    data[73..].copy_from_slice(&source.config);
    monero_lightclient::payment::message(b"zXMR market v2", &data)
}

/// A market: vaults that mint the same zXMR under one curator's rules.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Market {
    /// Its identifier, which also names its zXMR token.
    pub id: MarketId,
    /// The Monero chain state it trusts and its network, fixed.
    pub source: ChainSource,
    /// What its signed and proven messages commit to ([`market_domain`]).
    pub domain: Hash,
    /// The account that opened it.
    pub curator: AccountId,
    /// Its rules.
    pub params: crate::MarketParams,
    /// How many times its rules have changed since it opened: by a
    /// [`Change::SetParams`] executed or by an immediate change
    /// (`raise_min_stake`, `lower_max_per_operator`). A proposal of the whole
    /// parameters made at another version is stale and cannot be executed.
    #[serde(default)]
    pub params_version: u64,
    /// The collateral tokens it accepts, in the order they were added.
    pub collaterals: alloc::vec::Vec<MarketCollateral>,
    /// Which of them the curator's stake is in.
    pub stake_index: CollateralIndex,
    /// The curator's first-loss stake, in that token.
    pub stake: Collateral,
    /// Approved operators.
    pub approvals: alloc::collections::BTreeSet<AccountId>,
    /// Changes waiting for the timelock.
    pub pending: alloc::collections::BTreeMap<ChangeId, PendingChange>,
    /// Its zXMR in circulation or about to be: issued plus deposits in
    /// progress, over all its vaults (see [`crate::Bridge::market_supply`]).
    /// Kept by the bridge as vaults change.
    pub supply: u128,
    /// What its operating (active) vaults owe ([`Vault::liable`]), kept the
    /// same way: the base of each vault's share of the stake.
    pub operating_liable: u128,
}

/// Where a handover stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum HandoverStatus {
    /// Asked for; waiting for a vault to accept it.
    Requested,
    /// Accepted by `to`, which holds capacity for it; waiting for the old
    /// reserve to pay the new one.
    Accepted {
        /// The accepting vault.
        to: VaultId,
        /// After this, the handover may be cancelled.
        deadline: Time,
    },
    /// Paid and justified: the obligations moved to `to`. Waiting for its
    /// operator to register the output's key image.
    Paid {
        /// The accepting vault.
        to: VaultId,
        /// The output that paid its reserve.
        output: ReserveOutput,
        /// After this, the accepting vault may be slashed.
        deadline: Time,
    },
    /// The key image is registered.
    Done {
        /// The accepting vault.
        to: VaultId,
        /// The registered key image.
        key_image: Hash,
    },
    /// Withdrawn or cancelled.
    Cancelled,
    /// Paid to a vault liquidated since it accepted. The spend is justified
    /// and the obligations moved to that vault, whose liquidation counted
    /// them: its collateral settles them, and its operator keeps the XMR.
    Stranded {
        /// The vault the payment went to.
        to: VaultId,
        /// The output that paid its reserve.
        output: ReserveOutput,
    },
}

/// A handover of obligations, and the XMR behind them, between two vaults of
/// one market.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Handover {
    /// Its identifier.
    pub id: HandoverId,
    /// The vault handing over.
    pub from: VaultId,
    /// The zXMR obligations, and XMR, it hands over.
    pub amount: Piconero,
    /// The griefing bond the old operator locked, in the old vault's collateral token.
    pub bond: Collateral,
    /// Its state.
    pub status: HandoverStatus,
}

/// Why a vault is winding down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum ExitKind {
    /// Its operator chose to leave.
    Leaving,
    /// The curator removed its operator.
    Removed,
}

/// A vault winding down: it must owe nothing by `deadline`, and the market's
/// rules are frozen for it as they were when it started.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Exit {
    /// Left, or removed.
    pub kind: ExitKind,
    /// After this, anyone may liquidate it.
    pub deadline: Time,
    /// The market's parameters when it started to wind down. Every rule
    /// applied to the vault reads these: a curator's change executed later
    /// does not reach it.
    pub params: crate::MarketParams,
    /// When its operator announced that it settles what the vault owes at a
    /// later price ([`crate::Bridge::announce_settlement`]).
    pub settling: Option<Time>,
}

/// Why a vault was liquidated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum LiquidationReason {
    /// An unjustified spend of a registered key image, in this transaction.
    Theft {
        /// The spending transaction.
        tx_hash: Hash,
    },
    /// Collateral fell below the liquidation ratio.
    Undercollateralized,
    /// Winding down (left or removed), it still owed zXMR at its deadline.
    Expired,
    /// Winding down, its operator settled what it owed in collateral at the
    /// price, before the deadline.
    Settled,
    /// It never registered the key image of a handover paid to its reserve.
    UnregisteredHandover {
        /// The handover.
        handover: HandoverId,
    },
}

/// The market's periods that say how long a liquidated vault's spends may be
/// reported ([`crate::Bridge::reports_open`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct ReportPeriod {
    /// [`crate::MarketParams::max_chain_lag`].
    pub max_chain_lag: Time,
    /// [`crate::MarketParams::payment_grace`].
    pub payment_grace: Time,
    /// [`crate::MarketParams::removal_notice`].
    pub removal_notice: Time,
}

/// A liquidated vault's frozen exchange rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Liquidation {
    /// Why.
    pub reason: LiquidationReason,
    /// When. While its rate is capped, spends of the reserve may be reported
    /// for a while after this, and nothing is paid out until then
    /// ([`crate::Bridge::reports_open`]).
    pub at: Time,
    /// How long that is, under the vault's rules when it was liquidated: a
    /// change of the market's rules executed since does not move it.
    pub reports: ReportPeriod,
    /// When the last report against it was settled, or `at`: until then a
    /// deposit it was paid may not have been provable.
    pub quiet_since: Time,
    /// Collateral left at liquidation.
    pub collateral: Collateral,
    /// What the vault owed at liquidation ([`Vault::liable`]): issued, paid
    /// deposits awaiting their key image, redemptions not yet paid and
    /// handovers it accepted. Lowered when an accepted handover is cancelled,
    /// or when the vault pays one of its own.
    pub obligations: u128,
    /// After an under-collateralised or removal liquidation, the most paid
    /// per XMR (in collateral units): the price at liquidation plus the
    /// penalties. The rest goes back to the operator. A slashed vault has no
    /// cap.
    pub cap_per_xmr: Option<u128>,
    /// First-loss stake drawn from the market to cover a shortfall, in the
    /// stake token, paid out pro rata like the collateral.
    pub stake_drawn: Collateral,
    /// What is left of it.
    pub stake_left: Collateral,
    /// Who proved the theft, which receives the rounding left over after it.
    pub reporter: Option<AccountId>,
    /// Swept: everything settled, the rest paid out, the reserve's spend key
    /// freed. The operator may open a new vault in the market.
    pub swept: bool,
    /// Slashed while the stake's price was stale: the stake is still to be
    /// drawn, with [`crate::Bridge::draw_stake`].
    pub stake_pending: bool,
}

/// A vault's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // Copied around as a value; there are few.
pub enum VaultStatus {
    /// Operating.
    Active,
    /// Liquidated: every obligation is settled from collateral at a fixed rate.
    Liquidated(Liquidation),
    /// Closed by its operator, owing nothing; its outputs are released.
    Closed,
}

/// A vault.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Vault {
    /// Its identifier.
    pub id: VaultId,
    /// The market it belongs to.
    pub market: MarketId,
    /// The operator's LEZ account.
    pub operator: AccountId,
    /// The collateral token it posts, by its place in the market's list.
    pub collateral_index: CollateralIndex,
    /// The Monero standard address of the vault's reserve.
    pub reserve_address: Address,
    /// Collateral held for this vault.
    pub collateral: Collateral,
    /// zXMR minted against this vault and not yet redeemed.
    pub issued: Piconero,
    /// Requested and pending deposits.
    pub to_be_issued: Piconero,
    /// The part of `to_be_issued` held by requests whose payment is not
    /// proven yet: capacity, but owed to nobody until the payment is proven.
    pub unpaid: Piconero,
    /// zXMR burned for redemptions not yet paid.
    pub to_be_redeemed: Piconero,
    /// Handovers it accepted and that are not paid yet: capacity it holds,
    /// not owed to anyone yet.
    pub to_be_received: Piconero,
    /// Part of `issued` it asked to hand over, which redemptions cannot take.
    pub handing_over: Piconero,
    /// Why it is winding down, if it is.
    pub exit: Option<Exit>,
    /// When it was flagged under its liquidation ratio, if it is.
    pub flagged_at: Option<Time>,
    /// The deadline of its latest redemption: the next one is due no
    /// earlier than its share of the period after it.
    pub last_redemption_deadline: Time,
    /// XMR in the vault's reserve: its registered, unspent outputs.
    pub held: Piconero,
    /// XMR in it that redemptions paid in collateral left over, and that the
    /// operator has neither released nor paid late: what late payments may
    /// take.
    pub left_over: Piconero,
    /// Whether the vault takes new deposits.
    pub accepting_deposits: bool,
    /// The bond and operator fee new deposits pay.
    pub terms: DepositTerms,
    /// Spend reports awaiting justification.
    pub open_challenges: u32,
    /// Active, liquidated, or closed by its operator.
    pub status: VaultStatus,
    /// Key images of its live registered outputs, as of the last
    /// instruction (an index kept by the bridge).
    pub live_outputs: alloc::vec::Vec<Hash>,
    /// Handovers paid to it whose key image is not registered yet, as of
    /// the last instruction (an index kept by the bridge).
    pub paid_handovers: alloc::vec::Vec<HandoverId>,
}

impl Vault {
    /// Everything the vault may come to owe users: zXMR issued, deposit
    /// requests (paid or not) and redemptions not yet paid.
    pub fn obligations(&self) -> u128 {
        u128::from(self.issued) + u128::from(self.to_be_issued) + u128::from(self.to_be_redeemed)
    }

    /// What the vault owes users now: its obligations less deposit requests
    /// not yet paid. Liquidation is judged and settled on this, so requests
    /// nobody paid can neither trigger a liquidation nor dilute it.
    pub fn owed(&self) -> u128 {
        self.obligations() - u128::from(self.unpaid)
    }

    /// What it owes plus the handovers it accepted: what a liquidation
    /// counts, since an accepted handover may still be paid into its reserve.
    pub fn liable(&self) -> u128 {
        self.owed() + u128::from(self.to_be_received)
    }

    /// The obligations plus the handovers it accepted: what its collateral
    /// and cap must cover.
    pub fn committed(&self) -> u128 {
        self.obligations() + u128::from(self.to_be_received)
    }

    /// Closed, or liquidated and swept: it holds nothing and owes nothing.
    pub fn is_finished(&self) -> bool {
        match &self.status {
            VaultStatus::Closed => true,
            VaultStatus::Liquidated(l) => l.swept,
            VaultStatus::Active => false,
        }
    }

    /// The liquidation, if the vault is liquidated.
    pub fn liquidation(&self) -> Option<&Liquidation> {
        match &self.status {
            VaultStatus::Liquidated(l) => Some(l),
            _ => None,
        }
    }
}

/// An output proven to pay a vault's reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct ReserveOutput {
    /// The transaction.
    pub tx_hash: Hash,
    /// The output's index.
    pub index: u32,
    /// Its one-time key.
    pub one_time_key: Hash,
    /// Its amount.
    pub amount: Piconero,
}

/// A vault's terms for new deposits, set by its operator.
///
/// The depositor locks a bond of `bond_bps` of the deposit's value. Once the
/// payment is proven, the bond less the fees comes back; the operator's fee,
/// `operator_fee_bps` of the value, goes to the operator when the zXMR is minted, and
/// the market's curator fee to the curator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct DepositTerms {
    /// The bond, as a share of the deposit's value (basis points).
    pub bond_bps: u32,
    /// The operator's fee, as a share of the deposit's value (basis points),
    /// taken from the bond: with the market's curator fee, at most `bond_bps`.
    pub operator_fee_bps: u32,
}

/// Where a deposit stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum DepositStatus {
    /// Capacity requested; waiting for the user to prove the payment.
    AwaitingPayment {
        /// The payment is due by this time; anyone may cancel the request
        /// `payment_grace` after it.
        deadline: Time,
    },
    /// Payment proven; waiting for the operator to register the key image.
    AwaitingKeyImage {
        /// After this, the user may claim collateral instead.
        deadline: Time,
        /// The output that paid the reserve.
        output: ReserveOutput,
        /// The zXMR to mint: the payment, capped at the request.
        credit: Piconero,
        /// The operator's fee, kept from the bond until the zXMR is minted.
        fee: Collateral,
        /// The curator's fee, likewise.
        curator_fee: Collateral,
    },
    /// zXMR minted.
    Minted {
        /// The registered key image.
        key_image: Hash,
        /// The amount minted.
        credit: Piconero,
        /// The fee paid to the operator.
        fee: Collateral,
        /// The fee paid to the curator.
        curator_fee: Collateral,
    },
    /// The operator did not register the key image; the user was paid collateral.
    Defaulted {
        /// Collateral paid.
        paid: Collateral,
    },
    /// The request expired unpaid.
    Cancelled,
}

/// A deposit request.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Deposit {
    /// Its identifier.
    pub id: RequestId,
    /// The depositor, who receives the zXMR.
    pub user: AccountId,
    /// The vault.
    pub vault: VaultId,
    /// The capacity requested.
    pub requested: Piconero,
    /// Collateral the depositor locked against griefing: returned, less the
    /// fees, when the payment is proven; paid to the operator if the request
    /// is cancelled.
    pub bond: Collateral,
    /// The operator's fee for the whole requested amount, under the vault's
    /// terms when the deposit was requested. An underpayment pays it in
    /// proportion.
    pub fee: Collateral,
    /// The curator's fee for the whole requested amount, at the market's
    /// `curator_fee_bps` when the deposit was requested.
    pub curator_fee: Collateral,
    /// Its state.
    pub status: DepositStatus,
}

/// Where a redemption stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum RedemptionStatus {
    /// zXMR burned; waiting for the operator to pay.
    Pending {
        /// After this, the user may claim collateral instead.
        deadline: Time,
    },
    /// Paid by this output.
    Paid {
        /// The paying transaction.
        tx_hash: Hash,
        /// The output's index.
        index: u32,
    },
    /// Not paid in time; the user was paid collateral. A late payment can
    /// still be shown once, so that the spend carrying it is justified.
    Defaulted {
        /// Collateral paid.
        paid: Collateral,
    },
    /// Defaulted, and then paid late all the same by a justified spend: it
    /// justifies no other.
    LateSettled {
        /// Collateral paid at the default.
        paid: Collateral,
    },
}

/// A redemption request.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Redemption {
    /// Its identifier.
    pub id: RequestId,
    /// The redeemer, who receives collateral on default.
    pub user: AccountId,
    /// The vault that must pay.
    pub vault: VaultId,
    /// The XMR owed.
    pub amount: Piconero,
    /// Where to pay it.
    pub address: Address,
    /// Its state.
    pub status: RedemptionStatus,
}

/// Whether a registered output is still in the reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum OutputStatus {
    /// Unspent, as far as the bridge knows.
    Live,
    /// Spent by a justified transaction.
    Spent {
        /// The spending transaction.
        tx_hash: Hash,
        /// The block it was in when justified. If a reorganisation takes it
        /// off the main chain, a spend of the output by another
        /// transaction may be reported.
        block: Hash,
    },
    /// Released by the operator as surplus; no longer watched.
    Released,
}

/// An output whose key image the bridge watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct RegisteredOutput {
    /// The vault holding it.
    pub vault: VaultId,
    /// Its one-time key.
    pub one_time_key: Hash,
    /// Its amount.
    pub amount: Piconero,
    /// Its state.
    pub status: OutputStatus,
}

/// A reported spend of registered key images.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Challenge {
    /// The vault whose reserve outputs were spent.
    pub vault: VaultId,
    /// The spending transaction.
    pub tx_hash: Hash,
    /// Who reported it (rewarded if the vault is slashed).
    pub reporter: AccountId,
    /// The operator must justify the spend by then.
    pub deadline: Time,
    /// Open, justified or slashed.
    pub status: ChallengeStatus,
}

/// A challenge's outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum ChallengeStatus {
    /// Awaiting justification.
    Open,
    /// The operator justified the spend.
    Justified,
    /// The deadline passed; the vault was slashed.
    Slashed,
}
