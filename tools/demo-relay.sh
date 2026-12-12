#!/usr/bin/env bash
# The demo's relayer and operator node (tools/demo-up.sh starts it): every
# INTERVAL seconds it mines a regtest block to the depositor, has
# monero_attestation_module relay the new headers to the attestation
# (Unchecked: no proof of work), so the attestation's clock and confirmations
# keep up with Monero, then runs a round of the vault operator's duties
# (tools/demo-operator.sh: key images, redemptions paid and justified) for
# each vault demo.json lists (market 1's and market 2's, whose collateral is
# LEZ's native token). One process, so the relayer and the operator, who sign
# as the same LEZ account, never send at once.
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

while true; do
  curl -fsS "$monerod/json_rpc" -H 'content-type: application/json' \
    -d "{\"jsonrpc\":\"2.0\",\"id\":\"0\",\"method\":\"generateblocks\",\"params\":{\"amount_of_blocks\":1,\"wallet_address\":\"$addr\"}}" \
    > /dev/null || echo "$(date -Is) mining failed"
  out=$("$ctl" --json --timeout 600000 call monero_attestation_module relay 50 2>&1)
  echo "$(date -Is) relay: $out"
  if [ "${OPERATOR:-1}" != 0 ]; then
    for n in $(seq 0 $((vaults - 1))); do
      "$here/demo-operator.sh" --demo "$run" "$n" 2>&1 | grep -v '^$'
    done
  fi
  sleep "$interval"
done
