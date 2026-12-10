//! `zxmr_module`: the Logos core module for zXMR.
//!
//! It turns what a Monero wallet and node know into the evidence the zXMR
//! program checks, and submits instructions to the program on LEZ:
//!
//! * from the node ([`Node`], the `monero_node_module`): transactions,
//!   inclusion proofs, block headers for the light client, and a checkpoint to
//!   start one;
//! * from the wallet ([`Wallet`], the `monero_wallet_core_module`): transaction
//!   keys for payment proofs, signed key images, and the reserve's spend-key
//!   signature. The wallet module does not offer these yet
//!   (logos-co/logos-monero-wallet-core-module#25), so [`wallet::Unsupported`]
//!   stands in, and every builder that needs one also takes it as an argument;
//! * to LEZ ([`Lez`], the `lez_core` module): borsh-encoded
//!   [`Instruction`]s for the program, and its state.
//!
//! [`Zxmr`] holds the three and the [`Config`]. It is pure: the Logos glue
//! (behind the default `logos_module` feature) implements the traits with the
//! generated module clients, and the tests implement them with a regtest node,
//! `monero-wallet-rpc` and an in-memory [`Program`].

use std::collections::BTreeSet;

use borsh::BorshDeserialize;
use curve25519_dalek::Scalar;
use rand::rngs::OsRng;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zxmr_core::{
    deposit_message,
    monero::{
        block::InclusionProof,
        chain::{seed_height, CheckpointEntry},
        difficulty::DIFFICULTY_BLOCKS_COUNT,
        key_image::KeyImageProof,
        keys::{Address, Network},
        merkle,
        message::MessageSignature,
        payment::OutputProof,
        tx::{Tx, TxEvidence},
        Hash,
    },
    reserve_message, spend_message, AccountId, CollateralIndex, DepositTerms, HandoverId, Instruction, MarketId,
    OutputClaim, OutputUse, Program, RequestId, VaultId,
};

pub mod wallet;

#[cfg(feature = "logos_module")]
mod glue;

pub use wallet::{ReceivedOutput, Wallet};

/// Errors cross the module boundary as text.
pub type Result<T> = std::result::Result<T, String>;

/// A monerod, through `monero_node_module`'s escape hatches.
pub trait Node {
    /// A `/json_rpc` method; returns its `result`.
    fn json_rpc(&self, method: &str, params: Value) -> Result<Value>;
    /// Another endpoint (`/get_transactions`, say); returns the reply.
    fn endpoint(&self, path: &str, body: Value) -> Result<Value>;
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
    /// A public account as `get_account_public` returns it:
    /// `{ nonce, actor_states: [{ program, data }] }`, hex.
    fn account(&self, id: &str) -> Result<Value>;
}

/// How far behind the wall clock the module dates a message. The program
/// accepts it in blocks stamped within two minutes after that time.
pub const CLOCK_MARGIN_MS: u64 = 5_000;

/// The program's `Execute` message (`zxmr_program_types::Message`, borsh):
/// tag 1, the caller, the time in milliseconds, then the instruction's borsh.
pub fn execute_message(caller: &AccountId, now_ms: u64, ix: &Instruction) -> Result<Vec<u8>> {
    let ix = borsh::to_vec(ix).map_err(|e| e.to_string())?;
    borsh::to_vec(&(1u8, caller, now_ms, ix)).map_err(|e| e.to_string())
}

/// The inverse of [`execute_message`]: the caller, the time and the instruction.
pub fn decode_execute_message(message: &[u8]) -> Result<(AccountId, u64, Instruction)> {
    let (tag, caller, now, ix): (u8, AccountId, u64, Vec<u8>) =
        borsh::from_slice(message).map_err(|e| e.to_string())?;
    if tag != 1 {
        return Err(format!("not an Execute message (tag {tag})"));
    }
    Ok((caller, now, borsh::from_slice(&ix).map_err(|e| e.to_string())?))
}

