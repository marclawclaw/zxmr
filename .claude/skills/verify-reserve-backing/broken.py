#!/usr/bin/env python3
"""Break the bridge in a copy, one check at a time, and show the model checker
catches each: broken.py [name...]. Run it after changing the checker itself.
The working tree is not touched."""
import concurrent.futures
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
SRC = "crates/zxmr-core/src/"

# name: (file, code as it is, code broken, scenario, the property that must break)
BROKEN = {
    "release without the cover check": (
        "vault.rs",
        "if u128::from(held) < u128::from(v.issued) + u128::from(v.to_be_redeemed) {",
        "if false {",
        "redemptions", "panic"),
    "a spend justified with an output unclaimed": (
        "spend.rs",
        "(spends && claims.len() != pending.outputs as usize)",
        "(spends && claims.len() > pending.outputs as usize)",
        "justified_in_steps", "backing"),
    "a redemption paid the wrong amount": (
        "spend.rs", "if out.amount != r.amount {", "if false {", "wrong_amounts", "backing"),
    "late payments beyond what defaults left": (
        "spend.rs",
        "v.left_over.checked_sub(late_amount).ok_or(Error::WouldUnderback)?",
        "v.left_over.saturating_sub(late_amount)",
        "deposits", "backing"),
    "a handover paid the wrong amount": (
        "spend.rs", "if out.amount != h.amount {", "if false {", "wrong_amounts", "backing"),
    "a cancelled handover settled": (
        "spend.rs",
        "if !matches!(h.status, HandoverStatus::Accepted { to: t, .. } if t == to) {",
        "if false {",
        "justified_in_steps", "panic"),
    "a reorganisation that forgets the redemption": (
        "spend.rs",
        "v.to_be_redeemed = v.to_be_redeemed.saturating_add(owed);",
        "let _ = owed;",
        "reorganisations", "counters"),
    "a cancelled handover still set aside": (
        "handover.rs",
        'self.vaults.get_mut(&h.from).expect("checked").handing_over -= h.amount;',
        "",
        "handovers", "counters"),
    "holders burning what a paid handover needs": (
        "liquidation.rs",
        "if amount > v.issued - v.handing_over {",
        "if amount > v.issued {",
        "liquidated_while_handing_over", "counters"),
    "a slash that keeps the capped rate's stake": (
        "liquidation.rs",
        'self.markets.get_mut(&market).expect("market").stake += l.stake_left;',
        "",
        "liquidated_under_the_ratio", "escrow"),
    "a sweep before everyone is paid": (
        "liquidation.rs",
        "if v.obligations() > 0 || v.to_be_received > 0 {",
        "if false {",
        "leaving", "finished"),
    "a defaulted deposit still to be issued": (
        "deposit.rs",
        'self.vaults.get_mut(&vault).expect("checked").to_be_issued -= credit;',
        "",
        "deposits", "counters"),
}


WORKERS = 4


def catches(worker, names):
    """Break and check `names` one after the other, in a copy and a build of
    this worker's own. Returns (name, whether it was caught, what to print)."""
    results = []
    env = {**os.environ, "CARGO_TARGET_DIR": str(ROOT / f"target/broken/{worker}")}
    with tempfile.TemporaryDirectory(prefix="zxmr-broken-") as tmp:
        copy = pathlib.Path(tmp) / "zxmr"
        shutil.copytree(ROOT, copy, ignore=shutil.ignore_patterns("target", ".git", "node_modules"))
        for name in names:
            file, whole, broken, scenario, prop = BROKEN[name]
            path = copy / SRC / file
            code = path.read_text()
            if code.count(whole) != 1:
                results.append((name, False, f"{file} has {code.count(whole)} of the code to break: update BROKEN"))
                continue
            path.write_text(code.replace(whole, broken))
            run = subprocess.run(
                [copy / ".claude/skills/verify-reserve-backing/check.sh", "--exact", scenario],
                capture_output=True, text=True, env=env)
            path.write_text(code)
            out = run.stdout + run.stderr
            found = re.search(r"^[\w ]+: ((\w+)[\w ]*: .*)\n((?:  \d+\. .*\n?)+)", out, re.M)
            if run.returncode != 0 and found and found[2] == prop:
                results.append((name, True, f"{found[1]}\n{found[3]}"))
            else:
                results.append((name, False, f"expected {prop!r} to break\n{out[-1500:]}"))
    return results


def main():
    names = sys.argv[1:] or list(BROKEN)
    if unknown := [n for n in names if n not in BROKEN]:
        sys.exit(f"no broken variant {unknown}; there are {list(BROKEN)}")
    missed = []
    with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
        for results in pool.map(catches, range(WORKERS), [names[w::WORKERS] for w in range(WORKERS)]):
            for name, caught, told in results:
                print(f"{'caught' if caught else 'MISSED'}  {name} ({BROKEN[name][3]}): {told}")
                if not caught:
                    missed.append(name)
    if missed:
        sys.exit(f"missed: {', '.join(missed)}")


main()
