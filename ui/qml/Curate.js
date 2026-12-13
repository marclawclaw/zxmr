.pragma library
.import "Zxmr.js" as Z

// What the Curate pages need beyond Zxmr.js: the curator's instructions as
// `zxmr_module.submit` takes them, with what each one does and when, a market's
// health, and each vault's next duty. Nothing of Qt is in it, so the tests call
// it directly.
//
// The program's curator operations (crates/zxmr-core/src/market.rs):
//
//   at once            lower_cap, raise_min_stake, retire_collateral,
//                      remove_operator; add_stake (anyone)
//   on the timelock    propose { ApproveOperator | SetParams | ListCollateral |
//                      SetFeed | Unstake }, then anyone's execute once it is
//                      due and before it expires (a second timelock later);
//                      cancel_change (curator) drops a proposal
//   the feed's own     a collateral's price is a feed account of its own (a price-feed
//                      program's, Relay · Oracle), read by the bridge at every use; a
//                      curator names it (ListCollateral, SetFeed), nobody sets a price here
//   fixed              the market's attestation and exposure cap (ChainSource),
//                      a listing's ratios (retire it and list the token again)
//
// A plan is `{ ix, raw, mode, title, summary, effect, caveats }`, or `{ error }`
// while the input is not an instruction yet. `mode` is "now" or "timelock".
// `raw` names the instruction's decimal-string fields to write as JSON
// numbers digit for digit (Z.instructionJson). `env` is `{ now, names, meta }`:
// the program's clock (ms), the accounts' names and the tokens' symbols and
// decimals the view knows.

var MAX_RATIO_BPS = 1000000
var MAX_PERIOD = Math.pow(2, 48)
var MAX_COLLATERALS = 16
var EVIDENCE_MARGIN_BLOCKS = 1440
var HOUR = 3600000

// ── The market's parameters ─────────────────────────────────────────────

// Each parameter of MarketParams, in the order the page shows them. `kind`:
// bps (typed as a percentage), time (typed in hours, or in days where `unit` says so:
// the periods that are whole days by default), count, xmr.
var PARAMS = [
    { group: "Fees and bonds", items: [
        { key: "curator_fee_bps", label: "Curator fee", kind: "bps",
          help: "What you earn on each deposit, as a share of its value. It comes out of the depositor's bond, beside the operator's fee, so it is at most the highest bond." },
        { key: "max_bond_bps", label: "Highest bond", kind: "bps",
          help: "The most a depositor is asked to bond, as a share of the deposit's value: the operator's fee and the curator fee both come out of it, and the rest is returned." },
        { key: "handover_bond_bps", label: "Handover bond", kind: "bps",
          help: "What an operator locks (a share of the collateral backing the amount) when it asks to hand its obligations to another vault. It compensates the new vault if the old one never pays, and is returned once it pays." }
    ] },
    { group: "First-loss stake", items: [
        { key: "min_stake_bps", label: "Stake minimum", kind: "bps",
          help: "How much first-loss stake the market needs per unit of zXMR in circulation, valued at the stake token's feed price. Below it the market takes no deposits." }
    ] },
    { group: "Penalties", items: [
        { key: "penalty_bps", label: "Default penalty", kind: "bps",
          help: "The premium over the XMR's value that a user is paid, in collateral, when an operator defaults on a redemption or is liquidated." },
        { key: "removal_penalty_bps", label: "Removal penalty", kind: "bps",
          help: "Extra premium when a removed or leaving vault is liquidated at its deadline." },
        { key: "reporter_reward_bps", label: "Reporter reward", kind: "bps",
          help: "The share of a slashed vault's collateral paid to whoever reported the spend. At most 100%." }
    ] },
    { group: "Periods", items: [
        { key: "deposit_period", unit: "days", label: "Time to pay a deposit", kind: "time", help: "Time a user has to pay a deposit." },
        { key: "payment_grace", label: "Payment grace", kind: "time",
          help: "Extra time after a payment deadline before anyone may cancel, so a late payment can gather its confirmations." },
        { key: "key_image_period", unit: "days", label: "Time to register a key image", kind: "time", help: "Time an operator has to register a deposit's or handover's key image." },
        { key: "redemption_period", unit: "days", label: "Time to pay a redemption", kind: "time", help: "Time an operator has to pay a redemption." },
        { key: "justification_period", unit: "days", label: "Time to justify a spend", kind: "time", help: "Time an operator has to justify a reported spend." },
        { key: "handover_period", unit: "days", label: "Time to pay a handover", kind: "time", help: "Time an old vault has to pay an accepted handover." },
        { key: "removal_notice", unit: "days", label: "Removal notice", kind: "time",
          help: "Time an operator who leaves, or is removed, has to wind its vault down before anyone may liquidate it." },
        { key: "max_price_age", label: "Oldest price accepted", kind: "time", help: "How old a feed's price may be and still be used. Past it, deposits and liquidations wait for a new price." },
        { key: "max_chain_lag", label: "Monero lag allowed", kind: "time",
          help: "How far the attestation's tip may trail LEZ time before the chain counts as behind and deadlines wait." },
        { key: "liquidation_delay", label: "Liquidation delay", kind: "time",
          help: "Time between flagging an under-collateralised vault and liquidating it. Zero liquidates at once." },
        { key: "timelock", unit: "days", label: "Timelock", kind: "time",
          help: "The delay before one of your changes takes effect, so holders and operators who disagree can leave first." }
    ] },
    { group: "Confirmations and sizes", items: [
        { key: "min_confirmations", label: "Monero confirmations", kind: "count", help: "Confirmations a Monero transaction needs." },
        { key: "redemptions_per_period", label: "Redemptions per period", kind: "count",
          help: "How many redemptions a vault must pay per redemption period; more queue up." },
        { key: "max_spend_fee", label: "Highest Monero fee on a spend", kind: "xmr", help: "The highest Monero fee a spend of reserve outputs may pay." },
        { key: "min_amount", label: "Smallest amount", kind: "xmr", help: "The smallest deposit, redemption or handover." }
    ] }
]

// The unit a time parameter is typed in, in milliseconds.
function unitMs(f) {
    return f.unit === "days" ? 24 * HOUR : HOUR
}

function paramField(key) {
    for (var g = 0; g < PARAMS.length; ++g)
        for (var i = 0; i < PARAMS[g].items.length; ++i)
            if (PARAMS[g].items[i].key === key) return PARAMS[g].items[i]
    return null
}

// A value as it reads on the page.
function paramText(f, v) {
    switch (f.kind) {
    case "bps": return Z.bps(v)
    case "time": return Z.duration(v)
    case "xmr": return Z.xmr(v, 6) + " XMR"
    default: return String(Z.num(v))
    }
}

// A value as a field starts with it.
function paramInput(f, v) {
    switch (f.kind) {
    case "bps": return String(Math.round(Z.num(v)) / 100)
    case "time": return String(Math.round(Z.num(v) / unitMs(f) * 1e6) / 1e6)
    case "xmr": return Z.xmr(v, 12)
    default: return String(Z.num(v))
    }
}

function paramSuffix(f) {
    return f.kind === "bps" ? "%" : f.kind === "time" ? (f.unit === "days" ? "days" : "hours") : f.kind === "xmr" ? "XMR" : ""
}

// Text a person typed as the parameter's value: `{ value }` (a number, or for
// xmr a decimal string of piconero) or `{ error }`.
function parseParam(f, text) {
    var t = String(text === undefined ? "" : text).trim().replace(/,/g, "")
    if (f.kind === "xmr") {
        var p = Z.parseXmr(t)
        return p === null ? { error: "Not an amount of XMR (up to 12 decimals)." } : { value: p }
    }
    if (f.kind === "bps") {
        var b = parseBps(t)
        return b === null ? { error: "Not a percentage (up to 2 decimals, for example 0.25)." } : { value: b }
    }
    if (f.kind === "time") {
        if (!/^[0-9]+(\.[0-9]+)?$/.test(t)) return { error: "Not a number of " + paramSuffix(f) + "." }
        var ms = Math.round(parseFloat(t) * unitMs(f))
        return ms > MAX_PERIOD ? { error: "Too long." } : { value: ms }
    }
    if (!/^[0-9]+$/.test(t)) return { error: "Not a whole number." }
    return { value: Number(t) }
}

