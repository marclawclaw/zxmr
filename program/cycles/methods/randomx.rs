//! Times the step machine's one-step check (`monero_randomx::verified_step`)
//! on each witness the host sends, and commits `(name, cycles)` pairs. A
//! loop end decodes the cache's superscalar programs from their borsh, as
//! the attestation does from the record its cache claim stores: the time
//! counts that.
use std::io::Read;

use risc0_zkvm::guest::env;

fn main() {
    let mut bytes = Vec::new();
    env::stdin().read_to_end(&mut bytes).unwrap();
    // The programs' borsh, and (name, root before, witness, root after).
    #[allow(clippy::type_complexity)]
    let (programs, cases): (Vec<u8>, Vec<(String, [u8; 32], Vec<u8>, [u8; 32])>) =
        borsh::from_slice(&bytes).unwrap();
    let mut out: Vec<(String, u64)> = Vec::new();
    for (name, root, witness, next) in cases {
        let start = env::cycle_count();
        let r = monero_randomx::verified_step(&root, &witness, || borsh::from_slice(&programs).ok());
        let cycles = env::cycle_count() - start;
        assert_eq!(r, Ok(next), "{name}");
        out.push((name, cycles));
    }
    env::commit(&out);
}
