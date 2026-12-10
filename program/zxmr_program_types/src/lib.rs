//! The zXMR LEZ program's messages, state and token ledger, shared by the
//! guest (`methods/guest/src/bin/zxmr.rs`), host tools and clients.
//!
//! The crate does not depend on LEZ (`lee_core`, risc0): accounts are plain
//! 32-byte ids, encoded as LEZ's `AccountId` is, so a client such as the
//! Logos core module can build and dry-run messages with it alone. It is
//! `no_std` with `alloc`; the `std` feature (default) adds [`dry_run`], whose
//! recording store catches the run's panics.
//!
//! # Actors
//!
//! The program keeps its state in many actors, all public PDAs of the
//! program:
//!
//! * the *root*, seed [`STATE_SEED`] ([`state_account`]), holds the small
//!   [`Root`]: the light client's tip, the bridge's counters and the admin.
//!   Every message from a transaction goes to it.
//! * each *record*, seed `SHA-256(key)` ([`record_account`]), holds one record
//!   of the [`State`]: a market, a vault, a header, a balance, the main
//!   chain's difficulty window, and so on (see [`zxmr_monero::store`]). Its
//!   data is the record's stored value; an absent record has none.
//!
//! An actor can only read its own state, so a message carries *claims*: the
//! stored key and value of every record it needs ([`Claim`]). The root builds
//! a partial [`State`] from them, runs the message on it, and refuses if the
//! run used a record not claimed. It then sends each claimed record a
//! [`Message::Apply`] in the same transaction: the record checks the claimed
//! value is what it holds and stores the new one. A false claim fails the
//! transaction.
//!
//! A client learns the claims by running the message off-chain first, on
//! records it fetches as the run asks for them ([`dry_run`]), then sends the
//! message with the claims, declaring the root, each record's account
//! ([`record_account`]) and its own.
//!
//! # Callers and time
//!
//! A message names its `caller`; the transaction must be signed by that
//! account and declare its actor under this program (SPEL does both for an
//! `account_id` field with `--signer`), which gives the handler the caller's
//! grant. Programs cannot read the time in a public transaction without a
//! round trip to the clock, so a message carries `now` (LEZ milliseconds) and
//! the handler makes the transaction valid only in blocks stamped in
//! `[now, now + MAX_CLOCK_SKEW)`.
//!
//! # Tokens
//!
//! zXMR and collateral are tokens of LEZ's token program. The bridge's
//! effects (`zxmr_core::Effect`) become synchronous calls from the root to
//! the token and ATA programs in the same transaction ([`tokens`]): each
//! market's zXMR is a token this program mints, each market's collateral sits
//! in escrow holdings of its own, and users hold tokens in their associated
//! holdings. [`tokens::TokenPrograms::effects`] is the one place effects take
//! hold. A client declares the actors those calls reach
//! ([`tokens::TokenPlan::actors`]), found from the effects of its dry run.
//!
//! # Proof of work: none
//!
//! RandomX cannot run in a program, so **the program does not check the
//! proof of work of the headers it accepts** ([`UncheckedPow`]). Anyone may
//! submit headers, and the heaviest chain wins, but without the proof of work
//! "heaviest" means nothing: anyone can forge a chain heavier than Monero's,
//! with blocks holding whatever transactions they like, and mint zXMR against
//! deposits that never happened. **This is not secure. It is a devnet
//! prototype**, until the proof of work is checked (by a proof of RandomX
//! execution, or a committee).

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod tokens;

use alloc::{collections::BTreeMap, vec::Vec};

use borsh::{BorshDeserialize, BorshSerialize};
use zxmr_core::{Context, Instruction, MarketId, Outcome, Program, ProgramHead, Returned};
use zxmr_monero::{
    chain::{CheckpointEntry, HeaderChain, PowVerifier},
    keys::Network,
    store::{Misses, Partial, StoreError, StoredChange, StoredKey},
    Hash,
};

pub use tokens::TokenPrograms;

/// A LEZ account id: the 32 bytes of `lee_core::account::AccountId`, which
/// borsh encodes the same way.
pub type AccountId = [u8; 32];

/// The seed of the root actor's PDA.
pub const STATE_SEED: &str = "state";
/// Time units per second of LEZ timestamps (milliseconds).
pub const CLOCK_UNITS_PER_SECOND: u64 = 1000;
/// How long after a message's `now` its transaction stays valid, in
/// milliseconds: the most a caller can understate the time by.
pub const MAX_CLOCK_SKEW: u64 = 120_000;