// "0.25" → 25 (basis points); null if it is not a percentage.
function parseBps(text) {
    var t = String(text).trim()
    if (!/^[0-9]+(\.[0-9]{1,2})?$/.test(t)) return null
    var b = Math.round(parseFloat(t) * 100)
    return b > MAX_RATIO_BPS ? null : b
}

// What the program refuses in `p` (MarketParams::validate_for) in words, or
// "". `source` is the market's ChainSource.
function paramsError(p, source) {
    var periods = ["deposit_period", "payment_grace", "key_image_period", "redemption_period", "justification_period",
                   "handover_period", "removal_notice", "max_price_age", "timelock", "max_chain_lag", "liquidation_delay"]
    var i, f
    for (i = 0; i < periods.length; ++i)
        if (Z.num(p[periods[i]]) > MAX_PERIOD) return paramField(periods[i]).label + " is longer than the program's arithmetic allows."
    var bounded = ["penalty_bps", "removal_penalty_bps", "min_stake_bps", "max_bond_bps", "handover_bond_bps"]
    for (i = 0; i < bounded.length; ++i)
        if (Z.num(p[bounded[i]]) > MAX_RATIO_BPS) return paramField(bounded[i]).label + " is above 10,000%."
    if (Z.num(p.reporter_reward_bps) > 10000) return "The reporter reward is at most 100%."
    if (Z.num(p.curator_fee_bps) > Z.num(p.max_bond_bps))
        return "The curator fee is at most the highest bond (" + Z.bps(p.max_bond_bps) + "): both fees come out of the bond."
    if (Z.num(p.min_amount) < 1) return "The smallest amount is at least 1 piconero."
    if (Z.num(p.redemptions_per_period) < 1) return "A vault must pay at least one redemption per period."
    if (source) {
        if (Z.num(p.min_confirmations) >= Z.num(source.max_fork_depth))
            return "Confirmations must stay under the attestation's fork bound (" + source.max_fork_depth + " blocks)."
        var longest = Math.max(Z.num(p.deposit_period) + Z.num(p.payment_grace), Z.num(p.redemption_period),
                               Z.num(p.justification_period), Z.num(p.handover_period), Z.num(p.removal_notice))
        var margin = EVIDENCE_MARGIN_BLOCKS * Z.num(source.block_time)
        var retention = Z.num(source.retention) * Z.num(source.block_time)
        if (longest + margin > retention)
            return "The longest period (" + Z.duration(longest) + ") plus the evidence margin (" + Z.duration(margin)
                 + ") outlasts what the attestation keeps (" + Z.duration(retention) + ")."
    }
    return ""
}

// ── Time ────────────────────────────────────────────────────────────────

// "2026-12-15 10:00 UTC".
function whenText(ms) {
    return new Date(Z.num(ms)).toISOString().slice(0, 16).replace("T", " ") + " UTC"
}

// "in 3 days 4 h (2026-12-15 10:00 UTC)".
function whenWithin(ms, now) {
    return Z.relative(ms, now) + " (" + whenText(ms) + ")"
}

// What a proposal on the timelock does, in words: when it is due, when it
// expires.
function timelockEffect(market, now) {
    var at = Z.num(now) + Z.num(market.params.timelock)
    var expires = at + Z.num(market.params.timelock)
    return "Proposed now, not applied yet. It waits out the market's timelock of " + Z.duration(market.params.timelock)
         + ": anyone may execute it from about " + whenText(at) + ", and it expires, unexecuted, after about "
         + whenText(expires) + ". Until then holders and operators can still leave under today's rules."
}

var EFFECT_NOW = "Takes effect at once, when the transaction is on LEZ."

// ── Pending changes ─────────────────────────────────────────────────────

// The market's changes on the timelock, soonest first: `{ id, change, kind,
// executableAt, expiresAt, state }`, state "waiting", "due" (anyone may
// execute it) or "expired" (only cancelling clears it).
function pending(market, now) {
    var out = []
    var p = market && market.pending ? market.pending : {}
    for (var id in p) {
        var at = Z.num(p[id].executable_at)
        var expires = at + Z.num(market.params.timelock)
        out.push({ id: Z.num(id), change: p[id].change, kind: Z.tag(p[id].change), executableAt: at, expiresAt: expires,
                   state: Z.num(now) < at ? "waiting" : Z.num(now) > expires ? "expired" : "due" })
    }
    out.sort(function (a, b) { return a.executableAt - b.executableAt || a.id - b.id })
    return out
}

// The pending SetParams that would set `key` to another value than it has,
// the last to execute among them (it wins); null if none, or only expired ones.
function pendingParam(market, key, now) {
    var found = null
    var list = pending(market, now)
    for (var i = 0; i < list.length; ++i) {
        var c = list[i]
        if (c.kind !== "SetParams" || c.state === "expired") continue
        var v = Z.body(c.change)
        if (v[key] !== undefined && String(v[key]) !== String(market.params[key]))
            found = { id: c.id, value: v[key], executableAt: c.executableAt, expiresAt: c.expiresAt, state: c.state }
    }
    return found
}

// A change's words, for the lists: Z.changeText with the market's collaterals
// named.
function changeLine(market, c, env) {
    var b = Z.body(c.change)
    switch (c.kind) {
    case "ApproveOperator": {
        var cur = market.approvals ? market.approvals[Z.hex(b.operator)] : null
        return (cur ? "Raise the cap of " : "Approve ") + Z.nameOf(b.operator, env.names)
             + (cur ? " from " + Z.xmr(cur.cap, 2) + " to " : " with a cap of ") + Z.xmr(b.cap, 2) + " XMR"
    }
    case "SetParams": {
        var diffs = []
        for (var g = 0; g < PARAMS.length; ++g)
            for (var i = 0; i < PARAMS[g].items.length; ++i) {
                var f = PARAMS[g].items[i]
                if (String(b[f.key]) !== String(market.params[f.key]))
                    diffs.push(f.label + " " + paramText(f, market.params[f.key]) + " to " + paramText(f, b[f.key]))
            }
        return "Market parameters: " + (diffs.length ? diffs.join("; ") : "no value differs from today's")
    }
    case "ListCollateral":
        return "List " + Z.tokenLabel(b.token, env.meta) + " as collateral, secure at " + Z.bps(b.secure_ratio_bps)
             + ", liquidated below " + Z.bps(b.liquidation_ratio_bps)
    case "SetFeed": {
        var col = market.collaterals[b.index]
        return "Point " + (col ? Z.tokenLabel(col.spec.token, env.meta) : "collateral " + b.index) + " at the price feed " + Z.short(b.feed)
    }
    case "Unstake": return "Withdraw " + Z.units(b.amount, stakeMeta(market, env)) + " of the first-loss stake"
    default: return c.kind
    }
}

function stakeMeta(market, env) {
    var c = market && market.collaterals ? market.collaterals[market.stake_index] : null
    return c && env && env.meta ? env.meta[Z.hex(c.spec.token)] || null : null
}

// ── Operators ───────────────────────────────────────────────────────────

// Every operator of the market that is approved, or has a vault that is
// still active: `{ operator (hex), approval, vault, winding }`. `winding` is
// the vault's exit, if it is leaving or was removed.
function operators(market, vaults) {
    var rows = [], at = {}
    var approvals = market && market.approvals ? market.approvals : {}
    function vaultOf(op) {
        var found = null
        for (var i = 0; i < vaults.length; ++i)
            if (Z.hex(vaults[i].operator) === op && (Z.tag(vaults[i].status) === "Active" || found === null)) found = vaults[i]
        return found
    }
    for (var k in approvals) {
        var op = Z.hex(k)
        at[op] = true
        var v = vaultOf(op)
        rows.push({ operator: op, approval: approvals[k], vault: v, winding: v && v.exit ? v.exit : null })
    }
    for (var j = 0; j < vaults.length; ++j) {
        var o = Z.hex(vaults[j].operator)
        if (at[o] || Z.tag(vaults[j].status) !== "Active") continue
        at[o] = true
        rows.push({ operator: o, approval: null, vault: vaults[j], winding: vaults[j].exit || null })
    }
    return rows
}

