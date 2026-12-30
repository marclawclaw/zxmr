#!/usr/bin/env bash
# One round of an operator node's duties for one vault, through a logosctl
# daemon's zxmr_module, monero_attestation_module and wallet module, as the
# operator's node would make them:
#
#   1. deposits of the vault awaiting their key image: register it
#      (`register_deposit_key_image`, the reserve wallet's signed key image);
#   2. pending redemptions of the vault: pay each from the reserve wallet
#      (one transaction each, exactly the amount, to the redemption's
#      address), then, once the attestation places the payment with the
#      market's confirmations, justify it (`justify_spend`: OpenJustification,
#      a ClaimSpendOutput per output, RegisterChangeKeyImage for the change,
#      SettleJustification, the payment proven with the wallet's tx key).
#
# The daemon is a TEST daemon: module/e2e/logosctl.sh starts it with MONERO_WALLET_CORE_ALLOW_HOST=1 (the wallet
# engine answers create_transaction and commit_transaction to the command line only then, otherwise to
# phi_monero_wallet_backend alone), ZXMR_MODULE_ALLOW_HOST=1 (zxmr_module lets the host sign and send) and
# MONERO_ATTESTATION_ALLOW_HOST=1 (monero_attestation_module lets the host configure, stake and relay). Never
# set any of them in an app's own run.
#
# The payments made and not yet justified are kept in STATE (a JSON file), so
# a round never pays a redemption twice. A duty that fails is logged and
# tried again next round. module/e2e/logosctl.sh runs it in its redemption;
# tools/demo-relay.sh after each relay (one process, so the two never send
# from the shared LEZ account at once).
#
# Usage: tools/demo-operator.sh [--demo RUN_DIR [N]]
#   --demo RUN_DIR  everything from RUN_DIR/demo.json (tools/demo-up.sh's run);
#                   N picks the vault from its `vaults` (default 0: market 1's;
#                   1: market 2's, its collateral LEZ's native token, its
#                   reserve the wallet reserve2). A demo.json without `vaults`
#                   names one vault.
# Or the environment (module/e2e/logosctl.sh sets it):
#   C (logosctl), LOGOSCTL_CONFIG_DIR, HOME (the daemon's), PW (the wallet's
#   password), OPERATOR_VAULT, OPERATOR_RESERVE (the reserve's address),
#   OPERATOR_WALLET (its name in the wallet module, default reserve),
#   OPERATOR_STATE (default $LOGOSCTL_CONFIG_DIR/operator-state.json).
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=module/e2e/lib.sh
. "$here/../module/e2e/lib.sh"

if [ "${1:-}" = --demo ]; then
  json=${2:?run dir}/demo.json
  j() { python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))' "$json" "$1"; }
  C=$(j 'd["logosctl"]')
  LOGOSCTL_CONFIG_DIR=$(j 'd["logosctlConfigDir"]')
  HOME=$(j 'd["home"]')
  PW=$(j 'd["moneroWallets"]["password"]')
  n=${3:-0}
  if [ "$(j '"vaults" in d')" = True ]; then
    OPERATOR_VAULT=$(j "d['vaults'][$n]['vault']")
    OPERATOR_RESERVE=$(j "d['vaults'][$n]['reserve']")
    OPERATOR_WALLET=$(j "d['vaults'][$n]['wallet']")
    OPERATOR_STATE=${OPERATOR_STATE:-$2/$(j "d['vaults'][$n]['state']")}
  else
    OPERATOR_VAULT=$(j 'd["vault"]')
    OPERATOR_RESERVE=$(j 'd["moneroWallets"]["reserve"]["address"]')
    OPERATOR_STATE=${OPERATOR_STATE:-$2/operator-state.json}
  fi
  export LOGOSCTL_CONFIG_DIR HOME
