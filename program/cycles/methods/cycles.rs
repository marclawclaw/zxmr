//! Times each Monero check with the executor's cycle counter and commits
//! `(name, cycles)` pairs.
use std::hint::black_box;

use curve25519_dalek::{edwards::CompressedEdwardsY, traits::VartimeMultiscalarMul, EdwardsPoint, Scalar};
use risc0_zkvm::guest::env;
use zxmr_monero::{
    keys::{Address, Network},
    payment::{verify_payment, verify_payment_to_checked},
};

include!("../vectors.rs");

fn main() {
    let bytes: Vec<u8> = env::read();
    let v: Vectors = borsh::from_slice(&bytes).unwrap();
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut time = |name: &str, f: &mut dyn FnMut()| {
        let start = env::cycle_count();
        f();
        out.push((name.into(), env::cycle_count() - start));
    };
    let s = Scalar::from_bytes_mod_order(v.scalar);
    let p = CompressedEdwardsY(v.paid_to.spend).decompress().unwrap();
    let q = CompressedEdwardsY(v.paid_to.view).decompress().unwrap();
    time("decompress", &mut || {
        black_box(CompressedEdwardsY(black_box(v.paid_to.spend)).decompress().unwrap());
    });
    time("compress", &mut || {
        black_box(black_box(p).compress());
    });
    time("a*P (constant time)", &mut || {
        black_box(black_box(s) * black_box(p));
    });
    time("a*G (mul_base)", &mut || {
        black_box(EdwardsPoint::mul_base(&black_box(s)));
    });
    time("a*P + b*G (vartime)", &mut || {
        black_box(EdwardsPoint::vartime_double_scalar_mul_basepoint(&s, &p, &s));
    });
    time("a*P + b*Q (vartime)", &mut || {
        black_box(EdwardsPoint::vartime_multiscalar_mul([s, s], [p, q]));
    });
    time("torsion check", &mut || {
        assert!(black_box(p).is_torsion_free());
    });
    time("keccak 1 KB", &mut || {
        black_box(monero_oxide::primitives::keccak256(black_box(&v.kilobyte)));
    });
    time("hash to point", &mut || {
        let h: EdwardsPoint = monero_oxide::ed25519::Point::biased_hash(black_box(v.one_time_key)).into();
        black_box(h);
    });
    time("address parse", &mut || {
        black_box(Address::parse(Network::Mainnet, &v.address).unwrap());
    });
    let addr = Address::parse(Network::Mainnet, &v.address).unwrap();
    time("address decode (all checks)", &mut || {
        black_box(addr.decode().unwrap());
    });
    time("SigV2 verify", &mut || {
        v.signature.verify(&addr, &v.message).unwrap();
    });
    time("SigV2 verify (checked address)", &mut || {
        v.signature.verify_to_checked(&addr, &v.message).unwrap();
    });
    let mut tx = None;
    time("tx parse", &mut || {
        tx = Some(black_box(&v.tx).parse().unwrap());
    });
    let tx = tx.unwrap();
    time("payment proof (sender)", &mut || {
        black_box(verify_payment(&tx, &v.sent, &v.paid_to, &v.proof_message).unwrap());
    });
    time("payment proof (receiver)", &mut || {
        black_box(verify_payment(&tx, &v.received, &v.change_to, &v.proof_message).unwrap());
    });
    time("payment proof (checked address)", &mut || {
        black_box(verify_payment_to_checked(&tx, &v.sent, &v.paid_to, &v.proof_message).unwrap());
    });
    time("receiver proof (checked address)", &mut || {
        black_box(verify_payment_to_checked(&tx, &v.received, &v.change_to, &v.proof_message).unwrap());
    });
    time("key image proof", &mut || {
        v.key_image_proof.verify(&v.one_time_key, &v.key_image).unwrap();
    });
    time("inclusion proof", &mut || {
        black_box(v.inclusion.block(&v.tx_hash).unwrap());
    });

    // Whole instructions: Program::execute from the state before each, and
    // the cost of decoding and re-encoding that state.
    let steps: Vec<u8> = env::read();
    let steps: Vec<Step> = borsh::from_slice(&steps).unwrap();
    for step in steps {
        let mut program: Option<zxmr_core::Program> = None;
        time(&format!("{}: decode state ({} B)", step.name, step.program.len()), &mut || {
            program = Some(borsh::from_slice(&step.program).unwrap());
        });
        let mut program = program.unwrap();
        let ix: zxmr_core::Instruction = borsh::from_slice(&step.instruction).unwrap();
        let ctx = zxmr_core::Context { caller: step.caller, now: step.now, monero_tip: None };
        let mut ix = Some(ix);
        time(&format!("{}: execute", step.name), &mut || {
            program.execute(&ctx, ix.take().unwrap(), &zxmr_monero::sim::UncheckedPow).unwrap();
        });
        time(&format!("{}: encode state", step.name), &mut || {
            black_box(borsh::to_vec(&program).unwrap());
        });
    }
    env::commit(&out);
}

#[derive(borsh::BorshDeserialize)]
struct Step {
    name: String,
    program: Vec<u8>,
    caller: [u8; 32],
    now: u64,
    instruction: Vec<u8>,
}
