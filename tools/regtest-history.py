#!/usr/bin/env python3
"""Mine a regtest monerod's first blocks with timestamps in the past, spaced
as Monero's target block time, so the chain's difficulty stays 1.

  regtest-history.py <monerod url> <blocks> <address> [<spacing s>]

monerod runs without --fixed-difficulty, so its proof of work is Monero's: a
block's RandomX hash must meet the difficulty Monero's algorithm gives from
the last 720 blocks' timestamps, the rule a FraudProof attestation checks
claims against. `generateblocks` stamps blocks with the wall clock, so
hundreds of them in a few seconds would push that difficulty out of reach.
These blocks are built from block templates, stamped `spacing` seconds
apart (default 120, Monero's target) and ending `spacing` seconds ago, so
the difficulty stays 1 and any nonce meets it; later blocks, mined with
`generateblocks` at the wall clock, meet a difficulty that rises slowly as
they fill the window, and monerod grinds their nonces for real.
"""

import json
import sys
import time
import urllib.request


def rpc(url, method, params):
    body = json.dumps({"jsonrpc": "2.0", "id": "0", "method": method, "params": params}).encode()
    req = urllib.request.Request(url + "/json_rpc", body, {"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        out = json.load(r)
    if "error" in out:
        raise SystemExit(f"{method}: {out['error']}")
    return out["result"]


def varint(b, i):
    n = shift = 0
    while True:
        x = b[i]
        i += 1
        n |= (x & 0x7F) << shift
        shift += 7
        if not x & 0x80:
            return n, i


def enc(n):
    out = bytearray()
    while True:
        x = n & 0x7F
        n >>= 7
        out.append(x | (0x80 if n else 0))
        if not n:
            return bytes(out)


def main():
    url, blocks, address = sys.argv[1], int(sys.argv[2]), sys.argv[3]
    spacing = int(sys.argv[4]) if len(sys.argv) > 4 else 120
    start = int(time.time()) - (blocks + 1) * spacing
    for k in range(blocks):
        t = rpc(url, "get_block_template", {"wallet_address": address, "reserve_size": 0})
        if t["difficulty"] != 1:
            raise SystemExit(f"difficulty {t['difficulty']} at height {t['height']}: not a fresh regtest chain")
        blob = bytes.fromhex(t["blocktemplate_blob"])
        _, i = varint(blob, 0)  # major version
        _, i = varint(blob, i)  # minor version
        _, j = varint(blob, i)  # timestamp
        blob = blob[:i] + enc(start + k * spacing) + blob[j:]
        rpc(url, "submit_block", [blob.hex()])
    print(rpc(url, "get_info", {})["height"])


if __name__ == "__main__":
    main()
