//! The RandomX step machine's one-step check (`monero_randomx::verified_step`)
//! in the RISC Zero executor: for each kind of step, witnesses taken from a
//! real cache and a real hash (the costliest cases of each kind, and samples
//! across the run), their cycles and their size. A loop end's programs come
//! from outside its witness, as the attestation's cache claim stores them.
//!
//! `cargo run --release -p zxmr-cycles --bin randomx`
use std::{collections::BTreeMap, sync::Arc, time::Instant};

use monero_randomx::{
    machine::ARGON_STEPS,
    prover::{Run, SealedCache},
    vm::{Kind, OPCODES},
    StepKind,
};
use risc0_zkvm::{default_executor, ExecutorEnv};
use zxmr_cycles_methods::CYCLES_RANDOMX_ELF;

/// The cap on a transaction's execution gas (cycles), LEZ v0.4.1
/// `lez/programs/fee/core/src/market.rs` `MAX_GAS_EXEC`.
const CYCLE_CAP: u64 = 10_000_000;
/// The largest transaction at LEZ v0.4.1's defaults: a block's storage gas,
/// its bytes (`MAX_GAS_STOR`, `market.rs`), is at most 1,000,000; the
/// transaction size cap is `max_block_size - BLOCK_OVERHEAD` = 1 MiB - 2 KiB
/// (`lez/system_accounts/src/lib.rs` `DEFAULT_MAX_BLOCK_SIZE`,
/// `lez/sequencer/core/src/config.rs` `BLOCK_OVERHEAD`).
const BYTE_CAP: u64 = 1_000_000;

struct Case {
    group: String,
    root: [u8; 32],
    witness: Vec<u8>,
    next: [u8; 32],
}

/// The witness of the step from the cursor, filed under `group`.
fn take(run: &mut Run, group: impl Into<String>) -> Case {
    let root = run.root();
    let witness = run.step_witness();
    let next = run.root();
    Case { group: group.into(), root, witness, next }
}

fn instruction_name(k: Kind) -> &'static str {
    match k {
        Kind::IaddRs => "IADD_RS",
        Kind::IaddM => "IADD_M",
        Kind::IsubR => "ISUB_R",
        Kind::IsubM => "ISUB_M",
        Kind::ImulR => "IMUL_R",
        Kind::ImulM => "IMUL_M",
        Kind::ImulhR => "IMULH_R",
        Kind::ImulhM => "IMULH_M",
        Kind::IsmulhR => "ISMULH_R",
        Kind::IsmulhM => "ISMULH_M",
        Kind::ImulRcp => "IMUL_RCP",
        Kind::InegR => "INEG_R",
        Kind::IxorR => "IXOR_R",
        Kind::IxorM => "IXOR_M",
        Kind::IrorR => "IROR_R",
        Kind::IrolR => "IROL_R",
        Kind::IswapR => "ISWAP_R",
        Kind::FswapR => "FSWAP_R",
        Kind::FaddR => "FADD_R",
        Kind::FaddM => "FADD_M",
        Kind::FsubR => "FSUB_R",
        Kind::FsubM => "FSUB_M",
        Kind::FscalR => "FSCAL_R",
        Kind::FmulR => "FMUL_R",
        Kind::FdivM => "FDIV_M",
        Kind::FsqrtR => "FSQRT_R",
        Kind::Cbranch => "CBRANCH",
        Kind::Cfround => "CFROUND",
        Kind::Istore => "ISTORE",
        Kind::Nop => "NOP",
    }
}

const ROUNDING: [&str; 4] = ["nearest", "down", "up", "zero"];

/// Witnesses of the cache part: blocks 0 and 1 (from `H0`), pass-0 blocks
/// (two blocks read), blocks of passes 1 and 2 (three blocks read), every
/// superscalar program, the halted state. Returns the sealed cache too.
fn cache_cases(key: &[u8], out: &mut Vec<Case>) -> (Arc<SealedCache>, u64) {
    let mut run = Run::cache(key).unwrap();
    let a = u64::from(ARGON_STEPS);
    let third = a / 3;
    let samples: Vec<u64> =
        [0, 1, 2, 3, 1000, 100_000, third - 1, third, third + 1, 400_000, 2 * third, 700_000, a - 1]
            .into_iter()
            .chain(a..=a + 8)
            .collect();
    for s in samples {
        run.seek(s);
        let group = match run.state().kind() {
            StepKind::ArgonBlock if s < 2 => "Argon2d block 0 or 1 (from H0)".into(),
            StepKind::ArgonBlock if s < third => "Argon2d block, pass 0 (32 lines read)".into(),
            StepKind::ArgonBlock => "Argon2d block, passes 1-2 (48 lines read)".into(),
            StepKind::Superscalar => "SuperscalarHash program generation".into(),
            k => format!("{k:?} (cache part)"),
        };
        out.push(take(&mut run, group));
    }
    let steps = run.step_index() - 1;
    (Arc::new(run.into_sealed().unwrap()), steps)
}

