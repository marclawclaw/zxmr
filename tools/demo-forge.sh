#!/usr/bin/env bash
# One false header claim on the demo's FraudProof attestation, for a watcher
# to find and a person to challenge.
#
#   tools/demo-forge.sh [--dir DIR]       (the demo's, default ${TMPDIR:-/tmp}/zxmr-demo)
#
# A new LEZ account, the forger, funded by the demo's payer, stakes as a
# relayer and claims a sibling of the attestation's next block: the node's
# block with its nonce changed, with a RandomX hash of zero (`zxmr_smoke
# forge`, as logos-monero-attestation's `attestation_smoke duties` forges
# its claims). It meets the difficulty but is not the block's hash, so any
# watcher (`autoWatch`) lists the claim in `suspicious_headers` as
# `invalid_pow`, and the Relay page offers Challenge on it. Challenge within
# the attestation's challenge window (the claim's `windowEndsAt`): the
# forger never answers, so the challenger wins by timeout one response
# window later and takes its bond back with half the forger's stake.
#
# The app does the same from Relay · Headers, "Try the protocol" > "Push a
# false header" (zxmr_module's `forge_header`, module/rust-lib/src/forge.rs),
# which is refused, and not shown at all, on mainnet.
#
# module/e2e/logosctl.sh runs it with the environment instead of --dir: C,
# LOGOSCTL_CONFIG_DIR, HOME (the relayer's daemon), SMOKE (zxmr_smoke),
# LEE_WALLET_HOME_DIR (a wallet holding the payer), PAYER and ATTESTATION
# (hex). It prints `forge: {...}` (zxmr_smoke's) last.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=module/e2e/lib.sh
. "$here/../module/e2e/lib.sh"

dir=
while [ $# -gt 0 ]; do
  case $1 in
    --dir) dir=$2; shift 2 ;;
    -h | --help) sed -n '2,25p' "$0"; exit 0 ;;
    *) die "unknown argument $1" ;;
  esac
done
if [ -z "${SMOKE:-}" ] || [ -n "$dir" ]; then
  dir=${dir:-${TMPDIR:-/tmp}/zxmr-demo}
  demo=$dir/run/demo.json
  [ -f "$demo" ] || die "no $demo: is the demo up (tools/demo-up.sh)?"
  eval "$(python3 - "$demo" << 'EOF'
import json, shlex, sys
d = json.load(open(sys.argv[1]))
if d.get("pow") != "FraudProof":
    sys.exit("echo 'FAIL: the demo attestation is not FraudProof: nothing to challenge' >&2; exit 1")
for k, v in {
    "C": d["logosctl"], "LOGOSCTL_CONFIG_DIR": d["logosctlConfigDir"], "HOME": d["home"],
    "SMOKE": d["smoke"], "LEE_WALLET_HOME_DIR": d["lezWallet"]["home"],
    "PAYER": d["account"], "ATTESTATION": d["programs"]["attestation"],
}.items():
    print(f"export {k}={shlex.quote(v)}")
EOF
)"
fi
: "${C:?}" "${SMOKE:?}" "${LEE_WALLET_HOME_DIR:?}" "${PAYER:?}" "${ATTESTATION:?}"

# The attestation's final tip T: the forged block is a sibling of the node's
# block T+1, so the node must have one.
# A read may time out while the relayer's worker holds lez_core: retry.
retry() { local i; for i in 1 2 3 4 5 6; do (set +e; "$@" 2> /dev/null) && return 0; sleep 5; done; "$@"; }
tip=$(get "$(retry att attestation str:)" 'r["chain"]["tip"]["height"]')
top=$(get "$(call monero_node_module get_info regtest)" 'r["result"]["height"] - 1')
[ "$top" -gt "$tip" ] || die "the node has no block above the attestation's tip $tip yet: mine one (tools/demo-mine.sh 1)"
h=$((tip + 1))
block=$(retry att block "$h")
# The block's RandomX seed: Monero's seed height (epochs of 2048, lag 64).
seed_h=$(python3 -c 'h=int(__import__("sys").argv[1]); print(0 if h <= 2048 + 64 else (h - 64 - 1) & ~2047)' "$h")
seed=$(get "$(retry att block "$seed_h")" 'r["hash"]')

# A copy of the wallet: the forger's account goes there, and the daemon's
# lez_core keeps the original open.
wallet=$(mktemp -d "${TMPDIR:-/tmp}/zxmr-forge.XXXXXX")
trap 'rm -rf "$wallet"' EXIT
cp -a "$LEE_WALLET_HOME_DIR/." "$wallet/"
log "zxmr_smoke forge: a false claim of a sibling of block $h (the attestation's tip is $tip)"
out=$(LEE_WALLET_HOME_DIR=$wallet LEE_WALLET_PASSWORD='' timeout 900 "$SMOKE" forge "$ATTESTATION" "$PAYER" \
  "$(get "$block" 'r["header"]')" "$(get "$block" 'r["txRoot"]')" "$(get "$block" 'len(r["txHashes"])')" "$seed" 2>&1) \
  || die "zxmr_smoke forge: $(printf '%s' "$out" | tail -n 20)"
printf '%s\n' "$out" | grep -v '^forge: ' >&2 || true
printf '%s\n' "$out" | grep '^forge: '
