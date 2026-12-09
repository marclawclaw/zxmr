use anyhow::{bail, Context, Result};
use methods::ZXMR_RISC0_BENCH_GUEST_ELF;
use monero_oxide::block::BlockHeader;
use rand::{rngs::StdRng, SeedableRng};
use risc0_zkvm::{default_prover, ExecutorEnv};
use std::env;
use tracing_subscriber::EnvFilter;
use zxmr_monero::{
    block::InclusionProof,
    chain::{ChainView, CheckpointEntry, HeaderChain},
    difficulty::DIFFICULTY_BLOCKS_COUNT,
    payment::message,
    sim::{random_key_image, SimTxBuilder, SimWallet},
    Hash,
};
use zxmr_risc0_bench_common::BenchmarkInput;

const DEFAULT_OUTPUTS: usize = 8;
const DEFAULT_BLOCK_TRANSACTIONS: usize = 256;
const MAX_OUTPUTS: usize = 128;
const MAX_BLOCK_TRANSACTIONS: usize = 4096;
const CHECKPOINT_HEIGHT: u64 = 3_800_000;
const PAYMENT_AMOUNT: u64 = 1_234_567_890_123;

fn workload_size(name: &str, default: usize, min: usize, max: usize) -> Result<usize> {
    let value = match env::var(name) {
        Ok(raw) => raw.parse::<usize>().with_context(|| format!("{name} must be an integer"))?,
        Err(env::VarError::NotPresent) => default,
        Err(error) => return Err(error).with_context(|| format!("could not read {name}")),
    };
    if !(min..=max).contains(&value) {
        bail!("{name} must be between {min} and {max}, got {value}");
    }
    Ok(value)
}

fn indexed_hash(index: u64) -> Hash {
    let mut hash = [0u8; 32];
    hash[..8].copy_from_slice(&index.to_le_bytes());
    hash[8..16].copy_from_slice(&(!index).to_le_bytes());
    hash[16..24].copy_from_slice(&index.rotate_left(17).to_le_bytes());
    hash[24..].copy_from_slice(&index.wrapping_mul(0x9e37_79b9_7f4a_7c15).to_le_bytes());
    hash
}

fn build_checkpoint_and_inclusion(
    block_transactions: usize,
    transaction_hash: Hash,
) -> Result<(Vec<CheckpointEntry>, InclusionProof)> {
    let checkpoint_len = DIFFICULTY_BLOCKS_COUNT;
    let first_height =
        CHECKPOINT_HEIGHT.checked_sub((checkpoint_len - 1) as u64).context("checkpoint height underflow")?;
    let timestamp = 1_700_000_000 + (checkpoint_len as u64 - 1) * 120;

    let mut checkpoint = Vec::with_capacity(checkpoint_len);
    for index in 0..checkpoint_len - 1 {
        checkpoint.push(CheckpointEntry {
            height: first_height + index as u64,
            hash: indexed_hash(index as u64 + 10),
            timestamp: 1_700_000_000 + index as u64 * 120,
            cumulative_difficulty: (index as u128 + 1) * 1_000_000,
        });
    }

    let previous = checkpoint.last().context("checkpoint has no parent")?.hash;
    let header = BlockHeader { hardfork_version: 16, hardfork_signal: 16, timestamp, previous, nonce: 42 };

    let mut leaves = Vec::with_capacity(block_transactions);
    for index in 0..block_transactions {
        leaves.push(indexed_hash(index as u64 + 50_000));
    }
    // Position zero is the miner transaction; prove a regular transaction at
    // position one so the fixture follows Monero's transaction-tree layout.
    leaves[1] = transaction_hash;

    let inclusion_proof = InclusionProof::from_leaves(header.serialize(), &leaves, &transaction_hash)
        .context("could not build synthetic Merkle inclusion proof")?;
    let block_hash = inclusion_proof.block(&transaction_hash).context("synthetic inclusion proof is invalid")?.hash;

    checkpoint.push(CheckpointEntry {
        height: CHECKPOINT_HEIGHT,
        hash: block_hash,
        timestamp,
        cumulative_difficulty: checkpoint_len as u128 * 1_000_000,
    });

    Ok((checkpoint, inclusion_proof))
}