/// The program's state account: its public PDA with seed `"state"`,
/// `SHA-256("/LEE/v0.2/AccountId/PDA/" ‖ 8 zero bytes ‖ program ‖ seed)`
/// with the seed zero-padded to 32 bytes.
pub fn state_account(program: &AccountId) -> AccountId {
    use sha2::{Digest, Sha256};
    let mut prefix = [0u8; 32];
    prefix[..24].copy_from_slice(b"/LEE/v0.2/AccountId/PDA/");
    let mut seed = [0u8; 32];
    seed[..5].copy_from_slice(b"state");
    let mut h = Sha256::new();
    h.update(prefix);
    h.update(program);
    h.update(seed);
    h.finalize().into()
}

/// What the module is pointed at. Persisted by the glue.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// `mainnet`, `stagenet`, `testnet` or `regtest`: the node's network and
    /// the addresses expected.
    pub network: String,
    /// The zXMR program, as hex.
    pub program_id: String,
    /// The account holding the program's state, as hex; empty to derive it
    /// from `program_id` ([`state_account`]).
    pub state_account: String,
    /// The LEZ account this module acts as: it signs and pays, and it is the
    /// caller the program sees. Hex.
    pub account: String,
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

    /// The caller's account id.
    pub fn account_id(&self) -> Result<AccountId> {
        hash(&self.account).map_err(|e| format!("account: {e}"))
    }

    /// The program's state account, as hex.
    pub fn state_account(&self) -> Result<String> {
        if !self.state_account.is_empty() {
            return Ok(self.state_account.clone());
        }
        let program = hash(&self.program_id).map_err(|e| format!("program id: {e}"))?;
        Ok(hex::encode(state_account(&program)))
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

/// A transaction and the proof that it is in a block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// The pruned transaction.
    pub tx: TxEvidence,
    /// Its place in the block.
    pub inclusion: InclusionProof,
    /// The block's height.
    pub height: u64,
}

/// A starting point for the program's light client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Consecutive blocks, oldest first.
    pub entries: Vec<CheckpointEntry>,
    /// RandomX seed blocks below the checkpoint the next headers need.
    pub seeds: Vec<(u64, Hash)>,
}

/// The module's logic over a node, a wallet and LEZ.
pub struct Zxmr<N, W, L> {
    /// The Monero node.
    pub node: N,
    /// The wallet: the reserve's for an operator, the user's for a depositor.
    pub wallet: W,
    /// LEZ.
    pub lez: L,
    /// Where things are.
    pub config: Config,
}

impl<N: Node, W: Wallet, L: Lez> Zxmr<N, W, L> {
    /// A confirmed transaction with its inclusion proof.
    pub fn evidence(&self, txid: &str) -> Result<Evidence> {
        let tx_hash = hash(txid)?;
        let r = self.node.endpoint("/get_transactions", serde_json::json!({ "txs_hashes": [txid] }))?;
        let t = r["txs"].get(0).ok_or_else(|| format!("transaction {txid} not found"))?;
        if t["in_pool"].as_bool() == Some(true) {
            return Err(format!("transaction {txid} is not in a block yet"));
        }
        let blob = hex::decode(str_field(t, "as_hex")?).map_err(|e| e.to_string())?;
        let tx = TxEvidence::from_full_tx(&blob).map_err(|e| format!("{e:?}"))?;
        if parse(&tx)?.hash != tx_hash {
            return Err("the node returned another transaction".into());
        }
        let height = u64_field(t, "block_height")?;
        let (header, leaves) = self.block(height)?;
        let inclusion =
            InclusionProof::from_leaves(header, &leaves, &tx_hash).ok_or("the transaction is not in its block")?;
        Ok(Evidence { tx, inclusion, height })
    }

    /// The header of the block at `height` and its transaction hashes, miner
    /// transaction first.
    fn block(&self, height: u64) -> Result<(Vec<u8>, Vec<Hash>)> {
        let r = self.node.json_rpc("get_block", serde_json::json!({ "height": height }))?;
        let blob = hex::decode(str_field(&r, "blob")?).map_err(|e| e.to_string())?;
        let block = monero_oxide::block::Block::read(&mut blob.as_slice()).map_err(|e| e.to_string())?;
        let mut leaves = vec![block.miner_transaction().hash()];
        leaves.extend_from_slice(&block.transactions);
        Ok((block.header.serialize(), leaves))
    }

