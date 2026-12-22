# The zXMR LEZ program (the bridge, zxmr), against LEZ v0.4.1 and SPEL v0.8.1.
# The state attestation it reads is logos-monero-attestation's: build that
# repository's guest (its program/, `make guest`) and name it ATTESTATION.
# See README.md.
#
#   make guest            build the bridge's guest locally (risc0 toolchain, no Docker)
#   make test             the program-side tests (state layout, attestation and price reads, token calls, the actors' handlers)
#   make idl              zxmr-idl.json, with SPEL's `spel generate-idl`
#   make smoke PAYER=..   deploy to the sequencer and drive it (needs a wallet: see README.md)
#   make program-id       the guest's ImageID
#
# LEE_WALLET_HOME_DIR names the wallet; the sequencer is the wallet's.

SHELL := /bin/bash
SPEL ?= spel
GUEST := target/riscv-guest/zxmr-methods/zxmr-guest/riscv32im-risc0-zkvm-elf/release/zxmr.bin
# logos-monero-attestation at v0.1.0, its guest built there with `make guest`
# in its program/.
LOGOS_MONERO_ATTESTATION ?= ../../logos-monero-attestation
ATTESTATION ?= $(LOGOS_MONERO_ATTESTATION)/program/target/riscv-guest/monero-attestation-methods/monero-attestation-guest/riscv32im-risc0-zkvm-elf/release/attestation.bin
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
	@ls -l $(GUEST)

test:
	cargo test -p zxmr_program_types -p zxmr_program_core -p zxmr_actors

idl:
	$(SPEL) generate-idl zxmr_program_types --message Message > zxmr-idl.json

smoke: guest
	@test -n "$(PAYER)" || { echo "PAYER=<funded public account of the wallet> is required"; exit 1; }
	@test -f "$(ATTESTATION)" || { echo "ATTESTATION=<logos-monero-attestation's attestation.bin> is required: build it there (program/, make guest)"; exit 1; }
	cargo run --release -p zxmr-smoke -- $(GUEST) $(ATTESTATION) $(TOKEN_BIN) $(ATA_BIN) $(PAYER) $(PROGRAMS)

program-id: guest
	$(SPEL) program-id $(GUEST)