fn build_input(outputs: usize, block_transactions: usize) -> Result<BenchmarkInput> {
    let mut rng = StdRng::seed_from_u64(0x7a58_4d52_5f42_454e);
    let wallet = SimWallet::random(&mut rng);
    let payment_message = message(b"zxmr-risc0-benchmark", b"payment-output-0");

    let mut tx_builder = SimTxBuilder::new().spend(random_key_image(&mut rng));
    for index in 0..outputs {
        tx_builder = tx_builder.pay(wallet.address(), PAYMENT_AMOUNT + index as u64);
    }
    let simulated_tx = tx_builder.build(&mut rng);
    let payment_proof = simulated_tx.prove_output(0, &payment_message, &mut rng);
    let (key_image, key_image_proof) = wallet.key_image_proof(&simulated_tx, 0, &mut rng);

    // Validate the generated fixtures on the host as well, so a failed guest
    // benchmark cannot be caused by an invalid synthetic input.
    let parsed = simulated_tx.evidence.parse().context("host transaction parse failed")?;
    let transaction_hash = parsed.hash;
    let (checkpoint, inclusion_proof) = build_checkpoint_and_inclusion(block_transactions, transaction_hash)?;
    let paid = zxmr_monero::payment::verify_payment(&parsed, &payment_proof, &wallet.address(), &payment_message)
        .context("host payment-proof verification failed")?;
    if paid.amount != PAYMENT_AMOUNT {
        bail!("host fixture amount mismatch: expected {PAYMENT_AMOUNT}, got {}", paid.amount);
    }
    key_image_proof.verify(&simulated_tx.one_time_keys[0], &key_image).context("host key-image verification failed")?;
    inclusion_proof.block(&transaction_hash).context("host Merkle inclusion verification failed")?;
    HeaderChain::from_checkpoint(&checkpoint, &[])?
        .verify_inclusion(&transaction_hash, &inclusion_proof)
        .context("host main-chain inclusion verification failed")?;

    Ok(BenchmarkInput {
        transaction: simulated_tx.evidence,
        recipient: wallet.address(),
        payment_message,
        payment_proof,
        one_time_key: simulated_tx.one_time_keys[0],
        key_image,
        key_image_proof,
        checkpoint,
        transaction_hash,
        inclusion_proof,
        transaction_outputs: outputs as u32,
        block_transactions: block_transactions as u32,
    })
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter(EnvFilter::from_default_env()).with_target(false).init();

    if env::var("RISC0_DEV_MODE").ok().as_deref() != Some("1") {
        bail!("set RISC0_DEV_MODE=1 to run the executor benchmark without generating a proof");
    }

    let outputs = workload_size("ZXMR_BENCH_OUTPUTS", DEFAULT_OUTPUTS, 1, MAX_OUTPUTS)?;
    let block_transactions =
        workload_size("ZXMR_BENCH_BLOCK_TRANSACTIONS", DEFAULT_BLOCK_TRANSACTIONS, 2, MAX_BLOCK_TRANSACTIONS)?;
    let input = build_input(outputs, block_transactions)?;
    let env = ExecutorEnv::builder().write(&input)?.build()?;

    println!("zXMR RISC Zero verifier benchmark (RISC Zero 3.1.0)");
    println!("transaction outputs: {outputs}");
    println!("block transactions:  {block_transactions}");
    println!("running guest in dev mode; no proof is generated");

    let prove_info = default_prover().prove(env, ZXMR_RISC0_BENCH_GUEST_ELF)?;
    let report: zxmr_risc0_bench_common::BenchmarkReport =
        prove_info.receipt.journal.decode().context("could not decode guest benchmark report")?;
    println!("\nMeasured guest cycles");
    println!("  transaction parse:  {:>12}", report.transaction_parse_cycles);
    println!("  payment proof:      {:>12}", report.payment_proof_cycles);
    println!("  key image proof:    {:>12}", report.key_image_proof_cycles);
    println!("  checkpoint setup:   {:>12}", report.checkpoint_setup_cycles);
    println!("  inclusion proof:    {:>12}", report.inclusion_proof_cycles);
    println!("\nGuest execution totals");
    println!("  user cycles:        {:>12}", prove_info.stats.user_cycles);
    println!("  total cycles:       {:>12}", prove_info.stats.total_cycles);
    println!("  segments:           {:>12}", prove_info.stats.segments);
    println!("\nFixture checks");
    println!("  payment amount:     {:>12} piconero", report.payment_amount);
    println!("  confirmations:      {:>12}", report.confirmations);
    println!("  Merkle branch:      {:>12} hashes", report.merkle_branch_depth);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_fixture_is_a_valid_main_chain_payment() {
        let input = build_input(DEFAULT_OUTPUTS, DEFAULT_BLOCK_TRANSACTIONS)
            .expect("default synthetic workload must pass host verification");

        assert_eq!(input.transaction_outputs, DEFAULT_OUTPUTS as u32);
        assert_eq!(input.block_transactions, DEFAULT_BLOCK_TRANSACTIONS as u32);

        let transaction = input.transaction.parse().expect("transaction fixture must parse");
        assert_eq!(transaction.hash, input.transaction_hash);

        let chain = HeaderChain::from_checkpoint(&input.checkpoint, &[]).expect("synthetic checkpoint must be valid");
        let inclusion = chain
            .verify_inclusion(&input.transaction_hash, &input.inclusion_proof)
            .expect("transaction must be included on the synthetic main chain");
        assert_eq!(inclusion.height, CHECKPOINT_HEIGHT);
        assert_eq!(inclusion.confirmations, 1);
    }
}
