//! Answering disputes, what Relay says and decides about it so the view only
//! draws it. A person agrees to every LEZ transaction a dispute costs: the
//! attestation module (v0.3.7) sends a dispute's moves on its own only with
//! `autoDefend`, off by default; otherwise it lists what awaits an answer
//! (`awaiting`) and the person makes each move (`respond`). Pure: JSON in,
//! JSON out.
//!
//! The words follow the app's ([`ui/README.md`], "Words"): plain, no badges, a
//! move said as what it does, the account that signs and the deadline in the
//! confirmation, what is lost if it is missed.

use serde_json::{json, Value};

use crate::account_short as short;
use crate::headers::{duration, group};

type Result<T> = std::result::Result<T, String>;

/// The time of day of `at` (ms since the epoch) in the time zone chosen in Settings, with its name:
/// `14:32 CET`.
pub fn clock(at: u64) -> String {
    crate::timefmt::clock(at)
}

fn whole(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)).or_else(|| v.as_str()?.parse().ok())
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// What a move does, in words, as it is sent.
fn move_text(kind: &str) -> &'static str {
    match kind {
        "bisect" => "Answer this round: send the checkpoints of your node's own computation, which narrow the dispute down to a smaller part.",
        "one_step" => "Settle the dispute: send the single step in question, which LEZ checks itself.",
        "choose" => "Answer this round: pick the part where the relayer's checkpoints first differ from your node's computation, which narrows the dispute down.",
        "claim_bond" => "Take the challenger's bond: it missed its deadline.",
        "claim_win" => "Claim the win: the relayer missed its deadline, so its header falls and its stake is slashed, with part of it yours.",
        "close" => "Close the dispute: the header was settled another way, and your bond comes back.",
        _ => "Make the next move of this dispute.",
    }
}

/// What missing the deadline costs, for a move that has one.
fn late_text(role: &str) -> &'static str {
    if role == "challenger" {
        "if it is not sent in time, the relayer wins and you lose your bond"
    } else {
        "if it is not sent in time, the challenger wins and your stake is slashed"
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
}

fn what(item: &Value) -> String {
    let block = match whole(&item["height"]) {
        Some(h) => format!("block {}", group(h)),
        None => "the data its headers rely on".to_owned(),
    };
    if text(&item["role"]) == "challenger" {
        format!("Your challenge of {block}")
    } else {
        format!("Your header for {block} was challenged")
    }
}

/// One dispute that awaits a move: `awaiting`'s entry, in words.
fn answer(item: &Value, read_at: u64, window: Option<u64>, account: &str) -> Value {
    let kind = text(&item["move"]);
    let role = text(&item["role"]);
    let left = whole(&item["timeLeft"]);
    let deadline = whole(&item["deadline"]).map(|_| {
        let at = read_at + left.unwrap_or(0);
        (at, clock(at))
    });
    let urgent = left.is_some_and(|l| l < 5 * 60_000 || window.is_some_and(|w| l * 4 <= w));
    let who = if account.is_empty() { "your account".to_owned() } else { format!("your account {}", short(account)) };
    let (line, deadline_text) = match &deadline {
        Some((_, t)) if left == Some(0) => {
            ("Respond now: it costs a LEZ transaction.".to_owned(), format!("now (it was due at {t})"))
        }
        Some((_, t)) => (format!("Respond before {t}: it costs a LEZ transaction."), format!("before {t}")),
        None => ("It costs a LEZ transaction; no deadline presses.".to_owned(), String::new()),
    };
    let late = match &deadline {
        Some((_, t)) => format!(" It must be sent before {t}: {}.", late_text(role)),
        None => String::new(),
    };
    json!({
        "key": format!("{}:{}", text(&item["claim"]), text(&item["challenger"])),
        "claim": text(&item["claim"]), "challenger": text(&item["challenger"]), "program": text(&item["program"]),
        "role": role, "move": kind, "height": item["height"],
        "what": what(item),
        "moveText": move_text(kind),
        "deadlineText": deadline_text,
        "line": line,
        "urgent": urgent,
        "tone": if deadline.is_none() { "info" } else if urgent { "bad" } else { "wait" },
        "buttonText": "Respond",
        "confirmTitle": "Respond to this dispute?",
        "confirmMessage": format!("{}: {} This sends one LEZ transaction from {who}, and its fee comes out of that account.{late}",
                                  what(item), move_text(kind)),
        "confirmButton": "Send this move",
        "sort": deadline.map_or(u64::MAX, |d| d.0),
    })
}

