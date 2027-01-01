#!/usr/bin/env bash
# A released Logos Basecamp with zXMR's nightly installed and set up against a
# devnet that tools/demo-up.sh started, for dogfooding without building
# anything: the Basecamp release (AppImage, checked against its sha256 and run
# extracted, so no FUSE), the nightly catalogue's apps (φ zXMR, φ Monero Wallet,
# φ LEZ App and what they need, installed with logosctl as Basecamp's own
# installer would), then, from the devnet's run/demo.json:
#
#   zXMR         network regtest, the bridge and feed programs and the devnet's
#                own image ids (its guests are built on this machine, not the
#                reviewed builds); no account chosen for any role
#   attestation  the devnet's, no account, automatic watching on, automatic
#                relaying and defending off
#   Monero       the regtest node as your own node (no "Connect to stagenet"
#                card), the Monero Wallet on regtest, the devnet's depositor and
#                reserve wallets (password "pw")
#   LEZ          a copy of the devnet's LEZ wallet (empty password) with one
#                labelled, funded account per role (tools/demo-accounts.sh),
#                and the LEZ App pointed at it
#
# Then, in Basecamp: unlock the LEZ App, select each role's account in zXMR,
# open a Monero wallet. See docs/demo.md ("Basecamp from the nightly").
#
# Usage: tools/demo-basecamp.sh [--dir DIR] [--demo DEMO_DIR] [--start]
#   DIR        default ${TMPDIR:-/tmp}/zxmr-basecamp: basecamp-<version>/ (the
#              release, kept), data/ (Basecamp's data directory, --user-dir),
#              install/ (logosctl's session for the install), basecamp.log/.pid
#   DEMO_DIR   tools/demo-up.sh's --dir (default ${TMPDIR:-/tmp}/zxmr-demo); its
#              devnet must be running
#   --start    start Basecamp once set up (on $WAYLAND_DISPLAY, or X)
# Environment:
#   BASECAMP_VERSION  default 0.4.2 (a logos-co/logos-basecamp release)
#   CATALOG           default zXMR's nightly catalogue
#   ROLE_AMOUNT       native tokens each role account gets, in base units
#                     (default 1000000000000, 1000 LGO)
#   LEZ_APP_CONF      the LEZ App's settings file (default
#                     ~/.config/Logos/ExecutionZoneWalletUI.conf; it is per user,
#                     not per data directory: the previous one is kept as .bak)
#   QT_SCALE_FACTOR   passed on to Basecamp with --start
#
# Safe to run again: the release and the installed apps are kept (delete
# data/plugins to reinstall, e.g. a newer nightly), the configs and the wallets
# are written again, and the LEZ wallet copy is made again only if it is missing
# (it holds the role accounts). After a new devnet (demo-up --fresh), delete
# data/ or at least data/lez-wallet. Basecamp must not be running on data/.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
dir=${TMPDIR:-/tmp}/zxmr-basecamp
demo=${TMPDIR:-/tmp}/zxmr-demo
start_it=0
while [ $# -gt 0 ]; do
  case $1 in
    --dir) dir=$2; shift 2 ;;
    --demo) demo=$2; shift 2 ;;
    --start) start_it=1; shift ;;
    *) sed -n 2,48p "$0" | sed 's/^# \{0,1\}//' >&2; exit 2 ;;
  esac