/// The messages the program accepts, borsh-encoded: the tag byte is the
/// variant index.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Message {
    /// Start the program, once: the light client from `checkpoint` (borsh of
    /// [`Checkpoint`]), calling the token programs `tokens`. `admin` must
    /// sign. The transaction declares the root, with the root PDA's
    /// evidence, and the accounts of [`State::records`] of the new state.
    Initialize {
        /// Borsh of a [`Checkpoint`].
        checkpoint: Vec<u8>,
        /// The initializing account; it signs.
        admin: AccountId,
        /// The token and ATA programs, fixed for the deployment.
        tokens: TokenPrograms,
    },
    /// Run one bridge instruction (borsh of `zxmr_core::Instruction`) as
    /// `caller`, who signs, at time `now`, on the records claimed.
    Execute {
        /// The account the bridge sees as the caller; it signs.
        caller: AccountId,
        /// The current LEZ time (milliseconds); the transaction is valid only
        /// in blocks stamped in `[now, now + MAX_CLOCK_SKEW)`.
        now: u64,
        /// Borsh of a `zxmr_core::Instruction`.
        ix: Vec<u8>,
        /// The records the instruction uses, in key order.
        claims: Vec<Claim>,
    },
    /// Create `market`'s zXMR token ([`tokens::zxmr_definition`]): no
    /// supply, minted by its own definition on this program's seed alone.
    /// Anyone may send it, once per market (the token program refuses a
    /// second definition), and before the market's first deposit is minted.
    /// The token program needs a first holding: `holding`'s token actor,
    /// which must be empty, signs (the transaction marks it as a signer) and
    /// becomes an empty holding of the new token.
    CreateToken {
        /// The market, opened or not: a market's identifier names its token.
        market: MarketId,
        /// The first holding's account; it signs.
        holding: AccountId,
    },
    /// From the root to a record, in the same transaction: check the record
    /// holds `expect` and write it. Refused from anyone else.
    Apply {
        /// The record's stored key.
        key: StoredKey,
        /// What it holds (`None`: nothing).
        expect: Option<Vec<u8>>,
        /// What to do with it.
        write: Write,
    },
}

/// A record a message uses: its stored key and the value the sender says it
/// holds (`None`: absent).
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Claim {
    /// The stored key.
    pub key: StoredKey,
    /// The stored value.
    pub value: Option<Vec<u8>>,
}

/// What [`Message::Apply`] does to a record.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Write {
    /// Leave it: it was only read.
    Keep,
    /// Store this value.
    Put(Vec<u8>),
    /// Remove it.
    Delete,
}

/// The root actor's state.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Root {
    /// The bridge's and the light client's small state.
    pub head: ProgramHead,
    /// The account that initialized the program.
    pub admin: [u8; 32],
    /// The token and ATA programs the effects call.
    pub tokens: TokenPrograms,
}

/// The light client's starting point, as [`Message::Initialize`] carries it.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Checkpoint {
    /// At least 735 consecutive blocks, oldest first.
    pub entries: Vec<CheckpointEntry>,
    /// RandomX seed blocks below the checkpoint the next headers need.
    pub seeds: Vec<(u64, Hash)>,
    /// How far below the main tip a fork may start; deeper forks are
    /// refused and anyone may prune them. Fixed for the deployment.
    pub max_fork_depth: u64,
    /// The Monero network the blocks are on: markets must declare it.
    pub network: Network,
}

impl Checkpoint {
    /// The light client it starts.
    pub fn chain(&self) -> Result<HeaderChain, zxmr_monero::Error> {
        HeaderChain::from_checkpoint_on(self.network, &self.entries, &self.seeds, self.max_fork_depth)
    }
}

/// The program's state: the bridge with its light client. Complete in
/// tests; partial, with the records a message claims, in the program.
#[derive(Clone, Debug)]
pub struct State {
    /// The bridge and its light client.
    pub program: Program,
}

impl State {
    /// The state a program starts with from `checkpoint`.
    pub fn new(chain: HeaderChain) -> Self {
        State { program: Program::new(chain, CLOCK_UNITS_PER_SECOND) }
    }

    /// A state holding only `head`, its records to be loaded.
    pub fn partial(head: ProgramHead) -> Self {
        State { program: Program::partial(head) }
    }

    /// Every record, as stored keys and values.
    pub fn records(&self) -> Vec<StoredChange> {
        self.program.records()
    }

