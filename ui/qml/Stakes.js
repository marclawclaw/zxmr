.pragma library
.import "Zxmr.js" as Z

// Relay · Stakes: what the relayer's stake and a challenger's bonds are, and
// whether the configured account is ready to push headers or to challenge.
// Nothing of Qt is in it, so the tests call it directly, and the Relay pages
// (Headers, Disputes, Stakes) all say the same thing about readiness.
//
// A FraudProof attestation (monero_attestation_module v0.3.x):
//
//  * A relayer stakes `params.stake` once (`stake`): the amount moves from
//    the account's native balance into the attestation. It answers for every
//    header pushed until the header's challenge window passes. It leaves with
//    `unstake` (no new headers), then `withdraw` once `withdraw_delay` has run
//    and no header of the account is still in its window.
//  * A challenger needs no stake. Its bond (`params.challenger_bond`) is
//    posted with each challenge, from the account's native balance, and comes
//    back (with a share of a lying relayer's stake) if the challenge wins.
//
// Amounts are native units; 1 LGO is 10^9 of them.

// Native units as LGO, exact, trailing zeros cut: "3200000000" is "3.2 LGO".
function lgo(v) {
    var s = typeof v === "string" ? v.replace(/^0+(?=\d)/, "") : String(Math.round(Z.num(v)))
    if (!/^[0-9]+$/.test(s)) return "?"
    var d = Z.NATIVE.decimals
    while (s.length <= d) s = "0" + s
    var whole = Z.group(s.slice(0, s.length - d))
    var frac = s.slice(s.length - d).replace(/0+$/, "")
    return whole + (frac ? "." + frac : "") + " " + Z.NATIVE.symbol
}

// An amount as a number, for comparing: precise far beyond any stake.
function amount(v) {
    return v === null || v === undefined || v === "" ? null : Z.num(v)
}

// The relayer stake's state, from `standing` (`relayer("", "")`), the
// attestation's params, the clock `now` (ms) and a way to read the
// attestation's clock as ms (`toMs`). null when the standing is not read.
//
//  state       none | active | leaving | slashed
//  amount      what the attestation holds for the account (native units)
//  pending     headers in their challenge window
//  withdrawAt  ms: when leaving may be withdrawn (the wait), or null
//  waitLeft    ms of the wait left, 0 once it has run
//  free        what withdraw would pay out now (native units), else 0
//  locked      amount - free
//  why         why the stake is not free to withdraw, or ""
function stakeState(standing, params, now, toMs) {
    if (!standing) return null
    if (!standing.staked)
        return { state: "none", amount: 0, pending: 0, withdrawAt: null, waitLeft: 0, free: 0, locked: 0, why: "" }
    var amt = amount(standing.amount) || 0
    var pending = Z.num(standing.pending)
    var s = { state: standing.status, amount: amt, pending: pending, withdrawAt: null, waitLeft: 0, free: 0, locked: amt, why: "" }
    if (standing.status === "active") {
        s.why = pending > 0
            ? "It stands behind " + pending + " header" + (pending === 1 ? "" : "s") + " still in " + (pending === 1 ? "its" : "their") + " challenge window. Unstake to start leaving."
            : "Unstake to start leaving: it can be withdrawn once the wait has run."
    } else if (standing.status === "leaving") {
        s.withdrawAt = toMs(standing.since) + toMs(params.withdraw_delay)
        s.waitLeft = Math.max(0, s.withdrawAt - Z.num(now))
        if (s.waitLeft > 0) s.why = "Leaving: it can be withdrawn in " + Z.duration(s.waitLeft) + "."
        else if (pending > 0) s.why = pending + " header" + (pending === 1 ? " is" : "s are") + " still in " + (pending === 1 ? "its" : "their") + " challenge window: withdraw once " + (pending === 1 ? "it is" : "they are") + " final."
        else { s.free = amt; s.locked = 0 }
    } else if (standing.status === "slashed") {
        s.why = "Lost: a header it pushed was proven forged."
    }
    return s
}

// The stake's state in a word a person uses: "staked", "leaving", "lost".
function statusText(status) {
    return status === "active" ? "staked" : status === "leaving" ? "leaving" : status === "slashed" ? "lost" : String(status)
}

// Each fact the readiness texts are made of is a field of `ctx`:
//   account      the configured account (hex), or ""
//   fraud        the attestation's FraudProof params, or null (Unchecked)
//   standing     stakeState() of the account's stake, or null (not read)
//   balance      the account's native balance (units), or null (not read)
//   fees         the fee of each send, `{ "<spend>": { needed, amount } }` (zxmr_module's able_roles), or null (not read)
//   autoRelay    whether the node pushes on its own
// Each readiness is `{ ok, text, action }`: `action` is what to do about a
// "no": "stakes" (the Stakes page) or "" (none; with no account, the page's account bar selects it).

// The fee that comes out of the same balance as the stake or the bond: what to keep for it (units), and its words.
function feeOf(ctx, spend) {
    var f = ctx.fees && ctx.fees[spend]
    return f ? { keep: amount(f.needed), text: " and about " + f.amount + " in fees" } : { keep: 0, text: "" }
}

