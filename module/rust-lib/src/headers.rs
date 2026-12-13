//! What Relay · Headers decides and says, so the view only draws it: which
//! heights to read next (Monero's side from the node, the attestation's from
//! its own `headers`), how a time is put in words, and what a push says while
//! it runs and when it has finished. Pure: JSON in, JSON out; the view makes
//! the reads and asks again after each one.
//!
//! Times are milliseconds. A time of something that already happened (a block
//! mined, a tip moved, a header pushed) never reads as "in X": Monero allows a
//! block's timestamp ahead of the clock (a regtest chain's often is), and LEZ's
//! clock need not equal the device's, so a time at or after now reads "just
//! now".

use serde_json::{json, Value};

type Result<T> = std::result::Result<T, String>;

/// Heights the node gives in one `get_block_headers_range`.
pub const MONERO_CHUNK: u64 = 20;
/// Heights the attestation module gives in one `headers`.
pub const ATTESTED_CHUNK: u64 = 32;
/// Rows the list asks for first, and for each time it is scrolled to its end.
pub const PAGE: u64 = 20;
/// Younger than this, a past time is "just now".
const JUST_NOW_MS: u64 = 10_000;

/// A span of milliseconds in words: "12 s", "4 min", "1 h 5 min", "2 days 3 h".
pub fn duration(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    let (d, mut h, m) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60);
    if d >= 2 {
        return if h > 0 { format!("{d} days {h} h") } else { format!("{d} days") };
    }
    if d == 1 {
        h += 24;
    }
    if h > 0 {
        return if m > 0 { format!("{h} h {m} min") } else { format!("{h} h") };
    }
    if m > 0 {
        return format!("{m} min");
    }
    format!("{s} s")
}

/// When something already happened: "just now", "33 s ago", "4 min ago". A time
/// in the future (a clock ahead) is "just now" too.
pub fn ago(when: u64, now: u64) -> String {
    let dt = now.saturating_sub(when);
    if dt < JUST_NOW_MS {
        "just now".to_owned()
    } else {
        format!("{} ago", duration(dt))
    }
}

/// When something is still to come: "in 59 min"; "now" once it is due.
pub fn until(when: u64, now: u64) -> String {
    if when <= now {
        "now".to_owned()
    } else {
        format!("in {}", duration(when - now))
    }
}

/// `items` is `[{ at, tense: "past" | "future" }]`; one text each, in order.
/// An `at` of 0 (not known) is "".
pub fn times(now: u64, items: &Value) -> Result<Value> {
    let list = items.as_array().ok_or("times: a list of { at, tense }")?;
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let at = whole(&item["at"]);
        out.push(Value::String(if at == 0 {
            String::new()
        } else if item["tense"] == "future" {
            until(at, now)
        } else {
            ago(at, now)
        }));
    }
    Ok(Value::Array(out))
}

