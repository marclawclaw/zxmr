//! The zXMR LEZ program's messages, state and token ledger, shared by the
//! guest (`methods/guest/src/bin/zxmr.rs`) and host tools.
//!
//! # Actor
//!
//! The program is a LEZ actor program. Its whole state is one actor: the
//! program's public PDA with seed [`STATE_SEED`] ([`state_account`]). Every
//! [`Message`] is sent to that actor (the transaction's root). The state is a
//! borsh [`State`] whose first field is the [`zxmr_core::Program`], so a
//! client that only needs the bridge decodes a `Program` from the prefix.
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
//! [`Effect`]s move balances in an internal [`Ledger`] kept in the state: each
//! market's zXMR, and collateral tokens credited by the dev-only
//! [`Message::Fund`]. Real token-program messages are a later step.
//!
//! # Proof of work
//!
//! RandomX cannot run in a program. Headers are accepted only from the
//! relayer named at initialization, without checking their proof of work
//! ([`TrustedRelay`]): a trusted relay for devnets, not the design target.

#[cfg(feature = "devnet")]
pub mod devnet;

use std::collections::BTreeMap;

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::account::AccountId;
use zxmr_core::{Collateral, Effect, MarketId, Piconero, Program};
use zxmr_monero::{
    chain::{CheckpointEntry, HeaderChain, PowVerifier},
    Hash,
};

/// The seed of the state actor's PDA.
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
    /// [`Checkpoint`]); `relayer` alone may submit headers; `admin` must sign.
    Initialize {
        /// Borsh of a [`Checkpoint`].
        checkpoint: Vec<u8>,
        /// The only account that may submit headers.
        relayer: AccountId,
        /// The initializing account; it signs.
        admin: AccountId,
    },
    /// Run one bridge instruction (borsh of `zxmr_core::Instruction`) as
    /// `caller`, who signs, at time `now`.
    Execute {
        /// The account the bridge sees as the caller; it signs.
        caller: AccountId,
        /// The current LEZ time (milliseconds); the transaction is valid only
        /// in blocks stamped in `[now, now + MAX_CLOCK_SKEW)`.
        now: u64,
        /// Borsh of a `zxmr_core::Instruction`.
        ix: Vec<u8>,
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
    },
}

/// The program's whole state, the state actor's data.
#[derive(Clone, Debug, BorshSerialize, BorshDeserialize)]
pub struct State {
    /// The bridge and its light client. First, so clients can decode it alone.
    pub program: Program,
    /// The only account that may submit headers.
    pub relayer: [u8; 32],
    /// The account that initialized the program.
    pub admin: [u8; 32],
    /// Token balances.
    pub ledger: Ledger,
}

/// The light client's starting point, as [`Message::Initialize`] carries it.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Checkpoint {
    /// At least 735 consecutive blocks, oldest first.
    pub entries: Vec<CheckpointEntry>,
    /// RandomX seed blocks below the checkpoint the next headers need.
    pub seeds: Vec<(u64, Hash)>,
}

impl Checkpoint {
    /// The light client it starts.
    pub fn chain(&self) -> Result<HeaderChain, zxmr_monero::Error> {
        HeaderChain::from_checkpoint(&self.entries, &self.seeds)
    }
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
#[derive(Clone, Debug, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Ledger {
    /// Balances by asset and holder.
    pub balances: BTreeMap<(Asset, [u8; 32]), u128>,
    /// Collateral the program holds (locked collateral and stakes), by token.
    pub escrow: BTreeMap<[u8; 32], Collateral>,
    /// zXMR supply, by market.
    pub supply: BTreeMap<MarketId, Piconero>,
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
    /// `who`'s balance of `asset`.
    pub fn balance(&self, asset: Asset, who: &[u8; 32]) -> u128 {
        self.balances.get(&(asset, *who)).copied().unwrap_or(0)
    }

    fn credit(&mut self, asset: Asset, who: [u8; 32], amount: u128) -> Result<(), LedgerError> {
        let b = self.balances.entry((asset, who)).or_default();
        *b = b.checked_add(amount).ok_or(LedgerError::Overflow)?;
        Ok(())
    }

    fn debit(&mut self, asset: Asset, who: [u8; 32], amount: u128) -> Result<(), LedgerError> {
        let b = self.balances.entry((asset, who)).or_default();
        *b = b.checked_sub(amount).ok_or(LedgerError::InsufficientBalance)?;
        if *b == 0 {
            self.balances.remove(&(asset, who));
        }
        Ok(())
    }

    /// Credit `amount` of collateral `token` to `who` (the dev faucet).
    pub fn fund(&mut self, token: [u8; 32], who: [u8; 32], amount: u128) -> Result<(), LedgerError> {
        self.credit(Asset::Token(token), who, amount)
    }

    /// Execute `effects` in order. On error the transaction fails, so the
    /// state is discarded.
    pub fn apply(&mut self, effects: &[Effect]) -> Result<(), LedgerError> {
        for e in effects {
            match *e {
                Effect::MintZxmr { market, to, amount } => {
                    self.credit(Asset::Zxmr(market), to, u128::from(amount))?;
                    let s = self.supply.entry(market).or_default();
                    *s = s.checked_add(amount).ok_or(LedgerError::Overflow)?;
                }
                Effect::BurnZxmr { market, from, amount } => {
                    self.debit(Asset::Zxmr(market), from, u128::from(amount))?;
                    let s = self.supply.entry(market).or_default();
                    *s = s.checked_sub(amount).ok_or(LedgerError::InsufficientBalance)?;
                }
                Effect::LockCollateral { token, from, amount } => {
                    self.debit(Asset::Token(token), from, amount)?;
                    let h = self.escrow.entry(token).or_default();
                    *h = h.checked_add(amount).ok_or(LedgerError::Overflow)?;
                }
                Effect::PayCollateral { token, to, amount } => {
                    let h = self.escrow.entry(token).or_default();
                    *h = h.checked_sub(amount).ok_or(LedgerError::InsufficientBalance)?;
                    self.credit(Asset::Token(token), to, amount)?;
                }
            }
        }
        Ok(())
    }
}

/// Accepts any proof of work: headers come only from the trusted relayer.
pub struct TrustedRelay;

impl PowVerifier for TrustedRelay {
    fn verify(&self, _seed_hash: &Hash, _pow_blob: &[u8], _difficulty: u128) -> bool {
        true
    }
}

/// The state actor's account: the public PDA of the program at
/// `program_account` (the program's address, its header account) with seed
/// [`STATE_SEED`]. `SHA-256("/LEE/v0.2/AccountId/PDA/" ‖ 8 zero bytes ‖
/// program_account ‖ "state" zero-padded to 32 bytes)`.
pub fn state_account(program_account: &[u8; 32]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut prefix = [0u8; 32];
    prefix[..24].copy_from_slice(b"/LEE/v0.2/AccountId/PDA/");
    let mut seed = [0u8; 32];
    seed[..STATE_SEED.len()].copy_from_slice(STATE_SEED.as_bytes());
    let mut h = Sha256::new();
    h.update(prefix);
    h.update(program_account);
    h.update(seed);
    h.finalize().into()
}

/// The state seed as LEZ's `PdaSeed` bytes.
pub fn state_seed() -> [u8; 32] {
    let mut seed = [0u8; 32];
    seed[..STATE_SEED.len()].copy_from_slice(STATE_SEED.as_bytes());
    seed
}