// The operators that could be approved in `market`: those that run a vault anywhere
// on the bridge (`vaults`, every market's) and are not approved here, nor already
// proposed for approval on the timelock. `{ operator (hex), vaults: [market ids] }`,
// in the order their first vault was opened.
function applicants(market, vaults, now) {
    var approved = market && market.approvals ? market.approvals : {}
    var proposed = {}
    pending(market, now).forEach(function (c) {
        if (c.kind === "ApproveOperator" && c.state !== "expired") proposed[Z.hex(Z.body(c.change).operator)] = true
    })
    var out = [], at = {}
    vaults.forEach(function (v) {
        if (Z.tag(v.status) !== "Active") return
        var op = Z.hex(v.operator)
        if (approved[op] || proposed[op]) return
        if (at[op] === undefined) { at[op] = out.length; out.push({ operator: op, vaults: [] }) }
        var list = out[at[op]].vaults
        if (list.indexOf(Z.num(v.market)) < 0) list.push(Z.num(v.market))
    })
    return out
}

// ── The next duty of each vault ─────────────────────────────────────────

// The next thing the program's rules give the curator to do for vault `v`, and
// when it is due: `{ text, tone, due }`. The duties are the program's
// (liquidation.rs): flag a vault below its liquidation ratio, liquidate it
// from `liquidation_delay` after the flag until the flag lapses (twice that),
// and liquidate a vault that still owes at its exit deadline. Anyone may do
// each; the curator's stake is what is lost if it is late, so it is the
// curator's duty in practice. `due` is the time (ms) from which it can be
// done; null if nothing is due.
function nextAction(v, market, now) {
    var st = Z.tag(v.status)
    if (st !== "Active") return { text: "Nothing: the vault is " + st.toLowerCase(), tone: "info", due: null }
    var ratio = Z.vaultRatio(v, market)
    var spec = market.collaterals[v.collateral_index].spec
    var rules = v.exit && v.exit.params ? v.exit.params : market.params
    var delay = Z.num(rules.liquidation_delay)
    var below = ratio !== null && ratio * 10000 < Z.num(spec.liquidation_ratio_bps) && Z.vaultLiable(v) > 0
    var flagged = v.flagged_at !== null && v.flagged_at !== undefined
    var t = Z.num(now)
    if (below) {
        if (delay === 0) return { text: "Liquidate under-collateralised · due now", tone: "bad", due: t }
        var flag = Z.num(v.flagged_at)
        if (!flagged || t > flag + 2 * delay)
            return { text: (flagged ? "Flag again (the last flag lapsed)" : "Flag under-collateralised") + " · due now", tone: "bad", due: t }
        var opens = flag + delay
        if (t < opens) return { text: "Liquidate under-collateralised · due " + Z.relative(opens, t), tone: "wait", due: opens }
        return { text: "Liquidate under-collateralised · due now, until the flag lapses " + Z.relative(flag + 2 * delay, t), tone: "bad", due: opens }
    }
    if (v.exit && Z.vaultLiable(v) > 0) {
        var deadline = Z.num(v.exit.deadline)
        return t < deadline ? { text: "Liquidate at its exit deadline · due " + Z.relative(deadline, t), tone: "info", due: deadline }
                            : { text: "Liquidate at its exit deadline · due now", tone: "bad", due: deadline }
    }
    if (ratio === null && Z.vaultLiable(v) > 0) return { text: "Nothing until a price is set", tone: "wait", due: null }
    return { text: "Nothing due", tone: "ok", due: null }
}

// ── Health ──────────────────────────────────────────────────────────────

// What a curator watches: the stake against its minimum, each collateral's
// price against the oldest the market accepts, and the vaults by state.
//   stake    { have, needed, state }  state "ok", "short", "none" (supply 0),
//            "noprice"; `have` and `needed` in the stake token's units
//   prices   [{ index, state, age }]  state "fresh", "stale", "none"
//   vaults   { active, winding, liquidated, other, belowSecure, belowLiquidation, flagged, due }
function health(market, vaults, now) {
    // The vaults of this market: what a page read a moment ago may be another's.
    vaults = vaults.filter(function (v) { return Z.num(v.market) === Z.num(market.id) })
    var supply = Z.num(market.supply)
    var sp = Z.priceOf(market, market.stake_index)
    var stake = { have: Z.num(market.stake), needed: 0, state: "none" }
    if (supply > 0 && Z.num(market.params.min_stake_bps) > 0) {
        if (!sp) stake.state = "noprice"
        else {
            stake.needed = Math.ceil(Z.value(supply * Z.num(market.params.min_stake_bps) / 10000, sp))
            stake.state = stake.have >= stake.needed ? "ok" : "short"
        }
    }
    var prices = []
    for (var i = 0; i < market.collaterals.length; ++i) {
        var p = Z.priceOf(market, i)
        var age = p ? Z.num(now) - Z.num(p.updated_at) : null
        prices.push({ index: i, age: age, state: !p ? "none" : age > Z.num(market.params.max_price_age) ? "stale" : "fresh" })
    }
    var c = { active: 0, winding: 0, liquidated: 0, other: 0, belowSecure: 0, belowLiquidation: 0, flagged: 0, due: 0 }
    for (var j = 0; j < vaults.length; ++j) {
        var v = vaults[j], st = Z.tag(v.status)
        if (st === "Liquidated") { c.liquidated++; continue }
        if (st !== "Active") { c.other++; continue }
        if (v.exit) c.winding++
        else c.active++
        var ratio = Z.vaultRatio(v, market)
        var spec = market.collaterals[v.collateral_index].spec
        if (ratio !== null && Z.vaultLiable(v) > 0) {
            if (ratio * 10000 < Z.num(spec.liquidation_ratio_bps)) c.belowLiquidation++
            else if (ratio * 10000 < Z.num(spec.secure_ratio_bps)) c.belowSecure++
        }
        if (v.flagged_at !== null && v.flagged_at !== undefined) c.flagged++
        var next = nextAction(v, market, now)
        if (next.due !== null && next.due <= Z.num(now)) c.due++
    }
    return { stake: stake, prices: prices, vaults: c }
}

// ── Amounts in a token's units ──────────────────────────────────────────

// Text typed as an amount of a token (decimal, with the token's decimals if
// the view knows them; else raw units) as a decimal string of units; null if
// it is not one, or above u128.
function parseUnits(text, meta) {
    var t = String(text === undefined ? "" : text).trim().replace(/,/g, "")
    var decimals = meta && meta.decimals !== undefined ? Number(meta.decimals) : 0
    var m = /^([0-9]*)(?:\.([0-9]*))?$/.exec(t)
    if (!m || (m[1] === "" && (m[2] === undefined || m[2] === ""))) return null
    var frac = m[2] || ""
    if (frac.length > decimals) return null
    while (frac.length < decimals) frac += "0"
    var s = ((m[1] || "") + frac).replace(/^0+(?=\d)/, "")
    if (s.length > 39 || (s.length === 39 && s > "340282366920938463463374607431768211455")) return null
    return s
}

// -1, 0, 1 for decimal strings (or numbers) a, b.
function cmpDec(a, b) {
    var x = decimalDigits(a).replace(/^0+(?=\d)/, ""), y = decimalDigits(b).replace(/^0+(?=\d)/, "")
    if (x.length !== y.length) return x.length < y.length ? -1 : 1
    return x < y ? -1 : x > y ? 1 : 0
}

function decimalDigits(v) {
    return typeof v === "string" ? v : String(Math.round(Z.num(v)))
}

// ── Money made, and the market's activity ───────────────────────────────

// `a` + `b`, decimal strings of digits.
function addDec(a, b) {
    a = decimalDigits(a); b = decimalDigits(b)
    var out = "", carry = 0, i = a.length - 1, j = b.length - 1
    while (i >= 0 || j >= 0 || carry) {
        var d = (i >= 0 ? a.charCodeAt(i--) - 48 : 0) + (j >= 0 ? b.charCodeAt(j--) - 48 : 0) + carry
        out = String(d % 10) + out
        carry = d >= 10 ? 1 : 0
    }
    return out === "" ? "0" : out
}

// What the curator's fee has paid so far: for each token a vault of the
// market holds, `{ index, amount, deposits }`, from the deposits minted. The
// program pays it to the curator when each deposit is minted, so there is
// nothing left to claim.
function feesEarned(market, vaults, deposits) {
    var by = {}
    deposits.forEach(function (d) {
        if (Z.tag(d.status) !== "Minted") return
        var v = null
        for (var i = 0; i < vaults.length; ++i) if (Z.num(vaults[i].id) === Z.num(d.vault)) v = vaults[i]
        if (!v) return
        var f = Z.body(d.status).curator_fee
        var k = String(Z.num(v.collateral_index))
        if (!by[k]) by[k] = { index: Z.num(v.collateral_index), amount: "0", deposits: 0 }
        by[k].amount = addDec(by[k].amount, f)
        by[k].deposits++
    })
    return Object.keys(by).map(function (k) { return by[k] }).sort(function (a, b) { return a.index - b.index })
}

