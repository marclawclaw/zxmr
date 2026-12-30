#!/usr/bin/env bash
# A local zXMR stack for playing with the app: regtest monerod, a standalone
# LEZ v0.4.1 sequencer, the bridge, the attestation and the price-feed
# program deployed and configured, the account's price feeds (XMR in the
# token, XMR in LGO; the testnet's manual feed, kept fresh by the daemon's
# module) created before the markets that name them, market 1 (collateral a token or LEZ's native token) with an
# operator's vault and a minted deposit, market 2 (collateral LEZ's native
# token only) with a second vault and a minted deposit (each vault registers
# first, with at least the markets' minimum collateral, 1,000,000,000 units of the
# token or of LGO: `DEVNET_MIN_COLLATERAL` in program/smoke/src/setup.rs; the
# operator's approval comes after), a miner that keeps
# adding blocks and doing both vaults' duties, the relayer (the daemon's
# monero_attestation_module, `autoRelay`) and a watcher (a second daemon,
# `autoWatch`). The attestation verifies proofs of work optimistically, by
# fraud proofs, with docs/timing.md's regtest column: 5 minutes to challenge a
# claim, 1 for each move of a dispute, and the markets' periods of that column
# (a change waits its timelock, 10 minutes, before it executes). Everything is left running;
# tools/demo-down.sh stops it; tools/demo-forge.sh makes a false claim to
# challenge. See docs/demo.md.
#
# It is module/e2e/logosctl.sh with ZXMR_E2E_LEZ=1 and ZXMR_E2E_DEMO=1 (the
# same run as CI's lez-e2e workflow, left running), the pieces built by
# tools/lez-build.sh, then tools/demo-relay.sh in the background.
#
# Usage: tools/demo-up.sh [--dir DIR] [--fresh] [--bare] [--interval SECONDS]
#   --bare     only the chains and the programs, for doing the rest from the
#              app: monerod and the sequencer, the five programs deployed
#              (immutable; the price feed's too, with no feed in it), the
#              FraudProof attestation initialized and the bridge too, the
#              LEZ account and a second one funded with native tokens,
#              regtest XMR in the depositor and reserve wallets, a block
#              every --interval seconds. No relaying (start
#              it from the Relay pages), no price feed, market, vault or
#              deposit: in the app, relay headers, create a feed (Relay →
#              Oracle), then open a market naming it (Curate).
#   DIR        default ${TMPDIR:-/tmp}/zxmr-demo; holds build/ (kept between
#              runs), monero/, lgx/ and run/ (this run's state and logs)
#   --fresh    remove an earlier, stopped run/ first (a run cannot be resumed)
#   --interval seconds between the miner's blocks (default 20; the regtest column of
#              docs/timing.md counts 60: a longer interval makes the market's
#              confirmations take as long as it assumes)
# Environment:
#   ZXMR_LGX, ATTESTATION_LGX  the modules' .lgx files. Default: `nix build` if nix
#              works, else the e2e-lgx artifact of the newest green lez-e2e run on
#              master (gh run download), or LGX_RUN=<run id>'s.
#   MONEROD_PORT (default 18081), SEQ_PORT (default 3040)
#   ZXMR_E2E_POW=unchecked  a test attestation that takes headers as relayed
#   CHALLENGE_WINDOW_MS, RESPONSE_WINDOW_MS  the attestation's windows (default
#              300000, 5 minutes to challenge, enough to notice a false header and
#              challenge it by hand; and 60000: docs/timing.md's regtest column.
#              CI's e2e uses shorter ones. The markets' chain lag must exceed the
#              challenge window: a longer window needs a longer lag)
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
dir=${TMPDIR:-/tmp}/zxmr-demo
fresh=0
bare=0
interval=20
while [ $# -gt 0 ]; do
  case $1 in
    --dir) dir=$2; shift 2 ;;
    --fresh) fresh=1; shift ;;
    --bare) bare=1; shift ;;
    --interval) interval=$2; shift 2 ;;
    *) echo "usage: $0 [--dir DIR] [--fresh] [--interval SECONDS]" >&2; exit 2 ;;
  esac
done
mkdir -p "$dir"
dir=$(cd "$dir" && pwd)
run=$dir/run
start=$(date +%s)
log() { printf '\n=== demo-up: %s (%ss)\n' "$*" "$(($(date +%s) - start))" >&2; }