fi
: "${C:?}" "${PW:?}" "${OPERATOR_VAULT:?}" "${OPERATOR_RESERVE:?}" "${LOGOSCTL_CONFIG_DIR:?}"
WALLET=${OPERATOR_WALLET:-reserve}
STATE=${OPERATOR_STATE:-$LOGOSCTL_CONFIG_DIR/operator-state.json}
[ -s "$STATE" ] || echo '{}' > "$STATE"
say() { printf '%s operator: %s\n' "$(date -Is)" "$*"; }
# why <output>: a failed duty's reason, its FAIL line if it has one.
why() {
  local l
  l=$(printf '%s\n' "$1" | grep '^FAIL: ' | tail -n 1)
  [ -n "$l" ] || l=$(printf '%s\n' "$1" | tail -n 1)
  printf '%s' "${l:0:300}"
}

# state_get <redemption> / state_set <redemption> <txid> / state_del <redemption>
state_get() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get(sys.argv[2], ""))' "$STATE" "$1"; }
state_set() { python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); d[sys.argv[2]]=sys.argv[3]; json.dump(d, open(sys.argv[1],"w"))' "$STATE" "$1" "$2"; }
state_del() { python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); d.pop(sys.argv[2], None); json.dump(d, open(sys.argv[1],"w"))' "$STATE" "$1"; }

# The reserve wallet open in the wallet module and synced.
reserve_open() {
  local st
  st=$( (call phi_monero_wallet_core_module status) 2> /dev/null) || st='{}'
  if [ "$(get "$st" 'r.get("address") or ""')" != "$OPERATOR_RESERVE" ]; then
    [ "$(get "$st" 'r.get("address") or ""')" = "" ] || wallet_close
    wallet_open "$WALLET"
  else
    wallet_synced
  fi
}

(reserve_open) || { say "the reserve wallet could not be opened"; exit 1; }
vault=$(zxmr get vault "$OPERATOR_VAULT")
market=$(get "$vault" 'r["market"]')
confirmations=$(get "$(zxmr get market "$market")" 'r["params"]["min_confirmations"]')

# 1. Key images of the vault's deposits.
deposits=$(zxmr list deposit)
for id in $(get "$deposits" "' '.join(str(d['id']) for d in r if d['vault'] == $OPERATOR_VAULT and 'AwaitingKeyImage' in d['status'])"); do
  if out=$( (zxmr register_deposit_key_image "$id" "$PW") 2>&1); then
    say "deposit $id: key image registered"
  else
    say "deposit $id: key image not registered yet: $(why "$out")"
  fi
done

# 2. Redemptions: pay, then justify.
redemptions=$(zxmr list redemption)
pending=$(get "$redemptions" "json.dumps([d for d in r if d['vault'] == $OPERATOR_VAULT and 'Pending' in d['status']])")
for id in $(get "$pending" "' '.join(str(d['id']) for d in r)"); do
  txid=$(state_get "$id")
  if [ -z "$txid" ]; then
    address=$(get "$pending" "[d for d in r if d['id'] == $id][0]['address']")
    amount=$(get "$pending" "str([d for d in r if d['id'] == $id][0]['amount'])")
    if out=$( (
      tx=$(job create_transaction "{\"address\":\"$address\",\"amount\":\"$amount\"}") || exit 1
      sent=$(job commit_transaction "{\"txHandle\":\"$(get "$tx" 'r["txHandle"]')\"}") || exit 1
      get "$sent" 'r["txids"] if isinstance(r["txids"], str) else r["txids"][0]'
    ) 2>&1); then
      txid=$(echo "$out" | tail -n 1)
      state_set "$id" "$txid"
      say "redemption $id: paid $amount to $address in $txid"
    else
      say "redemption $id: not paid yet: $(why "$out")"
    fi
    continue
  fi
  ev=$( (att evidence "$txid") 2>/dev/null) || { say "redemption $id: $txid not on the node yet"; continue; }
  placed=$(get "$ev" "(r.get('attested') or {}).get('confirmations', 0)")
  if [ "$placed" -lt "$confirmations" ]; then
    say "redemption $id: $txid has $placed of $confirmations confirmations on the attestation"
    continue
  fi
  if out=$( (zxmr justify_spend "$OPERATOR_VAULT" "$txid" "str:[{\"redemption\":$id}]" str: "$PW") 2>&1); then
    state_del "$id"
    say "redemption $id: justified ($txid)"
  else
    say "redemption $id: not justified yet: $(why "$out")"
  fi
done