// The market's activity, newest first. Every request, vault and change takes
// its id from one counter, so the ids order them in time. A change that was
// executed or cancelled is no longer in the records.
// `[{ id, kind, text, tone }]`; kind "deposit", "redemption", "vault", "change".
function activity(market, vaults, deposits, redemptions, now, env) {
    var mine = {}
    vaults.forEach(function (v) { mine[Z.num(v.id)] = v })
    var out = []
    function who(d) { return Z.nameOf(mine[Z.num(d.vault)].operator, env.names) + " · vault " + d.vault }
    vaults.forEach(function (v) {
        var st = Z.tag(v.status)
        out.push({ id: Z.num(v.id), kind: "vault", tone: st === "Liquidated" ? "bad" : "",
                   text: "Vault " + v.id + " of " + Z.nameOf(v.operator, env.names) + " opened" + (st === "Active" ? "" : ", now " + st.toLowerCase()) })
    })
    deposits.forEach(function (d) {
        if (!mine[Z.num(d.vault)]) return
        var st = Z.tag(d.status), b = Z.body(d.status)
        var text = st === "Minted" ? "Deposit " + d.id + " minted " + Z.xmr(b.credit, 4) + " zXMR (" + who(d) + ")"
                 : st === "AwaitingKeyImage" ? "Deposit " + d.id + ": payment proven, waiting for the operator's key image (" + who(d) + ")"
                 : st === "AwaitingPayment" ? "Deposit " + d.id + " of " + Z.xmr(d.requested, 4) + " XMR requested, waiting for the payment (" + who(d) + ")"
                 : "Deposit " + d.id + " " + st.toLowerCase() + " (" + who(d) + ")"
        out.push({ id: Z.num(d.id), kind: "deposit", text: text, tone: st === "AwaitingKeyImage" ? "wait" : "" })
    })
    redemptions.forEach(function (r) {
        if (!mine[Z.num(r.vault)]) return
        var st = Z.tag(r.status)
        var text = st === "Paid" ? "Redemption " + r.id + " of " + Z.xmr(r.amount, 4) + " XMR paid (" + who(r) + ")"
                 : st === "Pending" ? "Redemption " + r.id + " of " + Z.xmr(r.amount, 4) + " XMR waiting to be paid, due " + whenText(Z.body(r.status).deadline) + " (" + who(r) + ")"
                 : st === "Defaulted" ? "Redemption " + r.id + " of " + Z.xmr(r.amount, 4) + " XMR not paid in time: the user was paid collateral (" + who(r) + ")"
                 : "Redemption " + r.id + " " + st.toLowerCase() + " (" + who(r) + ")"
        out.push({ id: Z.num(r.id), kind: "redemption", text: text, tone: st === "Defaulted" ? "bad" : st === "Pending" ? "wait" : "" })
    })
    pending(market, now).forEach(function (c) {
        out.push({ id: c.id, kind: "change", tone: c.state === "expired" ? "bad" : "wait",
                   text: "Change proposed: " + changeLine(market, c, env) + ", "
                         + (c.state === "waiting" ? "effective " + whenText(c.executableAt) : c.state === "due" ? "due now" : "expired") })
    })
    out.sort(function (a, b) { return b.id - a.id })
    return out
}

// ── Opening a market ────────────────────────────────────────────────────

// MarketParams::with_defaults(1000): a start for the form.
var DEFAULT_PARAMS = {
    min_confirmations: 30, penalty_bps: 1000, removal_penalty_bps: 500, reporter_reward_bps: 500, curator_fee_bps: 0,
    min_stake_bps: 1000, max_bond_bps: 1000, handover_bond_bps: 100,
    deposit_period: 24 * HOUR, payment_grace: 6 * HOUR, key_image_period: 24 * HOUR, redemption_period: 24 * HOUR,
    justification_period: 24 * HOUR, handover_period: 24 * HOUR, removal_notice: 96 * HOUR, max_price_age: HOUR,
    max_chain_lag: 2 * HOUR, liquidation_delay: HOUR, redemptions_per_period: 500, timelock: 72 * HOUR,
    max_spend_fee: "10000000000", min_amount: "1000000000"
}

// What the chain source of a market opened on `attestation` (the client's
// `attestation("")`) will be, for checking the parameters against it:
// `{ max_fork_depth, retention, block_time }`, or null while it is unknown.
function sourceOf(attestation) {
    if (!attestation || !attestation.chain || !attestation.config) return null
    return { max_fork_depth: attestation.chain.max_fork_depth, retention: attestation.config.retention,
             block_time: 120 * Z.num(attestation.config.second) }
}

var NETWORKS = ["Mainnet", "Stagenet", "Testnet"]

// The feed a collateral listing names: `feedText` (an account) must be a feed of the
// price-feed program that prices XMR in `token`, compared by id (`env.oracle` is
// oracle_status's answer). `{ feed, feed_program }`, or `{ error }`; `who` begins the error.
function feedChoice(feedText, token, env, who) {
    var feed = Z.hex(feedText)
    if (!/^[0-9a-f]{64}$/.test(feed)) return { field: "feed", error: who + "the price feed is an account of 64 hexadecimal digits." }
    var f = Z.feedAt(env.oracle, feed)
    if (!f) return { field: "feed", error: who + "that account is not a feed of the price-feed program (Relay · Oracle lists them, and creates one)." }
    if (f.baseIsXmr === false) return { field: "feed", error: who + "that feed does not price XMR." }
    if (Z.feedQuote(f) !== Z.tokenId(token))
        return { field: "feed", error: who + "that feed prices XMR in " + Z.tokenLabel(Z.feedQuote(f), env.meta) + ", not in " + Z.tokenLabel(token, env.meta) + "." }
    return { feed: feed, feed_program: Z.hex(f.program) }
}


// The form's values `v` (`program`, `image`, `cap`, `network`, `stake_in`,
// `stake`, `c1_*`, `c2_*`, `p_<param>`) as an OpenMarket. `choice` is the
// attestation as zxmr_module.attestation_choice gives it (it reads the config
// hash from the attestation's state), or null before it was asked.
function planOpenMarket(v, env, choice) {
    var program = Z.hex(v.program), image = Z.hex(v.image)
    if (!/^[0-9a-f]{64}$/.test(program)) return { error: "The attestation program is an account of 64 hexadecimal digits." }
    if (!/^[0-9a-f]{64}$/.test(image)) return { error: "The attestation's image id is 64 hexadecimal digits." }
    var cap = String(v.cap === undefined ? "" : v.cap).trim()
    if (cap !== "" && (Z.parseXmr(cap) === null)) return { error: "The exposure cap is an amount of XMR, or empty for none." }
    var network = String(v.network || "").trim()
    if (NETWORKS.indexOf(network) < 0) return { error: "The Monero network is Mainnet, Stagenet or Testnet." }
    var specs = []
    for (var n = 1; n <= MAX_COLLATERALS; ++n) {
        if (n > 1 && v["c" + n + "_token"] === undefined) break
        var tok = Z.tokenId(v["c" + n + "_token"] || "")
        if (tok === "" && n > 1) continue
        if (!/^[0-9a-f]{64}$/.test(tok)) return { error: "Collateral " + n + ": the token is native or an account of 64 hexadecimal digits." }
        var fc = feedChoice(v["c" + n + "_feed"] || "", tok, env, "Collateral " + n + ": ")
        if (fc.error !== undefined) return fc
        var secure = parseBps(v["c" + n + "_secure"]), liq = parseBps(v["c" + n + "_liq"])
        if (secure === null || liq === null) return { error: "Collateral " + n + ": ratios are percentages (for example 150)." }
        if (secure < liq) return { error: "Collateral " + n + ": the secure ratio is at least the liquidation ratio." }
        for (var i = 0; i < specs.length; ++i)
            if (specs[i].token === tok) return { error: "A token is listed once." }
        specs.push({ token: tok, feed: fc.feed, feed_program: fc.feed_program, secure_ratio_bps: secure, liquidation_ratio_bps: liq })
    }
    var stakeIn = Number(String(v.stake_in || "1").trim())
    if (!(stakeIn >= 1 && stakeIn <= specs.length && Math.floor(stakeIn) === stakeIn)) return { error: "The stake is held in collateral 1" + (specs.length > 1 ? " to " + specs.length : "") + "." }
    var meta = env.meta ? env.meta[specs[stakeIn - 1].token] || null : null
    var stake = parseUnits(v.stake, meta)
    if (stake === null || stake === "0") return { error: meta && meta.decimals !== undefined ? "The stake is an amount of " + (meta.symbol || "the token") + " above zero." : "The stake is a whole number of units above zero." }
    var params = {}, rawParams = []
    for (var g = 0; g < PARAMS.length; ++g)
        for (var k = 0; k < PARAMS[g].items.length; ++k) {
            var f = PARAMS[g].items[k]
            var r = parseParam(f, v["p_" + f.key])
            if (r.error !== undefined) return { error: f.label + ": " + r.error }
            params[f.key] = r.value
            if (f.kind === "xmr") rawParams.push("params." + f.key)
        }
    var err = paramsError(params, env.source || null)
    if (err !== "") return { error: err }
    var raw = ["stake"].concat(rawParams)
    var attestation = choice || { program: program, config: "(read from the attestation when you review)", image_id: image, exposure_cap: cap === "" ? null : Z.parseXmr(cap) }
    var caveats = [
        "The attestation and the exposure cap are fixed for the market's life. The image id is as its deployer published it: no program can check it, so check it yourself.",
        "The market's zXMR token is created first, in a transaction of its own (for the id the market takes, with a fresh account of your wallet as its first holding); then the market opens. If the token is made and the market is not, the token waits: sending again reuses it.",
        "The market takes no deposits until each collateral's price feed holds a fresh price and an approved operator has opened a vault. You approve operators on the Operators page; an approval waits out the market's timelock (" + Z.duration(params.timelock) + ")."]
    if (!env.source) caveats.push("The attestation's fork bound and retention are not known here, so the parameters could not be checked against them: the program checks them.")
    return { ix: { op: "open_market", attestation: attestation, network: network, params: params, collaterals: specs, stake_index: stakeIn - 1, stake: stake },
             raw: raw, mode: "now", title: "Open a market", createToken: true,
             summary: "Open a market on " + network + " in " + specs.map(function (c) { return Z.tokenLabel(c.token, env.meta) }).join(" and ") + ", staking "
                      + Z.units(stake, meta) + ", curated by you",
             effect: "Takes effect at once, when the transaction is on LEZ; you are its curator, with the next id.", caveats: caveats }
}

