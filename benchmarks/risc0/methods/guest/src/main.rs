#![no_main]
#![no_std]

use risc0_zkvm::guest::env;
use zxmr_monero::{
    chain::{ChainView, HeaderChain},
    payment::verify_payment,
};
use zxmr_risc0_bench_common::{BenchmarkInput, BenchmarkReport};

risc0_zkvm::guest::entry!(main);

fn main() {
    let input: BenchmarkInput = env::read();

    let start = env::cycle_count();
    let transaction = input.transaction.parse().expect("transaction fixture must parse");
    let transaction_parse_cycles = env::cycle_count() - start;

    let start = env::cycle_count();
    let paid = verify_payment(&transaction, &input.payment_proof, &input.recipient, &input.payment_message)
        .expect("payment proof fixture must verify");
    let payment_proof_cycles = env::cycle_count() - start;

    let start = env::cycle_count();
    input.key_image_proof.verify(&input.one_time_key, &input.key_image).expect("key image proof fixture must verify");
    let key_image_proof_cycles = env::cycle_count() - start;

    // Constructing the checkpoint is setup, not part of the proof-verification
    // measurement. This matches the program model where the chain view is
    // already available as authenticated state.
    let start = env::cycle_count();
    let chain = HeaderChain::from_checkpoint(&input.checkpoint, &[]).expect("checkpoint fixture must be valid");
    let checkpoint_setup_cycles = env::cycle_count() - start;
    let start = env::cycle_count();
    let inclusion = chain
        .verify_inclusion(&input.transaction_hash, &input.inclusion_proof)
        .expect("Merkle inclusion fixture must be on the main chain");
    let inclusion_proof_cycles = env::cycle_count() - start;

    let report = BenchmarkReport {
        transaction_outputs: input.transaction_outputs,
        block_transactions: input.block_transactions,
        merkle_branch_depth: input.inclusion_proof.branch.len() as u32,
        transaction_parse_cycles,
        payment_proof_cycles,
        key_image_proof_cycles,
        checkpoint_setup_cycles,
        inclusion_proof_cycles,
        payment_amount: paid.amount,
        confirmations: inclusion.confirmations,
    };
    env::commit(&report);
}