if [ -e "$run" ]; then
  for f in "$run"/*.pid; do
    [ -e "$f" ] && kill -0 "$(cat "$f")" 2> /dev/null \
      && { echo "already running ($f): tools/demo-down.sh --dir $dir first" >&2; exit 1; }
  done
  [ "$fresh" = 1 ] || { echo "$run exists from an earlier run: --fresh to replace it" >&2; exit 1; }
  rm -rf "$run"
fi

log "Monero"
if ! command -v monerod > /dev/null; then
  [ -x "$dir/monero/monerod" ] || "$root/tools/install-monero.sh" "$dir/monero"
  export PATH=$dir/monero:$PATH
fi

log "LEZ sequencer and wallet, guests, zxmr_smoke (tools/lez-build.sh)"
"$root/tools/lez-build.sh" lez "$dir/build/lez-bin" "$dir/build/work"
for g in zxmr attestation tokens; do "$root/tools/lez-build.sh" "$g" "$dir/build/guests" "$dir/build/work"; done
"$root/tools/lez-build.sh" smoke "$dir/build/smoke" "$dir/build/work"
command -v r0vm > /dev/null || { echo "r0vm is not on PATH (rzup install r0vm 3.1.0)" >&2; exit 1; }

log "the modules"
if [ -z "${ZXMR_LGX:-}" ] || [ -z "${ATTESTATION_LGX:-}" ]; then
  if nix --version > /dev/null 2>&1 && nix build "$root/module#lgx-portable" -o "$dir/lgx/zxmr-out" 2> /dev/null; then
    rev=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["nodes"]["monero_attestation_module"]["locked"]["rev"])' "$root/module/flake.lock")
    nix build "github:marclawclaw/logos-monero-attestation/$rev?dir=module#lgx-portable" --accept-flake-config -o "$dir/lgx/att-out"
    ZXMR_LGX=${ZXMR_LGX:-$(echo "$dir"/lgx/zxmr-out/*.lgx)}
    ATTESTATION_LGX=${ATTESTATION_LGX:-$(echo "$dir"/lgx/att-out/*.lgx)}
  else
    if [ -z "${LGX_RUN:-}" ]; then
      LGX_RUN=$(gh run list -R marclawclaw/zxmr -w lez-e2e.yml -b master -s success -L 1 --json databaseId --jq '.[0].databaseId')
    fi
    [ -n "$LGX_RUN" ] || { echo "no green lez-e2e run to take the modules from: set ZXMR_LGX and ATTESTATION_LGX" >&2; exit 1; }
    echo "the modules from lez-e2e run $LGX_RUN" >&2
    rm -rf "$dir/lgx/run-$LGX_RUN"
    gh run download "$LGX_RUN" -R marclawclaw/zxmr -n e2e-lgx -D "$dir/lgx/run-$LGX_RUN"
    ZXMR_LGX=${ZXMR_LGX:-$dir/lgx/run-$LGX_RUN/zxmr/zxmr_module.lgx}
    ATTESTATION_LGX=${ATTESTATION_LGX:-$dir/lgx/run-$LGX_RUN/attestation/monero_attestation_module.lgx}
  fi
fi

log "module/e2e/logosctl.sh, left running"
b=$dir/build
ZXMR_E2E_LEZ=1 ZXMR_E2E_DEMO=1 ZXMR_E2E_BARE=$bare ZXMR_E2E_DIR=$run \
  MONEROD_PORT=${MONEROD_PORT:-18081} SEQ_PORT=${SEQ_PORT:-3040} \
  CHALLENGE_WINDOW_MS=${CHALLENGE_WINDOW_MS:-300000} RESPONSE_WINDOW_MS=${RESPONSE_WINDOW_MS:-60000} \
  CATALOGS=https://raw.githubusercontent.com/marclawclaw/logos-modules/main/logos-repo.json \
  CATALOG_DOWNLOADS="marclawclaw-modules:phi_monero_wallet_core_module:0.3.0 marclawclaw-modules:lez_core:0.8.1" \
  PACKAGES="" ZXMR_LGX=$ZXMR_LGX ATTESTATION_LGX=$ATTESTATION_LGX \
  SEQUENCER=$b/lez-bin/bin/sequencer_service LEZ_WALLET=$b/lez-bin/bin/wallet LEZ_SRC=$b/lez-bin/src \
  SMOKE=$b/smoke/zxmr_smoke ZXMR_BIN=$b/guests/zxmr.bin ATTESTATION_BIN=$b/guests/attestation.bin \
  TOKEN_BIN=$b/guests/token.bin ATA_BIN=$b/guests/ata.bin \
  "$root/module/e2e/logosctl.sh"

log "the miner and the operator: a block every ${interval}s, then each vault's duties (tools/demo-relay.sh)"
OPERATOR=$((1 - bare)) setsid "$root/tools/demo-relay.sh" "$run" "$interval" > "$run/relay.log" 2>&1 < /dev/null &
echo $! > "$run/relay.pid"

if [ "$bare" = 1 ]; then
  python3 - "$run/demo.json" "$(($(date +%s) - start))" "$interval" << 'EOF'
import json, sys
d = json.load(open(sys.argv[1]))
interval = sys.argv[3]
w, a = d["moneroWallets"], d.get("secondAccount") or {}
base = d["dir"].rsplit("/run", 1)[0]
print(f"""
zXMR devnet (bare) up in {sys.argv[2]} s ({d['dir']}): the chains and the programs, nothing else

  LEZ sequencer      {d['sequencer']}
  LEZ wallet         {d['lezWallet']['home']}  (wallet_config.json, storage.json; empty password)
  LEZ account        {d['account']}  (funded by LEZ's genesis: yours)
  second account     {a.get('account')}  ({a.get('role')})
  zxmr program       {d['programs']['zxmr']}  (image id {d['zxmrModuleConfig']['expectedImageId']})
  attestation        {d['programs']['attestation']}  (image id {d['attestationImageId']}; FraudProof)
  token / ata        {d['programs']['token']} / {d['programs']['ata']}
  price feed         {d['programs'].get('feed')}  (image id {d.get('feedImageId')}; manual, testnet only; no feed yet)
  monerod (regtest)  {d['monerod']}, a block every {interval} s (--interval)
  Monero wallets     password "{w['password']}", in {d['logosctlConfigDir']}/data/phi_monero_wallet_core_module/<id>/wallets/
                     depositor {w['depositor']['address']}
                     reserve   {w['reserve']['address']}

  zxmr_module configure        {json.dumps(d['zxmrModuleConfig'])}
  monero_attestation_module    {json.dumps(d['attestationModuleConfig'])}

  Next, in the app: Relay → Headers (push missing headers, or push them
  automatically; stake first), Relay → Oracle (create a feed: XMR in LGO or
  in a token, and post a price), Curate (open a market: its collaterals and
  their feeds, rates, stake), Operate (open a vault), Use (mint, redeem).
  See docs/demo.md.

  mine:  tools/demo-mine.sh --dir {base} N
  stop:  tools/demo-down.sh --dir {base}
""")
EOF
  exit 0
fi

python3 - "$run/demo.json" "$(($(date +%s) - start))" "$interval" << 'EOF'
import json, sys
d = json.load(open(sys.argv[1]))
interval = sys.argv[3]
w = d["moneroWallets"]
n = d.get("nativeMarket") or {}
v2 = (d.get("vaults") or [{}, {}])[1]
print(f"""
zXMR demo up in {sys.argv[2]} s ({d['dir']})

  LEZ sequencer      {d['sequencer']}
  LEZ account        {d['account']}  (curator of markets 1 and 2, operator of vaults {d['vault']} and {v2.get('vault')}, depositor)
  LEZ wallet         {d['lezWallet']['home']}  (wallet_config.json, storage.json; empty password)
  zxmr program       {d['programs']['zxmr']}
  attestation        {d['programs']['attestation']}  (image id {d['attestationImageId']})
  token / ata        {d['programs']['token']} / {d['programs']['ata']}
  price feed         {d['programs'].get('feed')}  (manual, testnet only: XMR in the token and in LGO, kept fresh)
  monerod (regtest)  {d['monerod']}, a block every {interval} s (--interval)
  Monero wallets     reserve and reserve2 (operator), depositor (user); password "{w['password']}"
                     reserve   {w['reserve']['address']}
                     reserve2  {w.get('reserve2', {}).get('address')}
                     depositor {w['depositor']['address']}
  market 1 (collateral: the token, or LEZ's native token, LGO), vault {d['vault']} (token collateral),
  deposit {d['deposit']} (1.5 zXMR-1 minted to the account),
  redemption {d.get('redemption')} (0.5 zXMR-1 burned, paid to the depositor wallet and justified)
  market 2 (collateral: LEZ's native token only), vault {n.get('vault')} (400 LGO after a 100 LGO withdrawal),
  deposit {n.get('deposit')} (native bond, 1 zXMR-2 minted), redemption {n.get('redemption')} (0.5 zXMR-2, paid and justified)
  market 2's native escrow     {n.get('escrow')}

  proof of work      {"verified optimistically, by fraud proofs (FraudProof)" if d.get('pow') == 'FraudProof' else "devnet mode (Unchecked): headers taken as relayed"}
  relayer            the account, in the daemon (autoRelay){'' if not d.get('watcher') else f'''
  watcher            {d['watcher']['account']}  (a second daemon, autoWatch)
                     LOGOSCTL_CONFIG_DIR={d['watcher']['logosctlConfigDir']} HOME={d['watcher']['home']}'''}

  zxmr_module configure        {json.dumps(d['zxmrModuleConfig'])}
  monero_attestation_module    {json.dumps(d['attestationModuleConfig'])}
                               (Basecamp's: the watcher's account; the daemon relays with {json.dumps(d.get('relayerModuleConfig'))})
  logosctl                     LOGOSCTL_CONFIG_DIR={d['logosctlConfigDir']} HOME={d['home']} {d['logosctl']}

  a false claim to challenge:  tools/demo-forge.sh --dir {d['dir'].rsplit('/run', 1)[0]}

  mine:  tools/demo-mine.sh --dir {d['dir'].rsplit('/run', 1)[0]} N
  stop:  tools/demo-down.sh --dir {d['dir'].rsplit('/run', 1)[0]}
""")
EOF
