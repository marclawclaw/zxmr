//! `zxmr_module`: the Logos core module for zXMR.
//!
//! It turns what a Monero wallet and Monero's chain say into the evidence the
//! zXMR program checks, and submits instructions to the program on LEZ:
//!
//! * from the chain ([`Chain`], the `monero_attestation_module` of
//!   logos-monero-attestation, which reads its node): a transaction and its
//!   inclusion proof. That module also relays headers to attestation
//!   programs, reads them and builds the checkpoints that start them; this
//!   one only reads attestations' roots and records, for its dry runs;
//! * from the wallet ([`Wallet`], the `phi_monero_wallet_core_module`, in
//!   marclawclaw's fork that adds what logos-co/logos-monero-wallet-core-module#25
//!   asks for): transaction keys for payment proofs, received outputs and their
//!   signed key images, the view key for change, and the reserve's spend-key
//!   signature. The payment builders also take a transaction key as an
//!   argument, for a payment from another wallet;
//! * to LEZ ([`Lez`], the `lez_core` module): [`Instruction`]s for the
//!   program, sent with the records they claim and the token accounts they
//!   reach ([`Zxmr::submit`]), and reads of its root and records.
//!
//! [`Zxmr`] holds the three and the [`Config`]. It is pure: the Logos glue
//! (behind the default `logos_module` feature) implements the traits with the
//! generated module clients, and the tests implement them with
//! `monero_attestation_module`'s core on a regtest node, `monero-wallet-rpc`
//! and the programs' accounts held in memory.

use curve25519_dalek::Scalar;
use rand::rngs::OsRng;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zxmr_core::{
    deposit_message,
    monero::{
        block::InclusionProof,
        key_image::KeyImageProof,
        keys::{Address, Network},
        message::MessageSignature,
        payment::OutputProof,
        tx::{Tx, TxEvidence},
        Hash,
    },
    reserve_message, spend_message, AccountId, AttestationChoice, CollateralAsset, CollateralIndex, Deposit,
    DepositTerms, Handover, HandoverId, Instruction, Market, MarketId, OutputStatus, Program, ProvenUse, Redemption,
    RequestId, Returned, SpendOutputUse, Vault, VaultId,
};
pub use zxmr_program_types::{attestation::AttestationHead, state_account, DryRun, Root};
use zxmr_program_types::{
    dry_run, feed, is_chain_key, record_account,
    tokens::{escrow, zxmr_definition, zxmr_name, TokenPrograms, NATIVE_TOKEN_PROGRAM},
    Message, State,
};

pub mod address;
pub mod answers;
pub mod curate;
pub mod deploy;
pub mod exits;
pub mod finalize;
pub mod forge;
mod fraud;
pub mod gate;
pub mod headers;
pub mod headers_store;
pub mod inclusion;
pub mod jobs;
pub mod operate;
pub mod oracle;
pub mod overview;
pub mod private;
pub mod refusal;
pub mod roles;
pub mod sends;
pub mod service;
pub mod signer;
pub mod spending;
pub mod timefmt;
pub mod unsent;
pub mod verify;
pub mod view;
pub mod wallet;

#[cfg(feature = "logos_module")]
mod glue;

pub use roles::Role;
pub use wallet::{ReceivedOutput, Wallet};

/// Errors cross the module boundary as text.
pub type Result<T> = std::result::Result<T, String>;

pub use address::{account_address, account_short};

/// The codes an error starts with (`<code>: <text>`) when a program has no
/// state on LEZ yet. They are states to set up, not failures, and the app
/// shows a setup card for them instead of an error: the code is the
/// interface, the text after it is for people.
///
/// The program is not on LEZ at the configured id (a fresh devnet, or
/// settings that name a program of an older one).
pub const NOT_DEPLOYED: &str = "not_deployed";
/// The program is deployed, but nobody has initialized it.
pub const NOT_INITIALIZED: &str = "not_initialized";
/// LEZ answers nothing, for the program and for the configured account
/// alike: no LEZ wallet is open in `lez_core`.
pub const WALLET_CLOSED: &str = "wallet_closed";

/// The code of an error that says a program is not set up yet, if it is one:
/// `not_deployed`, `not_initialized`, `wallet_closed`, or
/// `attestation_not_deployed` and `attestation_not_initialized` for the
/// attestation program.
pub fn absent_code(error: &str) -> Option<&str> {
    let code = error.split_once(": ")?.0;
    let base = code.strip_prefix("attestation_").unwrap_or(code);
    [NOT_DEPLOYED, NOT_INITIALIZED, WALLET_CLOSED].contains(&base).then_some(code)
}

/// Monero's chain, through `monero_attestation_module`.
pub trait Chain {
    /// A confirmed transaction with its inclusion proof, as the module's
    /// `evidence(txid)` gives it from its node ([`Evidence::from_reply`]).
    fn evidence(&self, txid: &str) -> Result<Evidence>;
    /// What `monero_attestation_module` is set to: its network, the
    /// attestation it relays to and whether it will send to it
    /// ([`forge`], the Relay page's false header). A chain client without
    /// that module has none.
    fn relay_setup(&self) -> Result<forge::RelaySetup> {
        Err("this chain client has no attestation module".into())
    }
    /// The node's height: its number of blocks.
    fn node_height(&self) -> Result<u64> {
        Err("this chain client has no node".into())
    }
    /// The node's block at `height` on its main chain.
    fn node_block(&self, _height: u64) -> Result<forge::NodeBlock> {
        Err("this chain client has no node".into())
    }
}

/// How many times a transaction is built and sent while the attestation's
/// root keeps changing under it.
const ATTESTATION_ATTEMPTS: u32 = 3;

/// What the person is told while a transaction is built again.
const ATTESTATION_MOVED: &str = "The attestation moved on; trying again with its new state";

/// A transaction that runs an instruction, and what it was built from.
struct Execution {
    /// The program's root, the caller, then the rest: each account, its program, and whether it signs.
    actors: Vec<(AccountId, AccountId, bool)>,
    message: Message,
    /// The attestation it read, if it read one, and the root bytes it claims.
    claimed: Option<(AccountId, Vec<u8>)>,
    /// What the instruction returns.
    value: Returned,
}

/// Whether `error` carries the LEZ wallet's `wallet FFI error <code>`.
fn wallet_refused_with(error: &str, code: &str) -> bool {
    error.split("wallet FFI error ").skip(1).any(|rest| rest.split(|c: char| !c.is_ascii_digit()).next() == Some(code))
}