// ── The Open a market wizard (MarketWizard.qml) ─────────────────────────
//
// Three steps, then a review: 1 Collaterals (each a token and its price feed, which one
// is the stake's, the attestation the market trusts), 2 Rates and fees (the ratios of each
// collateral and the market's parameters, prefilled), 3 The first-loss stake and the
// attestation's exposure cap. The functions below are the wizard's rules, on a draft
//
//   { rows: [{ id, kind (0 native, 1 a token), address, info, infoError, feed, check,
//              secure, liq }], stakeId, att: { program, image, network }, params: { key: text },
//     stake, cap }
//
// and an `env` as the plans take (`{ now, names, meta, oracle }`). A problem is
// `{ field, short, message }`: `field` names what to mark, `short` is what the button's
// reason lists ("price feed for collateral 2"), `message` what the field says.

var WIZARD_STEPS = ["Collaterals", "Rates and fees", "Stake and cap"]

function wizardRow(id) {
    return { id: id, kind: 0, address: "", info: null, infoError: "", feed: "", check: null, secure: "150", liq: "120" }
}

// Every parameter as a field starts with it: MarketParams' defaults.
function wizardParamTexts() {
    var t = {}
    for (var g = 0; g < PARAMS.length; ++g)
        for (var i = 0; i < PARAMS[g].items.length; ++i) {
            var f = PARAMS[g].items[i]
            t[f.key] = paramInput(f, DEFAULT_PARAMS[f.key])
        }
    return t
}

// A fresh draft: one native collateral, the Settings attestation, the defaults.
function wizardDraft() {
    return { rows: [wizardRow(1)], nextId: 2, stakeId: 1, att: { custom: false, program: "", image: "", network: "" },
             params: wizardParamTexts(), stake: "", cap: "", step: 0 }
}

// What each step's "Reset to defaults" puts back: its own fields only.
function wizardReset(d, step) {
    if (step === 0) {
        d.rows = [wizardRow(d.nextId++)]
        d.stakeId = d.rows[0].id
        d.att = { custom: false, program: "", image: "", network: "" }
    } else if (step === 1) {
        d.rows.forEach(function (r) { r.secure = "150"; r.liq = "120" })
        d.params = wizardParamTexts()
    } else if (step === 2) {
        d.stake = ""
        d.cap = ""
    }
}

// The key a feed's check is for: it is stale once the feed or the token changes.
function wizardCheckKey(row) {
    var ts = Z.tokenState(row.kind, row.address, row.info, row.infoError)
    return Z.hex(row.feed) + "|" + Z.tokenArg(ts.id)
}

function wizardRowNumber(d, id) {
    for (var i = 0; i < d.rows.length; ++i) if (d.rows[i].id === id) return i + 1
    return 0
}

// What a collateral's feed is, for reading: its pair, short address, price and age.
function feedLine(env, accountText) {
    var f = Z.feedAt(env.oracle, accountText)
    if (!f) return ""
    var price = f.price === null || f.price === undefined ? "no price yet"
        : Z.group(String(f.price)) + " base units per XMR" + (f.ageMs === null || f.ageMs === undefined ? "" : ", " + Z.duration(f.ageMs) + " old")
    return Z.feedLabel(f, env.meta) + " · " + price + (f.state === "stale" ? " (stale: deposits wait for a new price)" : "")
}

// Step 1. The attestation `att` (program, image id, network) too.
function wizardStep1(d, env) {
    var out = [], seen = {}
    d.rows.forEach(function (r, i) {
        var n = i + 1, ts = Z.tokenState(r.kind, r.address, r.info, r.infoError)
        var tokenOk = false
        if (ts.problem !== "")
            out.push({ field: "token" + r.id, short: (String(r.address).trim() === "" ? "token" : "a valid token") + " for collateral " + n, message: ts.problem })
        else if (!ts.loaded)
            out.push({ field: "token" + r.id, short: "details of the token for collateral " + n, message: "Load the token's details: a market lists a token that exists." })
        else if (seen[ts.id] !== undefined)
            out.push({ field: "token" + r.id, short: "a different token for collateral " + n,
                       message: "A token is listed once: " + ts.display + " is collateral " + seen[ts.id] + "." })
        else { seen[ts.id] = n; tokenOk = true }
        var feed = Z.hex(r.feed)
        if (feed === "") {
            out.push({ field: "feed" + r.id, short: "price feed for collateral " + n, message: "Choose the feed that prices XMR in this token." })
            return
        }
        var f = Z.feedAt(env.oracle, feed)
        if (!f) {
            out.push({ field: "feed" + r.id, short: "a price feed of the program for collateral " + n, message: "That account is not a feed of the price-feed program." })
            return
        }
        if (ts.id !== "" && Z.feedQuote(f) !== ts.id) {
            out.push({ field: "feed" + r.id, short: "a price feed in the token of collateral " + n,
                       message: "That feed prices XMR in " + Z.tokenLabel(Z.feedQuote(f), env.meta) + ", not in " + ts.display + "." })
            return
        }
        if (ts.id === "") return
        var check = r.check && r.check.key === wizardCheckKey(r) ? r.check : null
        if (check === null) out.push({ field: "feed" + r.id, short: "the check of the price feed for collateral " + n, message: "Checking that feed…" })
        else if (!check.ok) out.push({ field: "feed" + r.id, short: "a usable price feed for collateral " + n, message: check.reason || check.code || "The feed cannot price this token." })
    })
    var att = d.att || {}
    var program = Z.hex(att.program), image = Z.hex(att.image)
    if (!/^[0-9a-f]{64}$/.test(program)) out.push({ field: "attProgram", short: "attestation program", message: "The attestation program is an account of 64 hexadecimal digits." })
    else if (!/^[0-9a-f]{64}$/.test(image)) out.push({ field: "attImage", short: "attestation image id", message: "The attestation's image id is 64 hexadecimal digits." })
    else if (NETWORKS.indexOf(String(att.network || "").trim()) < 0) out.push({ field: "attNetwork", short: "Monero network", message: "The Monero network is Mainnet, Stagenet or Testnet." })
    return out
}

