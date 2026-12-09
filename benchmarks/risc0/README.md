# zXMR verifier cycle benchmark

This is a standalone RISC Zero application for measuring the existing
`zxmr-monero` verifier code in the zkVM executor. It is intentionally kept out
of the root Cargo workspace so the library's normal test and `no_std` CI jobs do
not need the RISC Zero toolchain.

## Install the toolchain

Install Rust 1.88 or newer with `rustup`, then install RISC Zero's tooling. Keep `r0vm` and
`risc0-zkvm` on the same release; this benchmark pins `risc0-zkvm` 3.1.0.

```sh
curl -L https://risczero.com/install | bash
rzup install cargo-risczero 3.1.0
rzup install r0vm 3.1.0
rzup install rust 1.88.0
```

## Run

From this directory, execute the guest in development mode. Dev mode runs the
zkVM executor and collects cycle statistics without generating a cryptographic
proof, which is the intended way to profile guest execution.

```sh
RISC0_PROVER=ipc RISC0_DEV_MODE=1 RUST_LOG=info cargo run --release -p zxmr-risc0-bench-host
```

The host builds deterministic, valid synthetic Monero fixtures, checks them
with the native library first, and sends them to the guest. The guest measures
the following operations with `risc0_zkvm::guest::env::cycle_count()`:

* parsing a pruned Monero transaction (`TxEvidence::parse`);
* checking a message-bound output payment proof (`verify_payment`);
* checking a wallet2-compatible key image proof (`KeyImageProof::verify`);
* checking a transaction's Merkle inclusion and main-chain membership
  (`ChainView::verify_inclusion`).

Checkpoint construction is reported separately because the benchmark treats
the authenticated chain view as already available to the verifier. Total guest
and user cycles, segment count, transaction output count and Merkle branch
depth are also printed.

## Test fixtures without building the guest

The host-side test checks transaction parsing, both wallet proofs, checkpoint
construction and main-chain inclusion without invoking `r0vm` or building the
RISC Zero guest toolchain:

```sh
RISC0_SKIP_BUILD=1 cargo test -p zxmr-risc0-bench-host
```

## Compare input sizes

Set the number of outputs in the synthetic transaction and the number of leaves
in the synthetic block. The transaction output count is limited to 1–128 and
the block transaction count to 2–4096.

```sh
for outputs in 1 4 16 32; do
  for transactions in 16 256 1024; do
    ZXMR_BENCH_OUTPUTS="$outputs" \
      ZXMR_BENCH_BLOCK_TRANSACTIONS="$transactions" \
      RISC0_DEV_MODE=1 cargo run --release -p zxmr-risc0-bench-host
  done
done
```

## Scope and limitations

The transaction and wallet proofs are generated with the same `zxmr-monero`
simulation helpers used by the crate's tests. The checkpoint and block/Merkle
data are deterministic synthetic fixtures built by the host. They are not real
mainnet transactions or a production checkpoint. These measurements cover the
guest verification functions and their input-dependent work, not RandomX
proof-of-work, proof generation time, the future LEZ account ABI, or native
node-side header verification. Run the same workload on the target RISC Zero
toolchain and hardware when comparing changes. Cycle counts can change with
compiler, toolchain, and zkVM versions.