/// The whole of what Relay says about answering disputes.
///
/// `env`: `{ autoDefend (true, false, or null/absent: the attestation module
/// is older than v0.3.7 and answers on its own, always), awaiting (the
/// module's `awaiting()`), awaitingError, readAt (ms, the device's clock when
/// it was read), account (hex, or empty), walletClosed,
/// programOk (false: the attestation program failed its check), busy (a
/// response is on its way), responseWindowMs, challengedCount (the account's
/// headers under challenge) }`.
///
/// Answer: `{ mode ("on" | "off" | "always"), items, byKey (the same, by `key`), attention, blocked,
/// toggle, texts }`. `items`: a button's worth for each dispute that awaits a
/// move, soonest deadline first, `{ key, claim, challenger, role, move,
/// height, what, moveText, line, deadlineText, tone, buttonText, confirmTitle,
/// confirmMessage, confirmButton }`. `attention`: `{ text, tone }` while the
/// person must answer, or null. `blocked`: why a Respond button is greyed
/// out, or "". `toggle`: `{ label, checked, line, why (it cannot be changed
/// now), confirmTitle, confirmMessage, confirmButton }`. `texts`: the
/// sentences that depend on who answers: `hot`, `autoPush`, `unstake`,
/// `challengeAfter`, `suspicious`, `ongoing`, `noDisputes`, `bondNote`,
/// `challengedNote`.
pub fn view(env: &Value) -> Result<Value> {
    let mode = match env["autoDefend"].as_bool() {
        Some(true) => "on",
        Some(false) => "off",
        None => "always",
    };
    let account = text(&env["account"]);
    let read_at = whole(&env["readAt"]).unwrap_or(0);
    let window = whole(&env["responseWindowMs"]);
    let window_text = window.map_or_else(|| "the response window".to_owned(), duration);
    let who = if account.is_empty() { "your account".to_owned() } else { format!("your account {}", short(account)) };

    let mut items: Vec<Value> = env["awaiting"]
        .as_array()
        .map(|a| a.iter().map(|i| answer(i, read_at, window, account)).collect())
        .unwrap_or_default();
    items.sort_by_key(|i| i["sort"].as_u64().unwrap_or(u64::MAX));
    for i in &mut items {
        i.as_object_mut().expect("an object").remove("sort");
    }

    let by_key: serde_json::Map<String, Value> =
        items.iter().map(|i| (i["key"].as_str().unwrap_or("").to_owned(), i.clone())).collect();

    // What the person must do, said once, where it is not already a button.
    let timed: Vec<&Value> = items.iter().filter(|i| i["deadlineText"] != "").collect();
    let attention = if mode == "on" || items.is_empty() {
        Value::Null
    } else if let Some(first) = timed.first() {
        let n = timed.len();
        let loses = "A move missed loses the stake of a challenged header, or the bond of a challenge.";
        let text = if n == 1 {
            format!(
                "A dispute awaits your move: respond {}. Your node does not answer for you. {loses}",
                first["deadlineText"].as_str().unwrap_or("")
            )
        } else {
            format!(
                "{n} disputes await your move: the first is due {}. Your node does not answer for you. {loses}",
                first["deadlineText"].as_str().unwrap_or("")
            )
        };
        json!({ "text": text, "tone": if timed.iter().any(|i| i["urgent"] == true) { "bad" } else { "wait" } })
    } else {
        let n = items.len();
        let what = if n == 1 { "A dispute is".to_owned() } else { format!("{n} disputes are") };
        json!({ "text": format!("{what} waiting for you to collect: the other side missed its deadline. Nothing is lost by waiting."), "tone": "info" })
    };

    // What stops every send of the relayer's, in the app's words for it (ZxmrClient.roleReason).
    let stopped = if account.is_empty() {
        "Select the relayer's account first: at the top of this page."
    } else if env["walletClosed"].as_bool().unwrap_or(false) {
        "Unlock your LEZ wallet in the LEZ App first (top of this page)."
    } else if env["programOk"].as_bool() == Some(false) {
        "The attestation program failed its check, so nothing is sent to it. Choose another in Settings."
    } else {
        ""
    };
    let busy = env["busy"].as_bool().unwrap_or(false);
    let blocked = if stopped.is_empty() && busy { "Waiting for the last transaction." } else { stopped };

    let toggle = json!({
        "label": "Answer disputes automatically",
        "checked": mode != "off",
        "line": match mode {
            "on" => format!("On. {} signs each move of a dispute on its own while your LEZ wallet is unlocked, within each deadline: this is a hot wallet. Keep your node running and the wallet unlocked: a deadline missed loses the stake or the bond.", cap(&who)),
            "off" => format!("Off. Your node reads each dispute and sends nothing. When one of your headers is challenged, or a dispute you started needs your move, you respond yourself within {window_text}, or you lose the stake or the bond."),
            _ => "Your node's attestation module is older than v0.3.7: it always answers disputes on its own. Update it to choose.".to_owned(),
        },
        "why": if mode == "always" { "Your node's attestation module is older than v0.3.7: it always answers on its own." }
               // Turning it off is always possible.
               else if mode == "on" { "" } else { stopped },
        "confirmTitle": "Answer disputes automatically?",
        "confirmMessage": format!("From now on your node sends each move of a dispute from {who} on its own, while your LEZ wallet is unlocked, with no question asked: it defends your pushed headers when they are challenged, and plays the disputes you start. Each move is a LEZ transaction, and its fee comes out of that account. The account signs without you, so it is a hot wallet, and it holds the stake and the bonds that are at risk. If your node is stopped or the wallet is locked past a deadline ({window_text} for each move), the stake or the bond is lost. Turn it off to respond yourself."),
        "confirmButton": "Turn on",
    });

    let on = mode != "off";
    let challenged = whole(&env["challengedCount"]).unwrap_or(0);
    let texts = json!({
        "hot": if on { "Its stake is at risk if a header it pushed is proven forged, or if it stops defending a challenged header in time." }
               else { "Its stake is at risk if a header it pushed is proven forged, or if you do not answer a challenge of one in time." },
        "autoPush": if on { "Your node pushes each new Monero block, finalizes each header once its window has passed, and defends it if challenged. Keep it running while it relays." }
                    else { "Your node pushes each new Monero block and finalizes each header once its window has passed. It does not answer a challenge of one: you do, with Respond, or turn on Answer disputes automatically. Keep it running while it relays." },
        "unstake": if on { "Headers already pushed stay open and your node keeps defending them." }
                   else { "Headers already pushed stay open. Your node does not answer disputes for you: if one is challenged, you respond yourself before its deadline." },
        "challengeAfter": if on { format!("Your node then plays every round of the dispute for you, each within {window_text}. Keep it running until the dispute ends: if a round's deadline passes while it is stopped or offline, you lose the bond. If the header turns out to be true, you lose the bond too. If it is forged, you get the bond back and part of the relayer's stake.") }
                          else { format!("Your node does not play the dispute for you: you respond to each round yourself (Respond, on Headers or Disputes), each within {window_text}. A round you miss loses the bond, and so does a header that turns out to be true. If it is forged, you get the bond back and part of the relayer's stake.") },
        "suspicious": if on { "Pending headers your node finds forged. Challenge one to post a bond; your node then plays every round of the dispute for you until it ends." }
                      else { "Pending headers your node finds forged. Challenge one to post a bond; you then respond to each round of the dispute yourself until it ends." },
        "ongoing": if on { format!("Your node plays each move within the response window ({window_text}). Keep it running until a dispute ends.") }
                   else { format!("Your node does not play for you: respond to each move within the response window ({window_text}), or lose the stake or the bond.") },
        "noDisputes": if on { "None. A dispute starts when you challenge a header, or when someone challenges one your node pushed; your node then plays it." }
                      else { "None. A dispute starts when you challenge a header, or when someone challenges one your node pushed; you then respond to each move." },
        "bondNote": if on { format!("Your node plays each move of a dispute you started within {window_text}; a move it misses forfeits the bond, as does a header that turns out true.") }
                    else { format!("You play each move of a dispute you started within {window_text} (Respond); a move you miss forfeits the bond, as does a header that turns out true.") },
        "challengedNote": format!("{challenged} of your headers are challenged: their windows are paused, and {}",
                                  if on { "your node defends them" } else { "they await your response" }),
    });

    Ok(
        json!({ "mode": mode, "items": items, "byKey": by_key, "attention": attention, "blocked": blocked, "toggle": toggle, "texts": texts }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claimant(deadline_in: u64) -> Value {
        json!({ "program": "aa", "claim": "c1", "challenger": "d1", "role": "claimant", "move": "bisect", "height": 3000735,
                "deadline": 1_000_000 + deadline_in, "now": 1_000_000, "timeLeft": deadline_in, "account": "27".repeat(32) })
    }

    fn env(auto: Value, awaiting: Vec<Value>) -> Value {
        json!({ "autoDefend": auto, "awaiting": awaiting, "readAt": 1_700_000_000_000u64,
                "account": "27".repeat(32), "responseWindowMs": 1_800_000, "challengedCount": 1 })
    }

    #[test]
    fn the_clock_is_the_chosen_time_zones() {
        // 2023-11-14 22:13:20 UTC.
        crate::timefmt::with_zone("UTC", || {
            assert_eq!(clock(1_700_000_000_000), "22:13 UTC");
            assert_eq!(clock(1_700_000_000_000 + 2 * 3_600_000), "00:13 UTC");
        });
        crate::timefmt::with_zone("Europe/Paris", || assert_eq!(clock(1_700_000_000_000), "23:13 CET"));
        crate::timefmt::with_zone("America/New_York", || assert_eq!(clock(1_700_000_000_000), "17:13 EST"));
        crate::timefmt::with_zone("Asia/Kathmandu", || assert_eq!(clock(1_700_000_000_000), "03:58 +05:45"));
    }

    #[test]
    fn a_challenged_header_says_when_to_respond_what_the_move_is_and_from_which_account() {
        let v = view(&env(json!(false), vec![claimant(14 * 60_000)])).unwrap();
        assert_eq!(v["mode"], "off");
        let i = &v["items"][0];
        assert_eq!(i["key"], "c1:d1");
        assert_eq!(i["what"], "Your header for block 3,000,735 was challenged");
        assert_eq!(i["line"], "Respond before 22:27 UTC: it costs a LEZ transaction.");
        assert_eq!(i["buttonText"], "Respond");
        assert_eq!(i["tone"], "wait");
        let m = i["confirmMessage"].as_str().unwrap();
        assert!(
            m.contains(&format!("one LEZ transaction from your account {}", crate::account_short(&"27".repeat(32)))),
            "{m}"
        );
        assert!(m.contains("before 22:27") && m.contains("your stake is slashed"), "{m}");
        let a = &v["attention"];
        assert_eq!(a["tone"], "wait");
        assert!(a["text"].as_str().unwrap().contains("respond before 22:27"), "{a}");
        assert!(a["text"].as_str().unwrap().contains("Your node does not answer for you"), "{a}");
        assert_eq!(v["blocked"], "");
    }

    #[test]
    fn a_deadline_close_is_urgent_and_the_soonest_comes_first() {
        let mut later = claimant(20 * 60_000);
        later["claim"] = json!("c2");
        let v = view(&env(json!(false), vec![later, claimant(2 * 60_000)])).unwrap();
        assert_eq!(v["items"][0]["key"], "c1:d1");
        assert_eq!(v["items"][0]["tone"], "bad");
        assert_eq!(v["items"][1]["tone"], "wait");
        assert_eq!(v["attention"]["tone"], "bad");
        assert!(
            v["attention"]["text"]
                .as_str()
                .unwrap()
                .starts_with("2 disputes await your move: the first is due before 22:15"),
            "{}",
            v["attention"]
        );
    }

    #[test]
    fn a_challengers_move_and_a_collect_have_their_own_words() {
        let mut choose = claimant(10 * 60_000);
        choose["role"] = json!("challenger");
        choose["move"] = json!("choose");
        let mut collect = claimant(0);
        collect["move"] = json!("claim_bond");
        collect["deadline"] = Value::Null;
        collect["timeLeft"] = Value::Null;
        let v = view(&env(json!(false), vec![choose, collect])).unwrap();
        assert_eq!(v["items"][0]["what"], "Your challenge of block 3,000,735");
        assert!(v["items"][0]["confirmMessage"].as_str().unwrap().contains("you lose your bond"));
        assert_eq!(v["items"][1]["line"], "It costs a LEZ transaction; no deadline presses.");
        assert_eq!(v["items"][1]["tone"], "info");
        // The attention counts the timed one only: the collect waits.
        assert!(
            v["attention"]["text"].as_str().unwrap().starts_with("A dispute awaits your move"),
            "{}",
            v["attention"]
        );
        // Only a collect waits: nothing is lost by waiting.
        let mut only = claimant(0);
        only["move"] = json!("claim_win");
        only["deadline"] = Value::Null;
        only["timeLeft"] = Value::Null;
        let v = view(&env(json!(false), vec![only])).unwrap();
        assert_eq!(v["attention"]["tone"], "info");
        assert!(v["attention"]["text"].as_str().unwrap().contains("Nothing is lost by waiting"));
    }

    #[test]
    fn with_automatic_answers_on_there_is_no_attention_and_the_words_say_the_node_plays() {
        let v = view(&env(json!(true), vec![claimant(60_000)])).unwrap();
        assert_eq!(v["mode"], "on");
        assert_eq!(v["attention"], Value::Null);
        assert_eq!(v["toggle"]["checked"], true);
        assert!(
            v["toggle"]["line"]
                .as_str()
                .unwrap()
                .starts_with(&format!("On. Your account {} signs each move", crate::account_short(&"27".repeat(32)))),
            "{}",
            v["toggle"]["line"]
        );
        assert!(v["texts"]["unstake"].as_str().unwrap().contains("keeps defending"));
        assert!(v["texts"]["challengeAfter"].as_str().unwrap().contains("plays every round"));
        assert_eq!(
            v["texts"]["challengedNote"],
            "1 of your headers are challenged: their windows are paused, and your node defends them"
        );
    }

    #[test]
    fn with_them_off_no_text_says_the_node_defends() {
        let v = view(&env(json!(false), vec![])).unwrap();
        assert_eq!(v["attention"], Value::Null);
        assert_eq!(v["toggle"]["checked"], false);
        for key in [
            "hot",
            "autoPush",
            "unstake",
            "challengeAfter",
            "suspicious",
            "ongoing",
            "noDisputes",
            "bondNote",
            "challengedNote",
        ] {
            let t = v["texts"][key].as_str().unwrap();
            assert!(
                !t.contains("keeps defending")
                    && !t.contains("plays every round")
                    && !t.contains("your node plays")
                    && !t.contains("your node defends")
                    && !t.contains("and defends it"),
                "{key}: {t}"
            );
        }
        assert!(v["texts"]["challengedNote"].as_str().unwrap().ends_with("they await your response"));
        assert!(v["texts"]["ongoing"].as_str().unwrap().contains("(30 min)"), "{}", v["texts"]["ongoing"]);
        assert!(v["toggle"]["confirmMessage"].as_str().unwrap().contains("hot wallet"));
    }

    #[test]
    fn an_older_module_answers_on_its_own_and_cannot_be_asked_to_stop() {
        let mut e = env(Value::Null, vec![]);
        e["autoDefend"] = Value::Null;
        let v = view(&e).unwrap();
        assert_eq!(v["mode"], "always");
        assert_eq!(v["toggle"]["checked"], true);
        assert!(v["toggle"]["why"].as_str().unwrap().contains("older than v0.3.7"));
        assert!(v["texts"]["unstake"].as_str().unwrap().contains("keeps defending"));
    }

    #[test]
    fn respond_is_greyed_with_a_reason() {
        let mut e = env(json!(false), vec![claimant(60_000)]);
        e["walletClosed"] = json!(true);
        assert!(view(&e).unwrap()["blocked"].as_str().unwrap().starts_with("Unlock your LEZ wallet"));
        e["walletClosed"] = json!(false);
        e["busy"] = json!(true);
        assert_eq!(view(&e).unwrap()["blocked"], "Waiting for the last transaction.");
        e["account"] = json!("");
        assert!(view(&e).unwrap()["blocked"].as_str().unwrap().starts_with("Select the relayer"));
        assert!(view(&e).unwrap()["toggle"]["why"].as_str().unwrap().starts_with("Select the relayer"));
    }

    /// Turned on, it would send nothing to a program that failed its check; turned off, always.
    #[test]
    fn automatic_answers_wait_for_a_program_that_passes_and_can_always_be_turned_off() {
        for (key, value) in [("programOk", json!(false)), ("account", json!("")), ("walletClosed", json!(true))] {
            let why = |auto: bool| {
                let mut e = env(json!(auto), vec![]);
                e[key] = value.clone();
                view(&e).unwrap()["toggle"]["why"].as_str().unwrap().to_owned()
            };
            assert_ne!(why(false), "", "{key}");
            assert_eq!(why(true), "", "{key}");
        }
        // A move on its way is no reason.
        let mut e = env(json!(false), vec![]);
        e["busy"] = json!(true);
        assert_eq!(view(&e).unwrap()["toggle"]["why"], "");
    }
}
