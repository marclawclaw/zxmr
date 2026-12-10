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
//! This prototype does not call LEZ's token program. The bridge's
//! [`Effect`]s move balances in an internal [`Ledger`], itself made of
//! records: each market's zXMR, and collateral tokens credited by the
//! dev-only [`Message::Fund`]. [`Ledger::apply`] is the one place effects
//! take hold, which the token program's calls will replace.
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

use alloc::{collections::BTreeMap, vec::Vec};

use borsh::{BorshDeserialize, BorshSerialize};
use zxmr_core::{
    Collateral, Context, Effect, Instruction, MarketId, Outcome, Piconero, Program, ProgramHead, Returned,
};
use zxmr_monero::{
    chain::{CheckpointEntry, HeaderChain, PowVerifier},
    keys::Network,
    store::{Misses, Partial, StoreError, StoredChange, StoredKey, Table},
    Hash,
};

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
    /// [`Checkpoint`]). `admin` must sign. The transaction declares the root
    /// and the accounts of [`State::records`] of the new state.
    Initialize {
        /// Borsh of a [`Checkpoint`].
        checkpoint: Vec<u8>,
        /// The initializing account; it signs.
        admin: AccountId,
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
    /// Dev faucet: credit `amount` of collateral `token` to `caller` in the
    /// internal ledger. For devnets only.
    Fund {
        /// The account credited; it signs.
        caller: AccountId,
        /// The collateral token.
        token: AccountId,
        /// The amount.
        amount: u128,
        /// The records it uses, in key order.
        claims: Vec<Claim>,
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

/// The program's state: the bridge with its light client, and the ledger.
/// Complete in tests; partial, with the records a message claims, in the
/// program.
#[derive(Clone, Debug)]
pub struct State {
    /// The bridge and its light client.
    pub program: Program,
    /// Token balances.
    pub ledger: Ledger,
}

/// Why a message was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The bridge refused the instruction.
    Bridge(zxmr_core::Error),
    /// The ledger refused its effects.
    Ledger(LedgerError),
}

impl State {
    /// The state a program starts with from `checkpoint`.
    pub fn new(chain: HeaderChain) -> Self {
        State { program: Program::new(chain, CLOCK_UNITS_PER_SECOND), ledger: Ledger::default() }
    }

    /// A state holding only `head`, its records to be loaded.
    pub fn partial(head: ProgramHead) -> Self {
        State { program: Program::partial(head), ledger: Ledger::partial() }
    }

    /// Every record, as stored keys and values.
    pub fn records(&self) -> Vec<StoredChange> {
        let mut out = self.program.records();
        self.ledger.records(&mut out);
        out
    }

    /// Run `ix` as `caller` at `now`, and its effects on the ledger.
    pub fn execute(&mut self, caller: [u8; 32], now: u64, ix: Instruction) -> Result<Outcome<Returned>, Refusal> {
        // `Program` fills in `monero_tip` from its light client.
        let ctx = Context { caller, now, monero_tip: None };
        let out = self.program.execute(&ctx, ix, &UncheckedPow).map_err(Refusal::Bridge)?;
        self.ledger.apply(&out.effects).map_err(Refusal::Ledger)?;
        Ok(out)
    }

    /// Credit `amount` of `token` to `who` (the dev faucet).
    pub fn fund(&mut self, token: [u8; 32], who: [u8; 32], amount: u128) -> Result<(), Refusal> {
        self.ledger.fund(token, who, amount).map_err(Refusal::Ledger)
    }
}

impl Partial for State {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        match key.first() {
            Some(t) if *t >= tags::BALANCE => self.ledger.load(key, value),
            _ => self.program.load(key, value),
        }
    }

    fn misses(&self, out: &mut Misses) {
        self.program.misses(out);
        self.ledger.misses(out);
    }

    fn make_strict(&mut self) {
        self.program.make_strict();
        self.ledger.make_strict();
    }

    fn changes(&self, out: &mut Vec<StoredChange>) {
        self.program.changes(out);
        self.ledger.changes(out);
    }
}

/// Table tags of the ledger's records (the bridge's and the light client's
/// are below `0x20`).
pub mod tags {
    /// Balances, by asset and holder.
    pub const BALANCE: u8 = 0x20;
    /// Collateral the program holds, by token.
    pub const ESCROW: u8 = 0x21;
    /// zXMR supply, by market.
    pub const SUPPLY: u8 = 0x22;
}

/// A balance's asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, BorshSerialize, BorshDeserialize)]
pub enum Asset {
    /// A market's zXMR.
    Zxmr(MarketId),
    /// A collateral token.
    Token([u8; 32]),
}