/// Build a transaction and send it. The attestation program accepts only the
/// exact root a transaction claims, and every header pushed changes it, so one
/// the wallet's simulation refused is built again from fresh reads if `moved`
/// finds another root than it claims, [`ATTESTATION_ATTEMPTS`] times in all.
/// Any other refusal is returned as it is.
fn resend_while_attestation_moves<B, T>(
    mut build: impl FnMut() -> Result<B>,
    mut send: impl FnMut(&B) -> Result<T>,
    mut moved: impl FnMut(&B) -> bool,
    mut again: impl FnMut(),
) -> Result<(B, T)> {
    let mut attempt = 1;
    loop {
        let built = build()?;
        match send(&built) {
            Ok(sent) => return Ok((built, sent)),
            Err(e) if attempt < ATTESTATION_ATTEMPTS && unsent::would_fail(&e) && moved(&built) => {
                again();
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// LEZ, through the `lez_core` module.
pub trait Lez {
    /// Send a public transaction: `message` delivered to the actor at
    /// `accounts[root]`, each account acting under the program in
    /// `actor_programs` at the same index.
    fn send(
        &self,
        accounts: Vec<String>,
        root: u64,
        signers: Vec<bool>,
        message: Vec<u8>,
        actor_programs: Vec<String>,
    ) -> Result<Value>;
    /// Why the send with these arguments fails when it is simulated, in the simulator's words: [`Lez::send`]
    /// gives only a code. Nothing is sent. None when it does not fail, or the client cannot say.
    fn revert_reason(
        &self,
        _accounts: &[String],
        _root: u64,
        _signers: &[bool],
        _message: &[u8],
        _actor_programs: &[String],
    ) -> Option<String> {
        None
    }
    /// A public account as `get_account_public` returns it:
    /// `{ nonce, actor_states: [{ program, data }] }`, hex. `Ok(Value::Null)`
    /// when lez_core answers nothing, which it does for a missing account and
    /// for a failed read alike (no wallet open, any wallet error): a reader
    /// that must tell them apart treats `Null` as unread.
    fn account(&self, id: &str) -> Result<Value>;
    /// A public account's balance of LEZ's native token. By default its
    /// actor state under the native token program, read with
    /// [`Lez::account`] ([`native_balance_of`]); the glue asks `lez_core`'s
    /// `get_balance`.
    fn native_balance(&self, id: &str) -> Result<u128> {
        native_balance_of(&self.account(id)?)
    }
    /// LEZ's fees now (`lez_core`'s `get_fee_state`).
    fn fee_state(&self) -> Result<spending::FeeState> {
        Err("this LEZ client reads no fees".into())
    }
    /// The public accounts the LEZ wallet holds the keys of (`lez_core`'s `list_accounts`), hex,
    /// lower case. Empty while no wallet is open. The accounts a role may act as: nothing else is
    /// accepted for one.
    fn own_accounts(&self) -> Result<Vec<String>> {
        Err("this LEZ client lists no wallet accounts".into())
    }
    /// The private accounts the LEZ wallet holds the keys of (`lez_core`'s `list_accounts`), hex, lower case.
    fn private_accounts(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// The native token a private account of the wallet holds, as the wallet last saw it.
    fn private_balance(&self, _id: &str) -> Result<u128> {
        Err("this LEZ client reads no private accounts".into())
    }
    /// A private account of the wallet as the wallet last saw it, in [`Lez::account`]'s shape; `Null` when it gives
    /// none.
    fn private_account(&self, _id: &str) -> Result<Value> {
        Err("this LEZ client reads no private accounts".into())
    }
    /// Prove and send a privacy-preserving transaction, returning as [`Lez::send`] does. Takes minutes, and
    /// `lez_core` answers nothing else meanwhile.
    fn send_private(&self, _tx: &private::PrivateSend) -> Result<Value> {
        Err("this LEZ client sends no private transactions".into())
    }
    /// Whether the open LEZ wallet holds the key of the public account `id` (hex), and so can sign as it.
    /// `false` too while no wallet is open: [`Lez::own_accounts`] is empty then.
    fn holds_key(&self, _id: &str) -> Result<bool> {
        Ok(true)
    }
    /// A new public account of the LEZ wallet, hex: the wallet holds its key.
    /// For the accounts of a program deploy and the first holding of a token.
    fn new_account(&self) -> Result<String> {
        Err("this LEZ client makes no accounts".into())
    }
    /// Move `amount` of the native token from the wallet's account `from` to
    /// `to` (hex, `to` possibly new), returning once it is in a block.
    fn transfer(&self, _from: &str, _to: &str, _amount: u128) -> Result<()> {
        Err("this LEZ client makes no transfers".into())
    }
    /// Keep the LEZ wallet's keys (after [`Lez::new_account`]).
    fn persist(&self) -> Result<()> {
        Ok(())
    }
    /// A send that was refused is about to be built again: say `why` to
    /// whoever waits. A client nobody waits on says nothing.
    fn trying_again(&self, _why: &str) {}
    /// Deploy `binary` (a RISC Zero program binary) as an immutable program
    /// at `header`, its segments at `segments` (accounts made with
    /// [`Lez::new_account`]), `payer` (hex) paying: the whole upload, one
    /// transaction a segment and one for the header, returning once the
    /// header is in a block. Takes minutes.
    fn upload(&self, _header: &str, _segments: &[String], _binary: &[u8], _payer: &str) -> Result<()> {
        Err("this LEZ client deploys no programs".into())
    }
    /// The time to date a message with, in milliseconds: the wall clock
    /// [`CLOCK_MARGIN_MS`] back, so the block that includes it is stamped
    /// after it.
    fn now_ms(&self) -> Result<u64> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?;
        Ok(u64::try_from(now.as_millis()).map_err(|e| e.to_string())?.saturating_sub(CLOCK_MARGIN_MS))
    }
}

/// How far behind the wall clock the module dates a message. The program
/// accepts it in blocks stamped within two minutes after that time.
pub const CLOCK_MARGIN_MS: u64 = 5_000;

/// What the module is pointed at. Persisted by the glue.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// `mainnet`, `stagenet`, `testnet` or `regtest`: the node's network and
    /// the addresses expected.
    pub network: String,
    /// The zXMR program, as hex.
    pub program_id: String,
    /// The program's root account, as hex; empty to derive it from
    /// `program_id` ([`state_account`]).
    pub state_account: String,
    /// The LEZ account this module acted as before each role had its own: hex.
    /// Kept as stored, and never a role's account: a role with none of its own
    /// is on none until the person chooses one ([`roles`]); nothing that signs
    /// reads it. Each market names the attestation it reads; which one headers
    /// are relayed to is `monero_attestation_module`'s config.
    pub account: String,
    /// The LEZ account of each role (curator, operator, oracle, user), hex,
    /// "" for a role not chosen yet: it signs and pays for what the role
    /// does, and is the caller the program sees ([`roles`]). The relayer's is
    /// `monero_attestation_module`'s `account`.
    pub accounts: roles::RoleAccounts,
    /// What the LEZ wallet said of the account chosen for each role (by role name, the relayer's too): its CAIP-10
    /// `ref` and its `label`, kept with the choice ([`roles::Choice`]). Only `choose_account` writes it, and
    /// a role's is read only while it names the role's account now.
    pub account_choices: std::collections::BTreeMap<String, roles::Choice>,
    /// The image id the zXMR program must have, as hex, for a devnet that
    /// deploys its own build; empty for the reviewed build this module ships
    /// with ([`verify::ZXMR_IMAGE_ID`]).
    pub expected_image_id: String,
    /// Accept a mutable zXMR program, for a devnet. Off by default.
    pub allow_mutable: bool,
    /// The testnet price oracle: prices the configured account posts to its
    /// feeds, and whether the module keeps them fresh ([`oracle`]). Testnet
    /// only.
    pub oracle: oracle::OracleConfig,
    /// The manual price-feed program, as hex; empty for the one deployed
    /// from the Deploy page, if any ([`oracle`]).
    pub feed_program: String,
    /// The image id the price-feed program must have, as hex, for a devnet
    /// that deploys its own build; empty for the reviewed build
    /// ([`verify::FEED_IMAGE_ID`]). The Deploy page shows the check.
    pub expected_feed_image_id: String,
    /// The time zone the times are shown in ([`timefmt`]): "" for the machine's own (the default), `UTC`,
    /// or an IANA name such as `Europe/Paris`. `configure` refuses a name that is none.
    pub time_zone: String,
}

impl Config {
    /// The address network: regtest uses mainnet addresses.
    pub fn address_network(&self) -> Result<Network> {
        match self.network.as_str() {
            "mainnet" | "regtest" => Ok(Network::Mainnet),
            "stagenet" => Ok(Network::Stagenet),
            "testnet" => Ok(Network::Testnet),
            other => Err(format!("unknown network {other:?}")),
        }
    }

    /// The chain network: regtest blocks count as mainnet's.
    pub fn chain_network(&self) -> Result<Network> {
        self.address_network()
    }

    /// The program's state account, as hex.
    pub fn state_account(&self) -> Result<String> {
        if !self.state_account.is_empty() {
            return Ok(self.state_account.clone());
        }
        Ok(hex::encode(state_account(&self.program()?)))
    }

    /// The program's account.
    pub fn program(&self) -> Result<AccountId> {
        account_id(&self.program_id).map_err(|e| format!("program id: {e}"))
    }
}

/// A payment a spend of a reserve made, as the operator states it to justify
/// the spend. Every other output must be change back to the reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Payment {
    /// Paid a redemption of the vault.
    Redemption(RequestId),
    /// Paid an accepted handover into the acceptor's reserve.
    Handover(HandoverId),
}

/// A transaction and the proof that it is in a block: `monero_attestation_module`'s
/// `Evidence`, as its `evidence` call encodes it (borsh).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, borsh::BorshSerialize, borsh::BorshDeserialize)]
pub struct Evidence {
    /// The pruned transaction.
    pub tx: TxEvidence,
    /// Its place in the block.
    pub inclusion: InclusionProof,
    /// The block's height.
    pub height: u64,
    /// The block's hash.
    pub block_hash: Hash,
    /// Blocks on the node's main chain from this block to its tip, inclusive.
    pub confirmations: u64,
}

impl Evidence {
    /// The evidence in a reply of `monero_attestation_module.evidence` (its
    /// `result`): the `borsh` field, hex. The transaction's hash is checked
    /// against `txid`.
    pub fn from_reply(reply: &Value, txid: &str) -> Result<Evidence> {
        let bytes = hex::decode(str_field(reply, "borsh")?).map_err(|e| format!("evidence: {e}"))?;
        let e: Evidence = borsh::from_slice(&bytes).map_err(|e| format!("evidence: {e}"))?;
        if parse(&e.tx)?.hash != hash(txid)? {
            return Err("monero_attestation_module returned another transaction's evidence".into());
        }
        Ok(e)
    }
}

/// Every record of the bridge, by kind, each list in id order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Records {
    /// Markets.
    pub market: Vec<Market>,
    /// Vaults.
    pub vault: Vec<Vault>,
    /// Deposit requests.
    pub deposit: Vec<Deposit>,
    /// Redemption requests.
    pub redemption: Vec<Redemption>,
    /// Handovers.
    pub handover: Vec<Handover>,
}

/// A record kind, as `get` and `list` name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A market.
    Market,
    /// A vault.
    Vault,
    /// A deposit request.
    Deposit,
    /// A redemption request.
    Redemption,
    /// A handover.
    Handover,
}

impl Kind {
    /// Every kind, in the order [`Zxmr::records`] tries them.
    pub const ALL: [Kind; 5] = [Kind::Market, Kind::Vault, Kind::Deposit, Kind::Redemption, Kind::Handover];

    /// Its name: `market`, `vault`, `deposit`, `redemption` or `handover`.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Market => "market",
            Kind::Vault => "vault",
            Kind::Deposit => "deposit",
            Kind::Redemption => "redemption",
            Kind::Handover => "handover",
        }
    }

    /// The kind named `s` ([`Kind::name`]).
    pub fn parse(s: &str) -> Result<Kind> {
        Ok(match s {
            "market" => Kind::Market,
            "vault" => Kind::Vault,
            "deposit" => Kind::Deposit,
            "redemption" => Kind::Redemption,
            "handover" => Kind::Handover,
            other => return Err(format!("unknown kind {other:?}")),
        })
    }
}

/// `program`'s state on `account` on LEZ, if it has any.
pub(crate) fn actor_state_of(lez: &impl Lez, account: &AccountId, program: &AccountId) -> Result<Option<Vec<u8>>> {
    state_in(&lez.account(&hex::encode(account))?, program)
}

/// What `a`, an account as [`Lez::account`] returns it, holds under `program`.
fn state_in(a: &Value, program: &AccountId) -> Result<Option<Vec<u8>>> {
    let program = hex::encode(program);
    let Some(states) = a["actor_states"].as_array() else { return Ok(None) };
    let Some(state) = states.iter().find(|s| s["program"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&program)))
    else {
        return Ok(None);
    };
    let data = hex::decode(str_field(state, "data")?).map_err(|e| e.to_string())?;
    Ok((!data.is_empty()).then_some(data))
}

/// The native balance in an account as [`Lez::account`] returns it: its
/// actor state under the native token program, a `u128` little-endian (no
/// state: none).
pub fn native_balance_of(account: &Value) -> Result<u128> {
    let program = hex::encode(NATIVE_TOKEN_PROGRAM);
    let Some(state) = account["actor_states"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["program"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&program))))
    else {
        return Ok(0);
    };
    let data = hex::decode(str_field(state, "data")?).map_err(|e| e.to_string())?;
    match data.len() {
        0 => Ok(0),
        16 => Ok(u128::from_le_bytes(data.try_into().expect("16 bytes"))),
        n => Err(format!("native balance: {n} bytes")),
    }
}