// Step 2: every ratio and parameter reads, and the program accepts the set.
function wizardStep2(d, env) {
    var out = []
    d.rows.forEach(function (r, i) {
        var n = i + 1, secure = parseBps(r.secure), liq = parseBps(r.liq)
        if (secure === null) out.push({ field: "secure" + r.id, short: "secure ratio of collateral " + n, message: "Not a percentage (for example 150)." })
        if (liq === null) out.push({ field: "liq" + r.id, short: "liquidation ratio of collateral " + n, message: "Not a percentage (for example 120)." })
        if (secure !== null && liq !== null && secure < liq)
            out.push({ field: "secure" + r.id, short: "secure ratio of collateral " + n + " at least its liquidation ratio", message: "The secure ratio is at least the liquidation ratio." })
    })
    var parsed = {}, clean = true
    for (var g = 0; g < PARAMS.length; ++g)
        for (var i = 0; i < PARAMS[g].items.length; ++i) {
            var f = PARAMS[g].items[i]
            var text = d.params ? d.params[f.key] : ""
            var r = parseParam(f, text)
            if (r.error !== undefined) {
                clean = false
                out.push({ field: "p_" + f.key, short: f.label.toLowerCase(), message: r.error })
            } else parsed[f.key] = r.value
        }
    if (clean) {
        var err = paramsError(parsed, env.source || null)
        if (err !== "") out.push({ field: "params", short: "parameters the program accepts", message: err })
    }
    return out
}

// The row the stake is held in.
function wizardStakeRow(d) {
    for (var i = 0; i < d.rows.length; ++i) if (d.rows[i].id === d.stakeId) return d.rows[i]
    return d.rows[0]
}

// The stake token's `{ symbol, decimals }` as far as the wizard knows it.
function wizardStakeMeta(d) {
    var r = wizardStakeRow(d)
    return Z.tokenState(r.kind, r.address, r.info, r.infoError).meta
}

// Step 3: a stake above zero, in the stake token's units, and a cap that reads (or none).
function wizardStep3(d, env) {
    var out = []
    var meta = wizardStakeMeta(d)
    var stake = parseUnits(d.stake, meta)
    if (stake === null || stake === "0")
        out.push({ field: "stake", short: "stake", message: meta && meta.decimals !== undefined ? "The stake is an amount of " + (meta.symbol || "the token") + " above zero." : "The stake is a whole number of units above zero." })
    var cap = String(d.cap === undefined ? "" : d.cap).trim()
    if (cap !== "" && Z.parseXmr(cap) === null) out.push({ field: "cap", short: "attestation exposure cap", message: "An amount of XMR (up to 12 decimals), or empty for none." })
    return out
}

// "Needed before going on: a, b" for a step's problems, or "".
function wizardReason(problems) {
    if (problems.length === 0) return ""
    return "Needed before going on: " + problems.map(function (p) { return p.short }).join("; ") + "."
}

// The draft as the values planOpenMarket reads.
function wizardValues(d) {
    var v = { program: d.att ? d.att.program : "", image: d.att ? d.att.image : "", network: d.att ? d.att.network : "", cap: d.cap, stake: d.stake, stake_in: "1" }
    d.rows.forEach(function (r, i) {
        var n = i + 1, ts = Z.tokenState(r.kind, r.address, r.info, r.infoError)
        v["c" + n + "_token"] = ts.id
        v["c" + n + "_feed"] = r.feed
        v["c" + n + "_secure"] = r.secure
        v["c" + n + "_liq"] = r.liq
        if (r.id === d.stakeId) v.stake_in = String(n)
    })
    for (var k in d.params) v["p_" + k] = d.params[k]
    return v
}

// The meta of every collateral token the draft names, by id, over `base`: the view's own.
function wizardMeta(d, base) {
    var meta = {}
    for (var k in base || {}) meta[k] = base[k]
    d.rows.forEach(function (r) {
        var ts = Z.tokenState(r.kind, r.address, r.info, r.infoError)
        if (ts.id !== "" && ts.meta) meta[ts.id] = ts.meta
    })
    return meta
}

// ── Conversions at a feed's price ───────────────────────────────────────

// The price of 1 XMR in the feed's quote token's base units, or null with no price.
function feedPrice(env, accountText) {
    var f = Z.feedAt(env.oracle, accountText)
    if (!f || f.price === null || f.price === undefined || !(Number(f.price) > 0)) return null
    return Number(f.price)
}

// `base` units of the quote token (a decimal string) as XMR, at `price` (base units per XMR).
function quoteToXmr(base, price) {
    if (!price || base === null || base === undefined) return null
    var b = Number(base)
    return isFinite(b) ? b / price : null
}

// `xmr` (text of an amount of XMR) as the quote token's base units, at `price`.
function xmrToQuote(xmrText, price) {
    var pico = Z.parseXmr(xmrText)
    if (pico === null || !price) return null
    return Number(pico) / 1e12 * price
}

// An XMR amount with enough digits to read: "12.5 XMR", "0.000123 XMR".
function approxXmr(x) {
    if (x === null || !isFinite(x)) return ""
    var d = x >= 100 ? 2 : x >= 1 ? 4 : 8
    var s = x.toFixed(d)
    if (s.indexOf(".") >= 0) s = s.replace(/0+$/, "").replace(/\.$/, "")
    var parts = s.split(".")
    return Z.group(parts[0]) + (parts.length > 1 ? "." + parts[1] : "") + " XMR"
}

// Base units of a token (a number) for reading, in its units if the wizard knows its decimals.
function approxUnits(base, meta) {
    if (base === null || !isFinite(base)) return ""
    if (meta && meta.decimals !== undefined) {
        var x = base / Math.pow(10, meta.decimals)
        var s = x >= 1000 ? x.toFixed(0) : x >= 1 ? x.toFixed(2) : x.toPrecision(3)
        var parts = s.split(".")
        return Z.group(parts[0]) + (parts.length > 1 ? "." + parts[1].replace(/0+$/, "") : "").replace(/\.$/, "") + (meta.symbol ? " " + meta.symbol : "")
    }
    return Z.group(Math.round(base).toLocaleString("en-US", { useGrouping: false })) + " base units"
}

// ── Plans ───────────────────────────────────────────────────────────────

function propose(market, change) {
    return { op: "propose", market: Z.num(market.id), change: change }
}

function planTimelock(market, env, ix, raw, title, summary, caveats) {
    return { ix: ix, raw: raw, mode: "timelock", title: title, summary: summary, effect: timelockEffect(market, env.now), caveats: caveats || [] }
}

function planNow(ix, raw, title, summary, caveats) {
    return { ix: ix, raw: raw, mode: "now", title: title, summary: summary, effect: EFFECT_NOW, caveats: caveats || [] }
}

// One parameter set to `text`. A rise of the stake minimum applies at once;
// every other change is a SetParams proposal carrying all the parameters, with
// this one changed.
function planParam(market, key, text, env) {
    var f = paramField(key)
    var r = parseParam(f, text)
    if (r.error !== undefined) return { error: r.error }
    var current = market.params[key]
    if (String(r.value) === String(current)) return { error: "That is the value now." }
    var next = {}
    for (var k in market.params) next[k] = market.params[k]
    next[key] = r.value
    var err = paramsError(next, market.source)
    if (err !== "") return { error: err }
    var line = f.label + " from " + paramText(f, current) + " to " + paramText(f, r.value)
    if (key === "min_stake_bps" && Z.num(r.value) > Z.num(current)) {
        return planNow({ op: "raise_min_stake", market: Z.num(market.id), min_stake_bps: Z.num(r.value) }, [],
                       "Raise the stake minimum", line,
                       ["Raising the minimum is a rise in your own commitment, so it needs no timelock. A market whose stake is below the new minimum takes no deposits until the stake is added to.",
                        "A pending change of the parameters has its stake minimum raised to match, so it cannot undo this."])
    }
    var caveats = []
    var others = pending(market, env.now).filter(function (c) { return c.kind === "SetParams" && c.state !== "expired" })
    if (others.length > 0)
        caveats.push("Another change of the parameters is waiting on the timelock. Each carries the whole set, so whichever executes last sets them all. Cancel the other first if you want only this one.")
    if (key === "timelock") caveats.push("This change itself waits out the timelock in force now, " + Z.duration(market.params.timelock) + ".")
    if (key === "min_stake_bps") caveats.push("Lowering the stake minimum goes through the timelock; only raising it applies at once.")
    return planTimelock(market, env, propose(market, { SetParams: next }), f.kind === "xmr" ? ["change.SetParams." + key] : [],
                        "Change " + f.label.toLowerCase(), line, caveats)
}

