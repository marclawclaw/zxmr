//! The zXMR LEZ program's messages, state and token ledger, shared by the
//! guest (`methods/guest/src/bin/zxmr.rs`), host tools and clients. Monero
//! chain state comes from each market's state attestation, a program of its
//! own ([`attestation`]: logos-monero-attestation's `monero_attestation_types`
//! and its guest).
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
//!   [`Root`]: the bridge's counters, the admin and the token programs.
//!   Every message from a transaction goes to it.
//! * each *record*, seed `SHA-256(key)` ([`record_account`]), holds one record
//!   of the [`State`]: a market, a vault, a deposit, a key image seen spent,
//!   and so on (see [`monero_lightclient::store`]). Its data is the record's
//!   stored value; an absent record has none.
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
//! # Attestations
//!
//! Each market names the attestation program it trusts when it opens
//! (`zxmr_core::AttestationChoice`), fixed for its life. An instruction that
//! needs Monero chain state (evidence, a deadline that waits for evidence,
//! opening a market) reads that program's state the same way: the message
//! carries the attestation's root and the records the run used
//! ([`AttestationClaims`]), the root runs on them, read-only, and sends the
//! attestation's root an [`AttestationMessage::Expect`] that checks them all
//! in the same transaction. The bridge picks the program to send it to
//! itself, from the market's stored attestation (`Program::consulted`),
//! never from the message: claims of another program's state fail. A
//! client's [`dry_run`] reads the attestation's records as it does the
//! bridge's (light-client keys have tags below 0x10, [`is_chain_key`]), and
//! declares the attestation's root and records too.
//!
//! # Price feeds
//!
//! A market's collateral names its price feed: an actor of an oracle program
//! (`zxmr_core::CollateralSpec::feed` and `feed_program`), which answers
//! LEZ's standard price read ([`feed`]): the bridge sends it `ReadPrice` and
//! takes the price from its `PriceReply`.
//!
//! A client's [`dry_run`] reads the account each feed holds, to learn what
//! the run does, and its claims list the feeds the run read, keyed
//! [`feed::feed_key`] (their values are not used on chain). The root, on a
//! message with such claims, takes them out ([`split_feed_claims`]), keeps
//! the message and the feeds asked in its own state ([`Root::reads`]), sends
//! each feed's actor, under the program the claim names, a `ReadPrice`, and
//! then itself a [`Message::Resume`] with the message. Each reply is taken
//! only from the actor asked ([`Root::accept_reply`]); `Resume` runs the
//! message on the replies ([`Root::take_reads`]), and a feed that did not
//! reply fails the transaction. The run looks up a market's price at its
//! pinned `(feed_program, feed)` and nowhere else, so a reply of any other
//! actor, however many the client names, prices nothing.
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
//! zXMR is a token of LEZ's token program; collateral is either such a token
//! or LEZ's native token (`zxmr_core::NATIVE_TOKEN`), as each market lists
//! it. The bridge's effects (`zxmr_core::Effect`) become synchronous calls
//! from the root to the token and ATA programs, or to the native token
//! program, in the same transaction ([`tokens`]): each market's zXMR is a
//! token this program mints, each market's collateral sits in escrows of its
//! own (a token holding per token, a native balance for the native token),
//! and users hold tokens in their associated holdings and the native token
//! in their accounts. [`tokens::TokenPrograms::effects`] is the one place effects take
//! hold. A client declares the actors those calls reach
//! ([`tokens::TokenPlan::actors`]), found from the effects of its dry run.
//!
//! # Proof of work: none
//!
//! RandomX cannot run in a program, so **the attestation program does not
//! check the proof of work of the headers it accepts**
//! ([`attestation::PowMode::Unchecked`], published in its config). Anyone may
//! submit headers, and the heaviest chain wins, but without the proof of work
//! "heaviest" means nothing: anyone can forge a chain heavier than Monero's,
//! with blocks holding whatever transactions they like, and mint zXMR against
//! deposits that never happened. **This is not secure. It is a devnet
//! prototype**, until the proof of work is checked (by a proof of RandomX
//! execution, or a committee). The bridge accepts such an attestation only
//! because the guest builds `zxmr-core` with its `devnet` feature.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod feed;
pub mod tokens;

use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use monero_lightclient::store::{Misses, Partial, StoreError, StoredChange, StoredKey};
use zxmr_core::{Context, Instruction, MarketId, Outcome, PriceAccount, Program, ProgramHead, Returned};

