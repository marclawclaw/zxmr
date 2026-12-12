#!/usr/bin/env bash
# Builds what module/e2e/logosctl.sh needs for its LEZ part (ZXMR_E2E_LEZ=1),
# one piece at a time, into OUT. CI's lez-e2e workflow and tools/demo-up.sh
# both call it; each piece is skipped if its outputs are already in OUT.
#
# Usage: tools/lez-build.sh <piece> <OUT> [WORK]
#   lez          OUT/bin/{sequencer_service,wallet} (LEZ $LEZ_TAG, the sequencer
#                with --features standalone: no Bedrock) and the two configs the
#                script reads, as OUT/src/lez/... (LEZ_SRC=OUT/src)
#   zxmr         OUT/zxmr.bin and OUT/feed.bin: this repository's guests (program/, risc0 toolchain)
#   attestation  OUT/attestation.bin: logos-monero-attestation $ATTESTATION_TAG's guest
#   tokens       OUT/{token,ata}.bin: lez-programs at $LEZ_PROGRAMS_REV
#   smoke        OUT/zxmr_smoke (program/smoke)
# WORK (default OUT/.work) holds the checkouts and cargo target directories.
#
# The guests are built locally with risc0's toolchain (rzup's rust, cpp and
# cargo-risczero), not in Docker, so their image ids depend on the machine.
set -euo pipefail

LEZ_TAG=${LEZ_TAG:-v0.4.1}
# lez-programs' refactor/lez-v0.4.x, as program/Makefile names it.
LEZ_PROGRAMS_REV=${LEZ_PROGRAMS_REV:-73b901efa04129614f659b60445b2a787d6b6e6a}
ATTESTATION_TAG=${ATTESTATION_TAG:-v0.3.1}

piece=${1:?piece: lez, zxmr, attestation, tokens or smoke}
out=${2:?OUT directory}
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=${3:-$out/.work}
mkdir -p "$work"
work=$(cd "$work" && pwd)

log() { printf '== lez-build %s: %s\n' "$piece" "$*" >&2; }

# What a piece is built from: the pins, and for this repository's pieces the
# git trees they build (plus uncommitted changes there). A piece is rebuilt
# when its stamp (OUT/.<piece>.stamp) differs.
source_id() {
  local tree
  case $piece in
    lez) echo "lez $LEZ_TAG" ;;
    attestation) echo "attestation $ATTESTATION_TAG" ;;
    tokens) echo "tokens $LEZ_PROGRAMS_REV" ;;
    zxmr | smoke)
      tree=$(git -C "$root" rev-parse HEAD:program HEAD:crates 2> /dev/null | tr '\n' ' ')
      echo "$piece $ATTESTATION_TAG $tree $(git -C "$root" diff HEAD -- program crates 2> /dev/null | sha256sum | cut -c1-16)"
      ;;
  esac
}
stamp=$out/.$piece.stamp

have() {
  for f in "$@"; do [ -s "$out/$f" ] || return 1; done
  [ "$(cat "$stamp" 2> /dev/null)" = "$(source_id)" ] || { log "outdated: rebuilding"; return 1; }
  log "present in $out"
}

# clone <url> <ref> <dir>: a shallow checkout of a tag or a commit.
clone() {
  [ -d "$3/.git" ] && return 0
  git init -q "$3"
  git -C "$3" fetch -q --depth 1 "$1" "$2"
  git -C "$3" checkout -q FETCH_HEAD
}

case $piece in
  lez)
    have bin/sequencer_service bin/wallet src/lez/sequencer/service/networks/local.json \
      src/lez/wallet/configs/debug/wallet_config.json && exit 0
    src=$work/logos-execution-zone-$LEZ_TAG
    clone https://github.com/logos-blockchain/logos-execution-zone.git "refs/tags/$LEZ_TAG" "$src"
    log "cargo build (sequencer_service --features standalone, wallet)"
    (cd "$src" && cargo build --release --locked -p sequencer_service -p wallet \
      --features sequencer_service/standalone)
    mkdir -p "$out/bin" "$out/src/lez/sequencer/service/networks" "$out/src/lez/wallet/configs/debug"
    cp "$src/target/release/sequencer_service" "$src/target/release/wallet" "$out/bin/"
    strip "$out/bin/sequencer_service" "$out/bin/wallet" 2> /dev/null || true
    cp "$src/lez/sequencer/service/networks/local.json" "$out/src/lez/sequencer/service/networks/"
    cp "$src/lez/wallet/configs/debug/wallet_config.json" "$out/src/lez/wallet/configs/debug/"
    ;;
  zxmr)
    have zxmr.bin feed.bin && exit 0
    log "cargo build -p zxmr-methods"
    (cd "$root/program" && CARGO_TARGET_DIR=$work/target-program RUSTFLAGS="" \
      cargo build --release --locked -p zxmr-methods)
    g=$work/target-program/riscv-guest/zxmr-methods/zxmr-guest/riscv32im-risc0-zkvm-elf/release
    cp "$g/zxmr.bin" "$g/feed.bin" "$out/"
    ;;
  attestation)
    have attestation.bin && exit 0
    src=$work/logos-monero-attestation-$ATTESTATION_TAG
    clone https://github.com/marclawclaw/logos-monero-attestation.git "refs/tags/$ATTESTATION_TAG" "$src"
    log "cargo build -p monero-attestation-methods"
    (cd "$src/program" && RUSTFLAGS="" cargo build --release --locked -p monero-attestation-methods)
    cp "$src/program/target/riscv-guest/monero-attestation-methods/monero-attestation-guest/riscv32im-risc0-zkvm-elf/release/attestation.bin" "$out/"
    ;;
  tokens)
    have token.bin ata.bin && exit 0
    src=$work/lez-programs-$LEZ_PROGRAMS_REV
    clone https://github.com/logos-blockchain/lez-programs.git "$LEZ_PROGRAMS_REV" "$src"
    log "cargo build -p token-methods -p ata-methods"
    (cd "$src" && RUSTFLAGS="" cargo build --release --locked -p token-methods -p ata-methods)
    g=$src/target/riscv-guest
    cp "$g/token-methods/token-guest/riscv32im-risc0-zkvm-elf/release/token.bin" \
      "$g/ata-methods/ata-guest/riscv32im-risc0-zkvm-elf/release/ata.bin" "$out/"
    ;;
  smoke)
    have zxmr_smoke && exit 0
    log "cargo build -p zxmr-smoke"
    (cd "$root/program" && CARGO_TARGET_DIR=$work/target-program RISC0_SKIP_BUILD=1 \
      cargo build --release --locked -p zxmr-smoke)
    cp "$work/target-program/release/zxmr_smoke" "$out/"
    strip "$out/zxmr_smoke" 2> /dev/null || true
    ;;
  *)
    echo "unknown piece: $piece" >&2
    exit 2
    ;;
esac
source_id > "$stamp"
log "built into $out"