/// A market's collateral, as a holder and the market see it: what it is, the
/// holder's balance of it and the market's escrow of it
/// ([`Zxmr::collateral`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollateralBalance {
    /// The market.
    pub market: MarketId,
    /// Its place in the market's list.
    pub index: CollateralIndex,
    /// LEZ's native token, `{ "kind": "native" }`, or a token,
    /// `{ "kind": "token", "definition": … }`.
    pub asset: CollateralAsset,
    /// The holder asked about.
    pub holder: AccountId,
    /// For a token, the holder's associated holding of it, which may not
    /// exist yet; none for the native token, which an account holds itself.
    pub holding: Option<AccountId>,
    /// The holder's balance: its native balance (`lez_core`'s
    /// `get_balance`), or its holding's (0 without one).
    pub balance: u128,
    /// The market's escrow of it: a PDA of the bridge, holding the token, or
    /// the native token as its own balance.
    pub escrow: AccountId,
    /// What the escrow holds: the market's stakes, vault collateral and bonds
    /// in it.
    pub escrow_balance: u128,
}

/// A market's zXMR token: where it is on LEZ and a holder's balance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    /// The market.
    pub market: MarketId,
    /// Its name on LEZ (`zXMR market N`).
    pub name: String,
    /// The token's id: its definition account, a PDA of the bridge.
    pub definition: AccountId,
    /// The token program, which keeps the definition and holdings.
    pub token_program: AccountId,
    /// The associated-holding (ATA) program, which derives holdings.
    pub ata_program: AccountId,
    /// The total supply, if the token exists yet (`CreateToken`).
    pub supply: Option<u128>,
    /// The holder asked about; none when none was named and no depositor's account is chosen.
    pub holder: Option<AccountId>,
    /// Its associated holding of the token, which may not exist yet.
    pub holding: Option<AccountId>,
    /// Whether the holding exists.
    pub holding_exists: bool,
    /// Its balance (0 without a holding); none without a holder.
    pub balance: Option<u128>,
}

/// What a private account of the wallet holds of a market's zXMR, in its own state: nobody else sees it. It is not
/// the account's associated holding, which is public ([`Token::balance`]) and what a burn takes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PrivateHolding {
    pub market: MarketId,
    pub account: AccountId,
    pub balance: u128,
}

/// The token program's state on an account (`token_core::TokenState` of
/// `lez-programs` at `zxmr_program_types::tokens::LEZ_PROGRAMS_REV`), as
/// borsh encodes it.
#[derive(Clone, Debug, PartialEq, Eq, borsh::BorshSerialize, borsh::BorshDeserialize)]
pub enum TokenState {
    /// A token's definition.
    Definition {
        /// Its name.
        name: String,
        /// Its supply.
        total_supply: u128,
        /// Who may mint.
        authority: Option<AccountId>,
    },
    /// A holding of a token.
    Holding {
        /// The token.
        definition_id: AccountId,
        /// The balance.
        balance: u128,
    },
}

/// The module's logic over Monero's chain, a wallet and LEZ.
pub struct Zxmr<C, W, L> {
    /// Monero's chain.
    pub chain: C,
    /// The wallet: the reserve's for an operator, the user's for a depositor.
    pub wallet: W,
    /// LEZ.
    pub lez: L,
    /// Where things are.
    pub config: Config,
}

impl<C: Chain, W: Wallet, L: Lez> Zxmr<C, W, L> {
    /// A confirmed transaction with its inclusion proof, from
    /// `monero_attestation_module`.
    pub fn evidence(&self, txid: &str) -> Result<Evidence> {
        self.chain.evidence(txid)
    }

    /// Prove a payment to the reserve at `reserve` for deposit `deposit`. The
    /// paying wallet's key for the transaction comes from `tx_key` (as
    /// `get_tx_key` prints it, in hex) or else from the wallet.
    pub fn prove_deposit(
        &self,
        deposit: RequestId,
        txid: &str,
        reserve: &str,
        tx_key: Option<&str>,
    ) -> Result<Instruction> {
        let reserve = self.address(reserve)?;
        let vault = self.read(|p| p.bridge.deposit(deposit).map(|d| d.vault))?.ok_or("unknown deposit")?;
        let domain = self.vault_domain(vault)?;
        let evidence = self.evidence(txid)?;
        let key = match tx_key {
            Some(k) => hex::decode(k).map_err(|e| format!("tx key: {e}"))?,
            None => self.wallet.tx_key(txid)?,
        };
        let output = prove_paid(&parse(&evidence.tx)?, &key, &reserve, &deposit_message(&domain, deposit))?;
        Ok(Instruction::ProveDeposit { deposit, tx: evidence.tx, inclusion: evidence.inclusion, output })
    }

    /// Register the key image of the output that paid deposit `deposit` into
    /// the reserve, from the reserve wallet's signed key images.
    pub fn register_deposit_key_image(&self, deposit: RequestId) -> Result<Instruction> {
        let status = self.read(|p| p.bridge.deposit(deposit).map(|d| d.status))?.ok_or("unknown deposit")?;
        let zxmr_core::DepositStatus::AwaitingKeyImage { output, .. } = status else {
            return Err("the deposit is not awaiting its key image".into());
        };
        let (key_image, proof) = self.key_image_of(&output.one_time_key)?;
        Ok(Instruction::RegisterDepositKeyImage { deposit, key_image, proof })
    }

    /// The deposits that wait for their key image in the active vaults the operator's account runs.
    /// Only reads. `closed` keeps, between calls on one program, the ids that can never wait for one again
    /// (no deposit's, or a deposit's that has ended), so that each call reads only the others.
    pub fn key_images_due(&self, closed: &mut BTreeSet<RequestId>) -> Result<Vec<RequestId>> {
        use zxmr_core::DepositStatus::{AwaitingKeyImage, AwaitingPayment};
        let me = self.config.account_of(roles::Role::Operator)?;
        let ids: Vec<RequestId> = (1..self.root()?.head.bridge.next_id).filter(|id| !closed.contains(id)).collect();
        let open: Vec<zxmr_core::Deposit> = self
            .list(&ids, |p, id| p.bridge.deposit(id).cloned())?
            .into_iter()
            .filter(|d| matches!(d.status, AwaitingPayment { .. } | AwaitingKeyImage { .. }))
            .collect();
        closed.extend(ids.into_iter().filter(|id| !open.iter().any(|d| d.id == *id)));
        let waiting: Vec<&zxmr_core::Deposit> =
            open.iter().filter(|d| matches!(d.status, AwaitingKeyImage { .. })).collect();
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        let vaults: Vec<VaultId> = waiting.iter().map(|d| d.vault).collect();
        let mine: Vec<VaultId> = self
            .list(&vaults, |p, id| p.bridge.vault(id).cloned())?
            .iter()
            .filter(|v| v.operator == me && v.status == zxmr_core::VaultStatus::Active)
            .map(|v| v.id)
            .collect();
        Ok(waiting.iter().filter(|d| mine.contains(&d.vault)).map(|d| d.id).collect())
    }

    /// Register the key image of a handover's output in the acceptor's
    /// reserve, from the reserve wallet's signed key images.
    pub fn register_handover_key_image(&self, handover: HandoverId) -> Result<Instruction> {
        let status = self.read(|p| p.bridge.handover(handover).map(|h| h.status))?.ok_or("unknown handover")?;
        let zxmr_core::HandoverStatus::Paid { output, .. } = status else {
            return Err("the handover is not paid".into());
        };
        let (key_image, proof) = self.key_image_of(&output.one_time_key)?;
        Ok(Instruction::RegisterHandoverKeyImage { handover, key_image, proof })
    }

    /// The key image of the wallet's output with `one_time_key`, and its proof.
    pub fn key_image_of(&self, one_time_key: &Hash) -> Result<(Hash, KeyImageProof)> {
        let outputs = self.wallet.received_outputs()?;
        let out = outputs
            .iter()
            .find(|o| o.one_time_key == *one_time_key)
            .ok_or("the wallet has not received that output; refresh it")?;
        let signed = self.wallet.signed_key_images()?;
        let (_, sig) =
            signed.iter().find(|(ki, _)| *ki == out.key_image).ok_or("the wallet did not export that key image")?;
        let proof = KeyImageProof::from_bytes(sig);
        proof.verify(one_time_key, &out.key_image).map_err(|e| format!("{e:?}"))?;
        Ok((out.key_image, proof))
    }

    /// Open a vault in `market` with reserve address `reserve`, one of the
    /// wallet's: it signs [`reserve_message`] of the market's domain (as
    /// [`Zxmr::reserve_text`] gives it) with that address's spend key.
    pub fn register_vault(
        &self,
        market: MarketId,
        collateral_index: CollateralIndex,
        reserve: &str,
        collateral: u128,
        terms: DepositTerms,
    ) -> Result<Instruction> {
        let reserve_address = self.address(reserve)?;
        let message = reserve_message(&self.domain(market)?, &self.config.account_of(Role::Operator)?);
        let signature = self.wallet.sign_with_spend_key(reserve, &message)?;
        let ownership = MessageSignature::parse(&signature).map_err(|e| format!("{e:?}"))?;
        ownership.verify(&reserve_address, message.as_bytes()).map_err(|e| format!("ownership: {e:?}"))?;
        Ok(Instruction::RegisterVault { market, collateral_index, reserve_address, ownership, collateral, terms })
    }

    /// Refuse a vault whose collateral and fee are more LGO than the operator's account holds: both come out of
    /// the same balance. Collateral in another token is not checked. Fees that cannot be read count as none.
    pub fn check_vault_funds(&self, market: MarketId, index: CollateralIndex, collateral: u128) -> Result<()> {
        let operator = self.config.account_of(Role::Operator)?;
        let held = self.collateral(market, index, Some(operator))?;
        if held.asset != CollateralAsset::Native {
            return Ok(());
        }
        let fee = self.lez.fee_state().map_or(0, |fees| spending::estimate(spending::Spend::RegisterVault, 1, &fees));
        operate::vault_funds(&hex::encode(operator), held.balance, collateral, fee).map_err(|e| e.to_string())
    }