/// Witnesses of the hash part: every step that is not a VM instruction in
/// the first program and a sample of the others, and the first occurrences
/// of each instruction type (FDIV_M and FSQRT_R in each rounding mode,
/// CBRANCH taken and not), plus samples across the run.
fn hash_cases(cache: Arc<SealedCache>, input: &[u8], out: &mut Vec<Case>) -> u64 {
    let mut run = Run::hash(cache, input);
    let mut taken: BTreeMap<String, u32> = BTreeMap::new();
    let mut n = 0u64;
    while !run.state().is_halted() {
        let s = run.state();
        let kind = s.kind();
        let (group, quota) = match kind {
            StepKind::Instruction => {
                let k = OPCODES[s.program.instructions[s.ip as usize].opcode as usize];
                let name = instruction_name(k);
                match k {
                    Kind::FdivM | Kind::FsqrtR | Kind::FaddR | Kind::FmulR => {
                        (format!("{name} (rounding {})", ROUNDING[s.fprc as usize]), 12)
                    }
                    Kind::Cbranch => (name.to_string(), 300),
                    _ => (name.to_string(), 12),
                }
            }
            StepKind::HashInput => ("Hash512 of the input".into(), 1),
            StepKind::FillScratchpad => ("Fill chunk (AesGenerator1R, 256 lines written)".into(), 4),
            StepKind::GenerateProgram => ("VM program generation (AesGenerator4R)".into(), 8),
            StepKind::LoopStart => ("Loop start (2 lines read)".into(), 24),
            StepKind::LoopEnd => ("Loop end (dataset item: 8 cache lines, 2 written)".into(), 24),
            StepKind::ProgramEnd => ("Hash512 between programs".into(), 7),
            StepKind::HashScratchpad => ("Hash chunk (AesHash1R, 256 lines read)".into(), 4),
            StepKind::Finalize => ("Finalize (AesHash1R rounds, Hash256)".into(), 1),
            k => (format!("{k:?}"), 1),
        };
        let count = taken.entry(group.clone()).or_default();
        // Besides the first ones, one step in 200,000 (any kind).
        if *count < quota || n.is_multiple_of(200_000) {
            *count += 1;
            let ip = run.state().ip;
            let mut case = take(&mut run, group);
            if case.group == "CBRANCH" {
                let jumped = run.state().ip != ip + 1;
                case.group = format!("CBRANCH ({})", if jumped { "taken" } else { "not taken" });
            }
            out.push(case);
        } else {
            run.advance();
        }
        n += 1;
    }
    let steps = run.step_index();
    out.push(take(&mut run, "Halted (hash part)"));
    steps
}

fn main() {
    let t = Instant::now();
    let mut cases = Vec::new();
    let (sealed, cache_steps) = cache_cases(b"zXMR cycles key", &mut cases);
    let programs = borsh::to_vec(&sealed.programs).unwrap();
    let hash_steps = hash_cases(sealed, &[0x5a; 76], &mut cases);
    println!(
        "{} witnesses from a cache ({cache_steps} steps) and a hash ({hash_steps} steps) in {:.1?}",
        cases.len(),
        t.elapsed()
    );

    let input: Vec<(String, [u8; 32], Vec<u8>, [u8; 32])> =
        cases.iter().map(|c| (c.group.clone(), c.root, c.witness.clone(), c.next)).collect();
    let bytes = borsh::to_vec(&(programs, input)).unwrap();
    let env = ExecutorEnv::builder().write_slice(&bytes).build().unwrap();
    let t = Instant::now();
    let info = default_executor().execute(env, CYCLES_RANDOMX_ELF).unwrap();
    let cycles: Vec<(String, u64)> = info.journal.decode().unwrap();
    println!("executed {} cycles in {:.1?}", info.cycles(), t.elapsed());

    // Per group: samples, most cycles, most witness bytes.
    let mut table: BTreeMap<String, (u32, u64, u64, usize)> = BTreeMap::new();
    for (i, (c, (name, cy))) in cases.iter().zip(&cycles).enumerate() {
        assert_eq!(&c.group, name);
        let e = table.entry(name.clone()).or_insert((0, 0, 0, i));
        e.0 += 1;
        e.1 = e.1.max(*cy);
        e.2 = e.2.max(c.witness.len() as u64);
    }
    let mut rows: Vec<_> = table.into_iter().collect();
    rows.sort_by_key(|(_, v)| v.3);
    println!("| Step | Samples | Most cycles | Of the cap | Most witness bytes | Of the cap |");
    println!("| --- | ---: | ---: | ---: | ---: | ---: |");
    for (name, (n, cy, by, _)) in rows {
        println!(
            "| {name} | {n} | {cy} | {:.1}% | {by} | {:.1}% |",
            100.0 * cy as f64 / CYCLE_CAP as f64,
            100.0 * by as f64 / BYTE_CAP as f64
        );
    }
}
