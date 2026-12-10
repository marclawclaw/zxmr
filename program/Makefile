# The zXMR LEZ programs, against LEZ v0.4.1 and SPEL v0.8.1: the bridge
# (zxmr) and the state attestation it reads (attestation). See README.md.
#
#   make guest            build both guests locally (risc0 toolchain, no Docker)
#   make test             the program-side tests (state layout, attestation reads, token calls, wire format)
#   make idl              zxmr-idl.json and attestation-idl.json, with SPEL's `spel generate-idl`
#   make smoke PAYER=..   deploy to the sequencer and drive it (needs a wallet: see README.md)
#   make program-id       the guests' ImageIDs
#
# LEE_WALLET_HOME_DIR names the wallet; the sequencer is the wallet's.

SHELL := /bin/bash
SPEL ?= spel
GUEST := target/riscv-guest/zxmr-methods/zxmr-guest/riscv32im-risc0-zkvm-elf/release/zxmr.bin
ATTESTATION := target/riscv-guest/zxmr-methods/zxmr-guest/riscv32im-risc0-zkvm-elf/release/attestation.bin
# The token and ATA guests: lez-programs at 73b901e (refactor/lez-v0.4.x),
# built there with `cargo build --release -p token-methods -p ata-methods`.
LEZ_PROGRAMS ?= ../../lez-programs
TOKEN_BIN ?= $(LEZ_PROGRAMS)/target/riscv-guest/token-methods/token-guest/riscv32im-risc0-zkvm-elf/release/token.bin
ATA_BIN ?= $(LEZ_PROGRAMS)/target/riscv-guest/ata-methods/ata-guest/riscv32im-risc0-zkvm-elf/release/ata.bin
# Set PROGRAMS to "<zxmr> <attestation> <token> <ata>" from an earlier deploy
# to reuse them ("- - <token> <ata>" for fresh zxmr and attestation programs).
PROGRAMS ?=

.PHONY: guest test idl smoke program-id

guest:
	cargo build --release -p zxmr-methods
	@ls -l $(GUEST) $(ATTESTATION)

test:
	cargo test -p zxmr_attestation_types -p zxmr_program_types -p zxmr_program_core

idl:
	$(SPEL) generate-idl zxmr_program_types --message Message > zxmr-idl.json
	$(SPEL) generate-idl zxmr_attestation_types --message AttestationMessage > attestation-idl.json

smoke: guest
	@test -n "$(PAYER)" || { echo "PAYER=<funded public account of the wallet> is required"; exit 1; }
	cargo run --release -p zxmr-smoke -- $(GUEST) $(ATTESTATION) $(TOKEN_BIN) $(ATA_BIN) $(PAYER) $(PROGRAMS)

program-id: guest
	$(SPEL) program-id $(GUEST)
	$(SPEL) program-id $(ATTESTATION)