    /// The instruction submitting the header at `height` to the light client.
    pub fn header(&self, height: u64) -> Result<Instruction> {
        let (header, leaves) = self.block(height)?;
        let tx_root = merkle::root(&leaves).ok_or("a block has a miner transaction")?;
        Ok(Instruction::SubmitHeader { header, tx_root, tx_count: leaves.len() as u64 })
    }

    /// The node's height: the number of blocks.
    pub fn height(&self) -> Result<u64> {
        u64_field(&self.node.json_rpc("get_block_count", serde_json::json!({}))?, "count")
    }

    /// A checkpoint ending at `top`, to start the program's light client.
    pub fn checkpoint(&self, top: u64) -> Result<Checkpoint> {
        let count = DIFFICULTY_BLOCKS_COUNT as u64;
        let start = (top + 1).checked_sub(count).ok_or("not enough blocks for a checkpoint")?;
        let r = self
            .node
            .json_rpc("get_block_headers_range", serde_json::json!({ "start_height": start, "end_height": top }))?;
        let entries = r["headers"]
            .as_array()
            .ok_or("no headers")?
            .iter()
            .map(|h| {
                Ok(CheckpointEntry {
                    height: u64_field(h, "height")?,
                    hash: hash(str_field(h, "hash")?)?,
                    timestamp: u64_field(h, "timestamp")?,
                    cumulative_difficulty: difficulty(h)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        // The seeds of the next epochs' headers that fall below the checkpoint.
        let heights: BTreeSet<u64> =
            [top + 1, top + 1 + 2048].iter().map(|&h| seed_height(h)).filter(|&h| h < start).collect();
        let mut seeds = Vec::new();
        for h in heights {
            let r = self.node.json_rpc("get_block_header_by_height", serde_json::json!({ "height": h }))?;
            seeds.push((h, hash(str_field(&r["block_header"], "hash")?)?));
        }
        Ok(Checkpoint { entries, seeds })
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
        let evidence = self.evidence(txid)?;
        let key = match tx_key {
            Some(k) => hex::decode(k).map_err(|e| format!("tx key: {e}"))?,
            None => self.wallet.tx_key(txid)?,
        };
        let output = prove_paid(&parse(&evidence.tx)?, &key, &reserve, &deposit_message(deposit))?;
        Ok(Instruction::ProveDeposit { deposit, tx: evidence.tx, inclusion: evidence.inclusion, output })
    }

    /// Register the key image of the output that paid deposit `deposit` into
    /// the reserve, from the reserve wallet's signed key images.
    pub fn register_deposit_key_image(&self, deposit: RequestId) -> Result<Instruction> {
        let state = self.state()?;
        let d = state.bridge.deposit(deposit).ok_or("unknown deposit")?;
        let zxmr_core::DepositStatus::AwaitingKeyImage { output, .. } = d.status else {
            return Err("the deposit is not awaiting its key image".into());
        };
        let (key_image, proof) = self.key_image_of(&output.one_time_key)?;
        Ok(Instruction::RegisterDepositKeyImage { deposit, key_image, proof })
    }

    /// Register the key image of a handover's output in the acceptor's
    /// reserve, from the reserve wallet's signed key images.
    pub fn register_handover_key_image(&self, handover: HandoverId) -> Result<Instruction> {
        let state = self.state()?;
        let h = state.bridge.handover(handover).ok_or("unknown handover")?;
        let zxmr_core::HandoverStatus::Paid { output, .. } = h.status else {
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

    /// Open a vault in `market` with the wallet's primary address as its
    /// reserve. The ownership signature comes from `signature` (the wallet
    /// RPC's `sign` output for [`reserve_message`]) or else from the wallet.
    pub fn register_vault(
        &self,
        market: MarketId,
        collateral_index: CollateralIndex,
        reserve: &str,
        collateral: u128,
        terms: DepositTerms,
        signature: Option<&str>,
    ) -> Result<Instruction> {
        let reserve_address = self.address(reserve)?;
        let message = reserve_message(market, &self.config.account_id()?);
        let ownership = match signature {
            Some(s) => MessageSignature::parse(s).map_err(|e| format!("{e:?}"))?,
            None => {
                MessageSignature::parse(&self.wallet.sign_with_spend_key(&message)?).map_err(|e| format!("{e:?}"))?
            }
        };
        ownership.verify(&reserve_address, message.as_bytes()).map_err(|e| format!("ownership: {e:?}"))?;
        Ok(Instruction::RegisterVault { market, collateral_index, reserve_address, ownership, collateral, terms })
    }

    /// Justify a spend of `vault`'s reserve that made `payments`. The module
    /// finds which output pays each; every other output must be change to the
    /// reserve, with its key image from the reserve wallet. Payment proofs
    /// come from the transaction key (`tx_key`, or the reserve wallet's).
    pub fn justify_spend(
        &self,
        vault: VaultId,
        txid: &str,
        payments: &[Payment],
        tx_key: Option<&str>,
    ) -> Result<Instruction> {
        let state = self.state()?;
        let v = state.bridge.vault(vault).ok_or("unknown vault")?;
        let evidence = self.evidence(txid)?;
        let tx = parse(&evidence.tx)?;
        let key = match tx_key {
            Some(k) => hex::decode(k).map_err(|e| format!("tx key: {e}"))?,
            None => self.wallet.tx_key(txid)?,
        };
        let message = spend_message(vault, &tx.hash);
        let mut targets = Vec::with_capacity(payments.len());
        for p in payments {
            targets.push(match *p {
                Payment::Redemption(id) => {
                    let r = state.bridge.redemption(id).ok_or("unknown redemption")?;
                    (r.address, OutputUse::Redemption(id))
                }
                Payment::Handover(id) => {
                    let h = state.bridge.handover(id).ok_or("unknown handover")?;
                    let zxmr_core::HandoverStatus::Accepted { to, .. } = h.status else {
                        return Err(format!("handover {id} is not accepted"));
                    };
                    (state.bridge.vault(to).ok_or("unknown vault")?.reserve_address, OutputUse::Handover(id))
                }
            });
        }
        let mut claims = Vec::with_capacity(tx.outputs.len());
        let mut view: Option<Result<Hash>> = None;
        for index in 0..tx.outputs.len() as u32 {
            let paid = targets
                .iter()
                .position(|(to, _)| prove_at(&tx, index, &key, to, &message).is_ok())
                .map(|i| targets.swap_remove(i));
            let claim = match paid {
                Some((to, used_for)) => OutputClaim { output: prove_at(&tx, index, &key, &to, &message)?, used_for },
                None => {
                    // With the view key: the transaction key cannot prove the
                    // change of a payment to a single subaddress.
                    let view = view.get_or_insert_with(|| self.wallet.view_secret()).clone()?;
                    let view = Scalar::from_canonical_bytes(view).into_option().ok_or("bad view key")?;
                    let output =
                        OutputProof::prove_received(&tx, index, &view, &v.reserve_address, &message, &mut OsRng)
                            .map_err(|e| {
                                format!("output {index} pays neither a listed payment nor the reserve: {e:?}")
                            })?;
                    let (key_image, proof) = self.key_image_of(&tx.outputs[index as usize].key)?;
                    OutputClaim { output, used_for: OutputUse::Change { key_image, proof } }
                }
            };
            claims.push(claim);
        }
        if let Some((_, used_for)) = targets.first() {
            return Err(format!("no output pays {used_for:?}"));
        }
        Ok(Instruction::JustifySpend { vault, tx: evidence.tx, inclusion: evidence.inclusion, claims })
    }

    /// Report a confirmed spend of `vault`'s registered outputs.
    pub fn report_spend(&self, vault: VaultId, txid: &str) -> Result<Instruction> {
        let e = self.evidence(txid)?;
        Ok(Instruction::ReportSpend { vault, tx: e.tx, inclusion: e.inclusion })
    }

    /// Send `instruction` to the program, as the configured account.
    ///
    /// The message goes to the program's state account, acting under the
    /// program; the caller signs, also acting under the program. It is dated
    /// [`CLOCK_MARGIN_MS`] before the wall clock.
    pub fn submit(&self, instruction: &Instruction) -> Result<Value> {
        let c = &self.config;
        let now =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis()
                as u64;
        let message = execute_message(&c.account_id()?, now.saturating_sub(CLOCK_MARGIN_MS), instruction)?;
        self.lez.send(
            vec![c.state_account()?, c.account.clone()],
            0,
            vec![false, true],
            message,
            vec![c.program_id.clone(), c.program_id.clone()],
        )
    }

    /// The program's state, read from its account on LEZ.
    pub fn state(&self) -> Result<Program> {
        let c = &self.config;
        let account = self.lez.account(&c.state_account()?)?;
        let actor = account["actor_states"]
            .as_array()
            .and_then(|s| {
                s.iter().find(|s| s["program"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&c.program_id)))
            })
            .ok_or("the state account holds nothing for the program")?;
        let data = hex::decode(str_field(actor, "data")?).map_err(|e| e.to_string())?;
        // The program's state comes first; its own config follows.
        <Program as BorshDeserialize>::deserialize(&mut data.as_slice()).map_err(|e| format!("program state: {e}"))
    }

    fn address(&self, s: &str) -> Result<Address> {
        Address::parse(self.config.address_network()?, s).map_err(|e| format!("address: {e:?}"))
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

/// A 32-byte value from hex.
pub fn hash(s: &str) -> Result<Hash> {
    let bytes = hex::decode(s).map_err(|e| e.to_string())?;
    bytes.try_into().map_err(|_| "expected 32 bytes".into())
}

fn str_field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or_else(|| format!("missing {key}"))
}

fn u64_field(v: &Value, key: &str) -> Result<u64> {
    v[key].as_u64().ok_or_else(|| format!("missing {key}"))
}

/// A header's cumulative difficulty: monerod gives the low 64 bits, and the
/// whole value as hex in `wide_cumulative_difficulty`.
fn difficulty(h: &Value) -> Result<u128> {
    match h["wide_cumulative_difficulty"].as_str() {
        Some(w) => u128::from_str_radix(w.trim_start_matches("0x"), 16).map_err(|e| e.to_string()),
        None => u64_field(h, "cumulative_difficulty").map(u128::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_message_matches_the_program() {
        // The example the program's README gives: Execute { market: 1,
        // change: 2 } from 7VDm7YRP… at 1765281600000.
        let caller = hash("6060d0087b51759e8a0c646ad897664728f32dbc1acde8f339e64c81d085890b").unwrap();
        let ix = Instruction::Execute { market: 1, change: 2 };
        let m = execute_message(&caller, 1_765_281_600_000, &ix).unwrap();
        assert_eq!(
            hex::encode(&m),
            "016060d0087b51759e8a0c646ad897664728f32dbc1acde8f339e64c81d085890b0092fb029b0100001100000005\
             01000000000000000200000000000000"
        );
        assert_eq!(decode_execute_message(&m).unwrap(), (caller, 1_765_281_600_000, ix));
    }

    #[test]
    fn state_account_is_the_program_pda() {
        // The program's smoke deploy: EwornqWA… holds its state at CuK5Qyh8….
        let program: AccountId =
            bs58::decode("EwornqWAmnEj7yDozvNjSASzFdUmsmCZ5gBxen8JTUPu").into_vec().unwrap().try_into().unwrap();
        assert_eq!(bs58::encode(state_account(&program)).into_string(), "CuK5Qyh8oYUPTbTmN6Ji51Ah5qDkmucB8gFG32wjN9jX");
    }
}
