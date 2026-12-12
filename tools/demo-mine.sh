#!/usr/bin/env bash
# Mines N regtest blocks on the demo's monerod (tools/demo-up.sh), so a
# payment's confirmations advance; the relayer (tools/demo-relay.sh) relays
# them to the attestation within its interval.
#
# Usage: tools/demo-mine.sh [--dir DIR] [N] [ADDRESS]
#   N        blocks (default 10)
#   ADDRESS  the coinbase's recipient (default the depositor wallet)
set -euo pipefail

dir=${TMPDIR:-/tmp}/zxmr-demo
[ "${1:-}" = --dir ] && { dir=$2; shift 2; }
n=${1:-10}
json=$dir/run/demo.json
[ -f "$json" ] || { echo "no demo in $dir (tools/demo-up.sh)" >&2; exit 1; }
monerod=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["monerod"])' "$json")
addr=${2:-$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["moneroWallets"]["depositor"]["address"])' "$json")}
curl -fsS "$monerod/json_rpc" -H 'content-type: application/json' \
  -d "{\"jsonrpc\":\"2.0\",\"id\":\"0\",\"method\":\"generateblocks\",\"params\":{\"amount_of_blocks\":$n,\"wallet_address\":\"$addr\"}}" \
  | python3 -c 'import json,sys; r=json.load(sys.stdin)["result"]; print("mined %d, height %d" % (len(r["blocks"]), r["height"]))'