    /// The text a reserve wallet signs to open a vault in `market` for the
    /// configured account.
    pub fn reserve_text(&self, market: MarketId) -> Result<String> {
        Ok(reserve_message(&self.domain(market)?, &self.config.account_of(Role::Operator)?))
    }

    /// Justify a spend of `vault`'s reserve that made `payments`: the
    /// instructions to send, in order. The module finds which output pays
    /// each payment; every other output must be change to the reserve, proven
    /// with the reserve's view key, with its key image from the reserve
    /// wallet. Payment proofs come from the transaction key (`tx_key`, or the
    /// reserve wallet's).
    ///
    /// A spend is justified over several messages so that each fits LEZ's
    /// cycle cap: [`Instruction::OpenJustification`], one
    /// [`Instruction::ClaimSpendOutput`] per output, one
    /// [`Instruction::RegisterChangeKeyImage`] per change output, then
    /// [`Instruction::SettleJustification`].
    pub fn justify_spend(
        &self,
        vault: VaultId,
        txid: &str,
        payments: &[Payment],
        tx_key: Option<&str>,
    ) -> Result<Vec<Instruction>> {
        // Where each payment must go, and the reserve's address and domain.
        let (reserve, market, mut targets) = self
            .read(|p| {
                let v = p.bridge.vault(vault)?;
                let targets: Option<Vec<(Address, SpendOutputUse)>> = payments
                    .iter()
                    .map(|pay| match *pay {
                        Payment::Redemption(id) => {
                            p.bridge.redemption(id).map(|r| (r.address, SpendOutputUse::Redemption(id)))
                        }
                        Payment::Handover(id) => match p.bridge.handover(id)?.status {
                            zxmr_core::HandoverStatus::Accepted { to, .. } => {
                                p.bridge.vault(to).map(|t| (t.reserve_address, SpendOutputUse::Handover(id)))
                            }
                            _ => None,
                        },
                    })
                    .collect();
                Some((v.reserve_address, v.market, targets?))
            })?
            .ok_or("unknown vault, or a payment that is not open or accepted")?;
        let domain = self.domain(market)?;
        let evidence = self.evidence(txid)?;
        let tx = parse(&evidence.tx)?;
        let key = match tx_key {
            Some(k) => hex::decode(k).map_err(|e| format!("tx key: {e}"))?,
            None => self.wallet.tx_key(txid)?,
        };
        let message = spend_message(&domain, vault, &tx.hash);
        // What the program holds of it already: a justification that stopped half way goes on from
        // there, and a transaction that spends none of the vault's registered outputs (the reserve
        // holds other XMR too) claims its payments only, as the program asks.
        let (pending, spends) = self.read(|p| {
            let live = |k: &Hash| {
                p.bridge.registered_output(k).is_some_and(|o| o.vault == vault && o.status == OutputStatus::Live)
            };
            // Every key image is read, so the records are fetched in one run.
            let live = tx.key_images.iter().filter(|k| live(k)).count();
            (p.bridge.pending_justification(vault, &tx.hash).cloned(), live > 0)
        })?;
        let mut steps = Vec::new();
        // Opened on a block Monero has since dropped, it can never be settled: start over.
        let dropped = pending.as_ref().is_some_and(|p| p.block != evidence.block_hash);
        if dropped {
            steps.push(Instruction::CancelJustification { vault, tx_hash: tx.hash });
        }
        let pending = pending.filter(|_| !dropped);
        if pending.is_none() {
            steps.push(Instruction::OpenJustification {
                vault,
                tx: evidence.tx.clone(),
                inclusion: evidence.inclusion,
            });
        }
        let proven = pending.map(|p| p.proven).unwrap_or_default();
        let mut change = Vec::new();
        let mut view: Option<Result<Hash>> = None;
        for index in 0..tx.outputs.len() as u32 {
            let paid = targets
                .iter()
                .position(|(to, _)| prove_at(&tx, index, &key, to, &message).is_ok())
                .map(|i| targets.swap_remove(i));
            let (output, used_for) = match paid {
                Some((to, used_for)) => (prove_at(&tx, index, &key, &to, &message)?, used_for),
                None if !spends => continue,
                None => {
                    // With the view key: the transaction key cannot prove the
                    // change of a payment to a single subaddress.
                    let view = view.get_or_insert_with(|| self.wallet.view_secret()).clone()?;
                    let view = Scalar::from_canonical_bytes(view).into_option().ok_or("bad view key")?;
                    let output = OutputProof::prove_received(&tx, index, &view, &reserve, &message, &mut OsRng)
                        .map_err(|e| format!("output {index} pays neither a listed payment nor the reserve: {e:?}"))?;
                    change.push(index);
                    (output, SpendOutputUse::Change)
                }
            };
            match proven.iter().find(|p| p.index == index) {
                // Claimed already; its key image, once registered, is not registered again.
                Some(p) if p.used_for != (ProvenUse::Change { key_image: None }) => change.retain(|i| *i != index),
                Some(_) => {}
                None => steps.push(Instruction::ClaimSpendOutput { vault, tx: evidence.tx.clone(), output, used_for }),
            }
        }
        if let Some((_, used_for)) = targets.first() {
            return Err(format!("no output pays {used_for:?}"));
        }
        for index in change {
            let (key_image, proof) = self.key_image_of(&tx.outputs[index as usize].key)?;
            steps.push(Instruction::RegisterChangeKeyImage { vault, tx_hash: tx.hash, index, key_image, proof });
        }
        steps.push(Instruction::SettleJustification { vault, tx_hash: tx.hash });
        Ok(steps)
    }

    /// Report a confirmed spend of `vault`'s registered outputs.
    pub fn report_spend(&self, vault: VaultId, txid: &str) -> Result<Instruction> {
        let e = self.evidence(txid)?;
        Ok(Instruction::ReportSpend { vault, tx: e.tx, inclusion: e.inclusion })
    }

    /// Send `instruction` to the program, as the account of the role it belongs
    /// to ([`roles::role_of`]), and
    /// return what the dry run says it returns.
    ///
    /// The module first runs the instruction on records fetched from LEZ, as
    /// the program will. That gives the records the message must claim (each
    /// with the value the program checks), the state of the market's
    /// attestation it reads, if any, and its token effects. The message goes
    /// to the program's root; the caller signs, acting under the program; the
    /// claimed records act under the program; the attestation's root and the
    /// records read under the attestation program; the token actors under
    /// theirs. No account needs admission evidence: the programs grant the
    /// seeds of the records and token accounts they create.
    pub fn submit(&self, instruction: &Instruction) -> Result<Returned> {
        self.submit_as(instruction, None)
    }

    /// [`submit`](Self::submit), as the role `role` names when the instruction may be sent as it
    /// ([`roles::roles_of`]: only a settlement may), else as its own.
    pub fn submit_as(&self, instruction: &Instruction, role: Option<roles::Role>) -> Result<Returned> {
        let program = self.config.program()?;
        let role = roles::role_for(instruction, role)?;
        let caller = self.config.account_of(role)?;
        let private = self.config.is_private(role);
        if let Some(why) = roles::not_privately(instruction).filter(|_| private) {
            return Err(why.into());
        }
        let (execution, _) = resend_while_attestation_moves(
            || self.execution(&program, caller, instruction),
            |x| if private { self.send_private(caller, x) } else { self.send(x.actors.clone(), &x.message) },
            |x| self.attestation_moved(x),
            || self.lez.trying_again(ATTESTATION_MOVED),
        )?;
        Ok(execution.value)
    }

    /// The transaction that runs `instruction` as `caller`, built from what
    /// LEZ holds now.
    fn execution(&self, program: &AccountId, caller: AccountId, instruction: &Instruction) -> Result<Execution> {
        let program = *program;
        let now = self.lez.now_ms()?;
        let root = self.root()?;
        // Which attestation the instruction may read, then its state.
        let attestation = self.run(&root, None, |s| s.program.attestation_for(instruction))?.out;
        let head = attestation.map(|a| self.attestation_head(&a)).transpose()?;
        let given = attestation.as_ref().zip(head.as_ref());
        let run = self.run(&root, given, |s| s.execute(caller, now, instruction.clone()))?;
        let out = run.out.map_err(|e| format!("refused: {}", refusal::plain_for(instruction, &e)))?;
        let plan = root.tokens.effects(&program, &out.effects);
        let mut actors: Vec<(AccountId, AccountId, bool)> =
            vec![(state_account(&program), program, false), (caller, program, true)];
        // A price feed the run read is declared under its oracle program,
        // which the bridge asks to confirm it.
        actors.extend(run.claims.iter().map(|cl| match feed::parse_feed_key(&cl.key) {
            Some((feed_program, account)) => (account, feed_program, false),
            None => (record_account(&program, &cl.key), program, false),
        }));
        if let (Some(consulted), Some(read)) = (run.consulted, &run.attestation) {
            if Some(consulted) != attestation {
                return Err("the instruction read another attestation than its market's".into());
            }
            actors.push((state_account(&consulted), consulted, false));
            actors.extend(read.claims.iter().map(|cl| (record_account(&consulted, &cl.key), consulted, false)));
        }
        actors.extend(plan.actors().into_iter().map(|d| (d.actor.account, d.actor.program, d.signer)));
        let claimed = run.consulted.zip(run.attestation.as_ref().map(|read| read.root.clone()));
        let message = Message::Execute {
            caller,
            now,
            ix: borsh::to_vec(instruction).map_err(|e| e.to_string())?,
            claims: run.claims,
            attestation: run.attestation,
        };
        Ok(Execution { actors, message, claimed, value: out.value })
    }