function accountError(text) {
    var h = Z.hex(text)
    return /^[0-9a-f]{64}$/.test(h) ? "" : "An account is 64 hexadecimal digits."
}

// Approve an operator that is not approved yet, with a cap.
function planApprove(market, accountText, capText, env) {
    var e = accountError(accountText)
    if (e !== "") return { error: e }
    var op = Z.hex(accountText)
    var cap = Z.parseXmr(capText)
    if (cap === null || cap === "0") return { error: "The cap is an amount of XMR above zero." }
    if (market.approvals && market.approvals[op]) return { error: Z.nameOf(op, env.names) + " is approved already: change its cap instead." }
    var caveats = ["Approving the operator does not open its vault: the operator registers one itself, with its own reserve and collateral."]
    pending(market, env.now).forEach(function (c) {
        if (c.kind === "ApproveOperator" && Z.hex(Z.body(c.change).operator) === op && c.state !== "expired")
            caveats.push("An approval of this operator is already waiting on the timelock.")
    })
    return planTimelock(market, env, propose(market, { ApproveOperator: { operator: op, cap: cap } }), ["change.ApproveOperator.cap"],
                        "Approve an operator", "Approve " + Z.nameOf(op, env.names) + " with a cap of " + Z.xmr(cap, 4) + " XMR", caveats)
}

// Change an approved operator's cap: lower at once, or raise on the timelock.
function planCap(market, operator, capText, env) {
    var op = Z.hex(operator)
    var a = market.approvals ? market.approvals[op] : null
    if (!a) return { error: "That operator is not approved." }
    var cap = Z.parseXmr(capText)
    if (cap === null) return { error: "The cap is an amount of XMR." }
    var c = cmpDec(cap, a.cap)
    if (c === 0) return { error: "That is the cap now." }
    var line = "Cap of " + Z.nameOf(op, env.names) + " from " + Z.xmr(a.cap, 4) + " XMR to " + Z.xmr(cap, 4) + " XMR"
    if (c < 0)
        return planNow({ op: "lower_cap", market: Z.num(market.id), operator: op, cap: cap }, ["cap"], "Lower a cap", line,
                       ["Its vault keeps what it owes but takes no deposits beyond the new cap. A cap of 0 stops its deposits."])
    if (cap === "0") return { error: "The cap is an amount of XMR above zero." }
    return planTimelock(market, env, propose(market, { ApproveOperator: { operator: op, cap: cap } }), ["change.ApproveOperator.cap"],
                        "Raise a cap", line, [])
}

// Remove an operator at once; `vault` is its active vault, if any.
function planRemove(market, operator, vault, env) {
    var op = Z.hex(operator)
    var approved = market.approvals && market.approvals[op]
    if (!approved && !vault) return { error: "That operator is not approved and has no vault." }
    var caveats = ["Its approval is deleted. Approving it again waits out the timelock."]
    if (vault && Z.tag(vault.status) === "Active") {
        if (vault.exit) caveats.push("Its vault is winding down already and keeps its deadline.")
        else {
            var deadline = Z.num(env.now) + Z.num(market.params.removal_notice)
            caveats.push("Its vault stops taking deposits at once and must owe nothing by about " + whenText(deadline)
                         + " (the removal notice of " + Z.duration(market.params.removal_notice) + "). If it still owes zXMR then, anyone may liquidate it, and holders are paid the removal penalty of "
                         + Z.bps(market.params.removal_penalty_bps) + " on top of the default penalty.")
        }
        caveats.push("Removal never takes XMR from the operator's reserve: it only winds the vault down.")
    }
    return planNow({ op: "remove_operator", market: Z.num(market.id), operator: op }, [], "Remove an operator",
                   "Remove " + Z.nameOf(op, env.names) + " from the market", caveats)
}

// Add to the first-loss stake, at once (anyone may; the curator's account
// here), in the stake token's units.
function planAddStake(market, text, env) {
    var meta = stakeMeta(market, env)
    var amount = parseUnits(text, meta)
    if (amount === null || amount === "0") return { error: meta && meta.decimals !== undefined ? "An amount of " + (meta.symbol || "the token") + " above zero." : "A whole number of units above zero." }
    return planNow({ op: "add_stake", market: Z.num(market.id), amount: amount }, ["amount"], "Add to the first-loss stake",
                   "Lock " + Z.units(amount, meta) + " from your account into the market's stake",
                   ["Only you can take stake out again, and only on the timelock, never below the minimum while the market has supply."])
}

// Withdraw stake, on the timelock.
function planUnstake(market, text, env) {
    var meta = stakeMeta(market, env)
    var amount = parseUnits(text, meta)
    if (amount === null || amount === "0") return { error: meta && meta.decimals !== undefined ? "An amount of " + (meta.symbol || "the token") + " above zero." : "A whole number of units above zero." }
    if (cmpDec(amount, market.stake) > 0) return { error: "More than the stake (" + Z.units(market.stake, meta) + ")." }
    return planTimelock(market, env, propose(market, { Unstake: { amount: amount } }), ["change.Unstake.amount"], "Withdraw first-loss stake",
                        "Withdraw " + Z.units(amount, meta) + " of the stake",
                        ["When it executes, the program checks that what is left still covers the minimum for the market's supply at the price then; otherwise it is refused."])
}

// Stop accepting a collateral token, at once.
function planRetire(market, index, env) {
    var c = market.collaterals[index]
    if (!c) return { error: "No such collateral." }
    if (c.retired) return { error: "Already retired." }
    if (Z.num(index) === Z.num(market.stake_index)) return { error: "The stake's token cannot be retired." }
    return planNow({ op: "retire_collateral", market: Z.num(market.id), index: Z.num(index) }, [], "Retire a collateral token",
                   "Retire " + Z.tokenLabel(c.spec.token, env.meta),
                   ["Its vaults take no more deposits, and no new vault may post it. Nothing sets a deadline for the vaults already on it: to wind them down, remove their operators.",
                    "Retiring is also the first step of changing a listing's ratios: list the token again with the new ratios (on the timelock), before which the listing it replaces must be retired."])
}

// List a collateral token, on the timelock.
function planList(market, tokenText, feedText, secureText, liquidationText, env) {
    var token = Z.tokenId(tokenText)
    if (!/^[0-9a-f]{64}$/.test(token)) return { field: "token", error: "The token is native or an account of 64 hexadecimal digits." }
    var fc = feedChoice(feedText, token, env, "")
    if (fc.error !== undefined) return fc
    var secure = parseBps(secureText), liq = parseBps(liquidationText)
    if (secure === null || liq === null) return { field: secure === null ? "secure" : "liquidation", error: "Ratios are percentages (for example 150)." }
    if (secure < liq) return { field: "secure", error: "The secure ratio is at least the liquidation ratio." }
    if (market.collaterals.length >= MAX_COLLATERALS) return { error: "A market lists at most " + MAX_COLLATERALS + " tokens." }
    for (var i = 0; i < market.collaterals.length; ++i)
        if (!market.collaterals[i].retired && Z.hex(market.collaterals[i].spec.token) === token)
            return { error: Z.tokenLabel(token, env.meta) + " is listed already. To change its ratios, retire that listing first." }
    return planTimelock(market, env, propose(market, { ListCollateral: { token: token, feed: fc.feed, feed_program: fc.feed_program, secure_ratio_bps: secure, liquidation_ratio_bps: liq } }), [],
                        "List a collateral token",
                        "List " + Z.tokenLabel(token, env.meta) + ": secure at " + Z.bps(secure) + ", liquidated below " + Z.bps(liq) + ", priced by " + Z.short(fc.feed),
                        ["The program checks again when it executes: the token must not be listed (unretired) by then.",
                         "It has no price until its feed holds one; vaults cannot take deposits on it before."])
}

// Point a listed token at another price feed, on the timelock.
function planFeed(market, index, feedText, env) {
    var c = market.collaterals[index]
    if (!c) return { error: "No such collateral." }
    var fc = feedChoice(feedText, c.spec.token, env, "")
    if (fc.error !== undefined) return fc
    if (fc.feed === Z.hex(c.spec.feed) && fc.feed_program === Z.hex(c.spec.feed_program)) return { error: "That is its feed now." }
    return planTimelock(market, env, propose(market, { SetFeed: { index: Z.num(index), feed: fc.feed, feed_program: fc.feed_program } }), [], "Change a price feed",
                        "Point " + Z.tokenLabel(c.spec.token, env.meta) + " at the feed " + Z.short(fc.feed) + " (now " + Z.short(c.spec.feed) + ")",
                        ["The last price is not kept: the bridge reads the new feed's price at every use, so deposits wait while it holds none or an old one."])
}

