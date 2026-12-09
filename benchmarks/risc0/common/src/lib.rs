#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use zxmr_monero::{
    block::InclusionProof, chain::CheckpointEntry, key_image::KeyImageProof, keys::Address, payment::OutputProof,
    tx::TxEvidence, Hash,
};

/// Inputs for one reproducible verifier benchmark run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BenchmarkInput {
    /// A synthetic but well-formed Monero transaction, in the same pruned
    /// format accepted by the bridge.
    pub transaction: TxEvidence,
    /// The recipient address and message-bound payment proof for output zero.
    pub recipient: Address,
    pub payment_message: Hash,
    pub payment_proof: OutputProof,
    /// A matching key image proof for output zero.
    pub one_time_key: Hash,
    pub key_image: Hash,
    pub key_image_proof: KeyImageProof,
    /// A synthetic checkpoint ending at the block committed to by
    /// `inclusion_proof`.
    pub checkpoint: Vec<CheckpointEntry>,
    pub transaction_hash: Hash,
    pub inclusion_proof: InclusionProof,
    /// Workload metadata included in the report.
    pub transaction_outputs: u32,
    pub block_transactions: u32,
}

/// Per-operation cycle counts returned by the zkVM guest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BenchmarkReport {
    /// Number of outputs in the transaction fixture.
    pub transaction_outputs: u32,
    /// Number of transactions committed to by the synthetic block.
    pub block_transactions: u32,
    /// Number of hashes in the Merkle branch.
    pub merkle_branch_depth: u32,
    /// Cycles spent parsing `TxEvidence`.
    pub transaction_parse_cycles: u64,
    /// Cycles spent verifying the payment proof against the parsed transaction.
    pub payment_proof_cycles: u64,
    /// Cycles spent verifying the key image proof.
    pub key_image_proof_cycles: u64,
    /// Cycles spent constructing the in-memory header-chain view from the
    /// trusted checkpoint fixture.
    pub checkpoint_setup_cycles: u64,
    /// Cycles spent checking the Merkle inclusion proof and main-chain membership.
    pub inclusion_proof_cycles: u64,
    /// Amount recovered from the payment proof, in piconero.
    pub payment_amount: u64,
    /// Confirmations returned by the light client.
    pub confirmations: u64,
}