/// Balances of zXMR and collateral tokens, and what the program holds.
///
/// With LEZ's token program, each market's zXMR becomes a token whose mint
/// authority is a PDA of this program, collateral moves between users'
/// holdings and program-owned holding PDAs, and [`Ledger::apply`] becomes the
/// calls that do so.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    /// Balances by asset and holder.
    pub balances: Table<(Asset, [u8; 32]), u128>,
    /// Collateral the program holds (locked collateral and stakes), by token.
    pub escrow: Table<[u8; 32], Collateral>,
    /// zXMR supply, by market.
    pub supply: Table<MarketId, Piconero>,
}

/// Why the ledger refused effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerError {
    /// An account or the escrow holds less than an effect moves.
    InsufficientBalance,
    /// A balance would overflow.
    Overflow,
}

impl Ledger {
    /// A ledger whose records are to be loaded.
    pub fn partial() -> Self {
        Ledger { balances: Table::partial(), escrow: Table::partial(), supply: Table::partial() }
    }

    /// `who`'s balance of `asset`.
    pub fn balance(&self, asset: Asset, who: &[u8; 32]) -> u128 {
        self.balances.get(&(asset, *who)).copied().unwrap_or(0)
    }

    /// Add every record.
    pub fn records(&self, out: &mut Vec<StoredChange>) {
        self.balances.stored_records(tags::BALANCE, out);
        self.escrow.stored_records(tags::ESCROW, out);
        self.supply.stored_records(tags::SUPPLY, out);
    }

    fn credit(&mut self, asset: Asset, who: [u8; 32], amount: u128) -> Result<(), LedgerError> {
        let b = self.balance(asset, &who).checked_add(amount).ok_or(LedgerError::Overflow)?;
        self.balances.insert((asset, who), b);
        Ok(())
    }

    fn debit(&mut self, asset: Asset, who: [u8; 32], amount: u128) -> Result<(), LedgerError> {
        let b = self.balance(asset, &who).checked_sub(amount).ok_or(LedgerError::InsufficientBalance)?;
        if b == 0 {
            self.balances.remove(&(asset, who));
        } else {
            self.balances.insert((asset, who), b);
        }
        Ok(())
    }

    /// Credit `amount` of collateral `token` to `who` (the dev faucet).
    pub fn fund(&mut self, token: [u8; 32], who: [u8; 32], amount: u128) -> Result<(), LedgerError> {
        self.credit(Asset::Token(token), who, amount)
    }

    /// Execute `effects` in order: the one place the bridge's effects take
    /// hold. On error the transaction fails, so the state is discarded.
    pub fn apply(&mut self, effects: &[Effect]) -> Result<(), LedgerError> {
        for e in effects {
            match *e {
                Effect::MintZxmr { market, to, amount } => {
                    self.credit(Asset::Zxmr(market), to, u128::from(amount))?;
                    let s = self.supply.get(&market).copied().unwrap_or(0);
                    self.supply.insert(market, s.checked_add(amount).ok_or(LedgerError::Overflow)?);
                }
                Effect::BurnZxmr { market, from, amount } => {
                    self.debit(Asset::Zxmr(market), from, u128::from(amount))?;
                    let s = self.supply.get(&market).copied().unwrap_or(0);
                    self.supply.insert(market, s.checked_sub(amount).ok_or(LedgerError::InsufficientBalance)?);
                }
                Effect::LockCollateral { token, from, amount } => {
                    self.debit(Asset::Token(token), from, amount)?;
                    let h = self.escrow.get(&token).copied().unwrap_or(0);
                    self.escrow.insert(token, h.checked_add(amount).ok_or(LedgerError::Overflow)?);
                }
                Effect::PayCollateral { token, to, amount } => {
                    let h = self.escrow.get(&token).copied().unwrap_or(0);
                    self.escrow.insert(token, h.checked_sub(amount).ok_or(LedgerError::InsufficientBalance)?);
                    self.credit(Asset::Token(token), to, amount)?;
                }
            }
        }
        Ok(())
    }
}

impl Partial for Ledger {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        let (tag, k) = key.split_first().ok_or(StoreError::Malformed)?;
        match *tag {
            tags::BALANCE => self.balances.load_stored(k, value),
            tags::ESCROW => self.escrow.load_stored(k, value),
            tags::SUPPLY => self.supply.load_stored(k, value),
            _ => Err(StoreError::UnknownTag),
        }
    }

    fn misses(&self, out: &mut Misses) {
        self.balances.stored_misses(tags::BALANCE, out);
        self.escrow.stored_misses(tags::ESCROW, out);
        self.supply.stored_misses(tags::SUPPLY, out);
    }

    fn make_strict(&mut self) {
        self.balances.make_strict(tags::BALANCE);
        self.escrow.make_strict(tags::ESCROW);
        self.supply.make_strict(tags::SUPPLY);
    }

    fn changes(&self, out: &mut Vec<StoredChange>) {
        self.balances.stored_changes(tags::BALANCE, out);
        self.escrow.stored_changes(tags::ESCROW, out);
        self.supply.stored_changes(tags::SUPPLY, out);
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