pub use monero_attestation_types as attestation;
pub use monero_attestation_types::{
    is_chain_key, pda, record_account, record_seed, state_account, state_seed, AccountId, Apply, AttestationClaims,
    AttestationMessage, Claim, Write, CLOCK_UNITS_PER_SECOND, MAX_CLOCK_SKEW, MAX_PROVING_SKEW, STATE_SEED,
};
use monero_lightclient::attestation::Attestation;
pub use tokens::TokenPrograms;

/// The messages the program accepts, borsh-encoded: the tag byte is the
/// variant index.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Message {
    /// Start the program, once, calling the token programs `tokens`.
    /// `admin` must sign. The transaction declares the root, with the root
    /// PDA's evidence.
    Initialize {
        /// The initializing account; it signs.
        admin: AccountId,
        /// The token and ATA programs, fixed for the deployment.
        tokens: TokenPrograms,
    },
    /// Run one bridge instruction (borsh of `zxmr_core::Instruction`) as
    /// `caller`, who signs, at time `now`, on the records claimed, and on
    /// the state of the attestation of the market it concerns if it needs
    /// one.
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
        /// The state of the market's attestation the instruction uses, if
        /// any: checked with an [`AttestationMessage::Expect`] to the
        /// attestation program the market names. Ignored, and not checked,
        /// if the instruction did not consult one.
        attestation: Option<AttestationClaims>,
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
    /// Run one bridge instruction with its proof checks made off the root:
    /// sent to an actor of this program other than the root, normally the
    /// caller's own private actor in a privacy-preserving transaction, which
    /// makes the checks `checks` asks for (`zxmr_core::Checked::check`: the
    /// curve arithmetic of payment and key image proofs, proven by the
    /// caller instead of metered) and sends the root an
    /// [`Message::ExecuteChecked`] with the other fields and the results,
    /// lending the caller's grant.
    ProveChecks {
        /// The checks to make.
        checks: Vec<zxmr_core::CheckRequest>,
        /// The caller; it signs, its actor under this program marked.
        caller: AccountId,
        /// The LEZ time (milliseconds) when the proof is made: the root's
        /// run is valid in `[now, now + MAX_PROVING_SKEW)`.
        now: u64,
        /// Borsh of a `zxmr_core::Instruction`.
        ix: Vec<u8>,
        /// The records the instruction uses, in key order.
        claims: Vec<Claim>,
        /// The attestation state the instruction uses, as in `Execute`.
        attestation: Option<AttestationClaims>,
    },
    /// [`Message::Execute`] taking the proof checks made by an actor of this
    /// program ([`Message::ProveChecks`]) in place of making them
    /// (`zxmr_core::Program::execute_checked`). The root takes it only from
    /// an actor of its own program, never from the transaction's author.
    ExecuteChecked {
        /// The caller (its grant lent by the sender).
        caller: AccountId,
        /// The LEZ time (milliseconds) the proof was made at.
        now: u64,
        /// Borsh of a `zxmr_core::Instruction`.
        ix: Vec<u8>,
        /// The records the instruction uses, in key order.
        claims: Vec<Claim>,
        /// The attestation state the instruction uses, as in `Execute`.
        attestation: Option<AttestationClaims>,
        /// The checks made.
        checked: zxmr_core::Checked,
    },
    /// From the root to itself, after it asked the price feeds a message
    /// reads (`ReadPrice`): run `message`, the borsh of the
    /// [`Message::Execute`] or [`Message::ExecuteChecked`] it was sent, minus
    /// the feed claims ([`split_feed_claims`]), on the replies. Refused from
    /// anyone but the root, and while a feed has not replied. The caller's
    /// grants, and those of the token programs' actors the transaction
    /// marked, are lent to it, as the message had them.
    Resume {
        /// Borsh of the message to run.
        message: Vec<u8>,
    },
}

/// The root actor's state.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Root {
    /// The bridge's small state.
    pub head: ProgramHead,
    /// The account that initialized the program.
    pub admin: [u8; 32],
    /// The token and ATA programs the effects call.
    pub tokens: TokenPrograms,
    /// The price reads in flight: empty but between a message that reads
    /// prices and its [`Message::Resume`], within one transaction.
    pub reads: Vec<PriceRead>,
}

