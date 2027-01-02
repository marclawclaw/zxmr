//! What Relay · Headers says, so the view only draws it: a row for each height
//! (its state and every word of it), how a time is put in words, and what a
//! push says while it runs and when it has finished. Pure: JSON in, JSON out.
//! Which heights are read, and what is kept of them, is `headers_store.rs`.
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

/// A past time in its coarsest unit, for a narrow column: "33 s ago", "4 min ago", "24 h ago", "3 days ago".
pub fn ago_short(when: u64, now: u64) -> String {
    let dt = now.saturating_sub(when);
    if dt < JUST_NOW_MS {
        return "just now".to_owned();
    }
    let s = (dt + 500) / 1000;
    match s {
        0..=59 => format!("{s} s ago"),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=172_799 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86_400),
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

/// `items` is `[{ at, tense: "past" | "future" | "moment" }]`; one text each, in order. `moment` is the
/// date and time itself (`12 Jan 2027, 15:05 CET`, in the time zone chosen in Settings), for a tooltip or
/// a sentence; the others say how long ago or to come. An `at` of 0 (not known) is "".
pub fn times(now: u64, items: &Value) -> Result<Value> {
    let list = items.as_array().ok_or("times: a list of { at, tense }")?;
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let at = whole(&item["at"]);
        out.push(Value::String(if at == 0 {
            String::new()
        } else if item["tense"] == "moment" {
            crate::timefmt::moment(at / 1000)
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

/// Why LEZ could not be read, in plain words; the module's own error stays with the row.
fn unreadable_text(error: &str) -> String {
    let e = error.to_ascii_lowercase();
    if e.contains("timed out") || e.contains("timeout") || e.contains("did not answer") {
        "LEZ did not answer in time. Try again in a moment.".to_owned()
    } else {
        "LEZ could not be read for this height. Try again; the details are on hover.".to_owned()
    }
}

/// One row for each Monero block of the window, newest first, beside what the
/// attestation holds at that height, with the words for it. `env`: `{ now,
/// headers (the node's `get_block_headers_range`: `{ height, hash, timestamp,
/// miner_tx_hash }`), window: { from, to }, tip: { height, hash, prev }
/// (the attestation's), advancedAt (ms: when its tip last moved), attested
/// (by height: the attestation module's `headers`, `{ block: { hash } | null,
/// claims: [{ claim, hash, relayer, ours, claimedAt, windowEndsAt }] }`; a
/// height without one is not read yet), suspicious (the pending claims the
/// module finds false), lez: "ok" | "failed" (the attestation's side: read or
/// not readable), lezError (its words), fraud (a FraudProof attestation) }`.
///
/// `answers` (from `answers::view`, absent when none): the disputes that await the person's move; a
/// row at the height of one carries `answerKey`, `answerLine`, `answerTone` and `answerButton` (empty
/// otherwise), for the view's Respond button.
///
/// `state` is one of: `absent` (Not on LEZ), `window` (pushed, in its
/// challenge window), `finalizing` (pushed, its window over, and not final: the attestation holds
/// no final block here yet, so it is never said to be final), `final` (the attestation holds it as
/// final: Monero's block), `different`
/// (LEZ holds another final block), `false` (a pushed header found false),
/// `checking` (this row's LEZ read is not in yet), `unreadable` (it could
/// not be read). `relayerShort` is the Relayer column's word: "you", the
/// relayer's id cut, or "—" (a final block's relayer is not kept), with
/// `relayerHint` for its tooltip. `detail` is a second line in plain words
/// (why a header is false, why LEZ could not be read; the raw error is `note`). `tone`: `ok`, `wait`, `bad` or `info`.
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
        } else {
            // This height of the attestation has not been read yet.
            state = if lez == "failed" { "unreadable" } else { "checking" };
            if lez == "failed" {
                note = lez_error.to_owned();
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
        // A window that has run does not make a header final: the finalizing does, and until the
        // attestation holds the block as final the header is still a claim.
        if state == "window" && window_ends > 0 && window_ends <= now {
            state = "finalizing";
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
            "finalizing" => ("Window over, finalizing".to_owned(), "wait"),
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
            "finalizing" => {
                let pushed =
                    if claimed_at > 0 { format!("Pushed {}", ago(claimed_at, now)) } else { "Pushed".to_owned() };
                format!("{pushed}; window over, not finalized yet")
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
            format!("pushed by {}", crate::account_short(&relayer))
        };
        let (relayer_short, relayer_hint) = if relayer.is_empty() {
            let hint =
                if state == "final" { "Who relayed a final block is not kept." } else { "No header is pushed here." };
            ("\u{2014}".to_owned(), hint.to_owned())
        } else if ours {
            ("you".to_owned(), format!("Your account, {}", crate::account_address(&relayer)))
        } else {
            (crate::account_short(&relayer), crate::account_address(&relayer))
        };
        let detail = match state {
            "false" => reason_text(&reason),
            "unreadable" => unreadable_text(&note),
            _ => String::new(),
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
            "mined": mined, "minedText": ago_short(mined, now),
            "minedAtText": if mined == 0 { String::new() } else { crate::timefmt::moment(mined / 1000) },
            "state": state, "stateText": state_text, "tone": tone,
            "extra": extra, "hint": hint,
            "relayer": relayer, "relayerText": relayer_text, "relayerShort": relayer_short, "relayerHint": relayer_hint,
            "ours": ours, "detail": detail,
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

/// Why a push's call failed, in plain words: `error` as the attestation module's `lastError` or
/// `retry.error` says it (`lez_core: no answer within 420 s (send)`, `gave up after 3 tries in a
/// row: …`). A module that did not answer is said so, and that what was sent stays sent; the LEZ
/// wallet's own refusal (`wallet FFI error 26`: its simulation of the transaction failed) is said in
/// words; any other error (a transaction the sequencer refused, an unstaked account) is given as it is.
fn push_failure_reason(error: &str) -> String {
    let silent =
        ["no answer within", "not answering", "was lost", "in flight for over", "object_unavailable", "timed out"];
    if silent.iter().any(|m| error.contains(m)) {
        let who = if error.contains("monero_node_module") { "your Monero node" } else { "LEZ (lez_core)" };
        return format!("{who} did not answer");
    }
    // Another relayer's headers were final first: these are on LEZ, and nothing is wrong.
    if error.contains("AlreadyFinal") {
        return "another relayer's headers became final first, so the next ones on your list were already on LEZ"
            .to_owned();
    }
    if let Some(rest) = error.strip_prefix("busy:") {
        return format!("your node was busy{}", rest.trim_end_matches('.'));
    }
    if let Some(at) = error.find("wallet FFI error") {
        let code: String =
            error[at + "wallet FFI error".len()..].trim_start().chars().take_while(char::is_ascii_digit).collect();
        return match code.as_str() {
            "26" => "the LEZ wallet refused it: the transaction would fail".to_owned(),
            // The attestation module's own send: nothing checked its account's key, so both causes are said.
            "99" => "the LEZ wallet refused it (error 99), likely because it has no key for this account or because \
                     the installed lez_core is Logos's 0.8.1, which cannot sign (update it to 0.8.2 once released)"
                .to_owned(),
            "" => "the LEZ wallet refused it".to_owned(),
            n => format!("the LEZ wallet refused it (error {n})"),
        };
    }
    error.trim().trim_end_matches('.').to_owned()
}

/// How often the time left is renewed: between two renewals it is the same words.
const ETA_EVERY_MS: u64 = 10_000;

/// The time left to show, steady: `raw` is the module's `etaMs` (the time left at its
/// pace of the last minute; none until it has one). Held for [`ETA_EVERY_MS`] after it was
/// set, then renewed as the mean of the new raw value and what was shown, less the time
/// that has passed, so a pace that wavers moves it by half. `now` is the push's elapsed
/// time (0: no clock, nothing is held), `memo` what the last call made of it, `(at, eta)`.
/// Answers what to show and the memo for the next call.
fn steady_eta(raw: Option<u64>, now: u64, memo: Option<(u64, u64)>) -> Option<(u64, (u64, u64))> {
    let raw = raw?;
    let shown = match memo {
        Some((at, eta)) if now > 0 && at <= now => {
            let age = now - at;
            if age < ETA_EVERY_MS {
                return Some((eta, (at, eta)));
            }
            (raw + eta.saturating_sub(age)) / 2
        }
        _ => raw,
    };
    Some((shown, (now, shown)))
}

/// A time left in words, rounded so that it does not flicker: to 10 s under a minute, to the
/// minute under an hour, to 5 min under 10 h, else to the hour.
fn rough_left(ms: u64) -> String {
    let step = match ms {
        0..=59_999 => 10_000,
        60_000..=3_599_999 => 60_000,
        3_600_000..=35_999_999 => 300_000,
        _ => 3_600_000,
    };
    let rounded = (ms + step / 2) / step * step;
    if rounded == 0 {
        "under 10 s".to_owned()
    } else {
        format!("about {}", duration(rounded))
    }
}

/// The words under the "Automatically push headers" switch while a push runs: what turning it
/// on does now, or what it will do. `autoRelay`: whether it is on.
fn auto_line(env: &Value) -> &'static str {
    if env["autoRelay"].as_bool().unwrap_or(false) {
        "Takes over when this push is done: your node then pushes each new header itself."
    } else {
        "Switch it on and your node takes over when this push is done."
    }
}

/// What the push says. `env`: `{ stage: "pushing" | "retrying" | "silent" | "failed" | "done", count (headers to
/// push), sent (transactions sent so far: header claims on a fraud-proof
/// attestation, headers on LEZ on a test one; null if not known), etaMs (the
/// attestation module's time left at the pace of the last minute; null while
/// it has none), elapsedMs (since the push began: the clock the time left is
/// renewed by), memo (what the last answer returned, passed back as it is),
/// autoRelay (whether the module pushes on its own), from, to (done: the heights pushed, `from` up to
/// but not including `to`), fraud (a fraud-proof attestation: its headers wait
/// out a challenge window), windowMs, attempt and of (retrying: the try that failed and the tries
/// there are), nextInMs (retrying: the pause left), error (retrying and failed: the module's
/// reason), autoJob (the push is `autoRelay`'s own catch-up: `push_status.auto`), finalizeFailing (done: the module
/// says it is not finalizing, `autoRelay.finalize` non-null: the line promises no time to final) }`. `silent`: the view's
/// reads of the push's status have stopped being answered. Two more stages say what `autoRelay`
/// is doing when no push is the thing to say: `auto` (env `{ autoRelay: push_status's autoRelay
/// (null if not read), enabled: the config's switch, fraud }`: answer `{ line, tone: ok | info | wait | bad,
/// action: stakes | settings | account | wallet | "", blocked, finalize }`, `finalize` null, or `{ line, details }`
/// when `autoRelay.finalize` says the claims whose windows ran are not being finalized) and `refused` (env `{ error }`: what
/// push_headers answered while a catch-up runs). Answer of the push stages:
/// `{ button, line, note, auto, cancel, memo }`: the
/// push button's words, the line under it (how many are sent, about how long
/// is left, no time until the module has a pace to give, and a time that is
/// renewed every 10 s, rounded) and, apart, when they become final; `auto`, the line
/// under the automatic-push switch while the push runs; `cancel`, what Cancel does to it; `memo`,
/// for the next call.
pub fn push_text(env: &Value) -> Result<Value> {
    let fraud = env["fraud"].as_bool().unwrap_or(false);
    let auto_job = env["autoJob"].as_bool().unwrap_or(false);
    match env["stage"].as_str().unwrap_or("") {
        "auto" => Ok(auto_text(env)),
        "refused" => {
            let line = if env["error"].as_str().unwrap_or("").contains("catching up on its own") {
                "Your node is already catching up on its own, so no second push was started. Its progress is shown here; Cancel stops it."
            } else {
                ""
            };
            Ok(json!({ "line": line }))
        }
        "pushing" => {
            let count = whole(&env["count"]);
            let mut memo = Value::Null;
            let what = match count {
                0 => "headers".to_owned(),
                1 => "1 header".to_owned(),
                n => format!("{} headers", group(n)),
            };
            let line = match opt(&env["sent"]) {
                Some(n) if count > 0 => {
                    let n = n.min(count);
                    let raw = opt(&env["etaMs"]).filter(|_| n < count);
                    let memo_in = env["memo"]["at"].as_u64().zip(env["memo"]["eta"].as_u64());
                    let left = match steady_eta(raw, whole(&env["elapsedMs"]), memo_in) {
                        Some((eta, m)) => {
                            memo = json!({ "at": m.0, "eta": m.1 });
                            format!(", {} left", rough_left(eta))
                        }
                        None => String::new(),
                    };
                    format!("{} of {} header transactions sent{left}.", group(n), group(count))
                }
                _ => "Your node is sending them to LEZ: one transaction for each header.".to_owned(),
            };
            let note = if fraud {
                format!(
                    "Each header is final once its challenge window has passed, about {} after it is sent.",
                    duration(whole(&env["windowMs"]))
                )
            } else {
                String::new()
            };
            Ok(json!({
                "button": if auto_job { "Catching up\u{2026}".to_owned() } else { format!("Pushing {what}\u{2026}") },
                "line": line,
                "note": note,
                "auto": if auto_job { "" } else { auto_line(env) },
                "cancel": cancel_line(auto_job),
                "memo": memo,
            }))
        }
        "retrying" => {
            let (attempt, of) = (whole(&env["attempt"]).max(1), whole(&env["of"]).max(2));
            let pause = duration(whole(&env["nextInMs"]).div_ceil(1000) * 1000);
            let sent = match opt(&env["sent"]) {
                Some(n) if n > 0 => format!(" {} header transactions are sent and stay sent.", group(n)),
                _ => String::new(),
            };
            Ok(json!({
                "button": "Trying again\u{2026}",
                "line": format!(
                    "{}: try {attempt} of {of} failed. Trying again in {pause}.{sent}",
                    capital(&push_failure_reason(env["error"].as_str().unwrap_or("")))
                ),
                "note": "",
                "auto": if auto_job { "" } else { auto_line(env) },
                "cancel": cancel_line(auto_job),
            }))
        }
        "silent" => Ok(json!({
            "button": "Waiting for your node\u{2026}",
            "line": "The attestation module isn't answering. The push may still be running; this view asks again every few seconds.",
            "note": "",
            "auto": if auto_job { "" } else { auto_line(env) },
            "cancel": cancel_line(auto_job),
        })),
        "failed" => {
            let (count, sent) = (whole(&env["count"]), whole(&env["sent"]));
            let progress = if count > 0 {
                format!(" after {} of {} header transactions", group(sent.min(count)), group(count))
            } else {
                String::new()
            };
            let reason = push_failure_reason(env["error"].as_str().unwrap_or(""));
            let line = if auto_job {
                format!(
                    "The automatic catch-up stopped{progress}: {reason}. What was sent stays sent; your node tries again by itself, after a pause."
                )
            } else if env["error"].as_str().is_some_and(|e| e.contains("AlreadyFinal")) {
                format!("The push stopped{progress}: {reason}. What was sent stays sent; push again for the headers still missing.")
            } else if sent > 0 || count > 0 {
                format!("The push stopped{progress}: {reason}. What was sent stays sent; push again when it is back.")
            } else {
                format!("The push did not start: {reason}.")
            };
            Ok(json!({ "button": "", "line": line, "note": "" }))
        }
        "done" => {
            let (from, to) = (whole(&env["from"]), whole(&env["to"]));
            if to <= from {
                return Ok(json!({ "button": "", "line": "There was nothing to push.", "note": "" }));
            }
            let n = to - from;
            let what = if n == 1 { "1 header".to_owned() } else { format!("{} headers", group(n)) };
            let heights = if n == 1 {
                format!("height {}", group(from))
            } else {
                format!("heights {}\u{2013}{}", group(from), group(to - 1))
            };
            let line = if fraud && env["finalizeFailing"].as_bool().unwrap_or(false) {
                // The module's finalizing is failing: no time is promised.
                format!("Included in LEZ: {what}, {heights}. Not final yet: finalizing is failing.")
            } else if fraud {
                format!("Included in LEZ: {what}, {heights}; final in about {}.", duration(whole(&env["windowMs"])))
            } else {
                format!("Included in LEZ: {what}, {heights}.")
            };
            Ok(json!({ "button": "", "line": line, "note": "" }))
        }
        other => Err(format!("stage: pushing, retrying, silent, failed, done, auto or refused, not {other}")),
    }
}

/// What Cancel does to the push that runs: a push by hand stops after the transaction in flight; an
/// automatic catch-up too, and `autoRelay` then claims a batch each pass until it is switched off and on.
fn cancel_line(auto_job: bool) -> &'static str {
    if auto_job {
        "Cancel stops this catch-up after the transaction in flight; what was sent stays sent. Automatic pushing stays on, and your node then pushes one batch about every 20 s (slower than a catch-up) until you switch it off and on."
    } else {
        "Cancel stops the push after the transaction in flight; what was sent stays sent."
    }
}

/// What `autoRelay` says it is doing (`push_status.autoRelay`, monero_attestation_module v0.3.11), in words.
/// Never that the node pushes when it does not: each waiting `why` says what it waits for and where to
/// go about it (`action`: `stakes`, `settings`, `account` for the account bar above, `wallet` for the LEZ App).
fn auto_text(env: &Value) -> Value {
    let a = &env["autoRelay"];
    let enabled = a["enabled"].as_bool().or_else(|| env["enabled"].as_bool()).unwrap_or(false);
    let finalize = finalize_text(&a["finalize"]);
    let say = |line: String, tone: &str, action: &str| {
        let blocked = if a["state"] == "catching_up" {
            "Your node is catching up on its own: Cancel that, or switch automatic pushing off, to push by hand."
        } else {
            "Automatic pushing is on: your node pushes the headers itself. Switch it off to push by hand."
        };
        json!({ "line": line, "tone": tone, "action": action, "blocked": if enabled { blocked } else { "" },
                "finalize": if enabled { finalize.clone() } else { Value::Null } })
    };
    if !enabled {
        // Off, though a catch-up it started ends its transaction in flight.
        return if a["why"] == "stopping" {
            say("Stopping: your node ends the transaction it is sending, then stops.".into(), "wait", "")
        } else {
            say(String::new(), "info", "")
        };
    }
    if !a.is_object() {
        return say("Automatic pushing is on. What it is doing has not been read yet.".into(), "wait", "");
    }
    let behind = opt(&a["behind"]);
    let reason = a["reason"].as_str().unwrap_or("");
    match a["state"].as_str().unwrap_or("") {
        "starting" => say("Starting: your node is looking at where the attestation stands.".into(), "wait", ""),
        "level" => say("Level with Monero: your node pushes each new header as it is mined.".into(), "ok", ""),
        "catching_up" => {
            let left = behind.filter(|n| *n > 0).map(|n| format!(" {} still to push.", group(n))).unwrap_or_default();
            say(format!("Catching up on its own: the attestation lacked more than a batch.{left} Progress and time left are below."), "info", "")
        }
        "relaying" => {
            let left = behind.filter(|n| *n > 0).map(|n| format!(" {} still to go.", group(n))).unwrap_or_default();
            let held = if a["held"].as_bool().unwrap_or(false) {
                " The catch-up was cancelled, so your node pushes one batch about every 20 s until you switch automatic pushing off and on."
            } else {
                ""
            };
            say(format!("Your node pushes the next headers, a batch at a time.{left}{held}"), "info", "")
        }
        "waiting" => match a["why"].as_str().unwrap_or("") {
            "not_staked" => say(
                "Waiting for your stake: your node pushes nothing until the account is staked. It starts by itself once it is.".into(),
                "wait",
                "stakes",
            ),
            "stake_not_active" => say(
                "Your stake is not active (leaving or lost), so your node pushes nothing. Stake again; it starts by itself once the stake is active.".into(),
                "wait",
                "stakes",
            ),
            "wallet_closed" => say(
                "Your LEZ wallet is closed, so your node cannot sign. Unlock it in the LEZ App; your node goes on by itself.".into(),
                "wait",
                "wallet",
            ),
            "node_unreachable" => say(
                "Your node cannot reach the Monero node, so it pushes nothing. Check the Monero node in Settings; it goes on by itself when the node answers.".into(),
                "wait",
                "settings",
            ),
            "no_account" => say(
                "No account to push as: select one at the top of this page.".into(),
                "wait",
                "account",
            ),
            "no_attestation" => say("No attestation to push to: set one in Settings.".into(), "wait", "settings"),
            "attestation_unreadable" => say(
                "The attestation cannot be read now (LEZ or its program did not answer). Your node tries again by itself.".into(),
                "wait",
                "",
            ),
            "program_refused" => say(
                format!("The attestation program failed its check, so nothing is pushed to it{}. Check the attestation program in Settings.",
                        if reason.is_empty() { String::new() } else { format!(" ({})", reason.trim_end_matches('.')) }),
                "bad",
                "settings",
            ),
            "manual_push" => say(
                "A push you started is running. Automatic pushing goes on from the tip when it has ended.".into(),
                "info",
                "",
            ),
            _ => say(
                if reason.is_empty() { "Waiting: your node cannot push yet.".to_owned() } else { format!("Waiting: {}.", reason.trim_end_matches('.')) },
                "wait",
                "",
            ),
        },
        "retrying" => {
            let why = capital(&push_failure_reason(a["error"].as_str().unwrap_or("")));
            let failures = whole(&a["failures"]);
            let next = match opt(&a["nextInMs"]) {
                Some(ms) if ms > 0 => format!("Trying again in {}.", duration(ms.div_ceil(1000) * 1000)),
                _ => "Trying again with the next pass (about 20 s).".to_owned(),
            };
            let row = if failures > 1 { format!(" {failures} failures in a row: the pause grows, up to 5 min.") } else { String::new() };
            say(format!("The last try failed: {}. {next}{row}", why.trim_end_matches('.')), "bad", "")
        }
        // "off" while the config says on: the module has not caught up with a switch.
        _ => say("Automatic pushing is on. What it is doing has not been read yet.".into(), "wait", ""),
    }
}

/// How long the first line of a reason may be before it is cut (the whole error is in the details).
const FINALIZE_REASON_CHARS: usize = 90;

/// What `autoRelay.finalize` (monero_attestation_module v0.3.14) says, in words: `null` while the claims
/// whose windows ran are being finalized (or the module says nothing), else `{ line, details: [{ label,
/// value }] }`: one line for the page (a warning), and the module's own facts, the raw error first, for
/// a folded disclosure. `autoRelay.state` says nothing of it: a relayer can be level, or relaying, and
/// finalize nothing.
fn finalize_text(f: &Value) -> Value {
    if !f.is_object() {
        return Value::Null;
    }
    let error = f["error"].as_str().unwrap_or("").trim();
    let reason = push_failure_reason(error);
    let reason = reason.lines().next().unwrap_or("").trim_end_matches('.');
    let reason = if reason.chars().count() > FINALIZE_REASON_CHARS {
        format!("{}\u{2026}", reason.chars().take(FINALIZE_REASON_CHARS).collect::<String>().trim_end())
    } else {
        reason.to_owned()
    };
    let line = if reason.is_empty() {
        "Headers are not being finalized. Retrying.".to_owned()
    } else {
        format!("Headers are not being finalized ({reason}). Retrying.")
    };
    let mut details = Vec::new();
    if !error.is_empty() {
        details.push(json!({ "label": "Error", "value": error }));
    }
    let failures = whole(&f["failures"]);
    if failures > 0 {
        details.push(json!({ "label": "Passes failed in a row", "value": group(failures) }));
    }
    let since = whole(&f["since"]);
    if since > 0 {
        details.push(json!({ "label": "First failed", "value": crate::timefmt::moment(since / 1000) }));
    }
    if let Some(n) = opt(&f["waiting"]) {
        details.push(json!({ "label": "Headers waiting to be finalized", "value": group(n) }));
    }
    if let Some(n) = opt(&f["batch"]) {
        details.push(json!({ "label": "Sent in the next try", "value": group(n) }));
    }
    json!({ "line": line, "details": details })
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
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
        // The moment itself, in the zone chosen.
        let items = json!([{ "at": 1_799_762_700_000u64, "tense": "moment" }, { "at": 0, "tense": "moment" }]);
        crate::timefmt::with_zone("Europe/Paris", || {
            assert_eq!(times(now, &items).unwrap(), json!(["12 Jan 2027, 15:05 CET", ""]));
        });
        crate::timefmt::with_zone("UTC", || {
            assert_eq!(times(now, &items).unwrap(), json!(["12 Jan 2027, 14:05 UTC", ""]));
        });
        assert!(times(now, &json!({})).is_err());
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
                "tip": { "height": 10, "hash": "aa", "prev": "99" }, "advancedAt": 940_000,
                "attested": { "12": { "block": null, "claims": [] }, "11": { "block": null, "claims": [] },
                              "8": { "block": { "hash": "h8" }, "claims": [] }, "7": { "block": { "hash": "zz" }, "claims": [] } },
                "suspicious": [], "lez": "ok", "fraud": true })
    }

    fn states(rows: &Value) -> Vec<String> {
        rows.as_array().unwrap().iter().map(|r| r["state"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn rows_are_newest_first_beside_the_tip_its_parent_and_what_the_attestation_holds() {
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
        assert_eq!(rs[5]["attestedShort"], "zz");
        assert_eq!(rs[2]["mined"], 910_000);
        // The Relayer column: nobody pushed these, and a final block's relayer is not kept.
        assert_eq!(rs[1]["relayerShort"], "\u{2014}");
        assert_eq!(rs[1]["relayerHint"], "No header is pushed here.");
        assert_eq!(rs[2]["relayerHint"], "Who relayed a final block is not kept.");
        // A false header has its reason as a second line, in words.
        assert_eq!(rs[0]["detail"], "Its proof of work does not hold.");
        assert_eq!(rs[2]["detail"], "");
    }

    #[test]
    fn the_relayer_is_you_or_a_short_address_and_mined_is_short() {
        let mut env = row_env();
        env["attested"] = json!({
            "12": { "block": null, "claims": [{ "claim": "c12", "hash": "h12", "relayer": "27".repeat(32), "ours": true, "claimedAt": 980_000, "windowEndsAt": 1_042_000 }] },
            "11": { "block": null, "claims": [{ "claim": "c11", "hash": "h11", "relayer": "63".repeat(32), "ours": false, "claimedAt": 990_000, "windowEndsAt": 1_052_000 }] },
        });
        let rs = rows(&env).unwrap();
        assert_eq!(rs[0]["relayerShort"], "you");
        assert_eq!(rs[0]["relayerHint"], format!("Your account, {}", crate::account_address(&"27".repeat(32))));
        assert_eq!(rs[1]["relayerShort"], crate::account_short(&"63".repeat(32)));
        assert_eq!(rs[1]["relayerHint"], crate::account_address(&"63".repeat(32)));
        // Mined in its coarsest unit: a column narrow enough not to cut it.
        let now = 500_000_000;
        assert_eq!(ago_short(now - 33_000, now), "33 s ago");
        assert_eq!(ago_short(now - 4 * 60_000, now), "4 min ago");
        assert_eq!(ago_short(now - (24 * 3600 + 50 * 60) * 1000, now), "24 h ago");
        assert_eq!(ago_short(now - 50 * 3_600_000, now), "2 days ago");
        assert_eq!(ago_short(now + 5_000, now), "just now");
    }

    #[test]
    fn an_unreadable_row_says_why_in_words_and_keeps_the_raw_error() {
        let mut env = row_env();
        env["attested"] = json!({});
        env["lez"] = json!("failed");
        env["lezError"] =
            json!("monero_attestation_module.headers did not answer (timeout: call timed out after 30000ms)");
        let rs = rows(&env).unwrap();
        assert_eq!(rs[0]["state"], "unreadable");
        assert_eq!(rs[0]["detail"], "LEZ did not answer in time. Try again in a moment.");
        assert!(rs[0]["note"].as_str().unwrap().contains("timed out after 30000ms"));
        env["lezError"] = json!("lez_core: no account");
        assert_eq!(
            rows(&env).unwrap()[0]["detail"],
            "LEZ could not be read for this height. Try again; the details are on hover."
        );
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
    fn a_row_says_the_date_it_was_mined_in_the_chosen_zone() {
        let mut env = row_env();
        // 2027-01-12 14:05:00 UTC.
        env["headers"] = json!([{ "height": 12, "hash": "h12", "timestamp": 1_799_762_700u64 }]);
        env["now"] = json!(1_799_762_700_000u64 + 240_000);
        let at = |zone: &str| crate::timefmt::with_zone(zone, || rows(&env).unwrap()[0]["minedAtText"].clone());
        assert_eq!(at("UTC"), "12 Jan 2027, 14:05 UTC");
        assert_eq!(at("Europe/Paris"), "12 Jan 2027, 15:05 CET");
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
        assert_eq!(rs[1]["relayerText"], format!("pushed by {}", crate::account_short(&"63".repeat(32))));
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
    fn a_header_past_its_window_that_is_not_final_says_it_is_being_finalized_never_final() {
        let mut env = row_env();
        env["attested"] = json!({
            // The window ended 5 s ago, and 3 hours ago; the attestation holds no final block at either.
            "12": { "block": null, "claims": [{ "claim": "c12", "hash": "h12", "relayer": "27".repeat(32), "ours": true, "claimedAt": 900_000, "windowEndsAt": 995_000 }] },
            "11": { "block": null, "claims": [{ "claim": "c11", "hash": "h11", "relayer": "27".repeat(32), "ours": true, "claimedAt": 0, "windowEndsAt": 1_000_000 }] },
        });
        let rs = rows(&env).unwrap();
        for r in &rs.as_array().unwrap()[..2] {
            assert_eq!(r["state"], "finalizing");
            assert_eq!(r["stateText"], "Window over, finalizing");
            assert_eq!(r["tone"], "wait");
            assert!(!r["stateText"].as_str().unwrap().to_lowercase().contains("final now"));
        }
        assert_eq!(rs[0]["hint"], "Pushed 1 min ago; window over, not finalized yet");
        assert_eq!(rs[1]["hint"], "Pushed; window over, not finalized yet");
        // A second before it ends, it is still a window; once the attestation holds the block, it is final.
        env["now"] = json!(994_000);
        assert_eq!(rows(&env).unwrap()[0]["stateText"], "Pushed, final in 1 s");
        env["now"] = json!(1_000_000);
        env["attested"]["12"] = json!({ "block": { "hash": "h12" }, "claims": [] });
        let rs = rows(&env).unwrap();
        assert_eq!((rs[0]["state"].as_str(), rs[0]["stateText"].as_str()), (Some("final"), Some("Final")));
        // A window a dispute pauses has no end to pass.
        env["attested"]["11"]["claims"][0]["windowEndsAt"] = json!(null);
        assert_eq!(rows(&env).unwrap()[1]["stateText"], "Pushed, its window is paused by a dispute");
    }

    #[test]
    fn only_the_window_is_listed() {
        let mut env = row_env();
        env["window"] = json!({ "from": 9, "to": 11 });
        assert_eq!(rows_of(&env), ["absent", "final", "final"]);
    }

    #[test]
    fn the_push_says_what_it_is_doing_then_what_it_did() {
        let t =
            push_text(&json!({ "stage": "pushing", "count": 12, "sent": null, "fraud": true, "windowMs": 3_600_000 }))
                .unwrap();
        assert_eq!(t["button"], "Pushing 12 headers\u{2026}");
        assert_eq!(t["line"], "Your node is sending them to LEZ: one transaction for each header.");
        // Final once the challenge window has passed: said apart from the count.
        assert_eq!(t["note"], "Each header is final once its challenge window has passed, about 1 h after it is sent.");
        // Transactions sent, and the time left the module gives (the pace of its last minute), rounded.
        let t = push_text(&json!({ "stage": "pushing", "count": 1836, "sent": 312, "etaMs": 1_524_000, "elapsedMs": 312_000, "fraud": true, "windowMs": 3_600_000 }))
            .unwrap();
        assert_eq!(t["line"], "312 of 1,836 header transactions sent, about 25 min left.");
        // No time left until the module has a pace to give (not the pace since the start); and none when all are sent.
        let t = push_text(
            &json!({ "stage": "pushing", "count": 12, "sent": 5, "etaMs": null, "elapsedMs": 120_000, "fraud": false }),
        )
        .unwrap();
        assert_eq!(t["line"], "5 of 12 header transactions sent.");
        assert_eq!(t["note"], "");
        let t = push_text(&json!({ "stage": "pushing", "count": 12, "sent": 12, "etaMs": 0, "elapsedMs": 60_000 }))
            .unwrap();
        assert_eq!(t["line"], "12 of 12 header transactions sent.");
        assert_eq!(
            push_text(&json!({ "stage": "pushing", "count": 1 })).unwrap()["button"],
            "Pushing 1 header\u{2026}"
        );
        assert_eq!(push_text(&json!({ "stage": "pushing", "count": 0 })).unwrap()["button"], "Pushing headers\u{2026}");
        let done = push_text(&json!({ "stage": "done", "from": 1901, "to": 1913, "fraud": true, "windowMs": 60_000 }))
            .unwrap();
        assert_eq!(done["line"], "Included in LEZ: 12 headers, heights 1,901\u{2013}1,912; final in about 1 min.");
        let hour =
            push_text(&json!({ "stage": "done", "from": 5, "to": 6, "fraud": true, "windowMs": 3_600_000 })).unwrap();
        assert_eq!(hour["line"], "Included in LEZ: 1 header, height 5; final in about 1 h.");
        let test = push_text(&json!({ "stage": "done", "from": 3412087, "to": 3412091, "fraud": false })).unwrap();
        assert_eq!(test["line"], "Included in LEZ: 4 headers, heights 3,412,087\u{2013}3,412,090.");
        let none = push_text(&json!({ "stage": "done", "from": 7, "to": 7, "fraud": true })).unwrap();
        assert_eq!(none["line"], "There was nothing to push.");
        assert!(push_text(&json!({ "stage": "later" })).is_err());
    }

    #[test]
    fn the_time_left_is_rounded_and_renewed_every_ten_seconds() {
        let ask = |eta: u64, now: u64, memo: &Value| {
            push_text(
                &json!({ "stage": "pushing", "count": 600, "sent": 100, "etaMs": eta, "elapsedMs": now, "memo": memo }),
            )
            .unwrap()
        };
        // Rounded: to 10 s under a minute, to the minute under an hour, to 5 min under 10 h.
        for (ms, said) in [
            (3_000, "under 10 s"),
            (44_000, "about 40 s"),
            (49_999, "about 50 s"),
            (89_000, "about 1 min"),
            (1_524_000, "about 25 min"),
            (3_480_000, "about 58 min"),
            (5_070_000, "about 1 h 25 min"),
            (50_000_000, "about 14 h"),
        ] {
            let t = ask(ms, 20_000, &Value::Null);
            assert_eq!(t["line"], format!("100 of 600 header transactions sent, {said} left."), "{ms}");
        }
        // Held for 10 s: the same words and memo however the module's figure moves meanwhile.
        let first = ask(600_000, 60_000, &Value::Null);
        assert_eq!(first["line"], "100 of 600 header transactions sent, about 10 min left.");
        assert_eq!(first["memo"], json!({ "at": 60_000, "eta": 600_000 }));
        for now in [62_000, 65_000, 69_999] {
            let t = ask(1_200_000, now, &first["memo"]);
            assert_eq!(t["line"], first["line"], "{now}");
            assert_eq!(t["memo"], first["memo"], "{now}");
        }
        // Renewed at 10 s: half way between the new figure and what was shown, less the 10 s that passed
        // (600 s - 10 s = 590 s; with 1,200 s: 895 s, 15 min), not a jump to the new one.
        let renewed = ask(1_200_000, 70_000, &first["memo"]);
        assert_eq!(renewed["line"], "100 of 600 header transactions sent, about 15 min left.");
        assert_eq!(renewed["memo"], json!({ "at": 70_000, "eta": 895_000 }));
        // A new push (its clock back at the start) starts from the module's figure; no clock holds nothing.
        let fresh = ask(300_000, 15_000, &first["memo"]);
        assert_eq!(fresh["memo"], json!({ "at": 15_000, "eta": 300_000 }));
        let t = ask(300_000, 0, &first["memo"]);
        assert_eq!(t["line"], "100 of 600 header transactions sent, about 5 min left.");
        // The time left goes when the module has none, and the memo with it.
        let t = push_text(&json!({ "stage": "pushing", "count": 600, "sent": 100, "etaMs": null, "elapsedMs": 90_000, "memo": first["memo"] }))
            .unwrap();
        assert_eq!(t["line"], "100 of 600 header transactions sent.");
        assert_eq!(t["memo"], Value::Null);
    }

    #[test]
    fn the_switch_says_what_it_does_during_a_push() {
        let on = push_text(&json!({ "stage": "pushing", "count": 12, "sent": 5, "autoRelay": true })).unwrap();
        assert_eq!(on["auto"], "Takes over when this push is done: your node then pushes each new header itself.");
        let off = push_text(&json!({ "stage": "pushing", "count": 12, "sent": 5, "autoRelay": false })).unwrap();
        assert_eq!(off["auto"], "Switch it on and your node takes over when this push is done.");
        for stage in ["retrying", "silent"] {
            let t = push_text(&json!({ "stage": stage, "autoRelay": true })).unwrap();
            assert!(t["auto"].as_str().unwrap().starts_with("Takes over"), "{stage}");
        }
    }

    #[test]
    fn a_push_that_gets_no_answer_says_so_in_plain_words() {
        // Waiting to try again: the try that failed, the pause, what stays sent.
        let t = push_text(&json!({
            "stage": "retrying", "attempt": 1, "of": 3, "nextInMs": 9_400, "sent": 312, "count": 596,
            "error": "lez_core: no answer within 420 s (send)",
        }))
        .unwrap();
        assert_eq!(t["button"], "Trying again\u{2026}");
        assert_eq!(
            t["line"],
            "LEZ (lez_core) did not answer: try 1 of 3 failed. Trying again in 10 s. 312 header transactions are sent and stay sent."
        );
        let t = push_text(&json!({
            "stage": "retrying", "attempt": 2, "of": 3, "nextInMs": 20_000, "sent": 0,
            "error": "monero_node_module: no answer within 30 s (get_block 5)",
        }))
        .unwrap();
        assert_eq!(t["line"], "Your Monero node did not answer: try 2 of 3 failed. Trying again in 20 s.");
        // The status of the push is not read: not "Pushing N headers…" any more.
        let t = push_text(&json!({ "stage": "silent" })).unwrap();
        assert_eq!(t["button"], "Waiting for your node\u{2026}");
        assert_eq!(
            t["line"],
            "The attestation module isn't answering. The push may still be running; this view asks again every few seconds."
        );
        // Over: the tries spent, or an error that is not about an answer.
        let t = push_text(&json!({
            "stage": "failed", "count": 596, "sent": 312,
            "error": "gave up after 3 tries in a row: lez_core: no answer within 420 s (send)",
        }))
        .unwrap();
        assert_eq!(
            t["line"],
            "The push stopped after 312 of 596 header transactions: LEZ (lez_core) did not answer. What was sent stays sent; push again when it is back."
        );
        let t = push_text(&json!({ "stage": "failed", "count": 12, "sent": 2, "error": "header 5: lez_core: not sent: the sequencer refused" }))
            .unwrap();
        assert_eq!(
            t["line"],
            "The push stopped after 2 of 12 header transactions: header 5: lez_core: not sent: the sequencer refused. What was sent stays sent; push again when it is back."
        );
        let t =
            push_text(&json!({ "stage": "failed", "count": 11, "sent": 0, "error": "claims refused: AlreadyFinal" }))
                .unwrap();
        assert_eq!(
            t["line"],
            "The push stopped after 0 of 11 header transactions: another relayer's headers became final first, so the next ones on your list were already on LEZ. What was sent stays sent; push again for the headers still missing."
        );
        let t = push_text(&json!({ "stage": "failed", "error": "the configured account is not staked on the attestation (call stake)" }))
            .unwrap();
        assert_eq!(
            t["line"],
            "The push did not start: the configured account is not staked on the attestation (call stake)."
        );
    }

    #[test]
    fn counts_are_grouped() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(3412090), "3,412,090");
    }

    fn auto(a: Value) -> Value {
        push_text(&json!({ "stage": "auto", "enabled": true, "autoRelay": a })).unwrap()
    }

    #[test]
    fn automatic_pushing_says_each_state_and_never_that_it_pushes_when_it_does_not() {
        let at = |state: &str, why: Value| json!({ "enabled": true, "state": state, "why": why, "behind": null, "failures": 0, "nextInMs": null, "held": false });
        let level = auto(at("level", Value::Null));
        assert_eq!(level["line"], "Level with Monero: your node pushes each new header as it is mined.");
        assert_eq!(level["tone"], "ok");
        let start = auto(at("starting", Value::Null));
        assert!(start["line"].as_str().unwrap().starts_with("Starting"));
        let mut relaying = at("relaying", Value::Null);
        relaying["behind"] = json!(1200);
        assert_eq!(
            auto(relaying.clone())["line"],
            "Your node pushes the next headers, a batch at a time. 1,200 still to go."
        );
        relaying["held"] = json!(true);
        assert!(auto(relaying)["line"].as_str().unwrap().contains("The catch-up was cancelled"));
        let mut catching = at("catching_up", Value::Null);
        catching["behind"] = json!(1836);
        let c = auto(catching);
        assert!(c["line"].as_str().unwrap().starts_with("Catching up on its own"));
        assert!(c["line"].as_str().unwrap().contains("1,836 still to push"));
        assert!(c["blocked"].as_str().unwrap().contains("Cancel"));
        // Waiting: each why says what it waits for, and the way out where there is one.
        let waits = [
            ("not_staked", "Waiting for your stake", "stakes"),
            ("stake_not_active", "Your stake is not active", "stakes"),
            ("wallet_closed", "Your LEZ wallet is closed", "wallet"),
            ("node_unreachable", "Your node cannot reach the Monero node", "settings"),
            ("no_account", "No account to push as", "account"),
            ("no_attestation", "No attestation to push to", "settings"),
            ("attestation_unreadable", "The attestation cannot be read now", ""),
            ("program_refused", "The attestation program failed its check", "settings"),
            ("manual_push", "A push you started is running", ""),
        ];
        for (why, starts, action) in waits {
            let t = auto(at("waiting", json!(why)));
            assert!(t["line"].as_str().unwrap().starts_with(starts), "{why}: {}", t["line"]);
            assert_eq!(t["action"], action, "{why}");
            assert!(!t["line"].as_str().unwrap().contains("pushes each"), "{why} must not claim it pushes");
            assert_eq!(
                t["tone"],
                if why == "program_refused" {
                    "bad"
                } else if why == "manual_push" {
                    "info"
                } else {
                    "wait"
                },
                "{why}"
            );
        }
        // A why the view does not know yet: the module's own words.
        let mut other = at("waiting", json!("something_new"));
        other["reason"] = json!("the moon is in the wrong phase.");
        assert_eq!(auto(other)["line"], "Waiting: the moon is in the wrong phase.");
        let mut refused = at("waiting", json!("program_refused"));
        refused["reason"] = json!("the image id is not the one expected");
        assert!(auto(refused)["line"].as_str().unwrap().contains("(the image id is not the one expected)"));
    }

    #[test]
    fn automatic_pushing_that_failed_says_how_and_when_it_tries_again() {
        let t = auto(
            json!({ "enabled": true, "state": "retrying", "error": "lez_core: no answer within 60 s", "failures": 3,
                             "nextInMs": 41_500, "behind": null, "why": null, "held": false }),
        );
        assert_eq!(
            t["line"],
            "The last try failed: LEZ (lez_core) did not answer. Trying again in 42 s. 3 failures in a row: the pause grows, up to 5 min."
        );
        assert_eq!(t["tone"], "bad");
        let next =
            auto(json!({ "enabled": true, "state": "retrying", "error": "refused", "failures": 1, "nextInMs": null }));
        assert_eq!(next["line"], "The last try failed: Refused. Trying again with the next pass (about 20 s).");
    }

    #[test]
    fn headers_that_are_not_being_finalized_are_said_beside_a_healthy_state() {
        let level = json!({ "enabled": true, "state": "level", "why": null, "behind": null, "failures": 0 });
        // Finalizing works, or nothing is ready (null): nothing to say.
        assert_eq!(auto(level.clone())["finalize"], Value::Null);
        let mut failing = level.clone();
        failing["finalize"] = json!({ "error": "wallet FFI error 26", "failures": 41, "since": 1_799_762_700_000u64,
                                      "waiting": 182, "batch": 1 });
        let t = crate::timefmt::with_zone("UTC", || auto(failing.clone()));
        // `autoRelay.state` stays what it was: the state's own line is not touched.
        assert_eq!(t["line"], "Level with Monero: your node pushes each new header as it is mined.");
        assert_eq!(t["tone"], "ok");
        assert_eq!(
            t["finalize"]["line"],
            "Headers are not being finalized (the LEZ wallet refused it: the transaction would fail). Retrying."
        );
        let details: Vec<String> = t["finalize"]["details"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| format!("{}: {}", d["label"].as_str().unwrap(), d["value"].as_str().unwrap()))
            .collect();
        assert_eq!(
            details,
            [
                "Error: wallet FFI error 26",
                "Passes failed in a row: 41",
                "First failed: 12 Jan 2027, 14:05 UTC",
                "Headers waiting to be finalized: 182",
                "Sent in the next try: 1",
            ]
        );
        // Another error is given as it is, cut when long; the whole of it stays in the details.
        failing["finalize"] = json!({ "error": "x".repeat(300), "failures": 1, "since": 0, "waiting": 6, "batch": 6 });
        let t = auto(failing.clone());
        let line = t["finalize"]["line"].as_str().unwrap();
        assert!(
            line.starts_with("Headers are not being finalized (xxx") && line.ends_with("\u{2026}). Retrying."),
            "{line}"
        );
        assert!(line.chars().count() < 140);
        assert_eq!(t["finalize"]["details"][0]["value"].as_str().unwrap().len(), 300);
        // No error given: still said.
        failing["finalize"] = json!({ "failures": 2 });
        assert_eq!(auto(failing.clone())["finalize"]["line"], "Headers are not being finalized. Retrying.");
        // It shows in every state that is on, and in none when automatic pushing is off.
        failing["finalize"] = json!({ "error": "refused", "failures": 1 });
        failing["state"] = json!("relaying");
        assert_eq!(auto(failing.clone())["finalize"]["line"], "Headers are not being finalized (refused). Retrying.");
        failing["enabled"] = json!(false);
        let off = push_text(&json!({ "stage": "auto", "enabled": false, "autoRelay": failing })).unwrap();
        assert_eq!(off["finalize"], Value::Null);
    }

    #[test]
    fn what_a_push_did_promises_no_time_to_final_while_finalizing_fails() {
        let done = |failing: bool| {
            let mut env = json!({ "stage": "done", "from": 801, "to": 983, "fraud": true, "windowMs": 300_000 });
            if failing {
                env["finalizeFailing"] = json!(true);
            }
            push_text(&env).unwrap()["line"].as_str().unwrap().to_owned()
        };
        assert_eq!(done(false), "Included in LEZ: 182 headers, heights 801\u{2013}982; final in about 5 min.");
        assert_eq!(
            done(true),
            "Included in LEZ: 182 headers, heights 801\u{2013}982. Not final yet: finalizing is failing."
        );
        // A test attestation has no window to wait out.
        let test = push_text(&json!({ "stage": "done", "from": 5, "to": 6, "fraud": false, "finalizeFailing": true }))
            .unwrap();
        assert_eq!(test["line"], "Included in LEZ: 1 header, height 5.");
    }

    #[test]
    fn the_wallets_refusal_is_said_in_words() {
        assert_eq!(push_failure_reason("wallet FFI error 26"), "the LEZ wallet refused it: the transaction would fail");
        assert_eq!(
            push_failure_reason("lez_core: send failed: wallet FFI error 26 (SimulatedRevert)"),
            "the LEZ wallet refused it: the transaction would fail"
        );
        assert_eq!(push_failure_reason("wallet FFI error 7"), "the LEZ wallet refused it (error 7)");
        assert_eq!(push_failure_reason("wallet FFI error"), "the LEZ wallet refused it");
        // No signer: the push's account was not checked here, so neither cause is ruled out.
        let unsigned = push_failure_reason("send_generic_public_transaction: wallet FFI error 99");
        assert!(unsigned.contains("no key for this account") && unsigned.contains("lez_core"), "{unsigned}");
        // A push that failed with it says so too.
        let t =
            push_text(&json!({ "stage": "failed", "count": 10, "sent": 4, "error": "wallet FFI error 26" })).unwrap();
        assert_eq!(
            t["line"],
            "The push stopped after 4 of 10 header transactions: the LEZ wallet refused it: the transaction would fail. What was sent stays sent; push again when it is back."
        );
    }

    #[test]
    fn automatic_pushing_off_says_nothing_unless_it_is_stopping_and_unread_says_so() {
        let off = push_text(&json!({ "stage": "auto", "enabled": false, "autoRelay": { "enabled": false, "state": "off", "why": null } })).unwrap();
        assert_eq!(off["line"], "");
        assert_eq!(off["blocked"], "");
        let stopping = push_text(&json!({ "stage": "auto", "enabled": false, "autoRelay": { "enabled": false, "state": "off", "why": "stopping" } })).unwrap();
        assert!(stopping["line"].as_str().unwrap().starts_with("Stopping"));
        // On in the config, status not read (an older module has none): not "pushing".
        let unread = push_text(&json!({ "stage": "auto", "enabled": true, "autoRelay": null })).unwrap();
        assert_eq!(unread["line"], "Automatic pushing is on. What it is doing has not been read yet.");
    }

    #[test]
    fn a_catch_up_of_its_own_says_so_and_what_cancel_does() {
        let manual = push_text(&json!({ "stage": "pushing", "count": 600, "sent": 100 })).unwrap();
        assert_eq!(manual["button"], "Pushing 600 headers\u{2026}");
        assert_eq!(
            manual["cancel"],
            "Cancel stops the push after the transaction in flight; what was sent stays sent."
        );
        let auto_job =
            push_text(&json!({ "stage": "pushing", "count": 600, "sent": 100, "autoJob": true, "autoRelay": true }))
                .unwrap();
        assert_eq!(auto_job["button"], "Catching up\u{2026}");
        assert_eq!(auto_job["line"], "100 of 600 header transactions sent.");
        assert_eq!(auto_job["auto"], "");
        assert!(auto_job["cancel"].as_str().unwrap().contains("Automatic pushing stays on"));
        let failed = push_text(
            &json!({ "stage": "failed", "autoJob": true, "count": 600, "sent": 100, "error": "lez_core: timed out" }),
        )
        .unwrap();
        assert_eq!(
            failed["line"],
            "The automatic catch-up stopped after 100 of 600 header transactions: LEZ (lez_core) did not answer. What was sent stays sent; your node tries again by itself, after a pause."
        );
        let refused = push_text(&json!({ "stage": "refused", "error": "autoRelay is catching up on its own: its push is running (1,836 headers)" })).unwrap();
        assert!(refused["line"].as_str().unwrap().starts_with("Your node is already catching up on its own"));
        assert_eq!(push_text(&json!({ "stage": "refused", "error": "a push is running" })).unwrap()["line"], "");
    }
}
