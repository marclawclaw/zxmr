#!/usr/bin/env bash
# Helpers over a logosctl daemon, sourced by module/e2e/logosctl.sh and
# tools/demo-operator.sh. The caller sets C (logosctl), PW (the Monero
# wallets' password) and the daemon's LOGOSCTL_CONFIG_DIR and HOME.

log() { printf '\n== %s\n' "$*" >&2; }
die() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

# call <module> <method> [args...]: the method's result, a module's JSON
# string parsed, on stdout; a refusal (exit 4) or an { ok: false } reply fails.
# A module that answers "busy:" (its duties are sending a transaction and
# wait for its block) says to try again in a few seconds: so does this, for
# up to a minute, as a person would.
call() {
  local out tries=0
  while :; do
    out=$("$C" --json --timeout "${CALL_TIMEOUT:-60000}" call "$@" 2>&1) || die "call $*: $out"
    case $out in *'"error\":\"busy:'* | *'"error": "busy:'* | *'"error":"busy:'*) ;; *) break ;; esac
    tries=$((tries + 1))
    [ "$tries" -lt 12 ] || break
    sleep 5
  done
  # JSON goes through stdin: a wallet's outputs outgrow an argument.
  printf '%s' "$out" | python3 -c '
import json, sys
out = json.load(sys.stdin)
r = out.get("result", out)
if isinstance(r, str):
    try:
        r = json.loads(r)
    except ValueError:
        pass
if isinstance(r, dict) and (r.get("ok") is False or r.get("success") is False):
    sys.exit("refused: " + json.dumps(r))
print(json.dumps(r))
' || die "call $*: $(printf '%s' "$out" | cut -c1-2000)"
}

# get <json> <python expression on r>
get() { printf '%s' "$1" | python3 -c 'import json,sys; r=json.load(sys.stdin); v=eval(sys.argv[1]); print(v if isinstance(v,str) else json.dumps(v))' "$2"; }

check() { # check <what> <json> <python condition on r>
  printf '%s' "$2" | python3 -c 'import json,sys; r=json.load(sys.stdin); sys.exit(0 if eval(sys.argv[1]) else 1)' "$3" \
    || die "$1: $3 does not hold for $(printf '%s' "$2" | cut -c1-2000)"
  echo "ok: $1" >&2
}

# zxmr <method> [args...]: a zxmr_module result (`{ ok, result }` unwrapped).
# The calls that send are jobs (module/README.md, "Calls never block each
# other"): they answer at once with the job, which is followed here with
# job_status to its end, and the result is what the call returns.
ZXMR_JOB_CALLS=" submit register_vault prove_deposit register_deposit_key_image register_handover_key_image justify_spend report_spend initialize create_token feed_create feed_post forge_header send_zxmr "
zxmr() {
  local started
  started=$(CALL_TIMEOUT=${CALL_TIMEOUT:-300000} call zxmr_module "$@")
  case "$ZXMR_JOB_CALLS" in
    *" $1 "*) zxmr_job_result "$(get "$started" 'r["result"]["job"]')" ;;
    *) get "$started" 'r["result"]' ;;
  esac
}

# zxmr_job_result <job>: wait for the job to end; what it returned, or a failure with its error.
zxmr_job_result() {
  local s
  for _ in $(seq "${JOB_WAIT:-1200}"); do
    s=$(call zxmr_module job_status "$1")
    case $(get "$s" 'r["result"]["state"]') in
      done) get "$s" 'r["result"]["result"]'; return 0 ;;
      failed) die "zxmr_module job $1 (${s:0:200}) failed: $(get "$s" 'r["result"]["error"]')" ;;
    esac
    sleep 1
  done
  die "zxmr_module job $1 did not end: $s"
}

# att <method> [args...]: a monero_attestation_module result, likewise.
att() { get "$(CALL_TIMEOUT=${CALL_TIMEOUT:-300000} call monero_attestation_module "$@")" 'r["result"]'; }

# job <kind> <params json>: run a wallet module job to the end; its result.
job() {
  local j id rc s
  j=$(call phi_monero_wallet_core_module startJob "$1" "json:$2")
  id=$(get "$j" 'r["value"]["jobId"]'); rc=$(get "$j" 'r["value"]["receipt"]')
  for _ in $(seq 300); do
    s=$(call phi_monero_wallet_core_module jobStatus "$id" "$rc")
    case $(get "$s" 'r["state"]') in done) break ;; failed) die "job $1: $s" ;; esac
    sleep 1
  done
  [ "$(get "$s" 'r["state"]')" = done ] || die "job $1 did not finish: $s"
  get "$(call phi_monero_wallet_core_module jobResult "$id" "$rc")" 'r.get("value")'
}

wallet_open() { # wallet_open <name>, waiting until it has synced to the node's height
  job open_wallet "{\"name\":\"$1\",\"password\":\"$PW\",\"network\":\"regtest\"}" > /dev/null
  wallet_synced
}

wallet_synced() {
  local h st
  h=$(get "$(call monero_node_module get_info regtest)" 'r["result"]["height"]')
  for _ in $(seq 120); do
    st=$(call phi_monero_wallet_core_module status)
    if [ "$(get "$st" 'r.get("synchronized", False) and r.get("walletHeight", 0) >= '"$h")" = true ]; then
      return 0
    fi
    sleep 1
  done
  die "wallet not synced to $h: $st"
}

wallet_close() { job close_wallet '{}' > /dev/null; }

mine() { # mine <blocks> <address>, in batches the node module's request timeout allows
  local left=$1 n
  while [ "$left" -gt 0 ]; do
    n=$((left < 50 ? left : 50))
    call monero_node_module generateblocks regtest "$2" "$n" > /dev/null
    left=$((left - n))
  done
}
