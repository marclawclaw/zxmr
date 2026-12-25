#!/usr/bin/env bash
# Adds one public LEZ account per zXMR role to a wallet, labelled with the role
# (the LEZ App shows the label as the account's name) and funded with native
# tokens from a payer, so a dogfood session starts with an account to pick for
# each role. zXMR is not told about them: it never preselects an account.
#
# Usage: tools/demo-accounts.sh WALLET_HOME PAYER_BASE58 [AMOUNT]
#   WALLET_HOME   a LEZ wallet home (wallet_config.json, storage.json), unencrypted
#   PAYER_BASE58  a funded public account of that wallet
#   AMOUNT        native tokens sent to each account, in base units (9 decimals;
#                 default 1000000000000, 1000 LGO)
# Needs the sequencer the wallet points to. WALLET (default: the demo's build)
# names the wallet binary. A role whose label already exists is skipped.
set -euo pipefail

[ $# -ge 2 ] || { sed -n 2,13p "$0" | sed 's/^# \{0,1\}//'; exit 2; }
home=$1 payer=$2 amount=${3:-1000000000000}
wallet=${WALLET:-/home/agent/zxmr-demo/build/lez-bin/bin/wallet}
export LEE_WALLET_HOME_DIR=$home LEE_WALLET_PASSWORD=

for role in Oracle Relayer Curator Operator User; do
  if "$wallet" account id "$role" > /dev/null 2>&1; then
    echo "$role: already there, skipped"
    continue
  fi
  out=$("$wallet" account new public --label "$role" 2>&1)
  id=$(printf '%s\n' "$out" | grep -o -E 'Public/[1-9A-HJ-NP-Za-km-z]{32,44}' | head -1)
  [ -n "$id" ] || { echo "$role: no account id in: $out" >&2; exit 1; }
  "$wallet" auth-transfer send --from "Public/$payer" --to "$id" --amount "$amount" > /dev/null
  echo "$role: $id, $amount sent"
done
