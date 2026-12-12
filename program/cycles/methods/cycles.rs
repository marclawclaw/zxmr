//! Times each Monero check with the executor's cycle counter and commits
//! `(name, cycles)` pairs.
use std::hint::black_box;

use curve25519_dalek::{edwards::CompressedEdwardsY, traits::VartimeMultiscalarMul, EdwardsPoint, Scalar};
use risc0_zkvm::guest::env;
use monero_lightclient::{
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

    // Whole instructions, as each program's root runs them: load the
    // records claimed into a strict partial state (for the bridge, the
    // attestation's state it reads too), execute, and collect what changed
    // and the new head.
    let steps: Vec<u8> = env::read();
    let steps: Vec<Step> = borsh::from_slice(&steps).unwrap();
    for step in steps {
        use monero_lightclient::{attestation::Attestation, store::Partial};
        let size = |c: &[(Vec<u8>, Option<Vec<u8>>)]| c.iter().map(|(k, v)| k.len() + v.as_ref().map_or(0, Vec::len)).sum::<usize>();
        let read = step.attestation.as_ref().map_or(0, |(_, c)| c.len());
        let bytes = size(&step.claims) + step.attestation.as_ref().map_or(0, |(h, c)| h.len() + size(c));
        let label = format!("{}: load {} + {} records ({} B)", step.name, step.claims.len(), read, bytes);
        let attestation = |head: &[u8], claims: &[(Vec<u8>, Option<Vec<u8>>)]| {
            let mut a = Attestation::partial(borsh::from_slice(head).unwrap());
            for (k, v) in claims {
                a.load(k, v.as_deref()).unwrap();
            }
            a.make_strict();
            a
        };
        if step.kind == 0 {
            let mut loaded: Option<(zxmr_core::Program, Option<Attestation>)> = None;
            time(&label, &mut || {
                let head: zxmr_core::ProgramHead = borsh::from_slice(&step.head).unwrap();
                let mut p = zxmr_core::Program::partial(head);
                for (k, v) in &step.claims {
                    p.load(k, v.as_deref()).unwrap();
                }
                p.make_strict();
                let view = step.attestation.as_ref().map(|(h, c)| attestation(h, c));
                loaded = Some((p, view));
            });
            let (mut program, view) = loaded.unwrap();
            let ix: zxmr_core::Instruction = borsh::from_slice(&step.instruction).unwrap();
            let ctx = zxmr_core::Context { caller: step.caller, now: step.now };
            let mut ix = Some(ix);
            time(&format!("{}: execute", step.name), &mut || {
                program.execute(&ctx, ix.take().unwrap(), view.as_ref()).unwrap();
            });
            let mut changed = 0;
            time(&format!("{}: write back", step.name), &mut || {
                let mut changes = Vec::new();
                program.changes(&mut changes);
                changed = changes.len();
                black_box((changes, borsh::to_vec(&program.head()).unwrap()));
            });
            time(&format!("{}: {} of the records written", step.name, changed), &mut || {});
        } else {
            let mut loaded: Option<Attestation> = None;
            time(&label, &mut || loaded = Some(attestation(&step.head, &step.claims)));
            let mut att = loaded.unwrap();
            time(&format!("{}: execute", step.name), &mut || {
                if step.kind == 1 {
                    let (header, root, count): (Vec<u8>, [u8; 32], u64) = borsh::from_slice(&step.instruction).unwrap();
                    att.submit_header(&header, &root, count, step.now).unwrap();
                } else {
                    let blocks: Vec<[u8; 32]> = borsh::from_slice(&step.instruction).unwrap();
                    att.prune_fork(&blocks).unwrap();
                }
            });
            let mut changed = 0;
            time(&format!("{}: write back", step.name), &mut || {
                let mut changes = Vec::new();
                att.changes(&mut changes);
                changed = changes.len();
                black_box((changes, borsh::to_vec(&att.head()).unwrap()));
            });
            time(&format!("{}: {} of the records written", step.name, changed), &mut || {});
        }
    }
    env::commit(&out);
}
