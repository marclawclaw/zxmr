# The zXMR LEZ program, against LEZ v0.4.1 and SPEL v0.8.1. See README.md.
#
#   make guest            build the guest locally (risc0 toolchain, no Docker)
#   make test             the program-side tests (state layout, ledger, wire format)
#   make idl              zxmr-idl.json, with SPEL's `spel generate-idl`
#   make smoke PAYER=..   deploy to the sequencer and drive it (needs a wallet: see README.md)
#   make program-id       the guest's ImageID
#
# LEE_WALLET_HOME_DIR names the wallet; the sequencer is the wallet's.

SHELL := /bin/bash
SPEL ?= spel
GUEST := target/riscv-guest/zxmr-methods/zxmr-guest/riscv32im-risc0-zkvm-elf/release/zxmr.bin
# Set PROGRAM to an address from an earlier deploy to reuse it.
PROGRAM ?=

.PHONY: guest test idl smoke program-id

guest:
	cargo build --release -p zxmr-methods
	@ls -l $(GUEST)

test:
	cargo test -p zxmr_program_types -p zxmr_program_core

idl:
	$(SPEL) generate-idl zxmr_program_types --message Message > zxmr-idl.json

smoke: guest
	@test -n "$(PAYER)" || { echo "PAYER=<funded public account of the wallet> is required"; exit 1; }
	cargo run --release -p zxmr-smoke -- $(GUEST) $(PAYER) $(PROGRAM)

program-id: guest
	$(SPEL) program-id $(GUEST)