/// A price read in flight: the feed `account` of the oracle program
/// `program` was sent `ReadPrice`, and its reply is `price` once it came.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PriceRead {
    /// The oracle program the feed's actor belongs to.
    pub program: AccountId,
    /// The feed's account.
    pub account: AccountId,
    /// The price the feed replied with, once it did.
    pub price: Option<PriceAccount>,
}

/// Why a price read was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// Prices are already being read for another message.
    Busy,
    /// A feed is named twice.
    Twice,
    /// The reply is not from an actor the root asked.
    NotAsked,
    /// The actor replied already.
    Answered,
    /// A feed asked has not replied.
    Unanswered,
}

impl core::fmt::Display for ReadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            ReadError::Busy => "prices are already being read",
            ReadError::Twice => "a price feed is named twice",
            ReadError::NotAsked => "a price reply from an actor that was not asked",
            ReadError::Answered => "a price feed replied twice",
            ReadError::Unanswered => "a price feed did not reply",
        })
    }
}

impl Root {
    /// Note that each of `feeds` (as `(program, account)`) is sent
    /// `ReadPrice`. Only one message's reads are in flight at a time.
    pub fn start_reads(&mut self, feeds: &[(AccountId, AccountId)]) -> Result<(), ReadError> {
        if !self.reads.is_empty() {
            return Err(ReadError::Busy);
        }
        for (i, f) in feeds.iter().enumerate() {
            if feeds[..i].contains(f) {
                return Err(ReadError::Twice);
            }
        }
        self.reads = feeds.iter().map(|&(program, account)| PriceRead { program, account, price: None }).collect();
        Ok(())
    }

    /// Take `price`, the reply of the actor `(account, program)`: only if the
    /// root asked it, and it did not reply yet.
    pub fn accept_reply(
        &mut self,
        program: &AccountId,
        account: &AccountId,
        price: PriceAccount,
    ) -> Result<(), ReadError> {
        let read = self
            .reads
            .iter_mut()
            .find(|r| r.program == *program && r.account == *account)
            .ok_or(ReadError::NotAsked)?;
        if read.price.is_some() {
            return Err(ReadError::Answered);
        }
        read.price = Some(price);
        Ok(())
    }

    /// Whether the root asked the actor `(account, program)` and awaits its
    /// reply.
    pub fn awaits(&self, program: &AccountId, account: &AccountId) -> bool {
        self.reads.iter().any(|r| r.program == *program && r.account == *account && r.price.is_none())
    }

    /// The replies, as `(program, account, price)`, once every feed asked
    /// replied; the reads are over.
    pub fn take_reads(&mut self) -> Result<Vec<(AccountId, AccountId, PriceAccount)>, ReadError> {
        let replies = self
            .reads
            .iter()
            .map(|r| r.price.map(|p| (r.program, r.account, p)).ok_or(ReadError::Unanswered))
            .collect::<Result<Vec<_>, _>>()?;
        self.reads.clear();
        Ok(replies)
    }
}

/// The program's state: the bridge, and the attestation an instruction may
/// read. Complete in tests; partial, with the records a message claims, in
/// the program.
#[derive(Clone, Debug)]
pub struct State {
    /// The bridge.
    pub program: Program,
    /// The state of the attestation the instruction may consult, read-only.
    pub attestation: Option<Attestation>,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    /// The state a program starts with.
    pub fn new() -> Self {
        State { program: Program::new(CLOCK_UNITS_PER_SECOND), attestation: None }
    }

    /// A state holding only `head`, its records to be loaded, reading
    /// `attestation`.
    pub fn partial(head: ProgramHead, attestation: Option<Attestation>) -> Self {
        State { program: Program::partial(head), attestation }
    }

    /// Every record of the bridge, as stored keys and values.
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
        self.execute_checked(caller, now, ix, zxmr_core::Checked::default())
    }

    /// [`State::execute`] taking the proof checks `checked` made off the
    /// root in place of making them.
    pub fn execute_checked(
        &mut self,
        caller: [u8; 32],
        now: u64,
        ix: Instruction,
        checked: zxmr_core::Checked,
    ) -> Result<Outcome<Returned>, zxmr_core::Error> {
        let ctx = Context { caller, now };
        self.program.execute_checked(&ctx, ix, self.attestation.as_ref(), checked)
    }
}