    /// Send `x` as `caller`, a private account: its own actor under the program takes the message and hands it to
    /// the root with the account's grants. No proof check is made there (`checks` is empty): the root makes them,
    /// as for a public caller, which costs a little gas and saves minutes of proving.
    fn send_private(&self, caller: AccountId, x: &Execution) -> Result<Value> {
        let Message::Execute { caller: signer, now, ix, claims, attestation } = x.message.clone() else {
            return Err("only an instruction is sent from a private account".into());
        };
        let message = Message::ProveChecks { checks: Vec::new(), caller: signer, now, ix, claims, attestation };
        let message = borsh::to_vec(&message).map_err(|e| e.to_string())?;
        let program = self.config.program()?;
        let binary = |p: &AccountId| private::program_binary(&self.lez, p);
        self.lez.send_private(&private::PrivateSend::new(program, caller, &x.actors, message, binary)?)
    }

    /// Whether the attestation's root is no longer the one `execution` claims.
    /// One that cannot be read again counts as unchanged.
    fn attestation_moved(&self, execution: &Execution) -> bool {
        execution.claimed.as_ref().is_some_and(|(attestation, claimed)| {
            self.attestation_head(attestation).is_ok_and(|head| borsh::to_vec(&head).is_ok_and(|now| now != *claimed))
        })
    }

    /// The account `instruction` is sent as: that of the role it belongs to
    /// ([`roles::role_of`]), the one its page shows. An error that starts with
    /// `no_account` when that role has none.
    pub fn caller_of(&self, instruction: &Instruction) -> Result<AccountId> {
        self.caller_as(instruction, None)
    }

    /// The account `instruction` is sent as when the caller names `role` ([`roles::role_for`]).
    pub fn caller_as(&self, instruction: &Instruction, role: Option<roles::Role>) -> Result<AccountId> {
        self.config.account_of(roles::role_for(instruction, role)?)
    }

    /// Send each instruction in turn, stopping at the first refusal.
    pub fn submit_all(&self, instructions: &[Instruction]) -> Result<Vec<Returned>> {
        instructions.iter().enumerate().map(|(i, ix)| self.submit(ix).map_err(|e| format!("step {i}: {e}"))).collect()
    }

    /// Start the program, once: the configured account becomes its admin and
    /// `tokens` its token programs. The account's own actor takes the
    /// message and hands it to the root by naming the root's seed, which
    /// admits the root: `lez_core`'s generic send cannot attach the root
    /// PDA's evidence the program would otherwise need.
    pub fn initialize(&self, tokens: TokenPrograms) -> Result<()> {
        let program = self.config.program()?;
        let admin = self.config.account_of(Role::Curator)?;
        let root = state_account(&program);
        if self.actor_state(&root, &program)?.is_some() {
            return Err(format!("the program {} is initialized already", address::encode(&program)));
        }
        self.send(vec![(admin, program, true), (root, program, false)], &Message::Initialize { admin, tokens })?;
        Ok(())
    }

    /// Create `market`'s zXMR token (before the market is opened: the token
    /// is named by the id the market will take). The token program needs a
    /// first holding, a fresh account of the wallet that signs; the caller
    /// pays. Returns the token's definition and that holding, hex.
    pub fn create_token(&self, market: MarketId) -> Result<Value> {
        let program = self.config.program()?;
        let caller = self.config.account_of(Role::Curator)?;
        let root = self.root()?;
        let definition = zxmr_definition(&program, market);
        if self.account_exists(&definition)? {
            return Err(format!("market {market}'s token exists already"));
        }
        let holding = hash(&self.lez.new_account()?)?;
        self.lez.persist()?;
        let plan = root.tokens.create_token(&program, market, holding);
        let mut actors = vec![(state_account(&program), program, false), (caller, program, true)];
        actors.extend(plan.actors().into_iter().map(|d| (d.actor.account, d.actor.program, d.signer)));
        self.send(actors, &Message::CreateToken { market, holding })?;
        Ok(serde_json::json!({
            "market": market,
            "definition": hex::encode(definition),
            "holding": hex::encode(holding),
            "tokenProgram": hex::encode(root.tokens.token),
        }))
    }

    /// Whether LEZ has an account at `id` that holds any state.
    fn account_exists(&self, id: &AccountId) -> Result<bool> {
        let a = self.lez.account(&hex::encode(id))?;
        Ok(a["actor_states"]
            .as_array()
            .is_some_and(|s| s.iter().any(|s| s["data"].as_str().is_some_and(|d| !d.is_empty()))))
    }

    /// Send `message` to the actor `actors[0]`, declaring each actor as
    /// `(account, program, signs)`.
    fn send(&self, actors: Vec<(AccountId, AccountId, bool)>, message: &impl borsh::BorshSerialize) -> Result<Value> {
        self.lez.send(
            actors.iter().map(|a| hex::encode(a.0)).collect(),
            0,
            actors.iter().map(|a| a.2).collect(),
            borsh::to_vec(message).map_err(|e| e.to_string())?,
            actors.iter().map(|a| hex::encode(a.1)).collect(),
        )
    }

    /// The program's root: the bridge's globals, its admin and its token
    /// programs. A program with none yet answers with an error that starts
    /// with a code ([`absent_code`]): a state to set up, not a failure.
    pub fn root(&self) -> Result<Root> {
        let program = self.config.program()?;
        let data = self
            .actor_state(&state_account(&program), &program)?
            .ok_or_else(|| self.absent(&program, "the zXMR program", ""))?;
        borsh::from_slice(&data).map_err(|e| format!("program root: {e}"))
    }

    /// The error for a program whose root holds no state: `<code>: <text>`,
    /// with `prefix` before `not_deployed` and `not_initialized` (the
    /// attestation's are `attestation_not_deployed`, ...). The code says
    /// whether the program is not on LEZ, is there but not initialized, or
    /// whether LEZ answers nothing at all (no wallet open): see
    /// [`deploy::absent`].
    fn absent(&self, program: &AccountId, what: &str, prefix: &str) -> String {
        let id = hex::encode(program);
        let code = deploy::absent(&self.lez, program, &self.config.probe_account());
        match code {
            NOT_DEPLOYED => format!("{prefix}{code}: no program is deployed at {id}"),
            NOT_INITIALIZED => format!("{prefix}{code}: {what} {id} is deployed but not initialized"),
            _ => format!("{code}: LEZ gave no account at {id}: is the LEZ wallet unlocked and synced?"),
        }
    }

    /// The root of the attestation program `attestation`: its chain's tip,
    /// its published config and its stall history. One that is not deployed
    /// or not initialized answers with an error that starts with a code
    /// (`attestation_not_deployed`, `attestation_not_initialized`).
    pub fn attestation_head(&self, attestation: &AccountId) -> Result<AttestationHead> {
        let data = self
            .actor_state(&state_account(attestation), attestation)?
            .ok_or_else(|| self.absent(attestation, "the attestation", "attestation_"))?;
        borsh::from_slice(&data).map_err(|e| format!("attestation root: {e}"))
    }

    /// How `OpenMarket` names the attestation program `attestation`: the
    /// program, the hash of the config it publishes, and `image_id` as its
    /// deployer published it (no program can check that: verify it), with
    /// an optional cap on the zXMR it backs.
    pub fn attestation_choice(
        &self,
        attestation: &AccountId,
        image_id: Hash,
        exposure_cap: Option<u128>,
    ) -> Result<AttestationChoice> {
        let head = self.attestation_head(attestation)?;
        Ok(AttestationChoice { program: *attestation, config: head.config.hash(), image_id, exposure_cap })
    }

    /// The stored value of the program's record at `key`, if any.
    pub fn record(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        self.record_of(&self.config.program()?, key)
    }

    /// The stored value of `program`'s record at `key`, if any.
    fn record_of(&self, program: &AccountId, key: &[u8]) -> Result<Option<Vec<u8>>> {
        self.actor_state(&record_account(program, key), program)
    }

    /// `program`'s state on `account`, if it has any.
    pub(crate) fn actor_state(&self, account: &AccountId, program: &AccountId) -> Result<Option<Vec<u8>>> {
        actor_state_of(&self.lez, account, program)
    }

    /// Run `f` on the program's state as it is on LEZ, reading the
    /// attestation `attestation` (its program and root) if given, fetching
    /// each record the run needs from the program that keeps it.
    pub fn run<T>(
        &self,
        root: &Root,
        attestation: Option<(&AccountId, &AttestationHead)>,
        f: impl FnMut(&mut State) -> T,
    ) -> Result<DryRun<T>> {
        let program = self.config.program()?;
        let fetch = |key: &[u8]| {
            if let Some((feed_program, account)) = feed::parse_feed_key(key) {
                self.actor_state(&account, &feed_program)
            } else if is_chain_key(key) {
                let (a, _) = attestation.ok_or("the run reads an attestation it was not given")?;
                self.record_of(a, key)
            } else {
                self.record_of(&program, key)
            }
        };
        dry_run(root, attestation.map(|(_, h)| h), fetch, f).map_err(|e| format!("dry run: {e:?}"))
    }

    /// Read the program's state with `f`, fetching only the records it needs.
    pub fn read<T>(&self, mut f: impl FnMut(&Program) -> T) -> Result<T> {
        let root = self.root()?;
        Ok(self.run(&root, None, |s| f(&s.program))?.out)
    }

    /// A market's domain, which every message signed for it carries.
    pub fn domain(&self, market: MarketId) -> Result<Hash> {
        self.read(|p| p.bridge.market(market).map(|m| m.domain))?.ok_or_else(|| format!("unknown market {market}"))
    }

    /// The domain of the market `vault` is in.
    pub fn vault_domain(&self, vault: VaultId) -> Result<Hash> {
        let market = self.read(|p| p.bridge.vault(vault).map(|v| v.market))?.ok_or("unknown vault")?;
        self.domain(market)
    }

    /// The records of `get` for each id in `ids` that holds one, read in one
    /// dry run: one LEZ read per id.
    pub fn list<T>(&self, ids: &[u64], mut get: impl FnMut(&Program, u64) -> Option<T>) -> Result<Vec<T>> {
        self.read(|p| ids.iter().filter_map(|&id| get(p, id)).collect())
    }

