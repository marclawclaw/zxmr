---
name: verify-reserve-backing
description: Model-check zxmr-core's reserve bookkeeping over every order of steps (spends, redemptions, defaults, handovers, reports, slashes, liquidations, deposits, reorganisations). Use before committing a change to crates/zxmr-core/src, above all spend.rs, vault.rs, redeem.rs, deposit.rs, handover.rs, liquidation.rs or state.rs, and to reproduce or rule out a suspected ordering bug.
---

# Verify that a vault's reserve covers what it owes

**The property.** The XMR the bridge watches for an active vault always covers the zXMR that vault owes.

**The harm if it breaks.** An operator can take XMR out of its reserve, nobody can report the spend, and it keeps its collateral while holders are left with unbacked zXMR.

The check calls the real `zxmr_core::Bridge` through every order of steps within fixed bounds. There is no separate model of the bridge to keep in step. Only Monero is modelled: a fixed menu of transactions that get mined or orphaned.

## Does my change need it?

Yes, if it touches `crates/zxmr-core/src` or the `monero-lightclient` pin in `Cargo.toml`. No, if it touches only `module/`, `ui/`, `docs/` or `tools/`.

| Scenario | Covers (in `crates/zxmr-core/src`) |
| --- | --- |
| `redemptions` | `redeem.rs`; `spend.rs`: `justify_spend`, `plan_spend`, `apply_spend`, `report_spend`, `slash`, `forfeit`; `vault.rs`: `release_output`, `register_surplus_output`, `close_vault`; `liquidation.rs`: `redeem_liquidated`, `sweep_liquidated` |
| `wrong_amounts` | `spend.rs`: `prove_spend_output` |
| `handovers` | `handover.rs`, and the handover arms of `spend.rs` |
| `justified_in_steps` | `spend.rs`: `open_justification`, `claim_spend_output`, `register_change_key_image`, `settle_justification`, `cancel_justification` |
| `liquidated_under_the_ratio`, `liquidated_while_handing_over` | `liquidation.rs`: `flag_undercollateralized`, `liquidate_undercollateralized`, `liquidate`, `convert_to_theft`, `shortfall_stake`; `state.rs`: `check_payouts`, `liquidation_share` |
| `leaving` | `vault.rs`: `leave`; `liquidation.rs`: `announce_settlement`, `settle_exit`, `liquidate_exited` |
| `deposits` | `deposit.rs` |
| `reorganisations`, `known_gap_release_after_a_reorganisation` | `spend.rs`: `report_spend`, `undo_justification` |

Every scenario also runs `state.rs`: `fold`, `check_deadline`, `settle`, `pay_out`.

## Run it

```sh
.claude/skills/verify-reserve-backing/check.sh                       # everything: about 1 minute after the build
.claude/skills/verify-reserve-backing/check.sh --exact redemptions   # one scenario
```

It needs only cargo; `Cargo.lock` pins the rest. A pass ends with `test result: ok`, and each scenario prints `holds in all N states`. The search always runs to the end of its bounds: a scenario that grows past `MAX_STATES` fails.

Look at the `taken:` counts too. If your change adds or alters an operation and its step is missing there, the pass says nothing about it.

## Read a failure

A failure names the property and lists the fewest steps that break it, each with the function it calls. Tell it to the user as that story, not as test output.

| Starts with | Means |
| --- | --- |
| `backing` | the property above broke |
| `counters` | a vault's counter (`held`, `to_be_redeemed`, `handing_over`, ...) is not the sum of its records |
| `escrow`, `supply` | collateral in escrow, or zXMR in circulation, is not what the records say |
| `finished` | a closed or swept vault still owes something |
| `refusal` | a refused call changed the state |
| `panic` | the bridge panicked: on LEZ the transaction can never go through |

Then decide which it is:

1. **A real bug.** Each step is something its caller could do, and the last one does harm. Write the steps as a test in `crates/zxmr-core/tests/regressions.rs` with the `World` helpers. If it fails there too, the bug is real. Report it, or fix your change.
2. **An error in the check.** A step could not happen on Monero (look at `chain.rs`: `can_mine`, `is_leaf`), or a property reads a field whose meaning you changed on purpose (`properties.rs`). Fix the check and say so in the commit.

Never make a failure go away by dropping a step, a transaction or a property. If you are not sure which case it is, treat it as a bug and ask.

## Known findings

The check expects both of these, and fails when one disappears so that its exception gets removed.

* **A panic when a paid handover is justified late.** Vault 0 pays an accepted handover on Monero, but is liquidated before it justifies the payment; a price move is enough, no theft is needed. Holders then burn its zXMR with `redeem_liquidated`, which ignores `handing_over`. `justify_spend` or `settle_justification` now underflows at `v.issued -= plan.handed_amount` in `apply_spend`. The operator cannot show that it paid, so it loses the handover bond, and the accepting vault keeps the XMR without the obligation. When it is fixed, delete `State::known_panic`, `Scenario::known_panic` and their uses.
* **Release after a reorganisation.** `docs/spec.md` (`ReportSpend`, Effects) documents it: change from an orphaned spend still counts in `held`, so `release_output` can let real XMR go unwatched. It takes a reorganisation deeper than `min_confirmations`. `known_gap_release_after_a_reorganisation` prints the steps. When it is fixed, delete that test and set `on_monero: true` in `reorganisations`.

## What a pass does not say

* **Bounds.** One market, two vaults, one collateral token, 4 XMR at the start; at most two redemptions of 1 XMR, one handover of 2 XMR, one deposit of 1 XMR and one orphaned transaction, not all in the same scenario. Time moves in steps of 1 h or 31 h, and the price has two values. `reserve_model.rs` has each scenario's bounds.
* **Assumed.** Somebody reports every theft in time. Payment and key image proofs are sound: the menu's proofs are verified once, then reused through `set_checked`. The attestation is right and never stalls.
* **Left out.** Curator changes (`market.rs`), `withdraw_collateral`, `add_collateral`, `draw_stake`, several markets, Monero transactions with an `unlock_time`, the wire format, the LEZ program in `program/`, and whether a payout is the right amount or arrives in the end.

## Keep it in step with the code

**Last confirmed at commit `d054cc4`.** See what changed since:

```sh
git log --oneline d054cc4..HEAD -- crates/zxmr-core/src Cargo.toml
```

If that lists commits, read them against the table above before you trust a pass. The code that runs is always current, but a new operation, status or field is not explored until you add it:

* a new operation: a `Step` in `crates/zxmr-core/tests/reserve_model/steps.rs`, in `steps`, `call` and `tell`;
* a new kind of transaction: a name in `Menu::new` in `reserve_model/chain.rs`;
* a new counter or status: `reserve_model/properties.rs`;
* a new combination or bound: a scenario in `reserve_model.rs`. If it passes `MAX_STATES`, split it.

After changing the check itself, prove that it can still fail (about 5 minutes):

```sh
.claude/skills/verify-reserve-backing/broken.py
```

It breaks the bridge in 11 ways in a copy, and every line must say `caught`. Add a variant for each check you add to the bridge.

Move the commit above forward only when `check.sh` passes and you have confirmed that the table, the steps and the properties describe the code at the new commit.