/// Light-client keys go to the attestation, the rest to the bridge. The
/// attestation is read-only: its changes, which a run cannot make, are not
/// reported.
impl Partial for State {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        if is_chain_key(key) {
            self.attestation.as_mut().ok_or(StoreError::UnknownTag)?.load(key, value)
        } else {
            self.program.load(key, value)
        }
    }

    fn misses(&self, out: &mut Misses) {
        self.program.misses(out);
        if let Some(a) = &self.attestation {
            a.misses(out);
        }
    }

    fn make_strict(&mut self) {
        self.program.make_strict();
        if let Some(a) = &mut self.attestation {
            a.make_strict();
        }
    }

    fn changes(&self, out: &mut Vec<StoredChange>) {
        self.program.changes(out);
    }
}

/// What a message did to the bridge records it claimed: one
/// [`Message::Apply`] per claim, as `(key, expect, write)`, in claim order.
/// Fails if the run changed a record not claimed.
pub fn applies(claims: &[Claim], state: &State) -> Result<Vec<Apply>, StoredKey> {
    let mut changes = Vec::new();
    state.changes(&mut changes);
    let records: Vec<Claim> = claims.iter().filter(|c| !feed::is_feed_key(&c.key)).cloned().collect();
    monero_attestation_types::applies(&records, changes)
}

/// The price feeds a client's dry run read, as `(program, account, data)`:
/// the feed claims of a message. On chain only the `(program, account)`
/// matter ([`split_feed_claims`]): the price is the feed's reply.
pub fn feed_reads(claims: &[Claim]) -> Vec<(AccountId, AccountId, Option<Vec<u8>>)> {
    claims.iter().filter_map(|c| feed::parse_feed_key(&c.key).map(|(p, a)| (p, a, c.value.clone()))).collect()
}

/// A message's claims without its feed claims, and the feeds they name as
/// `(program, account)`, in claim order: the feeds the root asks with
/// `ReadPrice`. A feed claim's value is not used.
pub fn split_feed_claims(claims: Vec<Claim>) -> (Vec<Claim>, Vec<(AccountId, AccountId)>) {
    let mut feeds = Vec::new();
    let mut records = Vec::with_capacity(claims.len());
    for c in claims {
        match feed::parse_feed_key(&c.key) {
            Some(f) => feeds.push(f),
            None => records.push(c),
        }
    }
    (records, feeds)
}

/// A client's dry run: what `f` returned, and what a message running it
/// must carry.
#[cfg(feature = "std")]
#[derive(Debug)]
pub struct DryRun<T> {
    /// What `f` returned.
    pub out: T,
    /// The bridge records it used.
    pub claims: Vec<Claim>,
    /// The attestation state it used, if it consulted the attestation.
    pub attestation: Option<AttestationClaims>,
    /// The attestation program it consulted: the one whose root and records
    /// the transaction must declare.
    pub consulted: Option<AccountId>,
    /// The state as `f` left it.
    pub state: State,
}

/// A client's dry run of `f` from `root`, reading the attestation whose root
/// is `attestation` (that of the market the instruction concerns, if it may
/// need one), fetching records of either with `fetch` as the run asks for
/// them: light-client keys ([`is_chain_key`]) from the attestation program,
/// the others from this one.
#[cfg(feature = "std")]
pub fn dry_run<T, E>(
    root: &Root,
    attestation: Option<&attestation::AttestationHead>,
    fetch: impl FnMut(&[u8]) -> Result<Option<Vec<u8>>, E>,
    f: impl FnMut(&mut State) -> T,
) -> Result<DryRun<T>, monero_lightclient::store::RunError<E>> {
    let fresh = || State::partial(root.head.clone(), attestation.map(|h| Attestation::partial(h.clone())));
    let (out, state, used) = monero_lightclient::store::run_loading(fresh, fetch, f)?;
    let consulted = state.program.consulted();
    let (chain, bridge): (Vec<_>, Vec<_>) = used.into_iter().partition(|(k, _)| is_chain_key(k));
    let to_claims = |v: Vec<StoredChange>| v.into_iter().map(|(key, value)| Claim { key, value }).collect();
    let attestation = match (consulted, attestation) {
        (Some(_), Some(head)) => {
            Some(AttestationClaims { root: borsh::to_vec(head).expect("encodes"), claims: to_claims(chain) })
        }
        _ => None,
    };
    Ok(DryRun { out, claims: to_claims(bridge), attestation, consulted, state })
}
