#!/usr/bin/env bash
# Stops what tools/demo-up.sh left running: the relayer, the logosctl daemon
# (and the watcher's, on a FraudProof attestation),
# the sequencer and monerod, each by its PID file (and the daemon through
# logosctl). The run's state stays in DIR/run; `demo-up.sh --fresh` replaces it.
#
# Usage: tools/demo-down.sh [--dir DIR]
set -uo pipefail

dir=${TMPDIR:-/tmp}/zxmr-demo
[ "${1:-}" = --dir ] && dir=$2
run=$dir/run
[ -d "$run" ] || { echo "no demo in $dir" >&2; exit 1; }

# stop <name> <expected command>: the PID in run/<name>.pid, if it is still that command.
stop() {
  local f=$run/$1.pid pid
  [ -f "$f" ] || return 0
  pid=$(cat "$f")
  if kill -0 "$pid" 2> /dev/null && tr '\0' ' ' < "/proc/$pid/cmdline" | grep -q -- "$2"; then
    kill "$pid"
    for _ in $(seq 30); do kill -0 "$pid" 2> /dev/null || break; sleep 1; done
    kill -0 "$pid" 2> /dev/null && kill -9 "$pid"
    echo "stopped $1 ($pid)"
  fi
  rm -f "$f"
}

stop relay demo-relay.sh
# The daemon, through logosctl (demo.json names it; a run that failed early has
# only the default one module/e2e/logosctl.sh fetches).
if [ -f "$run/demo.json" ]; then
  ctl=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["logosctl"])' "$run/demo.json")
else
  ctl=${LOGOSCTL:-${XDG_CACHE_HOME:-$HOME/.cache}/zxmr-e2e/logosctl-0.4.0/squashfs-root/AppRun}
fi
if [ -d "$run/session" ] && [ -x "$ctl" ]; then
  LOGOSCTL_CONFIG_DIR=$run/session HOME=$run/home "$ctl" daemon stop > /dev/null 2>&1 && echo "stopped the logosctl daemon"
fi
if [ -d "$run/watcher/session" ] && [ -x "$ctl" ]; then
  LOGOSCTL_CONFIG_DIR=$run/watcher/session HOME=$run/watcher/home "$ctl" daemon stop > /dev/null 2>&1 \
    && echo "stopped the watcher's logosctl daemon"
fi
stop sequencer sequencer_service
stop monerod monerod
