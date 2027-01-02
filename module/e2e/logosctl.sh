#!/usr/bin/env bash
# zxmr_module end to end inside a real Logos core: every step is a `logosctl`
# call into a daemon that loads zxmr_module with monero_attestation_module
# (logos-monero-attestation v0.3.7; it brings monero_node_module and
# tor_module), phi_monero_wallet_core_module (marclawclaw's fork) and lez_core,
# against a regtest monerod and, with ZXMR_E2E_LEZ=1, a local LEZ v0.4.1
# sequencer.
#
# The Monero part (always):
#   the node module dials regtest monerod; the wallet module creates a
#   reserve wallet (view key, spend-key signature) and a depositor wallet,
#   mines to it and pays the reserve; monero_attestation_module reads a
#   light-client checkpoint and the payment's evidence through the node
#   module; the reserve wallet sees the output (received outputs, signed key
#   images).
# The LEZ part (ZXMR_E2E_LEZ=1):
#   `zxmr_smoke setup` deploys the bridge, attestation (logos-monero-attestation's
#   guest), token, ATA and price-feed programs, initializes the attestation from
#   monero_attestation_module's checkpoint and the bridge (what the modules
#   cannot send); then zxmr_module creates the payer's price feeds (XMR in
#   the token, XMR in LGO: the testnet's manual feed), opens market 1 on it
#   naming them, approves an operator, posts the prices to the feeds,
#   registers a vault (the reserve wallet signs) and
#   requests a deposit; monero_attestation_module relays the headers and
#   places the payment; zxmr_module proves the payment (its evidence from
#   monero_attestation_module, the depositor wallet's transaction key) and
#   registers its key image (the reserve wallet's signed key image): zXMR is
#   minted. Market 2 runs beside it with LEZ's native token as its only
#   collateral (the setup's second OpenMarket): its stake, a second vault's
#   collateral (a second reserve wallet, reserve2) and the deposit's bond are
#   the payer's native balance, locked in the market's native escrow; the
#   bond comes back when the payment is proven. The attestation verifies
#   proofs of work optimistically, by fraud proofs (`FraudProof`, a devnet's
#   windows of minutes): monero_attestation_module stakes the payer as a
#   relayer and relays on its own (`autoRelay`: ClaimHeaders, then FinalizeAll
#   once a claim's challenge window has run), so a payment is proven once the
#   headers it needs are final. Then it lists the records
#   (`records`, `list`) and reads the tokens, the depositor's balances
#   (`token`) and each market's collateral escrow (`collateral`, the native
#   one through lez_core's balance). Then a redemption: the depositor
#   asks for 0.5 XMR to the depositor wallet (`request_redemption`: 0.5 zXMR
#   burned), and a round of tools/demo-operator.sh, the operator's node, pays
#   it from the reserve wallet; once relayed with the market's confirmations,
#   the next round justifies the spend (`justify_spend`: OpenJustification,
#   ClaimSpendOutput for the payment and the change, RegisterChangeKeyImage,
#   SettleJustification); the redemption is Paid and the depositor wallet
#   holds the output. Market 2's redemption is paid and justified the same
#   way from reserve2; then its operator withdraws native collateral, paid
#   back from the escrow. With RISC0_DEV_MODE=1 a private account is then sent
#   0.1 zXMR and redeems it. Then a dispute: a watcher, a second daemon with an
#   account of its own (`autoWatch`), and `zxmr_smoke forge`, one false header
#   claim by a staked forger; the watcher lists it in `suspicious_headers`, is
#   told to challenge it (as a person would, with the app's Challenge button),
#   and wins it once the forger lets its response window run out.
#   ZXMR_E2E_POW=unchecked initializes the attestation `Unchecked` instead
#   (headers taken as relayed, with `relay`; no watcher, no dispute).
#
# Inputs (environment). The modules come one of two ways:
#   MODULES     a modules tree (`nix build ./module#e2e`: zxmr_module and its dependencies,
#               monero_attestation_module included, all built from source), handed to the
#               daemon as a modules directory; or
#   PACKAGES    installed with `logosctl install`, as CI does: CATALOG_PACKAGES (default
#               monero_node_module, which brings tor_module) from the official catalogue;
#               then CATALOG_DOWNLOADS, `catalog:name:version` entries fetched with `package
#               download` from a repository in CATALOGS (logos-repo.json URLs) and installed
#               (`install` does not pick a catalogue, and the official one has its own
#               lez_core and phi_monero_wallet_core_module); then the .lgx files in PACKAGES;
#               then ATTESTATION_LGX (monero_attestation_module, built with
#               `nix build "$ATTESTATION_MODULE#lgx-portable"` if unset, ATTESTATION_MODULE
#               defaulting to github:marclawclaw/logos-monero-attestation/v0.3.7?dir=module);
#               then ZXMR_LGX (built with `nix build ./module#lgx-portable` if unset).
#               CI: CATALOGS=https://raw.githubusercontent.com/marclawclaw/logos-modules/main/logos-repo.json
#               CATALOG_DOWNLOADS="marclawclaw-modules:phi_monero_wallet_core_module:0.3.0
#               marclawclaw-modules:lez_core:0.8.1" PACKAGES=
#   With neither MODULES nor PACKAGES set, `nix build ./module#e2e` provides MODULES.
#   LOGOSCTL    a portable logosctl (the 0.4.0 release is fetched and checked if unset)
#   monerod on PATH (tools/install-monero.sh)
#   For ZXMR_E2E_LEZ=1: SEQUENCER (sequencer_service, built with --features standalone),
#   LEZ_WALLET (LEZ's `wallet` CLI), LEZ_SRC (a logos-execution-zone v0.4.1 checkout, for its
#   configs), SMOKE (program's zxmr_smoke), ZXMR_BIN, ATTESTATION_BIN (logos-monero-attestation
#   v0.1.0's guest: program/README.md), TOKEN_BIN, ATA_BIN.
#   ZXMR_E2E_KEEP=1 keeps the work directory.
#   ZXMR_E2E_DIR    the work directory (default a new temporary one).
#   ZXMR_E2E_DEMO=1 leaves everything running once the checks pass (tools/demo-up.sh):
#                   monerod and the sequencer detached (PIDs in <dir>/*.pid), the daemon,
#                   and <dir>/demo.json saying what is where. tools/demo-down.sh stops them.
#   MONEROD_PORT, SEQ_PORT  fixed ports (default free ones).
#   ZXMR_E2E_POW    fraudproof (default) or unchecked: the attestation's mode.
#   ZXMR_E2E_BARE=1 with ZXMR_E2E_DEMO=1 (tools/demo-up.sh --bare): stop once the
#                   programs are deployed and the attestation initialized, the
#                   modules configured but not relaying; mine to the reserve
#                   wallet too; write demo.json. No market, vault or deposit.
#   CHALLENGE_WINDOW_MS, RESPONSE_WINDOW_MS  the FraudProof attestation's windows
#                   (default 300000 and 60000, `zxmr_smoke setup`'s: docs/timing.md's regtest column).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
# log, die, call, get, check, zxmr, att, job, wallet_open/_synced/_close, mine.
# shellcheck source=module/e2e/lib.sh
. "$here/lib.sh"
root=$(cd "$here/../.." && pwd)
if [ -n "${ZXMR_E2E_DIR:-}" ]; then
  mkdir -p "$ZXMR_E2E_DIR"
  work=$(cd "$ZXMR_E2E_DIR" && pwd)
else
  work=$(mktemp -d "${TMPDIR:-/tmp}/zxmr-e2e.XXXXXX")
fi
LEZ=${ZXMR_E2E_LEZ:-0}
DEMO=${ZXMR_E2E_DEMO:-0}
POW=${ZXMR_E2E_POW:-fraudproof}
BARE=${ZXMR_E2E_BARE:-0}
case "$POW" in fraudproof | unchecked) ;; *) die "ZXMR_E2E_POW: fraudproof or unchecked" ;; esac
PW=pw
pids=()