function pushReadiness(ctx) {
    if (!ctx.account)
        return { ok: false, action: "", text: qsNoAccount(ctx) }
    if (!ctx.fraud)
        return { ok: true, action: "", text: "Ready to push headers: this test attestation asks for no stake." }
    var st = ctx.standing
    if (!st) return { ok: false, action: "", text: "Your stake is not read yet." }
    var need = lgo(ctx.fraud.stake)
    if (st.state === "active")
        return { ok: true, action: "", text: "Ready to push headers: " + lgo(st.amount) + " staked." }
    if (st.state === "leaving")
        return { ok: false, action: "stakes", text: "Your stake is leaving: withdraw it, then stake " + need + " again to push headers." }
    if (st.state === "slashed")
        return { ok: false, action: "stakes", text: "Your stake was lost, so this account can no longer push headers." }
    var bal = amount(ctx.balance), fee = feeOf(ctx, "stake")
    if (bal !== null && bal < amount(ctx.fraud.stake) + fee.keep)
        return { ok: false, action: "stakes", text: "Stake " + need + " to push headers; your account holds " + lgo(ctx.balance) + (fee.text && ", short of that" + fee.text) + ", so fund it first." }
    return { ok: false, action: "stakes", text: "Stake " + need + " to push headers." }
}

function challengeReadiness(ctx) {
    if (!ctx.account)
        return { ok: false, action: "", text: qsNoAccount(ctx) }
    if (!ctx.fraud)
        return { ok: false, action: "", text: "This test attestation does not check proof of work, so there is nothing to challenge." }
    var bond = lgo(ctx.fraud.challenger_bond)
    var bal = amount(ctx.balance), fee = feeOf(ctx, "challenge")
    if (bal === null)
        return { ok: false, action: "", text: "Your account's balance is not read yet." }
    if (bal < amount(ctx.fraud.challenger_bond) + fee.keep)
        return { ok: false, action: "stakes", text: "Hold " + bond + fee.text + " to challenge: that is the bond each challenge posts, and your account holds " + lgo(ctx.balance) + "." }
    return { ok: true, action: "", text: "Ready to challenge: your account holds " + lgo(ctx.balance) + ", enough for a bond of " + bond + " each." }
}

// How many challenges the balance can post bonds (and pay fees) for, or null if unread.
function bondsCovered(ctx) {
    var bal = amount(ctx.balance), bond = ctx.fraud ? amount(ctx.fraud.challenger_bond) : null
    if (bal === null || !bond) return null
    return Math.floor(bal / (bond + feeOf(ctx, "challenge").keep))
}

// The bonds the account has posted in open disputes it started, and how
// many: from `disputes()`.
function lockedBonds(disputes) {
    var total = 0, n = 0
    for (var i = 0; i < disputes.length; ++i) {
        var d = disputes[i]
        if (d.role === "challenger" && d.outcome === "open") { total += amount(d.bond) || 0; n++ }
    }
    return { amount: total, count: n }
}

// The open disputes on the headers the account pushed.
function claimsChallenged(disputes) {
    var n = 0
    for (var i = 0; i < disputes.length; ++i)
        if (disputes[i].role === "claimant" && disputes[i].outcome === "open") n++
    return n
}

// Why each of Stake, Unstake and Withdraw cannot be done now, "" if it can:
// `{ stake, unstake, withdraw }`, from the readiness context (see above)
// and stakeState().
function stakeReason(ctx, st) {
    var none = qsNoAccount(ctx)
    if (none) return { stake: none, unstake: none, withdraw: none }
    if (!ctx.fraud) {
        var nothing = "This test attestation asks for no stake."
        return { stake: nothing, unstake: nothing, withdraw: nothing }
    }
    if (!st) {
        var unread = "Your stake is not read yet."
        return { stake: unread, unstake: unread, withdraw: unread }
    }
    var r = { stake: "", unstake: "", withdraw: "" }
    var bal = amount(ctx.balance)
    if (st.state === "active") {
        r.stake = "Already staked."
        r.withdraw = "Unstake first: a stake leaves in two steps, unstake and then withdraw."
    } else if (st.state === "leaving") {
        r.stake = "Your stake is leaving: withdraw it first, then stake again."
        r.unstake = "Already leaving: withdraw once the wait has run."
        r.withdraw = st.free > 0 ? "" : st.why
    } else if (st.state === "slashed") {
        r.stake = "This account's stake was lost: it cannot stake again."
        r.unstake = "The stake was lost: nothing is left to unstake."
        r.withdraw = "The stake was lost: nothing is left to withdraw."
    } else {
        r.unstake = "Nothing is staked to unstake or withdraw."
        r.withdraw = r.unstake
        var fee = feeOf(ctx, "stake")
        if (bal !== null && bal < amount(ctx.fraud.stake) + fee.keep)
            r.stake = "Your account holds " + lgo(ctx.balance) + ", short of the " + lgo(ctx.fraud.stake) + " stake" + fee.text + ": fund it first."
    }
    return r
}

function qsNoAccount(ctx) {
    return ctx.account ? "" : "No account is chosen for the relayer: select one at the top of this page."
}