// Drop a proposal.
function planCancel(market, id, env) {
    var c = pending(market, env.now).filter(function (p) { return p.id === Z.num(id) })[0]
    if (!c) return { error: "No such change." }
    return planNow({ op: "cancel_change", market: Z.num(market.id), change: Z.num(id) }, [], "Cancel a change",
                   "Cancel change #" + id + ": " + changeLine(market, c, env), [])
}

// Apply a due proposal (anyone may; here, the curator's account).
function planExecute(market, id, env) {
    var c = pending(market, env.now).filter(function (p) { return p.id === Z.num(id) })[0]
    if (!c) return { error: "No such change." }
    if (c.state === "waiting") return { error: "Not due until " + whenText(c.executableAt) + "." }
    if (c.state === "expired") return { error: "It expired at " + whenText(c.expiresAt) + "." }
    var caveats = []
    if (c.kind === "Unstake") caveats.push("The program pays the amount out of the escrow to your account if the stake still covers the minimum, and refuses otherwise.")
    if (c.kind === "ListCollateral") caveats.push("Refused if the token is listed and not retired by now.")
    return planNow({ op: "execute", market: Z.num(market.id), change: Z.num(id) }, [], "Execute a change",
                   "Execute change #" + id + ": " + changeLine(market, c, env), caveats)
}

// ── Vault duties ────────────────────────────────────────────────────────

// Why a vault's price cannot be used now, or "". `what` is the duty ("flagging").
function priceReason(market, index, now, what) {
    var p = Z.priceOf(market, index)
    if (!p) return "The vault's collateral has no price yet: " + what + " needs a fresh one."
    var age = Z.num(now) - Z.num(p.updated_at)
    var max = Z.num(market.params.max_price_age)
    if (age > max)
        return "The price is " + Z.duration(age) + " old, more than the " + Z.duration(max) + " the market accepts: " + what + " waits for a new price."
    return ""
}

// What each duty on vault `v` is now: "" if it can be done, otherwise why
// not and, where time is the reason, when it can. `{ flag, liquidate,
// liquidateExited }`. The program lets anyone do them (liquidation.rs); they
// are the curator's in practice, since its stake pays when one is late.
function vaultActions(v, market, now) {
    var st = Z.tag(v.status)
    var t = Z.num(now)
    if (st !== "Active") {
        var gone = "The vault is " + st.toLowerCase() + ": nothing is left to do for it."
        return { flag: gone, liquidate: gone, liquidateExited: gone }
    }
    var rules = v.exit && v.exit.params ? v.exit.params : market.params
    var delay = Z.num(rules.liquidation_delay)
    var spec = market.collaterals[v.collateral_index].spec
    var liable = Z.vaultLiable(v)
    var ratio = Z.vaultRatio(v, market)
    var flagged = v.flagged_at !== null && v.flagged_at !== undefined
    var flag = flagged ? Z.num(v.flagged_at) : 0
    var out = { flag: "", liquidate: "", liquidateExited: "" }

    var owes = "It owes nothing, so it cannot be under-collateralised."
    var pr = priceReason(market, v.collateral_index, t, "flagging")
    var below = ratio !== null && liable > 0 && ratio * 10000 < Z.num(spec.liquidation_ratio_bps)
    var healthy = "Not under-collateralised: its ratio is " + Z.ratioText(ratio) + ", above the liquidation ratio of " + Z.bps(spec.liquidation_ratio_bps) + "."

    if (liable === 0) out.flag = owes
    else if (pr !== "") out.flag = pr
    else if (!below && !flagged) out.flag = healthy
    else if (below && flagged && t <= flag + 2 * delay)
        out.flag = "Already flagged " + Z.relative(flag, t) + ": liquidation " + (t < flag + delay ? "opens " + whenWithin(flag + delay, t) : "is open until " + whenText(flag + 2 * delay)) + "."

    if (liable === 0) out.liquidate = owes
    else if (priceReason(market, v.collateral_index, t, "liquidating") !== "") out.liquidate = priceReason(market, v.collateral_index, t, "liquidating")
    else if (!below) out.liquidate = healthy
    else if (delay > 0) {
        if (!flagged) out.liquidate = "Not flagged yet: flag it first. Liquidation opens " + Z.duration(delay) + " after the flag."
        else if (t > flag + 2 * delay) out.liquidate = "The flag lapsed " + Z.relative(flag + 2 * delay, t) + ": flag it again."
        else if (t < flag + delay) out.liquidate = "The liquidation delay is still running: it opens " + whenWithin(flag + delay, t) + ", if a price set since the flag still shows the breach."
        else if (Z.num(Z.priceOf(market, v.collateral_index).updated_at) <= flag) out.liquidate = "Waiting for a price set after the flag, to confirm the breach."
    }

    if (!v.exit) out.liquidateExited = "The vault is not leaving or removed: it has no exit deadline."
    else if (liable === 0) out.liquidateExited = "It owes nothing: its operator can close it."
    else if (t < Z.num(v.exit.deadline)) out.liquidateExited = "Its exit deadline has not passed: it opens " + whenWithin(v.exit.deadline, t) + "."
    return out
}

function vaultTitle(v, env) {
    return Z.nameOf(v.operator, env.names) + ", vault " + v.id
}

function planVaultDuty(v, market, env, which, op, title, summary, caveats) {
    var why = vaultActions(v, market, env.now)[which]
    if (why !== "") return { error: why }
    return planNow({ op: op, vault: Z.num(v.id) }, [], title, summary + " " + vaultTitle(v, env), caveats)
}

function planFlag(v, market, env) {
    return planVaultDuty(v, market, env, "flag", "flag_undercollateralized", "Flag an under-collateralised vault", "Flag", [
        "A flag lets anyone liquidate the vault from " + Z.duration(market.params.liquidation_delay) + " after it until twice that, if a price set since still shows the breach.",
        "Meanwhile the operator may add collateral; once the vault is healthy again the flag clears. A lapsed flag is set again."])
}

function planLiquidate(v, market, env) {
    return planVaultDuty(v, market, env, "liquidate", "liquidate_undercollateralized", "Liquidate an under-collateralised vault", "Liquidate", [
        "What it owes is settled at the pro-rata rate, at most the price plus the default penalty of " + Z.bps(market.params.penalty_bps) + "; the operator gets the rest.",
        "If the collateral is worth less than what it owes, the first-loss stake makes up the difference, up to this vault's share of it."])
}

function planLiquidateExited(v, market, env) {
    return planVaultDuty(v, market, env, "liquidateExited", "liquidate_exited", "Liquidate a leaving vault", "Liquidate the exited", [
        "It is settled as an under-collateralised vault is, with the removal penalty of " + Z.bps(v.exit && v.exit.params ? v.exit.params.removal_penalty_bps : market.params.removal_penalty_bps) + " on top of the default penalty, under the rules frozen when it started to wind down.",
        "The program refuses it while the market's attestation is behind, and while a paid handover is past its key image deadline."])
}

// ── What is sent ────────────────────────────────────────────────────────

// The exact string zxmr_module.submit takes for `plan`.
function json(plan) {
    return Z.instructionJson(plan.ix, plan.raw)
}

// `s` (JSON text) indented, character for character otherwise: digits stay
// as they are written.
function pretty(s) {
    var out = "", depth = 0, inString = false, escaped = false
    function nl() { out += "\n"; for (var i = 0; i < depth; ++i) out += "  " }
    for (var i = 0; i < s.length; ++i) {
        var ch = s[i]
        if (inString) {
            out += ch
            if (escaped) escaped = false
            else if (ch === "\\") escaped = true
            else if (ch === "\"") inString = false
            continue
        }
        if (ch === "\"") { inString = true; out += ch }
        else if (ch === "{" || ch === "[") {
            var close = ch === "{" ? "}" : "]"
            if (s[i + 1] === close) { out += ch + close; ++i }
            else { out += ch; ++depth; nl() }
        }
        else if (ch === "}" || ch === "]") { --depth; nl(); out += ch }
        else if (ch === ",") { out += ch; nl() }
        else if (ch === ":") out += ": "
        else out += ch
    }
    return out
}
