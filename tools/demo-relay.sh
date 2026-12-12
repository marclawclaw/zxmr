#!/usr/bin/env bash
# The demo's Monero miner and operator node (tools/demo-up.sh starts it):
# every INTERVAL seconds it mines a regtest block to the depositor, then runs
# a round of the vault operator's duties (tools/demo-operator.sh: key images,
# redemptions paid and justified) for each vault demo.json lists (market 1's
# and market 2's, whose collateral is LEZ's native token).
#
# Relaying: on a FraudProof attestation (the demo's), the daemon's
# monero_attestation_module relays on its own (`autoRelay`, every 20 s: it
# claims new headers with ClaimHeaders and finalizes them with FinalizeAll
# once their challenge window has run), so this loop only mines. On an
# Unchecked one (a test attestation) it calls `relay` here, before the
# operator's rounds, so the two, who sign as the same LEZ account, never send
# at once.
#
# Usage: tools/demo-relay.sh <run dir> [INTERVAL]
#   OPERATOR=0  relay only
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)

run=${1:?run dir}
interval=${2:-20}
j() { python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))' "$run/demo.json" "$1"; }
monerod=$(j 'd["monerod"]')
addr=$(j 'd["moneroWallets"]["depositor"]["address"]')
ctl=$(j 'd["logosctl"]')
export LOGOSCTL_CONFIG_DIR HOME
LOGOSCTL_CONFIG_DIR=$(j 'd["logosctlConfigDir"]')
HOME=$(j 'd["home"]')
vaults=$(j 'len(d.get("vaults", [None]))')
pow=$(j 'd.get("pow", "Unchecked")')

while true; do
  curl -fsS "$monerod/json_rpc" -H 'content-type: application/json' \
    -d "{\"jsonrpc\":\"2.0\",\"id\":\"0\",\"method\":\"generateblocks\",\"params\":{\"amount_of_blocks\":1,\"wallet_address\":\"$addr\"}}" \
    > /dev/null || echo "$(date -Is) mining failed"
  if [ "$pow" = Unchecked ]; then
    out=$("$ctl" --json --timeout 600000 call monero_attestation_module relay 50 2>&1)
    echo "$(date -Is) relay: $out"
  fi
  if [ "${OPERATOR:-1}" != 0 ]; then
    for n in $(seq 0 $((vaults - 1))); do
      "$here/demo-operator.sh" --demo "$run" "$n" 2>&1 | grep -v '^$'
    done
  fi
  sleep "$interval"
done