cleanup() {
  status=$?
  if [ "$DEMO" = 1 ] && [ "$status" -eq 0 ]; then
    echo "left running; stop with tools/demo-down.sh $work" >&2
    return
  fi
  if [ -n "${C:-}" ]; then
    "$C" daemon stop > /dev/null 2>&1 || true
    if [ -d "$work/watcher/session" ]; then
      LOGOSCTL_CONFIG_DIR=$work/watcher/session HOME=$work/watcher/home "$C" daemon stop > /dev/null 2>&1 || true
    fi
  fi
  for p in "${pids[@]}"; do kill "$p" 2> /dev/null || true; done
  wait 2> /dev/null || true
  if [ "$status" -ne 0 ]; then
    echo "--- daemon log (tail)" >&2
    tail -n 80 "$work/session/logs/daemon.log" 2> /dev/null >&2 || true
  fi
  if [ "${ZXMR_E2E_KEEP:-0}" = 1 ] || [ "$status" -ne 0 ]; then
    echo "work directory kept: $work" >&2
  else
    rm -rf "$work"
  fi
}
trap cleanup EXIT
trap 'exit 143' TERM INT

# spawn <name> <command...>: in the background, logging to $work/<name>.log, its
# PID in $work/<name>.pid; with ZXMR_E2E_DEMO=1 in a session of its own, so it
# outlives the script.
spawn() {
  local name=$1
  shift
  if [ "$DEMO" = 1 ]; then
    setsid "$@" > "$work/$name.log" 2>&1 < /dev/null &
  else
    "$@" > "$work/$name.log" 2>&1 &
  fi
  pids+=($!)
  echo $! > "$work/$name.pid"
}

free_port() { python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])'; }

wait_for() { # wait_for <what> <seconds> <command...>
  local what=$1 secs=$2; shift 2
  for _ in $(seq "$secs"); do "$@" > /dev/null 2>&1 && return 0; sleep 1; done
  die "timed out waiting for $what"
}

# ---------------------------------------------------------------- logosctl
if [ -z "${LOGOSCTL:-}" ]; then
  cache=${XDG_CACHE_HOME:-$HOME/.cache}/zxmr-e2e/logosctl-0.4.0
  if [ ! -x "$cache/squashfs-root/AppRun" ]; then
    log "fetching logosctl 0.4.0"
    mkdir -p "$cache"
    curl -fsSL -o "$cache/logosctl.tar.gz" \
      https://github.com/logos-co/logos-logoscore-cli/releases/download/0.4.0/logosctl-x86_64-linux.tar.gz
    echo "3b466ff4053c0a5fb70d8a7c8dd4b435a6910fe6e5f6e5e9f7e3e14e224d4349  $cache/logosctl.tar.gz" | sha256sum -c -
    tar -xzf "$cache/logosctl.tar.gz" -C "$cache"
    # No FUSE needed: run it extracted.
    (cd "$cache" && ./logosctl-x86_64.AppImage --appimage-extract > /dev/null)
  fi
  LOGOSCTL=$cache/squashfs-root/AppRun
fi
if [ -z "${MODULES:-}" ] && [ -z "${PACKAGES+x}" ]; then
  log "building the modules (nix build ./module#e2e)"
  MODULES=$(nix build "$root/module#e2e" --no-link --print-out-paths)
fi
if [ -n "${MODULES:-}" ]; then
  [ -d "$MODULES/modules/zxmr_module" ] || die "no zxmr_module in $MODULES/modules"