    /// Run `ix` as `caller` at `now`: what it returned and the token
    /// effects to carry out ([`tokens::TokenPrograms::effects`]).
    pub fn execute(
        &mut self,
        caller: [u8; 32],
        now: u64,
        ix: Instruction,
    ) -> Result<Outcome<Returned>, zxmr_core::Error> {
        // `Program` fills in `monero_tip` from its light client.
        let ctx = Context { caller, now, monero_tip: None };
        self.program.execute(&ctx, ix, &UncheckedPow)
    }
}

impl Partial for State {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        self.program.load(key, value)
    }

    fn misses(&self, out: &mut Misses) {
        self.program.misses(out);
    }

    fn make_strict(&mut self) {
        self.program.make_strict();
    }

    fn changes(&self, out: &mut Vec<StoredChange>) {
        self.program.changes(out);
    }
}

/// Accepts any proof of work. **Insecure**: see the crate documentation.
/// Anyone can submit a forged chain heavier than Monero's.
pub struct UncheckedPow;

impl PowVerifier for UncheckedPow {
    fn verify(&self, _seed_hash: &Hash, _pow_blob: &[u8], _difficulty: u128) -> bool {
        true
    }
}

/// One record's [`Message::Apply`]: its key, what it must hold, and what to write.
pub type Apply = (StoredKey, Option<Vec<u8>>, Write);

/// What a message did to the records it claimed: one [`Message::Apply`] per
/// claim, as `(key, expect, write)`, in claim order. Fails if the run changed
/// a record not claimed.
pub fn applies(claims: &[Claim], state: &State) -> Result<Vec<Apply>, StoredKey> {
    let mut changes: BTreeMap<StoredKey, Option<Vec<u8>>> = BTreeMap::new();
    let mut list = Vec::new();
    state.changes(&mut list);
    changes.extend(list);
    let mut out = Vec::with_capacity(claims.len());
    for c in claims {
        let write = match changes.remove(&c.key) {
            None => Write::Keep,
            Some(Some(v)) => Write::Put(v),
            Some(None) => Write::Delete,
        };
        out.push((c.key.clone(), c.value.clone(), write));
    }
    match changes.into_keys().next() {
        Some(k) => Err(k),
        None => Ok(out),
    }
}

/// A client's dry run of `f` from `root`, fetching records with `fetch` as
/// the run asks for them: what `f` returned, and the claims a message
/// running `f` must carry.
#[cfg(feature = "std")]
pub fn dry_run<T, E>(
    root: &Root,
    fetch: impl FnMut(&[u8]) -> Result<Option<Vec<u8>>, E>,
    f: impl FnMut(&mut State) -> T,
) -> Result<(T, Vec<Claim>), zxmr_monero::store::RunError<E>> {
    let (out, _, used) = zxmr_monero::store::run_loading(|| State::partial(root.head.clone()), fetch, f)?;
    Ok((out, used.into_iter().map(|(key, value)| Claim { key, value }).collect()))
}

/// The account of a public PDA of the program at `program_account` with
/// `seed`: `SHA-256("/LEE/v0.2/AccountId/PDA/" ‖ 8 zero bytes ‖
/// program_account ‖ seed)`.
pub fn pda(program_account: &[u8; 32], seed: &[u8; 32]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut prefix = [0u8; 32];
    prefix[..24].copy_from_slice(b"/LEE/v0.2/AccountId/PDA/");
    let mut h = Sha256::new();
    h.update(prefix);
    h.update(program_account);
    h.update(seed);
    h.finalize().into()
}

/// The root actor's account: the program's public PDA with seed
/// [`STATE_SEED`] (zero-padded to 32 bytes).
pub fn state_account(program_account: &[u8; 32]) -> [u8; 32] {
    pda(program_account, &state_seed())
}

/// The state seed as LEZ's `PdaSeed` bytes.
pub fn state_seed() -> [u8; 32] {
    let mut seed = [0u8; 32];
    seed[..STATE_SEED.len()].copy_from_slice(STATE_SEED.as_bytes());
    seed
}

/// The PDA seed of the record with stored key `key`: `SHA-256(key)`.
pub fn record_seed(key: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(key).into()
}

/// The account of the record with stored key `key`.
pub fn record_account(program_account: &[u8; 32], key: &[u8]) -> [u8; 32] {
    pda(program_account, &record_seed(key))
}