    /// Every record of `kind`, in id order: every id the bridge gave out,
    /// read as that kind.
    pub fn list_kind(&self, kind: Kind) -> Result<Records> {
        let ids: Vec<u64> = (1..self.root()?.head.bridge.next_id).collect();
        let mut out = Records::default();
        self.read_kind(kind, &ids, &mut out)?;
        Ok(out)
    }

    /// Every record of every kind. Ids are shared by every kind (and the
    /// markets' changes), so each id is read as a market, then the ids left
    /// as a vault, and so on: at most five LEZ reads per id, one read per
    /// record found.
    pub fn records(&self) -> Result<Records> {
        let mut left: Vec<u64> = (1..self.root()?.head.bridge.next_id).collect();
        let mut out = Records::default();
        for kind in Kind::ALL {
            let found = self.read_kind(kind, &left, &mut out)?;
            left.retain(|id| !found.contains(id));
        }
        Ok(out)
    }

    /// Read `ids` as `kind` into `out`; the ids found.
    fn read_kind(&self, kind: Kind, ids: &[u64], out: &mut Records) -> Result<Vec<u64>> {
        Ok(match kind {
            Kind::Market => {
                out.market = self.list(ids, |p, id| p.bridge.market(id).cloned())?;
                out.market.iter().map(|r| r.id).collect()
            }
            Kind::Vault => {
                out.vault = self.list(ids, |p, id| p.bridge.vault(id).cloned())?;
                out.vault.iter().map(|r| r.id).collect()
            }
            Kind::Deposit => {
                out.deposit = self.list(ids, |p, id| p.bridge.deposit(id).cloned())?;
                out.deposit.iter().map(|r| r.id).collect()
            }
            Kind::Redemption => {
                out.redemption = self.list(ids, |p, id| p.bridge.redemption(id).cloned())?;
                out.redemption.iter().map(|r| r.id).collect()
            }
            Kind::Handover => {
                out.handover = self.list(ids, |p, id| p.bridge.handover(id).cloned())?;
                out.handover.iter().map(|r| r.id).collect()
            }
        })
    }

    /// `market`'s zXMR token and `holder`'s holding of it (the depositor's
    /// account if `None`; with none chosen either, the token alone).
    pub fn token(&self, market: MarketId, holder: Option<AccountId>) -> Result<Token> {
        let program = self.config.program()?;
        let root = self.root()?;
        self.read(|p| p.bridge.market(market).is_some())?
            .then_some(())
            .ok_or_else(|| format!("unknown market {market}"))?;
        let holder = holder.or_else(|| self.config.account_of(Role::User).ok());
        let definition = zxmr_definition(&program, market);
        let tokens = root.tokens;
        let holding = holder.map(|h| tokens.ata_holding(&h, &definition));
        let state = |account: &AccountId| -> Result<Option<TokenState>> {
            self.actor_state(account, &tokens.token)?
                .map(|d| borsh::from_slice(&d).map_err(|e| format!("token state: {e}")))
                .transpose()
        };
        let supply = match state(&definition)? {
            Some(TokenState::Definition { total_supply, .. }) => Some(total_supply),
            Some(TokenState::Holding { .. }) => return Err("the token's definition is a holding".into()),
            None => None,
        };
        let (holding_exists, balance) = match holding.map(|h| state(&h)).transpose()? {
            Some(Some(TokenState::Holding { definition_id, balance })) if definition_id == definition => {
                (true, Some(balance))
            }
            Some(Some(_)) => return Err("the holding is not one of this token".into()),
            Some(None) => (false, Some(0)),
            None => (false, None),
        };
        Ok(Token {
            market,
            name: zxmr_name(market),
            definition,
            token_program: tokens.token,
            ata_program: tokens.ata,
            supply,
            holder,
            holding,
            holding_exists,
            balance,
        })
    }

    /// What the wallet's private accounts hold of each market's zXMR in their own state, as the wallet last saw them.
    pub fn private_holdings(&self) -> Result<Vec<PrivateHolding>> {
        let accounts = self.lez.private_accounts()?;
        if accounts.is_empty() {
            return Ok(Vec::new());
        }
        let program = self.config.program()?;
        let token = self.root()?.tokens.token;
        let markets = self.list_kind(Kind::Market)?.market;
        let mut held = Vec::new();
        for id in accounts {
            let Some(state) = state_in(&self.lez.private_account(&id)?, &token)? else { continue };
            // Another program's layout under the token program's name is not a holding of ours.
            let Ok(TokenState::Holding { definition_id, balance }) = borsh::from_slice(&state) else { continue };
            let market = markets.iter().find(|m| zxmr_definition(&program, m.id) == definition_id);
            if let Some(m) = market.filter(|_| balance > 0) {
                held.push(PrivateHolding { market: m.id, account: hash(&id)?, balance });
            }
        }
        Ok(held)
    }

    /// Collateral `index` of `market`: LEZ's native token or a token,
    /// `holder`'s balance of it (the depositor's account if `None`) and the
    /// market's escrow of it.
    pub fn collateral(
        &self,
        market: MarketId,
        index: CollateralIndex,
        holder: Option<AccountId>,
    ) -> Result<CollateralBalance> {
        let program = self.config.program()?;
        let token = self
            .read(|p| p.bridge.market(market).map(|m| m.collaterals.get(usize::from(index)).map(|c| c.spec.token)))?
            .ok_or_else(|| format!("unknown market {market}"))?
            .ok_or_else(|| format!("market {market} has no collateral {index}"))?;
        let holder = match holder {
            Some(h) => h,
            None => self.config.account_of(Role::User)?,
        };
        let asset = CollateralAsset::of(&token);
        let escrow = escrow(&program, market, &token);
        let (holding, balance, escrow_balance) = match asset {
            CollateralAsset::Native => {
                (None, self.native_balance(&holder)?, self.lez.native_balance(&hex::encode(escrow))?)
            }
            CollateralAsset::Token { definition } => {
                let tokens = self.root()?.tokens;
                let holding = tokens.ata_holding(&holder, &definition);
                (
                    Some(holding),
                    self.holding_balance(&holding, &definition)?,
                    self.holding_balance(&escrow, &definition)?,
                )
            }
        };
        Ok(CollateralBalance { market, index, asset, holder, holding, balance, escrow, escrow_balance })
    }

    /// What `holder` has of LEZ's native token: a private account's balance is the wallet's to say.
    fn native_balance(&self, holder: &AccountId) -> Result<u128> {
        let id = hex::encode(holder);
        if self.config.is_private(Role::User) && self.config.account_hex(Role::User) == id {
            self.lez.private_balance(&id)
        } else {
            self.lez.native_balance(&id)
        }
    }

    /// The balance of the token program holding `holding` of `definition`
    /// (0 if it does not exist).
    fn holding_balance(&self, holding: &AccountId, definition: &AccountId) -> Result<u128> {
        let token = self.root()?.tokens.token;
        match self.actor_state(holding, &token)?.map(|d| borsh::from_slice(&d)).transpose() {
            Ok(Some(TokenState::Holding { definition_id, balance })) if definition_id == *definition => Ok(balance),
            Ok(Some(_)) => Err("the holding is not one of this token".into()),
            Ok(None) => Ok(0),
            Err(e) => Err(format!("token state: {e}")),
        }
    }

    fn address(&self, s: &str) -> Result<Address> {
        Address::parse(self.config.address_network()?, s).map_err(|e| format!("address: {e:?}"))
    }
}

/// An instruction from JSON as clients write it: serde's JSON of
/// [`Instruction`], where bytes (accounts, hashes; any string of 64 or more
/// hex digits) may also be hex, a Monero address its string on `network`,
/// and any whole number a decimal string, as [`view`] writes them (amounts
/// above 2^53 should be).
pub fn instruction_from_json(json: &str, network: Network) -> Result<Instruction> {
    let mut v: Value = serde_json::from_str(json).map_err(|e| format!("instruction: {e}"))?;
    unview(&mut v, network);
    serde_json::from_value(v).map_err(|e| format!("instruction: {e}"))
}

/// Turn hex back into bytes, address strings into addresses and decimal
/// strings that fit 64 bits into numbers (a `u128` amount takes either). A
/// collateral `token` may also be `"native"`, LEZ's native token
/// ([`zxmr_core::NATIVE_TOKEN`]).
fn unview(v: &mut Value, network: Network) {
    if let Value::Object(m) = v {
        if let Some(t) = m.get_mut("token").filter(|t| t.as_str() == Some("native")) {
            *t = Value::Array(zxmr_core::NATIVE_TOKEN.iter().map(|&b| Value::from(b)).collect());
        }
    }
    match v {
        Value::String(s) => {
            if s.len() >= 64 && s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
                if let Ok(bytes) = hex::decode(&*s) {
                    *v = Value::Array(bytes.into_iter().map(Value::from).collect());
                }
            } else if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(n) = s.parse::<u64>() {
                    *v = Value::from(n);
                }
            } else if s.len() >= 95 {
                if let Ok(a) = Address::parse(network, s) {
                    *v = serde_json::to_value(a).unwrap_or(Value::Null);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| unview(x, network)),
        Value::Object(m) => m.values_mut().for_each(|x| unview(x, network)),
        _ => {}
    }
}

/// Prove the output of `tx` that pays `to`, trying each in turn.
fn prove_paid(tx: &Tx, tx_key: &[u8], to: &Address, message: &Hash) -> Result<OutputProof> {
    (0..tx.outputs.len() as u32)
        .find_map(|i| prove_at(tx, i, tx_key, to, message).ok())
        .ok_or_else(|| "no output of the transaction pays that address with that key".into())
}

fn prove_at(tx: &Tx, index: u32, tx_key: &[u8], to: &Address, message: &Hash) -> Result<OutputProof> {
    OutputProof::prove_from_tx_key(tx, index, tx_key, to, message, &mut OsRng)
        .map_err(|e| format!("output {index}: {e:?}"))
}

fn parse(tx: &TxEvidence) -> Result<Tx> {
    tx.parse().map_err(|e| format!("{e:?}"))
}

/// The id of a LEZ account or program a person typed or a config holds: its base58 (what LEZ and the LEZ App show) or
/// 64 hexadecimal digits (an older config). A hash is [`hash`]: hex only.
pub fn account_id(s: &str) -> Result<AccountId> {
    address::parse(s)
}