else
  if [ -z "${ATTESTATION_LGX:-}" ]; then
    ATTESTATION_MODULE=${ATTESTATION_MODULE:-github:marclawclaw/logos-monero-attestation/v0.3.7?dir=module}
    log "building monero_attestation_module (nix build $ATTESTATION_MODULE#lgx-portable)"
    ATTESTATION_LGX=$(echo "$(nix build "$ATTESTATION_MODULE#lgx-portable" --accept-flake-config --no-link --print-out-paths)"/*.lgx)
  fi
  if [ -z "${ZXMR_LGX:-}" ]; then
    log "building zxmr_module (nix build ./module#lgx-portable)"
    ZXMR_LGX=$(echo "$(nix build "$root/module#lgx-portable" --no-link --print-out-paths)"/*.lgx)
  fi
fi

export LOGOSCTL_CONFIG_DIR=$work/session
export HOME=$work/home   # the daemon's package downloader keeps state in $HOME
mkdir -p "$LOGOSCTL_CONFIG_DIR" "$HOME"
C=$LOGOSCTL

# write_demo_json: what is left running, for tools/demo-*.sh and for a
# Basecamp pointed at it (<dir>/demo.json).
write_demo_json() {
  python3 - "$work/demo.json" "${setup:-null}" << EOF
import json, sys
setup = json.loads(sys.argv[2])
d = {
    "dir": "$work",
    "logosctl": "$C",
    "logosctlConfigDir": "$LOGOSCTL_CONFIG_DIR",
    "home": "$HOME",
    "monerod": "http://127.0.0.1:$MONEROD_PORT",
    "network": "regtest",
    "moneroWallets": {
        "password": "$PW",
        "reserve": {"address": "$RESERVE", "role": "the operator's vault reserve"},
        "reserve2": {"address": "${RESERVE2:-}", "role": "the reserve of the vault in market 2 (native collateral)"},
        "depositor": {"address": "$DEPOSITOR", "role": "the user: mined to, paid the deposit"},
    },
}
if setup:
    d.update({
        "sequencer": "http://127.0.0.1:${SEQ_PORT:-}",
        "lezWallet": {"home": "${LEE_WALLET_HOME_DIR:-}", "password": ""},
        "account": "${ME:-}",
        "programs": {k: setup[k] for k in ("zxmr", "attestation", "token", "ata", "feed") if k in setup},
        "feedImageId": setup.get("feedImageId"),
        "attestationImageId": setup.get("attestationImageId"),
        "attestationConfig": setup.get("attestationConfig"),
        "market": 1, "vault": int("${VAULT:-0}"), "deposit": int("${DEPOSIT:-0}"),
        "redemption": int("${REDEMPTION:-0}"),
        # Each vault the operator node serves (tools/demo-operator.sh --demo
        # <dir> <index>): market 1's, collateral the token; market 2's,
        # collateral LEZ's native token.
        "vaults": [
            {"market": 1, "vault": int("${VAULT:-0}"), "wallet": "reserve", "reserve": "$RESERVE",
             "state": "operator-state.json"},
            {"market": 2, "vault": int("${VAULT2:-0}"), "wallet": "reserve2", "reserve": "${RESERVE2:-}",
             "state": "operator-state-2.json"},
        ],
        "nativeMarket": {"market": 2, "vault": int("${VAULT2:-0}"), "deposit": int("${DEPOSIT2:-0}"),
                         "redemption": int("${REDEMPTION2:-0}"), "escrow": setup.get("nativeEscrow2"),
                         "price": setup.get("nativePrice")},
        "zxmrModuleConfig": {"network": "regtest", "programId": setup["zxmr"], "stateAccount": "",
                             "account": "${ME:-}", "expectedImageId": setup.get("zxmrImageId", ""),
                             "feedProgram": setup.get("feed", ""),
                             "expectedFeedImageId": setup.get("feedImageId", "")},
        "pow": setup.get("pow", "Unchecked"),
        "smoke": "${SMOKE:-}",
        # The relayer's daemon (this one): the payer relays on its own.
        "relayerModuleConfig": {"network": "regtest", "account": "${ME:-}",
                                "attestation": setup["attestation"],
                                "expectedImageId": setup.get("attestationImageId", ""),
                                "autoRelay": setup.get("pow") == "FraudProof" and "$BARE" != "1",
                                # No dispute move goes out without autoDefend (v0.3.7): the e2e answers on its own.
                                "autoDefend": setup.get("pow") == "FraudProof" and "$BARE" != "1", "batch": 16},
        # For Basecamp's monero_attestation_module: the watcher's account,
        # watching, so the Relay page lists false claims and Challenge posts
        # the watcher's bond (the relayer's account stays the daemon's).
        "bare": "$BARE" == "1",
        "attestationModuleConfig": {"network": "regtest",
                                    "account": "${ME:-}" if "$BARE" == "1" else setup.get("watcher", "${ME:-}"),
                                    "attestation": setup["attestation"],
                                    "expectedImageId": setup.get("attestationImageId", ""),
                                    "autoWatch": setup.get("pow") == "FraudProof",
                                    # The demo's watcher plays its disputes on its own: unattended runs end.
                                    "autoDefend": setup.get("pow") == "FraudProof"},
        "watcher": {"account": setup.get("watcher"), "accountBase58": setup.get("watcherBase58"),
                    "logosctlConfigDir": "$work/watcher/session", "home": "$work/watcher/home",
                    "lezWallet": "$work/watcher-lez-wallet"}
                   if setup.get("pow") == "FraudProof" and "$BARE" != "1" else None,
        "secondAccount": {"account": setup.get("watcher"), "accountBase58": setup.get("watcherBase58"),
                          "role": "funded with 10 native tokens: a watcher's or challenger's"},
    })
json.dump(d, open(sys.argv[1], "w"), indent=2)
EOF
  cat "$work/demo.json"
}

# attested_to_node_tip: the attestation's tip reaches the node's. Unchecked:
# `relay` submits the headers. FraudProof: the relayer (autoRelay) claims
# them and finalizes them once their challenge window has run; wait for it.
attested_to_node_tip() {
  local top t0 tip
  top=$(get "$(call monero_node_module get_info regtest)" 'r["result"]["height"] - 1')
  if [ "$POW" = unchecked ]; then
    check "headers relayed" "$(CALL_TIMEOUT=1800000 att relay 50)" "r['to'] == $((top + 1))"
    return
  fi
  t0=$(date +%s)
  while :; do
    # A read may time out while the relayer's worker holds lez_core: try again.
    tip=$("$C" --json --timeout 60000 call monero_attestation_module attestation str: 2> /dev/null | python3 -c '
import json, sys
try:
    out = json.load(sys.stdin)
    print(json.loads(out["result"])["result"]["chain"]["tip"]["height"])
except Exception:
    print(-1)')
    [ "$tip" -ge "$top" ] && break
    [ $(($(date +%s) - t0)) -lt "${ATTEST_TIMEOUT:-900}" ] || die "the attestation's tip is $tip after ${ATTEST_TIMEOUT:-900} s, not $top"
    sleep 5
  done
  echo "ok: the attestation's tip reached $top in $(($(date +%s) - t0)) s (claimed, then final)" >&2
}

# ------------------------------------------------------------------ monerod
log "regtest monerod"
MONEROD_PORT=${MONEROD_PORT:-$(free_port)}
mkdir -p "$work/monerod"
# Monero's own proof of work (no --fixed-difficulty): the difficulty a
# FraudProof attestation checks claims against is Monero's, from the
# timestamps (tools/regtest-history.py).
spawn monerod monerod --regtest --offline --no-zmq --non-interactive --log-level 0 \
  --data-dir "$work/monerod" --rpc-bind-ip 127.0.0.1 --rpc-bind-port "$MONEROD_PORT" \
  --p2p-bind-port "$(free_port)"
wait_for monerod 60 curl -fs "http://127.0.0.1:$MONEROD_PORT/get_info"

# ------------------------------------------------------------------ the daemon
"$C" --version | head -1
# daemon_up: start a daemon in $LOGOSCTL_CONFIG_DIR and give it the modules.
daemon_up() {
  # THESE test daemons only (never the app's own run): the command line is the host, and the host is
  # refused by default what signs, spends, posts, deploys or configures, because it is also what other
  # apps' views can present. The daemon's module processes inherit its environment (liblogos spawns
  # each with posix_spawn(..., environ)), so zxmr_module lets this script's calls through, monero_attestation_module
  # lets it configure, relay, stake and initialize (its own table, v0.3.12), and the wallet engine answers its
  # create_transaction/commit_transaction/dispose_transaction/deleteWallet (tools/demo-operator.sh).
  export ZXMR_MODULE_ALLOW_HOST=1 MONERO_ATTESTATION_ALLOW_HOST=1 MONERO_WALLET_CORE_ALLOW_HOST=1
  if [ -n "${MODULES:-}" ]; then
    log "logosctl daemon, modules from $MODULES"
    printf 'modules_dirs: [%s]\n' "$MODULES/modules" | "$C" daemon config set - > /dev/null
    "$C" daemon start --detach
  else
    log "logosctl daemon, modules installed as packages"
    "$C" daemon start --detach
    "$C" catalog source http > /dev/null
    for url in ${CATALOGS:-}; do "$C" catalog add "$url" > /dev/null; done
    [ -z "${CATALOGS:-}" ] || "$C" catalog refresh > /dev/null
    # shellcheck disable=SC2086 # lists of names and paths
    "$C" --json install ${CATALOG_PACKAGES:-monero_node_module} -y > "$work/install.json" \
      || die "install from the catalogue: $(cat "$work/install.json")"
    downloaded=()
    for entry in ${CATALOG_DOWNLOADS:-}; do
      IFS=: read -r cat name version <<< "$entry"
      "$C" --json package download "$name" --catalog "$cat" --version "$version" -o "$work/dl" \
        > "$work/download.json" || die "download $entry: $(cat "$work/download.json")"
      downloaded+=("$(get "$(cat "$work/download.json")" 'r["path"]')")
    done
    for f in "${downloaded[@]}" $PACKAGES "$ATTESTATION_LGX" "$ZXMR_LGX"; do
      "$C" --json install "$f" -y > "$work/install.json" || die "install $f: $(cat "$work/install.json")"
    done
    "$C" --json package ls | python3 -c '
import json, sys
for p in json.load(sys.stdin):
    if p.get("installType") == "user":
        print("installed %s %s" % (p["name"], p["version"]), file=sys.stderr)'
  fi
}
daemon_up
"$C" --json module load zxmr_module
loaded=$("$C" --json module ls --loaded)
for m in zxmr_module monero_attestation_module monero_node_module phi_monero_wallet_core_module lez_core tor_module; do
  check "$m loaded" "$loaded" "any(x.get('name') == '$m' for x in r)"
done

log "the node module on regtest"
call monero_node_module set_node_config regtest "str:{\"url\":\"http://127.0.0.1:$MONEROD_PORT\"}" > /dev/null
health=$(call monero_node_module node_health regtest)
check "monerod reachable through monero_node_module" "$health" 'r["reachable"] is True'

log "zxmr_module and monero_attestation_module: config"
ZERO=0000000000000000000000000000000000000000000000000000000000000000
call zxmr_module configure "str:{\"network\":\"regtest\",\"programId\":\"$ZERO\",\"stateAccount\":\"\",\"account\":\"$ZERO\"}" > /dev/null
check "config stored" "$(zxmr get_config)" 'r["network"] == "regtest"'
check "wallet calls offered" "$(zxmr wallet_support)" 'all(r.values())'
call monero_attestation_module configure "str:{\"network\":\"regtest\",\"account\":\"\",\"attestation\":\"\"}" > /dev/null
check "attestation module config stored" "$(att get_config)" 'r["network"] == "regtest" and r["attestation"] == ""'

log "wallet module: the reserve wallet"
job create_wallet "{\"name\":\"reserve\",\"password\":\"$PW\",\"network\":\"regtest\"}" > /dev/null
RESERVE=$(get "$(call phi_monero_wallet_core_module status)" 'r["address"]')
echo "reserve $RESERVE" >&2
vk=$(call phi_monero_wallet_core_module revealViewKey "$PW")
check "view key revealed" "$vk" 'len(r["value"]["viewKey"]) == 64'
sig=$(call phi_monero_wallet_core_module signMessage "$PW" "zxmr e2e" "$RESERVE")
check "spend-key signature" "$sig" 'r["value"]["signature"].startswith("SigV2")'
bad=$("$C" --json call phi_monero_wallet_core_module revealViewKey wrong 2>&1 || true)
check "a wrong password is refused" "$bad" 'r["result"]["success"] is False'
wallet_close

if [ "$LEZ" = 1 ]; then
  log "wallet module: reserve2, the native-collateral vault's reserve"
  job create_wallet "{\"name\":\"reserve2\",\"password\":\"$PW\",\"network\":\"regtest\"}" > /dev/null
  RESERVE2=$(get "$(call phi_monero_wallet_core_module status)" 'r["address"]')
  echo "reserve2 $RESERVE2" >&2
  wallet_close
fi

log "wallet module: the depositor wallet, mined to"
job create_wallet "{\"name\":\"depositor\",\"password\":\"$PW\",\"network\":\"regtest\"}" > /dev/null
DEPOSITOR=$(get "$(call phi_monero_wallet_core_module status)" 'r["address"]')
# The chain's first blocks, stamped two minutes apart in the past.
python3 "$root/tools/regtest-history.py" "http://127.0.0.1:$MONEROD_PORT" 800 "$DEPOSITOR" > /dev/null
wallet_synced
unlocked=$(call phi_monero_wallet_core_module unlockedBalance 0)
check "depositor has unlocked coinbase" "$unlocked" 'int(r) > 10**12'

log "monero_attestation_module: a light-client checkpoint read through the node module"
HEIGHT=$(get "$(call monero_node_module get_info regtest)" 'r["result"]["height"]')
cp=$(att checkpoint "$((HEIGHT - 1))" 30)
check "checkpoint ends at the tip" "$cp" "r['height'] == $((HEIGHT - 1)) and len(r['borsh']) > 1000"

if [ "$LEZ" = 1 ]; then
  # ------------------------------------------------------------- sequencer
  : "${SEQUENCER:?}" "${LEZ_WALLET:?}" "${LEZ_SRC:?}" "${SMOKE:?}"
  : "${ZXMR_BIN:?}" "${ATTESTATION_BIN:?}" "${TOKEN_BIN:?}" "${ATA_BIN:?}"
  log "LEZ v0.4.1 sequencer (standalone)"
  SEQ_PORT=${SEQ_PORT:-$(free_port)}
  "$SEQUENCER" setup "$work/seq" --config "$LEZ_SRC/lez/sequencer/service/networks/local.json" \
    --funding-public-key 2e03b2eff5a45478e7e79668d2a146cf2c5c7925bce927f2b1c67f2ab4fc0d26 \
    --create-channel > "$work/seq-setup.log" 2>&1
  python3 - "$work/seq" << 'EOF'
import json, pathlib, sys
home = pathlib.Path(sys.argv[1])
for f in home.glob("*.json"):
    try:
        c = json.loads(f.read_text())
    except ValueError:
        continue
    if isinstance(c, dict) and "block_create_timeout" in c:
        c["block_create_timeout"] = "2s"
        f.write_text(json.dumps(c, indent=2))
EOF
  spawn sequencer "$SEQUENCER" start "$work/seq" --rpc-listen-address "127.0.0.1:$SEQ_PORT" \
    --metrics-listen-address "127.0.0.1:${SEQ_METRICS_PORT:-$(free_port)}"
  wait_for sequencer 60 curl -fs -X POST -H 'content-type: application/json' \
    -d '{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}' "http://127.0.0.1:$SEQ_PORT"

  export LEE_WALLET_HOME_DIR=$work/lez-wallet LEE_WALLET_PASSWORD=
  mkdir -p "$LEE_WALLET_HOME_DIR"
  # The debug config waits 30 s between polls for a transaction, so each one
  # (a program deploy is one per 96 KiB) takes 30 s: poll every second instead.
  python3 - "$LEZ_SRC/lez/wallet/configs/debug/wallet_config.json" "$LEE_WALLET_HOME_DIR/wallet_config.json" \
    "http://127.0.0.1:$SEQ_PORT" << 'EOF'
import json, sys
c = json.load(open(sys.argv[1]))
c["sequencer"]["sequencer_addr"] = sys.argv[3]
c["seq_poll_timeout"] = "1s"
c["seq_tx_poll_max_blocks"] = 300
json.dump(c, open(sys.argv[2], "w"), indent=2)
EOF
  # A test account the local genesis funds: the payer, and the module's account.
  "$LEZ_WALLET" account import public --secret 10a26a9aec7d34b82364eeae45c5294dbb0a764b000b94eeb9b58511dc487c4d \
    > "$work/import.log" 2>&1
  PAYER=7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain

  log "programs: deploy and initialize (zxmr_smoke setup, from the module's checkpoint)"
  CHECKPOINT=$(get "$cp" 'r["borsh"]')
  setup_flags=()
  [ "$POW" = unchecked ] && setup_flags+=(--unchecked)
  [ -n "${CHALLENGE_WINDOW_MS:-}" ] && setup_flags+=(--challenge-window "$CHALLENGE_WINDOW_MS")
  [ -n "${RESPONSE_WINDOW_MS:-}" ] && setup_flags+=(--response-window "$RESPONSE_WINDOW_MS")
  timeout "${SETUP_TIMEOUT:-900}" "$SMOKE" setup "${setup_flags[@]}" "$ZXMR_BIN" "$ATTESTATION_BIN" "$TOKEN_BIN" "$ATA_BIN" \
    "$PAYER" "$CHECKPOINT" > "$work/setup.log" 2>&1 || {
    echo "--- setup.log (tail)" >&2; tail -n 40 "$work/setup.log" >&2
    echo "--- sequencer.log (tail)" >&2; tail -n 60 "$work/sequencer.log" >&2
    die "zxmr_smoke setup"
  }
  setup=$(sed -n 's/^setup: //p' "$work/setup.log")
  [ -n "$setup" ] || die "no setup output"
  ME=$(get "$setup" 'r["payer"]')
  WATCHER=$(get "$setup" 'r["watcher"]')
  ATT=$(get "$setup" 'r["attestation"]')
  # The watcher's node gets a copy of the wallet (it holds the watcher's key).
  cp -a "$LEE_WALLET_HOME_DIR" "$work/watcher-lez-wallet"

  log "lez_core: the payer's wallet, over RPC"
  opened=$("$C" --json call lez_core open "$LEE_WALLET_HOME_DIR/wallet_config.json" \
    "$LEE_WALLET_HOME_DIR/storage.json" "str:" true)
  check "lez_core opened the wallet" "$opened" 'r["result"] == 0'

  log "zxmr_module and monero_attestation_module: pointed at the programs"
  # Both programs are this run's local builds, deployed immutable: the
  # modules check them against those image ids (expectedImageId), not the
  # reviewed Docker builds they ship with.
  call zxmr_module configure "str:$(get "$setup" 'json.dumps({"network":"regtest","programId":r["zxmr"],"stateAccount":"","account":r["payer"],"accounts":{k:r["payer"] for k in ("curator","operator","oracle","user")},"expectedImageId":r["zxmrImageId"],"feedProgram":r["feed"],"expectedFeedImageId":r["feedImageId"]})')" > /dev/null
  call monero_attestation_module configure "str:$(get "$setup" 'json.dumps({"network":"regtest","account":r["payer"],"attestation":r["attestation"],"expectedImageId":r["attestationImageId"]})')" > /dev/null
  check "monero_attestation_module verified the attestation" "$(att program_check)" 'r["ok"] and r["immutable"] and r["expectedFrom"] == "override"'
  head=$(att attestation str:)
  check "the attestation starts at the checkpoint" "$head" "r['chain']['tip']['height'] == $((HEIGHT - 1)) and r['program'] == '$(get "$setup" 'r["attestation"]')'"
  if [ "$BARE" = 1 ]; then
    log "bare: the programs are up; the reserve wallet gets regtest XMR; no relaying, market or vault"
    mine 70 "$RESERVE" # 60 blocks until coinbase unlocks
    write_demo_json
    exit 0
  fi
  if [ "$POW" = fraudproof ]; then
    check "the attestation verifies proofs of work by fraud proofs" "$head" "'FraudProof' in r['config']['pow']"
    log "monero_attestation_module: the payer stakes as a relayer and relays on its own (autoRelay)"
    check "relayer staked" "$(att stake)" 'int(r["amount"]) > 0'
    call monero_attestation_module configure "str:$(get "$setup" 'json.dumps({"network":"regtest","account":r["payer"],"attestation":r["attestation"],"expectedImageId":r["attestationImageId"],"autoRelay":True,"autoDefend":True,"batch":16})')" > /dev/null
    check "relaying on its own" "$(att get_config)" 'r.get("autoRelay") is True'
  fi
  state=$(zxmr state)
  check "the bridge is initialized" "$state" 'r is not None'

  log "zxmr_module: price feeds first (testnet's manual feed): XMR in the token, XMR in LGO"
  check "no feed yet" "$(zxmr oracle_status)" 'r["feeds"] == [] and r["program"] == '"'$(get "$setup" 'r["feed"]')'"
  feed1=$(zxmr feed_create "str:$(get "$setup" 'r["collateral"]')")
  check "the token's feed, at the account the market names" "$feed1" \
    "r['account'] == '$(get "$setup" 'r["feedToken"]')' and r['baseIsXmr'] and r['mine'] and r['state'] == 'no_price'"
  feed2=$(zxmr feed_create str:native)
  check "the native token's feed" "$feed2" "r['account'] == '$(get "$setup" 'r["feedNative"]')' and r['asset'] == {'kind': 'native'}"
  FEED1=$(get "$feed1" 'r["account"]')
  FEED2=$(get "$feed2" 'r["account"]')
  check "a feed is checked against its token, by id" "$(zxmr feed_check "str:$FEED1" str:native)" 'not r["ok"] and r["code"] == "wrong_quote"'
  check "the token is a definition" "$(zxmr token_info "str:$(get "$setup" 'r["collateral"]')")" 'r["exists"] and r["decimals"] is None'

  log "zxmr_module: market 1 on the attestation"
  choice=$(zxmr attestation_choice "$(get "$setup" 'r["attestation"]')" "$(get "$setup" 'r["attestationImageId"]')" \
    "str:$(get "$setup" 'str(r["openMarket"]["attestation"]["exposure_cap"])')")
  open=$(python3 -c 'import json,sys; s=json.loads(sys.argv[1]); o=s["openMarket"]; c=json.loads(sys.argv[2]); assert c==o["attestation"], (c, o["attestation"]); print(json.dumps(o))' "$setup" "$choice") \
    || die "attestation_choice differs from the setup's: $choice"
  echo "ok: attestation_choice names the deployed attestation" >&2
  check "the market names the config hash monero_attestation_module reads" "$setup" "r['attestationConfig'] == '$(get "$head" 'r["configHash"]')'"
  check "market opened" "$(zxmr submit "str:$open")" 'r == {"id": 1}'
  # Market 2: LEZ's native token its only collateral, the stake from the
  # payer's native balance into the market's native escrow.
  NATIVE_ESCROW=$(get "$setup" 'r["nativeEscrow2"]')
  NATIVE_PRICE=$(get "$setup" 'r["nativePrice"]')
  check "market 2 opened, native" "$(zxmr submit "str:$(get "$setup" 'json.dumps(r["openMarket2"])')")" 'r == {"id": 2}'
  check "market 2's collateral is the native token, its stake in the escrow" "$(zxmr collateral 2 0 str:)" \
    "r['asset'] == {'kind': 'native'} and r['holding'] is None and r['escrow'] == '$NATIVE_ESCROW' and r['escrowBalance'] == '$(get "$setup" 'str(r["openMarket2"]["stake"])')' and int(r['balance']) > 0"
  check "market 1 lists a token and the native token" "$(zxmr get market 1)" \
    "[c['spec']['asset']['kind'] for c in r['collaterals']] == ['token', 'native']"
  check "zxmr_module verified its program and markets 1 and 2" "$(zxmr verification)" \
    'r["program"]["ok"] and r["program"]["immutable"] and r["attestation"]["ok"] and [m["ok"] for m in r["markets"]] == [True, True]'
  # An operator registers first and the curator approves after: the vaults are registered
  # before any approval, and wait for it, taking no deposit.
  log "zxmr_module: a vault, the reserve wallet signing"
  wallet_close
  wallet_open reserve
  msg=$(zxmr reserve_message 1)
  [[ $msg == *"$ME"* ]] || die "the reserve message does not name the operator: $msg"
  echo "ok: reserve message: $msg" >&2
  vault=$(zxmr register_vault 1 0 "$RESERVE" str:10000000000 'str:{"bond_bps":100,"operator_fee_bps":0}' "$PW")
  check "vault registered" "$vault" '"id" in r'
  VAULT=$(get "$vault" 'r["id"]')
  wallet_close
  check "the vault waits for the curator's approval, and is on the curator's list" "$(zxmr curate_view 1 'str:{}')" \
    "[w['vault'] for g in r['operatorList']['groups'] if g['key'] == 'waiting' for w in g['rows']] == [$VAULT]"

  log "zxmr_module: a vault in market 2, its collateral 500 native tokens, reserve2 signing"
  wallet_open reserve2
  NATIVE_COLLATERAL=500000000000
  before=$(get "$(zxmr collateral 2 0 str:)" 'r["escrowBalance"]')
  vault2=$(zxmr register_vault 2 0 "$RESERVE2" "str:$NATIVE_COLLATERAL" 'str:{"bond_bps":100,"operator_fee_bps":0}' "$PW")
  check "native vault registered" "$vault2" '"id" in r'
  VAULT2=$(get "$vault2" 'r["id"]')
  check "its collateral is in market 2's native escrow" "$(zxmr collateral 2 0 str:)" \
    "int(r['escrowBalance']) == $before + $NATIVE_COLLATERAL"
  # It waits for the curator's approval, so the operator closes it at once: all its collateral
  # comes back in one transaction, and the reserve and the place are free to register again.
  waiting=$(zxmr operate_view "str:{\"account\":\"$ME\"}" 'str:{}')
  check "the native vault waits for the curator's approval" "$waiting" \
    "r['vaults']['$VAULT2']['stage'] == 'waiting' and r['vaults']['$VAULT2']['close']['reason'] == ''"
  zxmr submit "str:{\"op\":\"close_vault\",\"vault\":$VAULT2}" > /dev/null
  CLOSED2=$VAULT2 # its record stays, closed
  check "closed at once: its collateral is out of the native escrow" "$(zxmr collateral 2 0 str:)" "int(r['escrowBalance']) == $before"
  vault2=$(zxmr register_vault 2 0 "$RESERVE2" "str:$NATIVE_COLLATERAL" 'str:{"bond_bps":100,"operator_fee_bps":0}' "$PW")
  check "the same reserve registers again after closing" "$vault2" '"id" in r'
  VAULT2=$(get "$vault2" 'r["id"]')
  check "its collateral is in the native escrow again" "$(zxmr collateral 2 0 str:)" \
    "int(r['escrowBalance']) == $before + $NATIVE_COLLATERAL"
  wallet_close
  # Accounts may go as hex and amounts as decimal strings, as records come.
  approve="{\"op\":\"propose\",\"market\":1,\"change\":{\"ApproveOperator\":{\"operator\":\"$ME\"}}}"
  change=$(zxmr submit "str:$approve")
  check "approval proposed" "$change" '"id" in r'
  change2=$(zxmr submit "str:${approve/\"market\":1/\"market\":2}")
  check "approval proposed in market 2" "$change2" '"id" in r'
  # A change executes in the timelock (10 minutes: docs/timing.md's regtest column) after `executable_at`; the module
  # dates a message 5 s behind the wall clock (CLOCK_MARGIN_MS).
  CHANGE=$(get "$change" 'r["id"]')
  CHANGE2=$(get "$change2" 'r["id"]')
  ready=$(get "$(zxmr get market 2)" "r['pending']['$CHANGE2']['executable_at']")
  # 5 s more: a margin for the block that includes the execution.
  while [ $(($(date +%s%3N) - 5000)) -le $((ready + 5000)) ]; do sleep 1; done
  zxmr submit "str:{\"op\":\"execute\",\"market\":1,\"change\":$CHANGE}" > /dev/null
  zxmr submit "str:{\"op\":\"execute\",\"market\":2,\"change\":$CHANGE2}" > /dev/null
  # The prices, posted to the feeds (the native one serves both markets).
  zxmr feed_post "str:$FEED1" str:300000000 > /dev/null
  zxmr feed_post "str:$FEED2" "str:$NATIVE_PRICE" > /dev/null
  market=$(zxmr get market 1)
  check "operator approved" "$market" 'len(r["approvals"]) == 1'
  check "operator approved in market 2" "$(zxmr get market 2)" 'len(r["approvals"]) == 1'
  check "approval ends the wait: both vaults take deposits" "$(zxmr operate_view "str:{\"account\":\"$ME\"}" 'str:{}')" \
    "r['vaults']['$VAULT']['stage'] == 'approved' and r['vaults']['$VAULT2']['stage'] == 'approved'"
  check "both feeds fresh, the native one named by both markets" "$(zxmr oracle_status)" \
    "[f['state'] for f in r['feeds']] == ['fresh', 'fresh'] and r['feeds'][0]['price'] == '300000000' and sorted((u['market'], u['collateral']) for u in r['feeds'][1]['usedBy']) == [(1, 1), (2, 0)]"

  wallet_open depositor

  log "zxmr_module: a deposit request"
  dep=$(zxmr submit "str:{\"op\":\"request_deposit\",\"vault\":$VAULT,\"amount\":1500000000000,\"terms\":{\"bond_bps\":100,\"operator_fee_bps\":0},\"curator_fee_bps\":0}")
  check "deposit requested" "$dep" '"id" in r'
  DEPOSIT=$(get "$dep" 'r["id"]')
  # Its bond, 1% of 1 XMR's worth of native tokens, from the payer's native
  # balance into the escrow.
  before=$(get "$(zxmr collateral 2 0 str:)" 'r["escrowBalance"]')
  dep2=$(zxmr submit "str:{\"op\":\"request_deposit\",\"vault\":$VAULT2,\"amount\":1000000000000,\"terms\":{\"bond_bps\":100,\"operator_fee_bps\":0},\"curator_fee_bps\":0}")
  check "native-bond deposit requested" "$dep2" '"id" in r'
  DEPOSIT2=$(get "$dep2" 'r["id"]')
  BOND2=$(get "$(zxmr get deposit "$DEPOSIT2")" 'str(r["bond"])')
  check "its bond is in the native escrow" "$(zxmr collateral 2 0 str:)" "int(r['escrowBalance']) == $before + $BOND2 and $BOND2 > 0"
fi

log "wallet module: the depositor pays the reserve 1.5 XMR"
tx=$(job create_transaction "{\"address\":\"$RESERVE\",\"amount\":\"1500000000000\"}")
handle=$(get "$tx" 'r["txHandle"]')
sent=$(job commit_transaction "{\"txHandle\":\"$handle\"}")
TXID=$(get "$sent" 'r["txids"]')
echo "txid $TXID" >&2
txkey=$(call phi_monero_wallet_core_module revealTxKey "$PW" "$TXID")
check "transaction key revealed" "$txkey" 'len(r["value"]["txKey"]) >= 64'
if [ "$LEZ" = 1 ]; then
  log "wallet module: the depositor pays reserve2 1 XMR (market 2's deposit)"
  tx2=$(job create_transaction "{\"address\":\"$RESERVE2\",\"amount\":\"1000000000000\"}")
  sent2=$(job commit_transaction "{\"txHandle\":\"$(get "$tx2" 'r["txHandle"]')\"}")
  TXID2=$(get "$sent2" 'r["txids"] if isinstance(r["txids"], str) else r["txids"][0]')
  echo "txid2 $TXID2" >&2
fi
mine 3 "$DEPOSITOR"

log "monero_attestation_module: the payment's evidence, through the node module"
ev=$(att evidence "$TXID")
check "evidence for the payment" "$ev" "r['height'] > 0 and r['confirmations'] >= 3 and len(r['borsh']) > 200"

if [ "$LEZ" = 1 ]; then
  log "monero_attestation_module: the headers attested; zxmr_module: prove the deposits"
  PAID_AT=$(date +%s)
  attested_to_node_tip
  placed=$(att place str: "$TXID")
  check "the attestation places the payment" "$placed" "r['height'] == $(get "$ev" 'r["height"]')"
  # A proof is a job: the call answers at once, and the module answers other calls while it runs.
  started=$(call zxmr_module prove_deposit "$DEPOSIT" "$TXID" "$RESERVE" str: "$PW")
  check "prove_deposit answers with a job" "$started" 'r["result"]["kind"] == "prove_deposit" and r["result"]["state"] in ("queued", "running", "done")'
  check "a read answers while the proof runs" "$(zxmr get_config)" 'r["network"] == "regtest"'
  check "job_status says what the job does" "$(call zxmr_module job_status "$(get "$started" 'r["result"]["job"]')")" 'r["result"]["text"] != ""'
  check "deposit proven" "$(zxmr_job_result "$(get "$started" 'r["result"]["job"]')")" 'r is not None'
  PROVEN_AT=$(date +%s)
  check "the attestation places market 2's payment" "$(att place str: "$TXID2")" 'r["height"] > 0'
  before=$(get "$(zxmr collateral 2 0 str:)" 'r["escrowBalance"]')
  check "market 2's deposit proven" "$(zxmr prove_deposit "$DEPOSIT2" "$TXID2" "$RESERVE2" str: "$PW")" 'r is not None'
  check "its native bond paid back from the escrow (no fees)" "$(zxmr collateral 2 0 str:)" "int(r['escrowBalance']) == $before - $BOND2"
fi

log "wallet module: the reserve wallet received it"
wallet_close
wallet_open reserve
outs=$(call phi_monero_wallet_core_module receivedOutputs)
check "reserve output" "$outs" 'any(o["amount"] == "1500000000000" and o["txid"] == "'"$TXID"'" for o in r["value"])'
ki=$(CALL_TIMEOUT=120000 call phi_monero_wallet_core_module exportSignedKeyImages "$PW" true)
check "signed key image" "$ki" 'len(r["value"]["signedKeyImages"]) >= 1 and len(r["value"]["signedKeyImages"][0]["signature"]) == 128'

if [ "$LEZ" = 1 ]; then
  log "zxmr_module: the key image, signed by the reserve wallet: zXMR minted"
  zxmr register_deposit_key_image "$DEPOSIT" "$PW" > /dev/null
  echo "ok: minted $(($(date +%s) - PAID_AT)) s after the payment was mined (attested and proven in $((PROVEN_AT - PAID_AT)) s; $POW)" >&2
  v=$(zxmr get vault "$VAULT")
  check "vault issued 1.5 zXMR" "$v" 'int(r["issued"]) == 1500000000000'
  d=$(zxmr get deposit "$DEPOSIT")
  echo "deposit $d" >&2

  log "zxmr_module: market 2's key image, signed by reserve2: zXMR-2 minted"
  wallet_close
  wallet_open reserve2
  check "reserve2 output" "$(call phi_monero_wallet_core_module receivedOutputs)" \
    'any(o["amount"] == "1000000000000" and o["txid"] == "'"$TXID2"'" for o in r["value"])'
  zxmr register_deposit_key_image "$DEPOSIT2" "$PW" > /dev/null
  check "vault 2 issued 1 zXMR-2" "$(zxmr get vault "$VAULT2")" 'int(r["issued"]) == 1000000000000'
  wallet_close
  wallet_open reserve

  log "zxmr_module: lists and the token"
  records=$(zxmr records)
  check "records list the markets and the vaults" "$records" "[m['id'] for m in r['market']] == [1, 2] and [v['id'] for v in r['vault']] == [$VAULT, $CLOSED2, $VAULT2]"
  check "list vault" "$(zxmr list vault)" "[v['id'] for v in r] == [$VAULT, $CLOSED2, $VAULT2] and r[0]['reserve_address'] == '$RESERVE' and r[0]['operator'] == '$ME' and r[1]['status'] == 'Closed' and int(r[1]['collateral']) == 0 and r[2]['reserve_address'] == '$RESERVE2'"
  check "the depositor holds 1 zXMR-2" "$(zxmr token 2 str:)" "r['holdingExists'] and r['balance'] == '1000000000000' and r['name'] == 'zXMR market 2'"
  check "market 1's token collateral: the payer's holding and the escrow's" "$(zxmr collateral 1 0 str:)" \
    "(r['asset']['kind'], r['asset']['definition']) == ('token', '$(get "$setup" 'r["collateral"]')') and r['holding'] == '$(get "$setup" 'r["collateralHolding"]')' and int(r['escrowBalance']) > 0"
  token=$(zxmr token 1 str:)
  check "the depositor holds 1.5 zXMR-1" "$token" "r['holdingExists'] and r['balance'] == '1500000000000' and r['supply'] == '1500000000000' and r['name'] == 'zXMR market 1'"

  # Each role signs as an account of its own. This headless run chose the payer for every role above (the
  # configure of the setup names `accounts`; the old `account` alone is no role's: the app never preselects);
  # now the depositor's role chooses the second funded account (the watcher's), reads as it (it holds no
  # zXMR), and goes back to the first, the others never changing.
  log "zxmr_module: each role acts as its own account"
  roles=$(zxmr role_accounts)
  check "every role acts as the account this run chose for it" "$roles" \
    "all(r[k]['account'].lower() == '$ME'.lower() and r[k]['source'] == 'chosen' for k in ('curator', 'operator', 'oracle', 'user'))"
  if [ -n "${WATCHER:-}" ] && [ "$WATCHER" != "$ME" ]; then
    check "a change of the depositor's account is read first: allowed" "$(zxmr account_change user "str:$WATCHER")" "r['ok'] and r['role'] == 'user'"
    # Not acknowledged: refused, the account unchanged (the depositor's 1.5 zXMR stay with the old one, and say so).
    nope=$("$C" --json call zxmr_module choose_account user "str:$WATCHER" "str:" 2>&1 || true)
    check "a change that leaves things behind is refused without the acknowledgement" "$nope" \
      '"needs your confirmation" in json.dumps(r) and "1.5 zXMR" in json.dumps(r)'
    # Not one of the wallet's accounts: refused, whatever the acknowledgement.
    other=$("$C" --json call zxmr_module choose_account user "str:$(printf '%064d' 7)" "str:[]" 2>&1 || true)
    check "an account the wallet does not list is refused" "$other" '"not one of the LEZ wallet" in json.dumps(r)'
    check "neither changed the role" "$(zxmr role_accounts)" "r['user']['account'].lower() == '$ME'.lower()"
    # The warnings read (and shown) are what the change is made with: a change whose warnings differ is refused.
    shown=$(get "$(zxmr account_change user "str:$WATCHER")" 'r["warnings"]')
    other=$("$C" --json call zxmr_module choose_account user "str:$WATCHER" 'str:["something else"]' 2>&1 || true)
    check "warnings that are not the ones shown are refused" "$other" '"not what you were shown" in json.dumps(r)'
    zxmr choose_account user "str:$WATCHER" "str:$shown" > /dev/null
    check "the depositor's role is the watcher's account; the other roles are unchanged" "$(zxmr role_accounts)" \
      "r['user']['source'] == 'chosen' and r['user']['account'].lower() == '$WATCHER'.lower() and all(r[k]['source'] == 'chosen' and r[k]['account'].lower() == '$ME'.lower() for k in ('curator', 'operator', 'oracle'))"
    check "read as the depositor's own account it holds no zXMR-1" "$(zxmr token 1 str:)" "not r['holdingExists']"
    check "the first account still holds its 1.5 zXMR-1, read by name" "$(zxmr token 1 "str:$ME")" "r['holdingExists'] and r['balance'] == '1500000000000'"
    shown=$(get "$(zxmr account_change user "str:$ME")" 'r["warnings"]')
    zxmr choose_account user "str:$ME" "str:$shown" > /dev/null
    check "back to the first account" "$(zxmr token 1 str:)" "r['holdingExists'] and r['balance'] == '1500000000000'"

    log "zxmr_module: 0.05 zXMR-2 sent to an account that never held any"
    send() { printf 'str:{"market":2,"from":"%s","fromLabel":"Payer","to":"%s","toLabel":"Watcher","toVia":"wallet","amount":"%s"}' "$ME" "$WATCHER" "$1"; }
    check "more than the balance is not offered" "$(zxmr send_plan "$(send 1.5)" 'str:{}')" "'less than that' in r['reason']"
    check "the plan says it creates the holding" "$(zxmr send_plan "$(send 0.05)" 'str:{}')" "r['reason'] == '' and r['creates'] != ''"
    zxmr send_zxmr "$(send 0.05)" > /dev/null
    check "the recipient holds it" "$(zxmr token 2 "str:$WATCHER")" "r['holdingExists'] and r['balance'] == '50000000000'"
    check "the sender holds the rest" "$(zxmr token 2 str:)" "r['balance'] == '950000000000'"
    check "it is listed as sent" "$(zxmr sends)" "[s['outcome'] for s in r] == ['sent']"
  fi

  log "zxmr_module: a redemption of 0.5 zXMR-1 to the depositor wallet (the zXMR burned)"
  REDEEM=500000000000
  red=$(zxmr submit "str:{\"op\":\"request_redemption\",\"vault\":$VAULT,\"amount\":\"$REDEEM\",\"address\":\"$DEPOSITOR\"}")
  check "redemption requested" "$red" '"id" in r'
  REDEMPTION=$(get "$red" 'r["id"]')
  check "0.5 zXMR-1 burned" "$(zxmr token 1 str:)" "r['balance'] == '1000000000000' and r['supply'] == '1000000000000'"
  red2=$(zxmr submit "str:{\"op\":\"request_redemption\",\"vault\":$VAULT2,\"amount\":\"$REDEEM\",\"address\":\"$DEPOSITOR\"}")
  check "market 2's redemption requested" "$red2" '"id" in r'
  REDEMPTION2=$(get "$red2" 'r["id"]')
  check "0.5 zXMR-2 burned" "$(zxmr token 2 str:)" "r['supply'] == '500000000000'"

  log "the operator's duties (tools/demo-operator.sh): pay it from the reserve, then justify the spend"
  export C PW OPERATOR_VAULT=$VAULT OPERATOR_RESERVE=$RESERVE OPERATOR_STATE=$work/operator-state.json
  mine 10 "$DEPOSITOR" # the reserve's output unlocks after 10 blocks
  # The operator of market 2's vault: reserve2, its own state.
  operator2() {
    OPERATOR_VAULT=$VAULT2 OPERATOR_RESERVE=$RESERVE2 OPERATOR_WALLET=reserve2 \
      OPERATOR_STATE=$work/operator-state-2.json "$root/tools/demo-operator.sh" >&2
  }
  paid() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get(sys.argv[2], ""))' "$1" "$2" 2> /dev/null; }
  for round in 1 2 3 4; do
    "$root/tools/demo-operator.sh" >&2 || echo "operator round $round failed; again" >&2
    operator2 || echo "operator 2 round $round failed; again" >&2
    [ -n "$(paid "$OPERATOR_STATE" "$REDEMPTION")" ] && [ -n "$(paid "$work/operator-state-2.json" "$REDEMPTION2")" ] && break
    sleep 10
  done
  PAYTX=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get(sys.argv[2], ""))' "$OPERATOR_STATE" "$REDEMPTION")
  [ -n "$PAYTX" ] || die "the operator did not pay redemption $REDEMPTION"
  echo "ok: the reserve paid redemption $REDEMPTION in $PAYTX" >&2
  PAYTX2=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get(sys.argv[2], ""))' "$work/operator-state-2.json" "$REDEMPTION2")
  [ -n "$PAYTX2" ] || die "the operator did not pay redemption $REDEMPTION2"
  echo "ok: reserve2 paid redemption $REDEMPTION2 in $PAYTX2" >&2
  mine 3 "$DEPOSITOR"
  attested_to_node_tip
  # A round's call may time out while the relayer's worker holds lez_core:
  # the operator's node tries again next round, as here.
  for round in 1 2 3 4; do
    "$root/tools/demo-operator.sh" >&2 || echo "operator round $round failed; again" >&2
    operator2 || echo "operator 2 round $round failed; again" >&2
    case $(zxmr get redemption "$REDEMPTION")$(zxmr get redemption "$REDEMPTION2") in *Paid*Paid*) break ;; esac
    sleep 10
  done
  check "redemption paid and justified" "$(zxmr get redemption "$REDEMPTION")" "'Paid' in r['status']"
  check "the vault owes nothing and holds the change" "$(zxmr get vault "$VAULT")" "int(r['to_be_redeemed']) == 0 and int(r['issued']) == 1000000000000 and 0 < int(r['held']) < 1000000000000"
  check "market 2's redemption paid and justified" "$(zxmr get redemption "$REDEMPTION2")" "'Paid' in r['status']"
  check "vault 2 owes nothing" "$(zxmr get vault "$VAULT2")" "int(r['to_be_redeemed']) == 0 and int(r['issued']) == 500000000000"

  log "zxmr_module: vault 2 withdraws 100 native tokens of collateral, paid back from the escrow"
  WITHDRAW=100000000000
  before=$(get "$(zxmr collateral 2 0 str:)" 'r["escrowBalance"]')
  # A withdrawal checks the vault's ratio at a fresh price: the regtest column's max_price_age is 5
  # minutes (docs/timing.md), and the redemptions above take longer than that since the last post.
  zxmr feed_post "str:$FEED2" "str:$NATIVE_PRICE" > /dev/null
  zxmr submit "str:{\"op\":\"withdraw_collateral\",\"vault\":$VAULT2,\"amount\":\"$WITHDRAW\"}" > /dev/null
  check "vault 2's collateral" "$(zxmr get vault "$VAULT2")" "int(r['collateral']) == $NATIVE_COLLATERAL - $WITHDRAW"
  check "the escrow paid it out" "$(zxmr collateral 2 0 str:)" "int(r['escrowBalance']) == $before - $WITHDRAW"

  # A real proof takes minutes and 10 GB, so this runs where nothing is proven for real.
  if [ "${RISC0_DEV_MODE:-0}" = 1 ]; then
    log "a private account receives 0.1 zXMR-1 and redeems it (docs/private-accounts.md)"
    lez() { CALL_TIMEOUT=300000 call lez_core "$@"; }
    lez_sync() { lez sync_to_block "$(lez get_current_block_height)" > /dev/null; }
    PRIVATE=$(get "$(lez create_account_private)" 'r')
    FEES=100000000000
    shielded=$(lez transfer_shielded_owned "$ME" "$PRIVATE" "$(python3 -c "print(($FEES).to_bytes(16, 'little').hex())")" "str:" false)
    check "LGO sent to the private account" "$shielded" "r['success']"
    lez_sync
    check "the wallet reads it" "$(lez get_balance "$PRIVATE" false)" "int(r) == $FEES"
    zxmr send_zxmr "str:{\"market\":1,\"from\":\"$ME\",\"fromLabel\":\"Payer\",\"to\":\"$PRIVATE\",\"toLabel\":\"Hidden\",\"toVia\":\"wallet\",\"amount\":\"0.1\"}" > /dev/null

    entry=$(python3 - "$PRIVATE" << 'EOF'
import json, sys
n, out = int(sys.argv[1], 16), ""
while n:
    n, d = divmod(n, 58)
    out = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"[d] + out
zeros = len(sys.argv[1]) // 2 - len(bytes.fromhex(sys.argv[1]).lstrip(b"\0"))
print(json.dumps({"ref": "lez:local:" + "1" * zeros + out, "kind": "private", "label": "Hidden"}))
EOF
    )
    check "an operator is not a private account" "$(zxmr account_change operator "str:$entry")" \
      "not r['ok'] and \"can't act from a private account\" in r['refusal']"
    shown=$(get "$(zxmr account_change user "str:$entry")" 'r["warnings"]')
    zxmr choose_account user "str:$entry" "str:$shown" > /dev/null
    check "the depositor's role is the private account" "$(zxmr role_accounts)" "r['user']['private'] and r['user']['account'] == '$PRIVATE'"
    check "it holds 0.1 zXMR-1" "$(zxmr token 1 str:)" "r['balance'] == '100000000000'"
    redeem() { printf 'str:{"op":"request_redemption","vault":%s,"amount":"%s","address":"%s"}' "$VAULT" "$1" "$DEPOSITOR"; }
    nope=$( (zxmr submit "$(redeem 200000000000)") 2>&1 || true)
    check "more than it holds is refused, and nothing is burned" "$(printf '%s' "$nope" | python3 -c 'import json,sys; print(json.dumps(sys.stdin.read()))')" "'FAIL' in r"
    check "it still holds 0.1 zXMR-1" "$(zxmr token 1 str:)" "r['balance'] == '100000000000'"
    hidden=$(zxmr submit "$(redeem 100000000000)")
    check "the private account's zXMR is burned" "$(zxmr token 1 str:)" "r['balance'] == '0'"
    check "its redemption waits for the operator" "$(zxmr get redemption "$(get "$hidden" 'r["id"]')")" \
      "'Pending' in r['status'] and r['user'] == '$PRIVATE' and int(r['amount']) == 100000000000"
    shown=$(get "$(zxmr account_change user "str:$ME")" 'r["warnings"]')
    zxmr choose_account user "str:$ME" "str:$shown" > /dev/null
  fi

  log "wallet module: the depositor wallet received the redemption"
  wallet_close
  wallet_open depositor
  outs=$(call phi_monero_wallet_core_module receivedOutputs)
  check "depositor output of 0.5 XMR" "$outs" 'any(o["amount"] == "'"$REDEEM"'" and o["txid"] == "'"$PAYTX"'" for o in r["value"])'
  check "depositor output of 0.5 XMR from reserve2" "$outs" 'any(o["amount"] == "'"$REDEEM"'" and o["txid"] == "'"$PAYTX2"'" for o in r["value"])'

  if [ "$POW" = fraudproof ]; then
    log "a watcher: a second daemon, signing as the watcher's account, watching (autoWatch)"
    WS=$work/watcher
    mkdir -p "$WS/session" "$WS/home"
    (export LOGOSCTL_CONFIG_DIR=$WS/session HOME=$WS/home; daemon_up > "$WS/daemon-up.log" 2>&1) \
      || die "the watcher's daemon: $(tail -n 20 "$WS/daemon-up.log")"
    wcall() { LOGOSCTL_CONFIG_DIR=$WS/session HOME=$WS/home call "$@"; }
    watt() { get "$(CALL_TIMEOUT=${CALL_TIMEOUT:-300000} wcall monero_attestation_module "$@")" 'r["result"]'; }
    LOGOSCTL_CONFIG_DIR=$WS/session HOME=$WS/home "$C" --json module load monero_attestation_module > /dev/null
    wcall monero_node_module set_node_config regtest "str:{\"url\":\"http://127.0.0.1:$MONEROD_PORT\"}" > /dev/null
    opened=$(LOGOSCTL_CONFIG_DIR=$WS/session HOME=$WS/home "$C" --json call lez_core open \
      "$work/watcher-lez-wallet/wallet_config.json" "$work/watcher-lez-wallet/storage.json" "str:" true)
    check "the watcher's lez_core opened its wallet" "$opened" 'r["result"] == 0'
    WATCHER_CONFIG=$(get "$setup" 'json.dumps({"network":"regtest","account":r["watcher"],"attestation":r["attestation"],"expectedImageId":r["attestationImageId"],"autoWatch":True,"autoDefend":True})')
    wcall monero_attestation_module configure "str:$WATCHER_CONFIG" > /dev/null
    check "the watcher verified the attestation" "$(watt program_check)" 'r["ok"]'

    log "a false header claim (tools/demo-forge.sh: zxmr_smoke forge)"
    mine 1 "$DEPOSITOR"
    FORGE_STARTED=$(date +%s)
    forged=$(PAYER=$ME ATTESTATION=$ATT "$root/tools/demo-forge.sh" | sed -n 's/^forge: //p')
    [ -n "$forged" ] || die "no forge output"
    CLAIM=$(get "$forged" 'r["claim"]')
    FORGER=$(get "$forged" 'r["forger"]')
    echo "ok: forged claim $CLAIM by $FORGER in $(($(date +%s) - FORGE_STARTED)) s" >&2

    log "the watcher finds it; challenged through it, as the app's Challenge button does"
    t0=$(date +%s)
    until [ "$(get "$(watt suspicious_headers str:)" "any(s['claimHash'] == '$CLAIM' for s in r)")" = true ]; do
      [ $(($(date +%s) - t0)) -lt 300 ] || die "the watcher did not list claim $CLAIM: $(watt suspicious_headers str:)"
      sleep 5
    done
    sus=$(watt suspicious_headers str:)
    check "the watcher lists it, challengeable: invalid proof of work" "$sus" \
      "any(s['claimHash'] == '$CLAIM' and s['reason'] == 'invalid_pow' and s['challengeable'] for s in r)"
    echo "ok: listed $(($(date +%s) - t0)) s after the claim" >&2
    check "challenged" "$(watt challenge str: "$CLAIM")" "r['outcome'] == 'open' and r['role'] == 'challenger'"
    t0=$(date +%s)
    while :; do
      [ $(($(date +%s) - t0)) -lt 600 ] || die "the dispute is still open: ${st:-}"
      st=$(watt dispute_status str: "$CLAIM" 2> /dev/null) || { sleep 5; continue; }
      [ "$(get "$st" 'r["outcome"]')" = open ] || break
      sleep 5
    done
    check "the watcher won: the forger let its response window run out" "$st" "r['outcome'] == 'won'"
    echo "ok: won $(($(date +%s) - t0)) s after the challenge" >&2
    check "the forger is slashed" "$(att relayer str: "$FORGER")" "r.get('status') == 'slashed' or not r['staked']"
  fi
fi

log "all checks passed"

# A demo left running keeps its prices fresh (max_price_age is an hour): the
# daemon's module posts them again by itself (oracle.auto: the account signs
# by itself, as a hot account does). Not during the checks: its worker's
# reads would compete with theirs for lez_core.
if [ "$DEMO" = 1 ] && [ -n "${FEED1:-}" ]; then
  check "kept fresh" "$(zxmr oracle_keep_fresh "str:$FEED1" str:)" 'r["auto"] and r["feeds"][0]["keepFresh"]'
  check "both kept fresh" "$(zxmr oracle_keep_fresh "str:$FEED2" str:)" 'all(f["keepFresh"] for f in r["feeds"])'
fi

if [ "$DEMO" = 1 ]; then write_demo_json; fi