fn whole(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

fn opt(v: &Value) -> Option<u64> {
    if v.is_null() {
        None
    } else {
        Some(whole(v))
    }
}

/// Which of the two sides' heights the list is anchored at.
#[derive(PartialEq, Clone, Copy)]
enum Follow {
    Monero,
    Lez,
}

/// `{ from, to }` as a pair, or none.
fn interval(v: &Value) -> Option<(u64, u64)> {
    if v.is_null() {
        None
    } else {
        Some((whole(&v["from"]), whole(&v["to"])))
    }
}

/// The next read the list needs, or none: the heights the window holds, with
/// what is read already.
///
/// `env`: `{ follow: "monero" | "lez", nodeHeight (the node's block count; its
/// newest block is one below), tip (the attested tip's height), claimsTo
/// (the highest height the attestation has a pending header at, of the heights
/// read so far), probedTo (the highest height of the attestation read to find
/// the newest header), tipKnown (Monero's newest block is read), shown (rows
/// asked for), monero and attested (`{ from, to }` heights read, or null),
/// noHeights (the attestation module cannot give heights: nothing is asked of
/// it), attestedFailed (its side could not be read: nothing more is asked of
/// it), failed: `{ error, tries }` (a read that failed: the answer is only
/// `{ retryIn, missing }`: milliseconds to wait or null, and whether the module
/// lacks the call) }`.
///
/// Answer: `{ top, lezTop, window: { from, to }, more, reset, read }`. `top`
/// is the newest height listed: Monero's newest block, or, following LEZ, the
/// newest header the attestation has, one still in its challenge window
/// included. `more`: older heights exist. `reset`: what was read does not
/// touch the window (it moved on), so read it anew. `read`: the next read,
/// `{ kind: "monero" | "attested", from, to }`; none when the window is read.
pub fn plan(env: &Value) -> Result<Value> {
    // A read failed: `{ error, tries }`. Whether to read it again, and when.
    if !env["failed"].is_null() {
        let error = env["failed"]["error"].as_str().unwrap_or("");
        let retry = retry_in(error, whole(&env["failed"]["tries"]));
        return Ok(json!({ "retryIn": retry, "missing": retry.is_none() && lacks_heights(error) }));
    }
    let follow = match env["follow"].as_str().unwrap_or("monero") {
        "monero" => Follow::Monero,
        "lez" => Follow::Lez,
        other => return Err(format!("follow: monero or lez, not {other}")),
    };
    let shown = whole(&env["shown"]).max(1);
    let Some(node_top) = opt(&env["nodeHeight"]).and_then(|h| h.checked_sub(1)) else {
        return Ok(json!({ "top": null, "lezTop": null, "window": null, "more": false, "reset": false, "read": null }));
    };
    let tip = opt(&env["tip"]);
    // A failed read of the attestation's side is not tried again by this plan: the person asks.
    let no_heights = env["noHeights"].as_bool().unwrap_or(false) || env["attestedFailed"].as_bool().unwrap_or(false);
    let attested = if no_heights { None } else { interval(&env["attested"]) };
    let monero = interval(&env["monero"]);
    let read = |kind: &str, from: u64, to: u64| json!({ "kind": kind, "from": from, "to": to });
    let answer = |top: u64, lez_top: Option<u64>, reset: bool, next: Value| {
        let from = (top + 1).saturating_sub(shown);
        json!({ "top": top, "lezTop": lez_top, "window": { "from": from, "to": top }, "more": from > 0, "reset": reset, "read": next })
    };

    // The newest header the attestation has: its tip, or a pending header above it. The
    // heights above the tip are read from the tip up, a chunk at a time, until one has no header.
    let lez_top = match tip {
        Some(tip) if !no_heights => {
            let claims_to = opt(&env["claimsTo"]).unwrap_or(0);
            let top = tip.max(claims_to).min(node_top.max(tip));
            let probed = opt(&env["probedTo"]);
            let more_above = match probed {
                None => tip < node_top,
                Some(p) => claims_to >= p && p < node_top,
            };
            if follow == Follow::Lez && more_above {
                let from = probed.map_or(tip + 1, |p| p + 1);
                return Ok(answer(top, None, false, read("attested", from, (from + ATTESTED_CHUNK - 1).min(node_top))));
            }
            Some(top)
        }
        Some(tip) => Some(tip),
        None => None,
    };
    let top = match follow {
        Follow::Monero => node_top,
        Follow::Lez => lez_top.unwrap_or(node_top),
    };
    let from = (top + 1).saturating_sub(shown);

    // The window's missing part, next to what is read: the newer end first, then the older.
    let missing = |have: Option<(u64, u64)>, chunk: u64| -> std::result::Result<Option<(u64, u64)>, ()> {
        let Some((a, b)) = have else { return Ok(Some((from.max((top + 1).saturating_sub(chunk)), top))) };
        if b + 1 < from || a > top + 1 {
            return Err(());
        }
        if top > b {
            return Ok(Some((b + 1, top.min(b + chunk))));
        }
        if from < a {
            return Ok(Some((from.max(a.saturating_sub(chunk)), a - 1)));
        }
        Ok(None)
    };
    // Monero's newest block is wanted for the tip line, whatever is listed.
    if !env["tipKnown"].as_bool().unwrap_or(true) && follow == Follow::Lez {
        return Ok(answer(top, lez_top, false, read("monero", node_top, node_top)));
    }
    // Monero's side first, so the rows stand at once; then what LEZ holds at those heights.
    match missing(monero, MONERO_CHUNK) {
        Err(()) => return Ok(answer(top, lez_top, true, Value::Null)),
        Ok(Some((a, b))) => return Ok(answer(top, lez_top, false, read("monero", a, b))),
        Ok(None) => {}
    }
    if !no_heights {
        match missing(attested, ATTESTED_CHUNK) {
            Err(()) => return Ok(answer(top, lez_top, true, Value::Null)),
            Ok(Some((a, b))) => return Ok(answer(top, lez_top, false, read("attested", a, b))),
            Ok(None) => {}
        }
    }
    Ok(answer(top, lez_top, false, Value::Null))
}

/// Lower-case hex of a hash as the modules give it.
fn hx(v: &Value) -> String {
    v.as_str().unwrap_or("").trim_start_matches("0x").to_ascii_lowercase()
}

/// An id cut for reading: `abcd…wxyz`.
pub fn short(h: &str) -> String {
    let n = h.chars().count();
    if n <= 9 {
        h.to_owned()
    } else {
        format!("{}…{}", h.chars().take(4).collect::<String>(), h.chars().skip(n - 4).collect::<String>())
    }
}

/// Why a pushed header is false, in words.
fn reason_text(reason: &str) -> String {
    match reason {
        "" => "It names another block than Monero's at this height.".to_owned(),
        "not_on_main_chain" => "It is not on Monero's chain.".to_owned(),
        "invalid_pow" => "Its proof of work does not hold.".to_owned(),
        other => format!("Found false: {}.", other.replace('_', " ")),
    }
}

/// Whether a failed read is one the module will answer once its duties are done.
fn busy(error: &str) -> bool {
    error.starts_with("busy:")
}

/// Whether an error says the attestation module has no `headers` call (a version before 0.3.4).
fn lacks_heights(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    ["method not found", "unknown method", "no such method", "not implemented", "is not called", "not found: headers"]
        .iter()
        .any(|m| e.contains(m))
}

/// How long to wait before a read that failed is made again, or none: a
/// module's `busy:` answer (it is sending, and answers once it has) is tried
/// again, up to eight times; anything else is a failure to show.
pub fn retry_in(error: &str, tries: u64) -> Option<u64> {
    (busy(error) && tries < 8).then_some(2_000)
}

/// One row for each Monero block of the window, newest first, beside what the
/// attestation holds at that height, with the words for it. `env`: `{ now,
/// headers (the node's `get_block_headers_range`: `{ height, hash, timestamp,
/// miner_tx_hash }`), window: { from, to }, tip: { height, hash, prev }
/// (the attestation's), advancedAt (ms: when its tip last moved), attested
/// (by height: the attestation module's `headers`, `{ block: { hash } | null,
/// claims: [{ claim, hash, relayer, ours, claimedAt, windowEndsAt }] }`; null
/// from a module without it), placed (by height, then: `{ blockHash }` or
/// `{ error }`), suspicious (the pending claims the module finds false), lez:
/// "ok" | "reading" | "failed" (the attestation's side: read, being read, or
/// not readable), fraud (a FraudProof attestation) }`.
///
/// `answers` (from `answers::view`, absent when none): the disputes that await the person's move; a
/// row at the height of one carries `answerKey`, `answerLine`, `answerTone` and `answerButton` (empty
/// otherwise), for the view's Respond button.
///
/// `state` is one of: `absent` (Not on LEZ), `window` (pushed, in its
/// challenge window), `final` (past its window, Monero's block), `different`
/// (LEZ holds another final block), `false` (a pushed header found false),
/// `checking` (this row's LEZ read is not in yet), `unreadable` (it could
/// not be read). `tone`: `ok`, `wait`, `bad` or `info`.
pub fn rows(env: &Value) -> Result<Value> {
    let now = whole(&env["now"]);
    let (from, to) = (whole(&env["window"]["from"]), whole(&env["window"]["to"]));
    let tip = if env["tip"].is_null() { None } else { Some(&env["tip"]) };
    let tip_height = tip.map(|t| whole(&t["height"]));
    let advanced_at = whole(&env["advancedAt"]);
    let lez = env["lez"].as_str().unwrap_or("ok");
    let lez_error = env["lezError"].as_str().unwrap_or("");
    let fraud = env["fraud"].as_bool().unwrap_or(false);
    let attested = env["attested"].as_object();
    let placed = env["placed"].as_object();
    let suspicious: Vec<&Value> = env["suspicious"].as_array().map(|a| a.iter().collect()).unwrap_or_default();

    let mut headers: Vec<&Value> = env["headers"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    headers.sort_by(|a, b| whole(&b["height"]).cmp(&whole(&a["height"])));
    headers.dedup_by_key(|h| whole(&h["height"]));
    let mut out = Vec::new();
    for h in headers {
        let height = whole(&h["height"]);
        if height < from || height > to {
            continue;
        }
        let mine = hx(&h["hash"]);
        let mined = whole(&h["timestamp"]) * 1000;
        let mut attested_hash = String::new();
        let (mut claimed_at, mut window_ends, mut attested_at) = (0u64, 0u64, 0u64);
        let (mut relayer, mut ours, mut claim, mut reason, mut note) =
            (String::new(), false, String::new(), String::new(), String::new());
        let mut state = "absent";
        let found: Vec<&&Value> =
            suspicious.iter().filter(|c| c["kind"] != "cache" && whole(&c["height"]) == height).collect();
        let a = attested.and_then(|m| m.get(&height.to_string()));
        if let Some(a) = a {
            let claims: Vec<&Value> = a["claims"].as_array().map(|c| c.iter().collect()).unwrap_or_default();
            let block = if a["block"].is_null() { None } else { Some(&a["block"]) };
            if let Some(b) = block {
                attested_hash = hx(&b["hash"]);
                state = if attested_hash == mine { "final" } else { "different" };
                if Some(height) == tip_height {
                    attested_at = advanced_at;
                }
            }
            let odd: Vec<&&Value> = claims
                .iter()
                .filter(|c| hx(&c["hash"]) != mine || found.iter().any(|f| hx(&f["claimHash"]) == hx(&c["claim"])))
                .collect();
            let shown = if let Some(c) = odd.first() {
                Some(**c)
            } else if block.is_none() {
                claims.first().copied()
            } else {
                None
            };
            if let Some(c) = shown {
                if !odd.is_empty() || block.is_none() {
                    attested_hash = hx(&c["hash"]);
                    state = if odd.is_empty() { "window" } else { "false" };
                }
                relayer = hx(&c["relayer"]);
                ours = c["ours"].as_bool().unwrap_or(false);
                claimed_at = whole(&c["claimedAt"]);
                window_ends = whole(&c["windowEndsAt"]);
                claim = hx(&c["claim"]);
            }
        } else if Some(height) == tip_height {
            let t = tip.map_or(Value::Null, |t| t.clone());
            attested_hash = hx(&t["hash"]);
            attested_at = advanced_at;
            state = if attested_hash == mine { "final" } else { "different" };
        } else if tip_height.is_some_and(|t| t > 0 && height == t - 1) {
            attested_hash = hx(&tip.map_or(Value::Null, |t| t["prev"].clone()));
            state = if attested_hash == mine { "final" } else { "different" };
        } else if attested.is_some() {
            // Heights are asked of the attestation and this one has not come yet.
            state = if lez == "failed" { "unreadable" } else { "checking" };
            if lez == "failed" {
                note = lez_error.to_owned();
            }
        } else if tip_height.is_some_and(|t| height < t) {
            let p = placed.and_then(|m| m.get(&height.to_string()));
            match p {
                Some(p) if p["blockHash"].is_string() => {
                    attested_hash = hx(&p["blockHash"]);
                    state = if attested_hash == mine { "final" } else { "different" };
                }
                Some(p) if p["error"].as_str().is_some_and(|e| e.contains("does not place")) => {
                    // Its main chain has another block here: Monero's is not on it.
                    state = "different";
                    note = p["error"].as_str().unwrap_or("").to_owned();
                }
                Some(p) => {
                    state = "unreadable";
                    note = p["error"].as_str().unwrap_or("").to_owned();
                }
                None => state = if lez == "failed" { "unreadable" } else { "checking" },
            }
        }
        if let Some(c) = found.first() {
            state = "false";
            claim = hx(if c["challengeClaim"].is_null() || c["challengeClaim"] == "" {
                &c["claimHash"]
            } else {
                &c["challengeClaim"]
            });
            reason = c["reason"].as_str().unwrap_or("").to_owned();
            if !c["windowEndsAt"].is_null() && whole(&c["windowEndsAt"]) > 0 {
                window_ends = whole(&c["windowEndsAt"]);
            }
            if relayer.is_empty() {
                relayer = hx(&c["relayer"]);
            }
            let block = hx(&c["blockHash"]);
            if !block.is_empty() && (a.is_some() || attested_hash.is_empty()) {
                attested_hash = block;
            }
        }
        if state == "false" && reason.is_empty() && found.is_empty() {
            reason = String::new();
        }
        // A dispute at this height that awaits the person's move: `answers.rs`'s item, the soonest first.
        let answer = env["answers"]
            .as_array()
            .and_then(|a| a.iter().find(|i| i["height"].as_u64() == Some(height)))
            .unwrap_or(&Value::Null);

        let (state_text, tone) = match state {
            "absent" => ("Not on LEZ".to_owned(), "info"),
            "window" if window_ends > 0 => (format!("Pushed, final {}", until(window_ends, now)), "wait"),
            "window" => ("Pushed, its window is paused by a dispute".to_owned(), "wait"),
            "final" => ("Final".to_owned(), "ok"),
            "different" => ("Different block on LEZ".to_owned(), "bad"),
            "false" => ("False header: challenge it".to_owned(), "bad"),
            "checking" => ("Checking…".to_owned(), "info"),
            _ => ("Couldn't read LEZ".to_owned(), "bad"),
        };
        let extra = match state {
            "final" if attested_at > 0 => format!("became final {}", ago(attested_at, now)),
            "false" if window_ends > 0 => format!("its window ends {}", until(window_ends, now)),
            "false" if !claim.is_empty() => "in dispute".to_owned(),
            _ => String::new(),
        };
        let hint = match state {
            "window" | "false" if claimed_at > 0 || window_ends > 0 => {
                let pushed =
                    if claimed_at > 0 { format!("Pushed {}", ago(claimed_at, now)) } else { "Pushed".to_owned() };
                if window_ends > 0 {
                    format!("{pushed}; final {} unless challenged", until(window_ends, now))
                } else {
                    format!("{pushed}; its window is paused by a dispute")
                }
            }
            "final" if attested_at > 0 => format!("Final on LEZ since {}", ago(attested_at, now)),
            "final" => "Final on LEZ; when it became final is not recorded".to_owned(),
            "unreadable" if !note.is_empty() => note.clone(),
            _ => note.clone(),
        };
        let relayer_text = if relayer.is_empty() {
            String::new()
        } else if ours {
            "pushed by you".to_owned()
        } else {
            format!("pushed by {}", short(&relayer))
        };
        let attested_short = if !attested_hash.is_empty() {
            short(&attested_hash)
        } else if state == "different" {
            "another block".to_owned()
        } else {
            "—".to_owned()
        };
        out.push(json!({
            "height": height, "heightText": group(height),
            "moneroHash": mine, "moneroShort": short(&mine),
            "attestedHash": attested_hash, "attestedShort": attested_short,
            "mined": mined, "minedText": ago(mined, now),
            "state": state, "stateText": state_text, "tone": tone,
            "extra": extra, "hint": hint,
            "relayer": relayer, "relayerText": relayer_text, "ours": ours,
            "claim": claim, "reason": reason,
            "reasonText": if state == "false" { reason_text(&reason) } else { String::new() },
            "retry": state == "unreadable",
            "note": note, "fraud": fraud,
            "answerKey": answer["key"].as_str().unwrap_or(""),
            "answerLine": answer["line"].as_str().unwrap_or(""),
            "answerTone": answer["tone"].as_str().unwrap_or(""),
            "answerButton": answer["buttonText"].as_str().unwrap_or(""),
        }));
    }
    Ok(Value::Array(out))
}

/// What the push says. `env`: `{ stage: "pushing" | "done", count (headers to
/// push), onLez (of them, seen on LEZ so far; null if not known), from, to
/// (done: the heights pushed, `from` up to but not including `to`), fraud (a
/// fraud-proof attestation: its headers wait out a challenge window),
/// windowMs }`. Answer: `{ button, line }`: the push button's words and the
/// line under it.
pub fn push_text(env: &Value) -> Result<Value> {
    let fraud = env["fraud"].as_bool().unwrap_or(false);
    match env["stage"].as_str().unwrap_or("") {
        "pushing" => {
            let count = whole(&env["count"]);
            let what = match count {
                0 => "headers".to_owned(),
                1 => "1 header".to_owned(),
                n => format!("{} headers", group(n)),
            };
            let line = match opt(&env["onLez"]) {
                Some(n) if count > 0 => format!("{} of {} are on LEZ so far.", group(n.min(count)), group(count)),
                _ => "Your node is sending them to LEZ: one batch at a time, each in a LEZ block.".to_owned(),
            };
            Ok(json!({ "button": format!("Pushing {what}…"), "line": line }))
        }
        "done" => {
            let (from, to) = (whole(&env["from"]), whole(&env["to"]));
            if to <= from {
                return Ok(json!({ "button": "", "line": "There was nothing to push." }));
            }
            let n = to - from;
            let what = if n == 1 { "1 header".to_owned() } else { format!("{} headers", group(n)) };
            let heights = if n == 1 {
                format!("height {}", group(from))
            } else {
                format!("heights {}\u{2013}{}", group(from), group(to - 1))
            };
            let line = if fraud {
                format!("Pushed {what}, {heights}; final in about {}.", duration(whole(&env["windowMs"])))
            } else {
                format!("Submitted {what}, {heights}.")
            };
            Ok(json!({ "button": "", "line": line }))
        }
        other => Err(format!("stage: pushing or done, not {other}")),
    }
}

/// Digits in groups of three: 3412090 is 3,412,090.
pub fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: Value) -> Value {
        plan(&v).unwrap()
    }

    #[test]
    fn a_time_in_the_past_is_ago_and_never_in() {
        let now = 500_000_000;
        assert_eq!(ago(now - 33_000, now), "33 s ago");
        assert_eq!(ago(now - 4 * 60_000, now), "4 min ago");
        assert_eq!(ago(now - 65 * 60_000, now), "1 h 5 min ago");
        assert_eq!(ago(now - 50 * 3_600_000, now), "2 days 2 h ago");
        // Under ten seconds, and a time ahead of the clock (regtest, a LEZ clock ahead): just now.
        assert_eq!(ago(1_000_000 - 9_000, 1_000_000), "just now");
        assert_eq!(ago(1_000_000, 1_000_000), "just now");
        assert_eq!(ago(1_000_000 + 4 * 60_000, 1_000_000), "just now");
        assert_eq!(ago(1_000_000 + 90_000_000, 1_000_000), "just now");
    }

    #[test]
    fn a_time_to_come_is_in_and_now_when_due() {
        assert_eq!(until(1_000_000 + 59 * 60_000, 1_000_000), "in 59 min");
        assert_eq!(until(1_000_000, 1_000_000), "now");
        assert_eq!(until(900_000, 1_000_000), "now");
    }

    #[test]
    fn times_answers_each_item_by_its_tense() {
        let now = 10_000_000u64;
        let out = times(
            now,
            &json!([{ "at": now - 240_000, "tense": "past" }, { "at": now + 240_000, "tense": "past" },
                    { "at": now + 3_540_000, "tense": "future" }, { "at": 0, "tense": "past" }]),
        )
        .unwrap();
        assert_eq!(out, json!(["4 min ago", "just now", "in 59 min", ""]));
        assert!(times(now, &json!({})).is_err());
    }

    #[test]
    fn monero_follows_its_newest_block_and_reads_the_window_a_chunk_at_a_time() {
        // The node counts 3,412,091 blocks: its newest is 3,412,090. Twenty rows.
        let env = json!({ "follow": "monero", "nodeHeight": 3412091, "tip": 3412086, "shown": 20, "attested": null, "monero": null });
        let a = p(env.clone());
        assert_eq!(a["top"], 3412090);
        assert_eq!(a["window"], json!({ "from": 3412071, "to": 3412090 }));
        assert_eq!(a["more"], true);
        // Monero's blocks first, so the rows stand; then what LEZ holds there.
        assert_eq!(a["read"], json!({ "kind": "monero", "from": 3412071, "to": 3412090 }));
        let mut env = env;
        env["monero"] = json!({ "from": 3412071, "to": 3412090 });
        assert_eq!(p(env.clone())["read"], json!({ "kind": "attested", "from": 3412071, "to": 3412090 }));
        env["attested"] = json!({ "from": 3412071, "to": 3412090 });
        assert_eq!(p(env.clone())["read"], Value::Null);
        // Scrolled to the end: forty rows, the twenty below the ones read, from the older end of them.
        env["shown"] = json!(40);
        assert_eq!(p(env.clone())["read"], json!({ "kind": "monero", "from": 3412051, "to": 3412070 }));
        env["monero"] = json!({ "from": 3412051, "to": 3412090 });
        assert_eq!(p(env.clone())["read"], json!({ "kind": "attested", "from": 3412051, "to": 3412070 }));
        env["attested"] = json!({ "from": 3412051, "to": 3412090 });
        assert_eq!(p(env)["read"], Value::Null);
    }

    #[test]
    fn a_chain_shorter_than_the_page_has_no_more() {
        let a =
            p(json!({ "follow": "monero", "nodeHeight": 8, "tip": 5, "shown": 20, "attested": null, "monero": null }));
        assert_eq!(a["window"], json!({ "from": 0, "to": 7 }));
        assert_eq!(a["more"], false);
        assert_eq!(a["read"], json!({ "kind": "monero", "from": 0, "to": 7 }));
        // Nothing read from the node yet: nothing to plan.
        let none = p(json!({ "follow": "monero", "nodeHeight": null, "shown": 20 }));
        assert_eq!(none["top"], Value::Null);
        assert_eq!(none["read"], Value::Null);
        assert_eq!(p(json!({ "follow": "monero", "nodeHeight": 0, "shown": 20 }))["top"], Value::Null);
    }

    #[test]
    fn lez_follows_the_newest_header_pending_ones_included() {
        // The tip is 100, Monero's newest block 150: look above the tip for headers.
        let mut env = json!({ "follow": "lez", "nodeHeight": 151, "tip": 100, "shown": 20, "tipKnown": true,
                              "attested": null, "monero": null, "probedTo": null, "claimsTo": null });
        let a = p(env.clone());
        assert_eq!(a["read"], json!({ "kind": "attested", "from": 101, "to": 132 }));
        // Headers up to 112 and none after: the list is anchored at 112.
        env["probedTo"] = json!(132);
        env["claimsTo"] = json!(112);
        env["attested"] = json!({ "from": 101, "to": 132 });
        let a = p(env.clone());
        assert_eq!(a["top"], 112);
        assert_eq!(a["lezTop"], 112);
        assert_eq!(a["window"], json!({ "from": 93, "to": 112 }));
        // The heights below the tip, next to what was read.
        assert_eq!(a["read"], json!({ "kind": "monero", "from": 93, "to": 112 }));
        env["monero"] = json!({ "from": 93, "to": 112 });
        assert_eq!(p(env.clone())["read"], json!({ "kind": "attested", "from": 93, "to": 100 }));
        env["attested"] = json!({ "from": 93, "to": 132 });
        assert_eq!(p(env.clone())["read"], Value::Null);
        // A header at the end of what was read: look further up, and stop at Monero's newest block.
        env["claimsTo"] = json!(132);
        let a = p(env.clone());
        assert_eq!(a["read"], json!({ "kind": "attested", "from": 133, "to": 150 }));
        env["probedTo"] = json!(150);
        env["claimsTo"] = json!(150);
        assert_eq!(p(env)["lezTop"], 150);
    }

    #[test]
    fn lez_with_nothing_pending_is_anchored_at_the_tip() {
        let env = json!({ "follow": "lez", "nodeHeight": 151, "tip": 100, "shown": 10, "attested": { "from": 101, "to": 132 },
                          "probedTo": 132, "claimsTo": null, "monero": null });
        let a = p(env);
        assert_eq!(a["top"], 100);
        assert_eq!(a["window"], json!({ "from": 91, "to": 100 }));
        // Level with Monero: nothing above to look at.
        let level =
            p(json!({ "follow": "lez", "nodeHeight": 101, "tip": 100, "shown": 10, "attested": null, "monero": null }));
        assert_eq!(level["top"], 100);
        assert_eq!(level["read"], json!({ "kind": "monero", "from": 91, "to": 100 }));
    }

    #[test]
    fn lez_reads_monero_newest_block_for_the_tip_line() {
        let env = json!({ "follow": "lez", "nodeHeight": 151, "tip": 100, "shown": 10, "tipKnown": false,
                          "attested": { "from": 101, "to": 132 }, "probedTo": 132, "claimsTo": null, "monero": null });
        assert_eq!(p(env)["read"], json!({ "kind": "monero", "from": 150, "to": 150 }));
    }

    #[test]
    fn what_was_read_far_from_the_window_is_read_again() {
        let env = json!({ "follow": "monero", "nodeHeight": 1001, "tip": 990, "shown": 20,
                          "attested": null, "monero": { "from": 500, "to": 520 } });
        let a = p(env);
        assert_eq!(a["reset"], true);
        assert_eq!(a["read"], Value::Null);
    }

    #[test]
    fn a_module_without_heights_is_not_asked_for_them() {
        let env = json!({ "follow": "lez", "nodeHeight": 151, "tip": 100, "shown": 10, "noHeights": true, "attested": null, "monero": null });
        let a = p(env);
        assert_eq!(a["top"], 100);
        assert_eq!(a["read"], json!({ "kind": "monero", "from": 91, "to": 100 }));
        // So is one whose read failed: it is Monero's side that goes on.
        let failed = p(json!({ "follow": "monero", "nodeHeight": 151, "tip": 100, "shown": 10, "attestedFailed": true,
                               "attested": null, "monero": { "from": 141, "to": 150 } }));
        assert_eq!(failed["read"], Value::Null);
    }

    #[test]
    fn a_busy_module_is_asked_again_and_a_failure_is_shown() {
        let busy = p(json!({ "failed": { "error": "busy: sending headers", "tries": 0 } }));
        assert_eq!(busy["retryIn"], 2000);
        assert_eq!(p(json!({ "failed": { "error": "busy: sending headers", "tries": 8 } }))["retryIn"], Value::Null);
        let timeout = p(json!({ "failed": { "error": "lez_core: timeout", "tries": 0 } }));
        assert_eq!(timeout["retryIn"], Value::Null);
        assert_eq!(timeout["missing"], false);
        // A module before v0.3.4 has no `headers`: its blocks are placed one by one instead.
        assert_eq!(p(json!({ "failed": { "error": "Method not found: headers", "tries": 0 } }))["missing"], true);
        assert_eq!(p(json!({ "failed": { "error": "busy: sending", "tries": 8 } }))["missing"], false);
    }

    #[test]
    fn follow_is_monero_or_lez() {
        assert!(plan(&json!({ "follow": "ethereum", "nodeHeight": 5 })).is_err());
    }

    fn row_env() -> Value {
        // The old view test's heights: the tip 10 (hash aa, parent 99) and Monero's blocks 7 to 12.
        let headers: Vec<Value> = [8u64, 9, 10, 11, 12, 7]
            .iter()
            .map(|h| {
                let hash = match h {
                    9 => "99".to_owned(),
                    10 => "aa".to_owned(),
                    _ => format!("h{h}"),
                };
                json!({ "height": h, "hash": hash, "timestamp": 900 + h })
            })
            .collect();
        json!({ "now": 1_000_000, "headers": headers, "window": { "from": 0, "to": 100 },
                "tip": { "height": 10, "hash": "aa", "prev": "99" }, "advancedAt": 940_000, "attested": null,
                "placed": { "8": { "blockHash": "h8" }, "7": { "error": "the attestation does not place it: UnknownBlock" } },
                "suspicious": [], "lez": "ok", "fraud": true })
    }

    fn states(rows: &Value) -> Vec<String> {
        rows.as_array().unwrap().iter().map(|r| r["state"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn rows_are_newest_first_beside_the_tip_its_parent_and_what_is_placed() {
        let mut env = row_env();
        env["suspicious"] = json!([{ "kind": "header", "height": 12, "blockHash": "ff", "claimHash": "c1", "challengeClaim": "c1",
                                     "reason": "invalid_pow", "windowEndsAt": 1_042_000 }, { "kind": "cache", "height": null, "claimHash": "c2" }]);
        let rs = rows(&env).unwrap();
        let heights: Vec<u64> = rs.as_array().unwrap().iter().map(|r| r["height"].as_u64().unwrap()).collect();
        assert_eq!(heights, [12, 11, 10, 9, 8, 7]);
        assert_eq!(states(&rs), ["false", "absent", "final", "final", "final", "different"]);
        assert_eq!(rs[0]["attestedHash"], "ff");
        assert_eq!(rs[0]["claim"], "c1");
        assert_eq!(rs[0]["stateText"], "False header: challenge it");
        assert_eq!(rs[0]["tone"], "bad");
        assert_eq!(rs[0]["reasonText"], "Its proof of work does not hold.");
        assert_eq!(rs[0]["extra"], "its window ends in 42 s");
        assert_eq!(rs[1]["stateText"], "Not on LEZ");
        assert_eq!(rs[1]["attestedShort"], "—");
        assert_eq!(rs[2]["stateText"], "Final");
        assert_eq!(rs[2]["tone"], "ok");
        assert_eq!(rs[2]["extra"], "became final 1 min ago");
        assert_eq!(rs[3]["extra"], "");
        assert_eq!(rs[5]["stateText"], "Different block on LEZ");
        assert_eq!(rs[5]["attestedShort"], "another block");
        assert_eq!(rs[2]["mined"], 910_000);
    }

    #[test]
    fn a_block_mined_after_now_was_mined_just_now() {
        let mut env = row_env();
        // Regtest: a block time ahead of the clock.
        env["headers"] = json!([{ "height": 12, "hash": "h12", "timestamp": 1_000 + 240 }]);
        env["now"] = json!(1_000_000);
        let rs = rows(&env).unwrap();
        assert_eq!(rs[0]["minedText"], "just now");
        env["now"] = json!(1_240_000 + 240_000);
        assert_eq!(rows(&env).unwrap()[0]["minedText"], "4 min ago");
    }

    #[test]
    fn a_header_in_its_window_says_when_it_is_final_and_who_pushed_it() {
        let mut env = row_env();
        env["tip"] = json!({ "height": 10, "hash": "aa", "prev": "99" });
        env["attested"] = json!({
            "12": { "block": null, "claims": [{ "claim": "c12", "hash": "h12", "relayer": "27".repeat(32), "ours": true, "claimedAt": 980_000, "windowEndsAt": 1_042_000 }] },
            "11": { "block": null, "claims": [{ "claim": "c11", "hash": "h11", "relayer": "63".repeat(32), "ours": false, "claimedAt": 990_000, "windowEndsAt": 1_052_000 }] },
            "10": { "block": { "hash": "aa" }, "claims": [] },
            "9": { "block": { "hash": "bb" }, "claims": [] },
        });
        let rs = rows(&env).unwrap();
        assert_eq!(rs[0]["stateText"], "Pushed, final in 42 s");
        assert_eq!(rs[0]["tone"], "wait");
        assert_eq!(rs[0]["relayerText"], "pushed by you");
        assert_eq!(rs[0]["hint"], "Pushed 20 s ago; final in 42 s unless challenged");
        assert_eq!(rs[1]["relayerText"], format!("pushed by {}", short(&"63".repeat(32))));
        assert_eq!(rs[1]["state"], "window");
        assert_eq!(rs[2]["state"], "final");
        // A final block that is not Monero's.
        assert_eq!(rs[3]["state"], "different");
        assert_eq!(rs[3]["stateText"], "Different block on LEZ");
        assert_eq!(rs[3]["attestedHash"], "bb");
        // A pushed header that is not Monero's block is false, whoever pushed it; one the module finds false too.
        env["attested"]["11"]["claims"][0]["hash"] = json!("other");
        let rs = rows(&env).unwrap();
        assert_eq!(rs[1]["state"], "false");
        assert_eq!(rs[1]["reasonText"], "It names another block than Monero's at this height.");
        env["suspicious"] = json!([{ "kind": "header", "height": 11, "claimHash": "c11", "challengeClaim": "c11", "reason": "not_on_main_chain" }]);
        let rs = rows(&env).unwrap();
        assert_eq!(rs[1]["reasonText"], "It is not on Monero's chain.");
        assert_eq!(rs[1]["extra"], "its window ends in 52 s");
        // A window paused by a dispute.
        env["attested"]["12"]["claims"][0]["windowEndsAt"] = Value::Null;
        assert_eq!(rows(&env).unwrap()[0]["stateText"], "Pushed, its window is paused by a dispute");
    }

    #[test]
    fn a_row_not_read_yet_is_checking_and_one_that_failed_says_so() {
        let mut env = row_env();
        env["attested"] = json!({ "10": { "block": { "hash": "aa" }, "claims": [] } });
        env["lez"] = json!("reading");
        let rs_now = rows(&env).unwrap();
        // The tip is read from the root; heights asked of the attestation are not in yet.
        assert_eq!(states(&rs_now), ["checking", "checking", "final", "final", "checking", "checking"]);
        assert_eq!(rs_now[0]["stateText"], "Checking…");
        env["lez"] = json!("failed");
        env["lezError"] = json!("lez_core: timeout");
        let failed = rows(&env).unwrap();
        assert_eq!(failed[0]["state"], "unreadable");
        assert_eq!(failed[0]["stateText"], "Couldn't read LEZ");
        assert_eq!(failed[0]["retry"], true);
        assert_eq!(failed[0]["note"], "lez_core: timeout");
        assert_eq!(failed[2]["state"], "final");
    }

    #[test]
    fn without_heights_a_block_below_the_tip_is_placed_or_not_read() {
        let mut env = row_env();
        env["placed"] = json!({ "8": { "error": "lez_core: timeout" } });
        env["lez"] = json!("ok");
        let rs = rows(&env).unwrap();
        // Above the tip: not on LEZ. Below it: asked through `place`.
        assert_eq!(states(&rs), ["absent", "absent", "final", "final", "unreadable", "checking"]);
        assert_eq!(rs[4]["note"], "lez_core: timeout");
        // The same blocks, a fork's: the attestation's main chain has another block there.
        env["placed"] = json!({ "7": { "error": "the attestation does not place it: UnknownBlock" } });
        assert_eq!(rows_of(&env)[5], "different");
    }

    #[test]
    fn a_row_at_the_height_of_a_dispute_that_awaits_an_answer_carries_its_button() {
        let mut env = row_env();
        env["attested"] = json!({
            "12": { "block": null, "claims": [{ "claim": "c12", "hash": "h12", "relayer": "27".repeat(32), "ours": true,
                                                "claimedAt": 980_000, "windowEndsAt": null, "disputes": 1 }] },
        });
        let plain = rows(&env).unwrap();
        assert_eq!(plain[0]["answerKey"], "");
        assert_eq!(plain[0]["answerButton"], "");
        env["answers"] = json!([{ "key": "c12:d1", "height": 12, "line": "Respond before 14:32: it costs a LEZ transaction.",
                                  "tone": "wait", "buttonText": "Respond" }]);
        let rs = rows(&env).unwrap();
        assert_eq!(rs[0]["height"], 12);
        assert_eq!(rs[0]["answerKey"], "c12:d1");
        assert_eq!(rs[0]["answerLine"], "Respond before 14:32: it costs a LEZ transaction.");
        assert_eq!(rs[0]["answerButton"], "Respond");
        assert_eq!(rs[1]["answerKey"], "", "only the row at its height");
    }

    fn rows_of(env: &Value) -> Vec<String> {
        states(&rows(env).unwrap())
    }

    #[test]
    fn only_the_window_is_listed() {
        let mut env = row_env();
        env["window"] = json!({ "from": 9, "to": 11 });
        assert_eq!(rows_of(&env), ["absent", "final", "final"]);
    }

    #[test]
    fn the_push_says_what_it_is_doing_then_what_it_did() {
        let t = push_text(&json!({ "stage": "pushing", "count": 12, "onLez": null })).unwrap();
        assert_eq!(t["button"], "Pushing 12 headers…");
        assert!(t["line"].as_str().unwrap().contains("sending them to LEZ"));
        let t = push_text(&json!({ "stage": "pushing", "count": 12, "onLez": 5 })).unwrap();
        assert_eq!(t["line"], "5 of 12 are on LEZ so far.");
        assert_eq!(push_text(&json!({ "stage": "pushing", "count": 1 })).unwrap()["button"], "Pushing 1 header…");
        assert_eq!(push_text(&json!({ "stage": "pushing", "count": 0 })).unwrap()["button"], "Pushing headers…");
        let done = push_text(&json!({ "stage": "done", "from": 1901, "to": 1913, "fraud": true, "windowMs": 60_000 }))
            .unwrap();
        assert_eq!(done["line"], "Pushed 12 headers, heights 1,901\u{2013}1,912; final in about 1 min.");
        let hour =
            push_text(&json!({ "stage": "done", "from": 5, "to": 6, "fraud": true, "windowMs": 3_600_000 })).unwrap();
        assert_eq!(hour["line"], "Pushed 1 header, height 5; final in about 1 h.");
        let test = push_text(&json!({ "stage": "done", "from": 3412087, "to": 3412091, "fraud": false })).unwrap();
        assert_eq!(test["line"], "Submitted 4 headers, heights 3,412,087\u{2013}3,412,090.");
        let none = push_text(&json!({ "stage": "done", "from": 7, "to": 7, "fraud": true })).unwrap();
        assert_eq!(none["line"], "There was nothing to push.");
        assert!(push_text(&json!({ "stage": "later" })).is_err());
    }

    #[test]
    fn counts_are_grouped() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(3412090), "3,412,090");
    }
}