/// A 32-byte value from hex.
pub fn hash(s: &str) -> Result<Hash> {
    let bytes = hex::decode(s).map_err(|e| e.to_string())?;
    bytes.try_into().map_err(|_| "expected 32 bytes".into())
}

fn str_field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or_else(|| format!("missing {key}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn state_account_is_the_program_pda() {
        // The program's smoke deploy: EwornqWA… holds its state at CuK5Qyh8….
        let program: AccountId =
            bs58::decode("EwornqWAmnEj7yDozvNjSASzFdUmsmCZ5gBxen8JTUPu").into_vec().unwrap().try_into().unwrap();
        assert_eq!(bs58::encode(state_account(&program)).into_string(), "CuK5Qyh8oYUPTbTmN6Ji51Ah5qDkmucB8gFG32wjN9jX");
    }

    /// LEZ as the tests of "not set up yet" need it: the accounts it holds,
    /// and nothing at all (as lez_core answers) for any other.
    struct Accounts(std::collections::BTreeMap<String, Value>);

    impl Lez for Accounts {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            Err("no sends".into())
        }
        fn account(&self, id: &str) -> Result<Value> {
            Ok(self.0.get(id).cloned().unwrap_or(Value::Null))
        }
    }

    struct Nothing;
    impl Chain for Nothing {
        fn evidence(&self, _: &str) -> Result<Evidence> {
            Err("no chain".into())
        }
    }
    impl Wallet for Nothing {
        fn tx_key(&self, _: &str) -> Result<Vec<u8>> {
            Err("no wallet".into())
        }
        fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
            Err("no wallet".into())
        }
        fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
            Err("no wallet".into())
        }
        fn sign_with_spend_key(&self, _: &str, _: &str) -> Result<String> {
            Err("no wallet".into())
        }
        fn view_secret(&self) -> Result<Hash> {
            Err("no wallet".into())
        }
    }

    /// A program that is not deployed, one deployed and not initialized, and
    /// no wallet open each answer with a code of their own: states to set up,
    /// told apart from a failure by the code alone.
    #[test]
    fn a_program_that_is_not_set_up_says_which_way() {
        let program = [0x5a; 32];
        let attestation = [0x6b; 32];
        let me = hex::encode([0x71; 32]);
        let loader = hex::encode(monero_attestation_types::loader::PROGRAM_LOADER);
        let mut header = vec![0u8];
        header.extend_from_slice(&[9; 32]);
        header.extend_from_slice(&[7; 32]);
        header.push(1);
        let funded = json!({ "nonce": "0", "actor_states": [] });
        let module = |accounts: &[(String, Value)]| Zxmr {
            chain: Nothing,
            wallet: Nothing,
            lez: Accounts(accounts.iter().cloned().collect()),
            config: Config {
                program_id: hex::encode(program),
                accounts: roles::RoleAccounts { curator: me.clone(), ..Default::default() },
                ..Config::default()
            },
        };
        let code = |e: Result<Root>| absent_code(&e.expect_err("an error")).map(str::to_owned);
        let code_att = |m: &Zxmr<Nothing, Nothing, Accounts>| {
            absent_code(&m.attestation_head(&attestation).expect_err("an error")).map(str::to_owned)
        };

        // A fresh devnet, or settings naming an old program: the wallet is
        // open (LEZ answers for the account) and nothing is at the program.
        let m = module(&[(me.clone(), funded.clone())]);
        assert_eq!(code(m.root()).as_deref(), Some("not_deployed"));
        assert_eq!(code_att(&m).as_deref(), Some("attestation_not_deployed"));
        // An account there that is no program is not one either.
        let m = module(&[
            (hex::encode(program), json!({ "nonce": "0", "actor_states": [] })),
            (me.clone(), funded.clone()),
        ]);
        assert_eq!(code(m.root()).as_deref(), Some("not_deployed"));

        // The program's header is on LEZ, its root holds nothing.
        let deployed = json!({ "nonce": "0", "actor_states": [{ "program": loader, "data": hex::encode(&header) }] });
        let m = module(&[
            (hex::encode(program), deployed.clone()),
            (hex::encode(attestation), deployed),
            (me.clone(), funded),
        ]);
        let e = m.root().err().unwrap();
        assert!(e.starts_with("not_initialized: "), "{e}");
        assert!(e.contains(&hex::encode(program)), "{e}");
        assert_eq!(code_att(&m).as_deref(), Some("attestation_not_initialized"));

        // The same programs with the wallet locked: their headers read, the
        // wallet's own account does not. They are not "not initialized": the
        // wallet has to be unlocked to tell.
        let locked = json!({ "nonce": "0", "actor_states": [{ "program": loader, "data": hex::encode(&header) }] });
        let m = module(&[(hex::encode(program), locked.clone()), (hex::encode(attestation), locked)]);
        assert_eq!(code(m.root()).as_deref(), Some("wallet_closed"));
        assert_eq!(code_att(&m).as_deref(), Some("wallet_closed"));

        // LEZ answers nothing for anything: no wallet is open.
        let m = module(&[]);
        assert_eq!(code(m.root()).as_deref(), Some("wallet_closed"));
        assert_eq!(code_att(&m).as_deref(), Some("wallet_closed"));
    }

    #[test]
    fn only_the_codes_are_states_to_set_up() {
        for e in [
            "not_deployed: no program is deployed at ab",
            "not_initialized: the zXMR program ab is deployed but not initialized",
            "wallet_closed: LEZ gave no account",
            "attestation_not_deployed: no program is deployed at ab",
            "attestation_not_initialized: the attestation ab is deployed but not initialized",
        ] {
            assert!(absent_code(e).is_some(), "{e}");
        }
        for e in
            ["program root: bad", "refused: Unauthorized", "the program is not initialized", "lez_core: timeout: x", ""]
        {
            assert_eq!(absent_code(e), None, "{e}");
        }
    }

    #[test]
    fn instructions_take_hex_and_address_strings() {
        const ADDRESS: &str =
            "44AFFq5kSiGBoZ4NMDwYtN18obc8AemS33DBLWs3H7otXft3XjrpDtQGv7SqSsaBYBb98uNbr2VBBEt7f2wfn3RVGQBEP3A";
        let address = Address::parse(Network::Mainnet, ADDRESS).unwrap();
        let ix = Instruction::RequestRedemption { vault: 3, amount: 5, address };
        // As serde writes it, and as the module writes records.
        let plain = serde_json::to_string(&ix).unwrap();
        let viewed = view::to_json(&ix, Some(Network::Mainnet)).unwrap();
        assert_eq!(viewed["address"], ADDRESS);
        for json in [plain, viewed.to_string()] {
            assert_eq!(instruction_from_json(&json, Network::Mainnet).unwrap(), ix);
        }
        // Accounts in hex; amounts as decimal strings.
        let op =
            Instruction::Propose { market: 1, change: zxmr_core::Change::ApproveOperator { operator: [0xab; 32] } };
        let json = format!(
            r#"{{"op":"propose","market":1,"change":{{"ApproveOperator":{{"operator":"{}"}}}}}}"#,
            "ab".repeat(32)
        );
        assert_eq!(instruction_from_json(&json, Network::Mainnet).unwrap(), op);
        // An account of digits only is still an account.
        let zero = Instruction::Propose { market: 1, change: zxmr_core::Change::ApproveOperator { operator: [0; 32] } };
        let json = view::to_json(&zero, None).unwrap().to_string();
        assert_eq!(instruction_from_json(&json, Network::Mainnet).unwrap(), zero);
        assert_eq!(view::to_json(&op, None).unwrap()["change"]["ApproveOperator"]["operator"], "ab".repeat(32));
        // Another network's address stays a string, which the instruction refuses.
        let stagenet = view::to_json(&ix, Some(Network::Stagenet)).unwrap().to_string();
        assert!(instruction_from_json(&stagenet, Network::Mainnet).is_err());
    }

    #[test]
    fn token_states_decode_as_token_core_encodes_them() {
        // token_core::TokenState::Holding(TokenHolding { definition_id, balance }):
        // the variant's index, then its fields.
        let mut holding = vec![1u8];
        holding.extend_from_slice(&[9; 32]);
        holding.extend_from_slice(&1_500_000_000_000u128.to_le_bytes());
        assert_eq!(
            borsh::from_slice::<TokenState>(&holding).unwrap(),
            TokenState::Holding { definition_id: [9; 32], balance: 1_500_000_000_000 }
        );
        // TokenDefinition { name, total_supply, authority }.
        let mut definition = vec![0u8, 12, 0, 0, 0];
        definition.extend_from_slice(b"zXMR market ");
        definition.extend_from_slice(&7u128.to_le_bytes());
        definition.push(1);
        definition.extend_from_slice(&[2; 32]);
        assert_eq!(
            borsh::from_slice::<TokenState>(&definition).unwrap(),
            TokenState::Definition { name: "zXMR market ".into(), total_supply: 7, authority: Some([2; 32]) }
        );
    }

    #[test]
    fn evidence_comes_from_the_attestation_modules_borsh() {
        use zxmr_core::monero::sim::{random_key_image, SimTxBuilder, SimWallet};
        let wallet = SimWallet::random(&mut OsRng);
        let tx = SimTxBuilder::new().spend(random_key_image(&mut OsRng)).pay(wallet.address(), 5).build(&mut OsRng);
        let txid = hex::encode(tx.hash);
        let e = Evidence {
            tx: tx.evidence,
            inclusion: InclusionProof { header: vec![5; 40], tx_count: 3, tx_index: 1, branch: vec![[6; 32]] },
            height: 7,
            block_hash: [8; 32],
            confirmations: 9,
        };
        // As monero_attestation_module's `evidence` replies: its fields as
        // JSON, and the whole as borsh.
        let reply = serde_json::json!({ "height": 7, "borsh": hex::encode(borsh::to_vec(&e).unwrap()) });
        assert_eq!(Evidence::from_reply(&reply, &txid), Ok(e));
        assert!(Evidence::from_reply(&reply, &"00".repeat(32)).is_err());
        assert!(Evidence::from_reply(&serde_json::json!({ "height": 7 }), &txid).is_err());
    }

    #[test]
    fn native_balances_decode_from_the_native_token_programs_state() {
        let program = "00".repeat(32);
        let account = |data: &str| {
            serde_json::json!({ "nonce": "1", "actor_states": [
                { "program": "ab".repeat(32), "data": "01" },
                { "program": program, "data": data },
            ] })
        };
        let amount = 1_234_567_890_123u128;
        assert_eq!(native_balance_of(&account(&hex::encode(amount.to_le_bytes()))), Ok(amount));
        assert_eq!(native_balance_of(&account("")), Ok(0));
        assert_eq!(native_balance_of(&Value::Null), Ok(0));
        assert!(native_balance_of(&account("0102")).is_err());
    }

    #[test]
    fn a_collateral_token_may_be_native() {
        let spec = |token| zxmr_core::CollateralSpec {
            token,
            feed: [2; 32],
            feed_program: [3; 32],
            secure_ratio_bps: 15_000,
            liquidation_ratio_bps: 12_000,
            min_collateral: 0,
        };
        let ix = |token| Instruction::Propose { market: 1, change: zxmr_core::Change::ListCollateral(spec(token)) };
        let native = ix(zxmr_core::NATIVE_TOKEN);
        // As records show a spec: the token, and what it is.
        let viewed = view::to_json(&native, None).unwrap();
        let shown = &viewed["change"]["ListCollateral"];
        assert_eq!(shown["token"], "00".repeat(32));
        assert_eq!(shown["asset"], serde_json::json!({ "kind": "native" }));
        let token = view::to_json(&ix([9; 32]), None).unwrap();
        let shown = &token["change"]["ListCollateral"]["asset"];
        assert_eq!(*shown, serde_json::json!({ "kind": "token", "definition": "09".repeat(32) }));
        // Read back, with the asset or without; the token as hex or "native".
        assert_eq!(instruction_from_json(&viewed.to_string(), Network::Mainnet).unwrap(), native);
        let json = r#"{"op":"propose","market":1,"change":{"ListCollateral":{"token":"native","feed":"0202020202020202020202020202020202020202020202020202020202020202","feed_program":"0303030303030303030303030303030303030303030303030303030303030303","secure_ratio_bps":15000,"liquidation_ratio_bps":12000,"min_collateral":"0"}}}"#;
        assert_eq!(instruction_from_json(json, Network::Mainnet).unwrap(), native);
    }

    /// Sends a transaction that fails with each of `errors` in turn, then
    /// succeeds: what came of it, how often it was built and how often the
    /// person was told it is being tried again.
    fn resend(errors: &[&str], moved: bool) -> (Result<u32>, u32, u32) {
        let (mut built, mut told) = (0, 0);
        let mut errors = errors.iter();
        let sent = resend_while_attestation_moves(
            || {
                built += 1;
                Ok(built)
            },
            |_| errors.next().map_or(Ok(()), |e| Err((*e).to_owned())),
            |_| moved,
            || told += 1,
        );
        (sent.map(|(from, ())| from), built, told)
    }

    const REVERTED: &str = "Refused by LEZ, nothing was sent: send_generic_public_transaction: wallet FFI error 26";

    #[test]
    fn a_refused_send_is_built_again_only_while_the_attestation_moves() {
        assert_eq!(resend(&[], true), (Ok(1), 1, 0));
        // The root changed under it: built again, and what is sent is the new build.
        assert_eq!(resend(&[REVERTED], true), (Ok(2), 2, 1));
        assert_eq!(resend(&[REVERTED, REVERTED], true), (Ok(3), 3, 2));
        // The same root: a real refusal.
        assert_eq!(resend(&[REVERTED], false), (Err(REVERTED.to_owned()), 1, 0));
        // Three tries in all.
        assert_eq!(resend(&[REVERTED, REVERTED, REVERTED], true), (Err(REVERTED.to_owned()), 3, 2));
    }

    #[test]
    fn a_send_that_may_have_gone_out_is_never_sent_again() {
        for e in [
            "Refused by LEZ, nothing was sent: send_generic_public_transaction: wallet FFI error 260",
            "Refused by LEZ, nothing was sent: send_generic_public_transaction: wallet FFI error 7",
            "lez_core: no answer within 180 s (send)",
            "Sent, but not included in a LEZ block in time (transaction ab). wallet FFI error 26",
            "Failed: included in LEZ block 4, but the program refused it there (ab): wallet FFI error 26",
        ] {
            assert_eq!(resend(&[e], true), (Err(e.to_owned()), 1, 0), "{e}");
        }
    }

    #[test]
    fn kinds_name_themselves() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.name()), Ok(k));
        }
        assert!(Kind::parse("change").is_err());
    }

    /// LEZ that keeps what is sent to it: who the transaction names first and who signs.
    #[derive(Default)]
    struct Recorder(std::cell::RefCell<Vec<(Vec<String>, Vec<bool>)>>);

    impl Lez for Recorder {
        fn send(&self, accounts: Vec<String>, _: u64, signers: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            self.0.borrow_mut().push((accounts, signers));
            Ok(Value::Null)
        }
        fn account(&self, _: &str) -> Result<Value> {
            Ok(Value::Null)
        }
    }

    /// One account per role, and an old shared one none of them is.
    fn four_accounts() -> Config {
        let a = |n: u8| hex::encode([n; 32]);
        Config {
            program_id: a(0x5a),
            feed_program: a(0x6c),
            account: a(0x11),
            accounts: roles::RoleAccounts { curator: a(0xc1), operator: a(0xd2), oracle: a(0xe3), user: a(0xf4) },
            ..Config::default()
        }
    }

    fn signer(sent: &Recorder) -> String {
        let log = sent.0.borrow();
        let (accounts, signers) = log.last().expect("something was sent");
        let who: Vec<&String> = accounts.iter().zip(signers).filter(|(_, s)| **s).map(|(a, _)| a).collect();
        assert_eq!(who.len(), 1, "one account signs: {accounts:?}");
        who[0].clone()
    }

    /// Each action is sent as the account of the role it belongs to, whatever the other roles chose
    /// and whatever the old shared account is: the curator's program start, the oracle's feed, and
    /// each kind of instruction.
    #[test]
    fn every_role_signs_as_its_own_account() {
        let a = |n: u8| hex::encode([n; 32]);
        let module = |config: Config| Zxmr { chain: Nothing, wallet: Nothing, lez: Recorder::default(), config };
        // The curator starts the program, as its admin.
        let z = module(four_accounts());
        z.initialize(TokenPrograms { token: [7; 32], ata: [8; 32] }).unwrap();
        assert_eq!(signer(&z.lez), a(0xc1));
        // The oracle creates its feed.
        let z = module(four_accounts());
        let _ = z.feed_create(zxmr_core::NATIVE_TOKEN);
        assert_eq!(signer(&z.lez), a(0xe3));
        // Each instruction is its role's.
        let z = module(four_accounts());
        let account = |ix: Instruction| hex::encode(z.caller_of(&ix).unwrap());
        assert_eq!(account(Instruction::Execute { market: 1, change: 1 }), a(0xc1));
        assert_eq!(account(Instruction::AddStake { market: 1, amount: 1 }), a(0xc1));
        assert_eq!(account(Instruction::Leave { vault: 1 }), a(0xd2));
        assert_eq!(account(Instruction::CloseVault { vault: 1 }), a(0xd2));
        assert_eq!(account(Instruction::ClaimDepositDefault { deposit: 1 }), a(0xf4));
        assert_eq!(account(Instruction::ClaimRedemptionDefault { redemption: 1 }), a(0xf4));
        // The reserve's ownership message is the operator's.
        assert_eq!(z.config.account_hex(Role::Operator), a(0xd2));
    }

    /// A role that never chose has no account, whatever the old `account` holds: it sends nothing and
    /// says which role to choose for.
    #[test]
    fn a_role_with_no_account_of_its_own_signs_as_none_even_with_an_old_account() {
        let a = |n: u8| hex::encode([n; 32]);
        let mut config = four_accounts();
        config.accounts.curator.clear();
        let z = Zxmr { chain: Nothing, wallet: Nothing, lez: Recorder::default(), config };
        let e = z.initialize(TokenPrograms { token: [7; 32], ata: [8; 32] }).unwrap_err();
        assert!(e.starts_with("no_account: choose the account "), "the curator never chose: {e}");
        assert!(z.lez.0.borrow().is_empty(), "nothing was sent as the old account");
        let curator = Config { accounts: roles::RoleAccounts::default(), account: String::new(), ..four_accounts() };
        let z2 = Zxmr { chain: Nothing, wallet: Nothing, lez: Recorder::default(), config: curator };
        for e in [
            z2.initialize(TokenPrograms { token: [7; 32], ata: [8; 32] }).unwrap_err(),
            z2.feed_create(zxmr_core::NATIVE_TOKEN).unwrap_err(),
        ] {
            assert!(e.starts_with("no_account: choose the account "), "{e}");
        }
        assert!(z2.lez.0.borrow().is_empty(), "nothing was sent");
        // Another role's account does not stand in for it either.
        let z3 = Zxmr {
            chain: Nothing,
            wallet: Nothing,
            lez: Recorder::default(),
            config: Config { account: String::new(), ..four_accounts() },
        };
        assert_eq!(hex::encode(z3.caller_of(&Instruction::Leave { vault: 1 }).unwrap()), a(0xd2));
        let mut only_user =
            Config { account: String::new(), accounts: roles::RoleAccounts::default(), ..four_accounts() };
        only_user.accounts.user = a(0xf4);
        let z4 = Zxmr { chain: Nothing, wallet: Nothing, lez: Recorder::default(), config: only_user };
        assert!(z4.caller_of(&Instruction::Leave { vault: 1 }).unwrap_err().starts_with("no_account"));
        assert_eq!(hex::encode(z4.caller_of(&Instruction::ClaimDepositDefault { deposit: 1 }).unwrap()), a(0xf4));
    }
}