done
version=${BASECAMP_VERSION:-0.4.2}
catalog=${CATALOG:-https://github.com/marclawclaw/zxmr/releases/download/nightly/logos-repo.json}
conf=${LEZ_APP_CONF:-$HOME/.config/Logos/ExecutionZoneWalletUI.conf}
mkdir -p "$dir"
dir=$(cd "$dir" && pwd)
data=$dir/data
summary=$demo/run/demo.json
log() { printf '\n=== demo-basecamp: %s\n' "$*" >&2; }
die() { echo "demo-basecamp: $*" >&2; exit 1; }

[ -f "$summary" ] || die "no devnet in $demo (tools/demo-up.sh --dir $demo first)"
curl -fs "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["monerod"])' "$summary")/get_info" > /dev/null \
  || die "the devnet's monerod does not answer: is the devnet in $demo running?"
for p in /proc/[0-9]*; do
  if tr '\0' ' ' < "$p/cmdline" 2> /dev/null | grep -q -- "LogosBasecamp --user-dir $data\( \|$\)"; then
    die "Basecamp is running on $data (pid ${p#/proc/}): quit it first"
  fi
done

# ------------------------------------------------------------------ Basecamp
log "Basecamp $version"
app=$dir/basecamp-$version
if [ ! -x "$app/squashfs-root/AppRun" ]; then
  mkdir -p "$app"
  base=https://github.com/logos-co/logos-basecamp/releases/download/$version
  # The asset names carry a short commit; the checksum file lists them.
  shaname=$(gh release view "$version" -R logos-co/logos-basecamp --json assets --jq '.assets[].name' 2> /dev/null \
    | grep -E '\.sha256$' | head -1 || true)
  [ -n "$shaname" ] || die "cannot list Basecamp $version's assets (gh release view); download it by hand into $app"
  curl -fsSL -o "$app/$shaname" "$base/$shaname"
  image=$(grep -oE '[^ *]+-x86_64\.AppImage' "$app/$shaname" | head -1)
  [ "$(uname -m)" = x86_64 ] || image=$(grep -oE '[^ *]+-aarch64\.AppImage' "$app/$shaname" | head -1)
  curl -fsSL -o "$app/$image" "$base/$image"
  (cd "$app" && grep -F "$image" "$shaname" | sha256sum -c -)
  chmod +x "$app/$image"
  (cd "$app" && "./$image" --appimage-extract > /dev/null)
fi

# ------------------------------------------------------------------ the apps
if [ ! -d "$data/plugins/zxmr_ui" ]; then
  log "the nightly's apps, with logosctl"
  cache=${XDG_CACHE_HOME:-$HOME/.cache}/zxmr-e2e/logosctl-0.4.0
  if [ ! -x "$cache/squashfs-root/AppRun" ]; then
    mkdir -p "$cache"
    curl -fsSL -o "$cache/logosctl.tar.gz" \
      https://github.com/logos-co/logos-logoscore-cli/releases/download/0.4.0/logosctl-x86_64-linux.tar.gz
    echo "3b466ff4053c0a5fb70d8a7c8dd4b435a6910fe6e5f6e5e9f7e3e14e224d4349  $cache/logosctl.tar.gz" | sha256sum -c -
    tar -xzf "$cache/logosctl.tar.gz" -C "$cache"
    (cd "$cache" && ./logosctl-x86_64.AppImage --appimage-extract > /dev/null)
  fi
  C=$cache/squashfs-root/AppRun
  rm -rf "$dir/install"
  export LOGOSCTL_CONFIG_DIR=$dir/install
  mkdir -p "$LOGOSCTL_CONFIG_DIR"
  "$C" daemon start --detach > /dev/null
  trap '"$C" daemon stop > /dev/null 2>&1 || true' EXIT
  "$C" catalog source http > /dev/null
  "$C" catalog add "$catalog" > /dev/null
  "$C" catalog refresh > /dev/null
  # The downloader has been seen to leave out one package's file; a second try fetches it.
  "$C" --json install zxmr_ui phi_monero_wallet_ui phi_lez_wallet_ui -y > "$dir/install.json" \
    || "$C" --json install zxmr_ui phi_monero_wallet_ui phi_lez_wallet_ui -y > "$dir/install.json" \
    || die "install from $catalog: $(cat "$dir/install.json")"
  "$C" daemon stop > /dev/null
  trap - EXIT
  unset LOGOSCTL_CONFIG_DIR
  mkdir -p "$data"
  rm -rf "$data/modules" "$data/plugins"
  cp -a "$dir/install/modules" "$dir/install/plugins" "$data/"
  ls "$data/modules" "$data/plugins" >&2
fi

# ------------------------------------------------------------------ configs
# A module keeps its data in data/module_data/<module>/<instance id>/ and
# reuses the directory it finds there, so one made before its first start is
# the one it uses.
log "the devnet's settings, the Monero wallets and the LEZ wallet"
python3 - "$summary" "$data" "$catalog" << 'EOF'
import glob, json, os, secrets, shutil, sys
summary, data, catalog = sys.argv[1:]
d = json.load(open(summary))

def mdir(name):
    found = sorted(glob.glob(f"{data}/module_data/{name}/*/"))
    if found:
        return found[0].rstrip("/")
    path = f"{data}/module_data/{name}/{secrets.token_hex(6)}"
    os.makedirs(path)
    return path

def write(path, value):
    with open(path, "w") as f:
        json.dump(value, f, indent=2)
    print("wrote", path, file=sys.stderr)

# The nightly catalogue beside Logos's own, so a new nightly shows as an update.
write(f"{mdir('package_downloader')}/repositories.json", {
    "schemaVersion": 1, "downloadSource": "http", "followIncludes": True,
    "defaultDisabled": False, "defaultRemoved": False,
    "repositories": [{"enabled": True, "url": catalog}]})

# zXMR: the devnet's programs, no account for any role (the person selects them).
zp = f"{mdir('zxmr_module')}/zxmr.json"
z = json.load(open(zp)) if os.path.exists(zp) else {}
z.update(d["zxmrModuleConfig"])
z.update(account="", accounts={r: "" for r in ("curator", "operator", "oracle", "user")})
z.pop("accountChoices", None)
z.setdefault("allowMutable", False)
write(zp, z)

# The attestation: no account, watching only.
a = dict(d["attestationModuleConfig"])
a.update(account="", autoRelay=False, autoDefend=False, autoWatch=True, batch=0)
a.setdefault("allowMutable", False)
write(f"{mdir('monero_attestation_module')}/monero_attestation.json", a)

# The regtest node as the person's own node; the other networks keep the module's defaults.
np_ = f"{mdir('monero_node_module')}/monero_nodes.json"
nodes = json.load(open(np_)) if os.path.exists(np_) else {}
nodes["regtest"] = {"url": d["monerod"], "username": "", "proxyRequired": False, "timeoutSecs": 8,
                    "trusted": False, "source": "external", "mode": "remote", "own": True,
                    "reachThroughTor": True}
write(np_, nodes)

# The Monero Wallet on regtest, with the devnet's depositor and reserve.
src = glob.glob(f"{d['logosctlConfigDir']}/data/phi_monero_wallet_core_module/*/wallets")[0]
dst = f"{mdir('phi_monero_wallet_core_module')}/wallets"
os.makedirs(dst, exist_ok=True)
for name in ("depositor", "reserve"):
    for f in (name, f"{name}.keys"):
        shutil.copy2(f"{src}/{f}", f"{dst}/{f}")
backend = mdir("phi_monero_wallet_backend")
wj = f"{backend}/wallets.json"
wallets = json.load(open(wj)) if os.path.exists(wj) else {}
for name in ("depositor", "reserve"):
    wallets[name] = {"network": "regtest", "label": "", "viewOnly": False, "restoreHeight": 0,
                     "address": d["moneroWallets"][name]["address"]}
write(wj, wallets)
write(f"{backend}/settings.json", {"activeNetwork": "regtest"})
EOF

# The LEZ wallet: the devnet's, with a funded account per role. The role
# accounts are made in the full copy, and only then is the copy trimmed to the
# accounts worth listing: a wallet derives a new account at the first chain
# index it does not hold, so one made after trimming would take an index the
# devnet already uses (in the devnet's wallet, index 0 is the bridge program's
# id), and could not sign.
lez=$data/lez-wallet
if [ ! -f "$lez/storage.json" ]; then
  mkdir -p "$lez"
  home=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["lezWallet"]["home"])' "$summary")
  cp "$home/wallet_config.json" "$home/storage.json" "$lez/"
  chmod 600 "$lez/storage.json"
  payer=$(python3 -c '
import json, sys
A = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
n, s = int(json.load(open(sys.argv[1]))["account"], 16), ""
while n: n, r = divmod(n, 58); s = A[r] + s
print(s)' "$summary")
  WALLET=${WALLET:-$demo/build/lez-bin/bin/wallet} "$root/tools/demo-accounts.sh" "$lez" "$payer" "${ROLE_AMOUNT:-1000000000000}"
  python3 - "$summary" "$lez/storage.json" << 'EOF'
import json, sys
A = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
def b58(h):
    n, s = int(h, 16), ""
    while n: n, r = divmod(n, 58); s = A[r] + s
    return s
d, path = json.load(open(sys.argv[1])), sys.argv[2]
st = json.load(open(path))
keep_ids = {v["Public"] for v in st.get("labels", {}).values() if "Public" in v}
second = (d.get("secondAccount") or {}).get("account")
if second: keep_ids.add(b58(second))
before = len(st["key_chain"]["accounts"])
st["key_chain"]["accounts"] = [a for a in st["key_chain"]["accounts"]
    if (lambda k, v: k != "Public" or v.get("chain_index") == [] or v.get("account_id") in keep_ids)(*next(iter(a.items())))]
with open(path, "w") as f: json.dump(st, f, indent=2)
print(f"LEZ wallet: {before} accounts -> {len(st['key_chain']['accounts'])}", file=sys.stderr)
EOF
fi

mkdir -p "$(dirname "$conf")"
new=$(printf '[General]\nconfigPath=%s/wallet_config.json\nlastSequencer=%s\nstoragePath=%s/storage.json\n' \
  "$lez" "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["sequencer"])' "$summary")" "$lez")
if [ -f "$conf" ] && [ "$(cat "$conf")" != "$new" ]; then cp "$conf" "$conf.bak"; fi
printf '%s\n' "$new" > "$conf"
echo "the LEZ App opens $lez ($conf)" >&2

# ------------------------------------------------------------------ start
if [ "$start_it" = 1 ]; then
  log "starting Basecamp"
  setsid "$app/squashfs-root/AppRun" --user-dir "$data" > "$dir/basecamp.log" 2>&1 < /dev/null &
  echo $! > "$dir/basecamp.pid"
  echo "Basecamp: pid $(cat "$dir/basecamp.pid"), log $dir/basecamp.log" >&2
fi

cat << EOF

Basecamp $version with zXMR's nightly, set up for the devnet in $demo
  start     $app/squashfs-root/AppRun --user-dir $data
  LEZ App   Unlock (empty password): roles Oracle, Relayer, Curator, Operator, User, labelled and funded.
            Do not make new accounts in this wallet: they could take an index the devnet uses.
  zXMR      on each role's pages, Select account
  Monero    open depositor or reserve, password pw (regtest)
EOF
