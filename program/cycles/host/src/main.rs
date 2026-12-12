//! Builds real Monero evidence and a vault's lifecycle with the simulator,
//! runs the cycle guests in the executor and prints what each check and each
//! instruction costs, without and with risc0's accelerated curve arithmetic.
use monero_lightclient::sim::{SimChain, SimTxBuilder, SimWallet};
use rand::{rngs::StdRng, SeedableRng};
use risc0_zkvm::{default_executor, ExecutorEnv};
use zxmr_cycles_methods::{CYCLES_ACCEL_ELF, CYCLES_ELF};

include!("../../vectors.rs");

mod lifecycle;

fn vectors() -> Vectors {
    let mut rng = StdRng::seed_from_u64(7);
    let reserve = SimWallet::random(&mut rng);
    let user = SimWallet::random(&mut rng);
    let address = reserve.address();
    let point = |b: [u8; 32]| monero_oxide::ed25519::CompressedPoint::from(b).decompress().unwrap();
    let address_str = monero_address::MoneroAddress::new(
        monero_address::Network::Mainnet,
        monero_address::AddressType::Legacy,
        point(address.spend),
        point(address.view),
    )
    .to_string();
    let message = b"zXMR reserve of operator 00 in market 1".to_vec();
    let signature = reserve.sign(&message, &mut rng);
    // A payment to the user with change back to the reserve, as a redemption.
    let ki = monero_lightclient::sim::random_key_image(&mut rng);
    let tx = SimTxBuilder::new().spend(ki).pay(user.address(), 5_000).change(&reserve, 7_000).build(&mut rng);
    let proof_message = [9u8; 32];
    let sent = tx.prove_output(0, &proof_message, &mut rng);
    let received = tx.prove_received(1, &reserve, &proof_message, &mut rng);
    let (key_image, key_image_proof) = reserve.key_image_proof(&tx, 1, &mut rng);
    let mut chain = SimChain::new();
    chain.mine(&[tx.hash]);
    let inclusion = chain.prove(&tx.hash);
    Vectors {
        address: address_str,
        message,
        signature,
        tx: tx.evidence.clone(),
        tx_hash: tx.hash,
        proof_message,
        paid_to: user.address(),
        sent,
        change_to: reserve.address(),
        received,
        one_time_key: tx.one_time_keys[1],
        key_image,
        key_image_proof,
        inclusion,
        scalar: [3u8; 32],
        kilobyte: vec![7u8; 1024],
    }
}

fn run(elf: &[u8], input: &[u8], steps: &[u8]) -> (Vec<(String, u64)>, u64) {
    let env = ExecutorEnv::builder().write(&input.to_vec()).unwrap().write(&steps.to_vec()).unwrap().build().unwrap();
    let info = default_executor().execute(env, elf).unwrap();
    (info.journal.decode().unwrap(), info.cycles())
}

fn main() {
    let input = borsh::to_vec(&vectors()).unwrap();
    let steps = borsh::to_vec(&lifecycle::steps()).unwrap();
    let (plain, plain_total) = run(CYCLES_ELF, &input, &steps);
    let (accel, accel_total) = run(CYCLES_ACCEL_ELF, &input, &steps);
    println!("{:<56} {:>12} {:>12}", "cycles", "plain", "accelerated");
    for ((name, a), (_, b)) in plain.iter().zip(&accel) {
        println!("{name:<56} {a:>12} {b:>12}");
    }
    println!("{:<56} {:>12} {:>12}", "whole run (with reading the input)", plain_total, accel_total);
}
