//! A transaction that was not sent, and why, in words. `lez_core` gives a refused send only as the wallet's code
//! (`wallet FFI error 26`); the person reads what stopped it and what to do. The code and the simulator's own
//! message stay beside it, as the technical details.
//!
//! An error is a `String` in this crate, so an [`Unsent`] is one too: its sentence, then [`TECHNICAL`] and the
//! details. `job_status` reads it back ([`Unsent::read`]) and gives the two apart.

use serde_json::{json, Value};

use crate::curate::fmt::{native_meta, units};
use crate::{account_short, address, wallet_refused_with};

/// How a refusal by `lez_core` starts, as `service::judge` gives it.
pub const REFUSED: &str = "Refused by LEZ, nothing was sent: ";
const TECHNICAL: &str = "\nTechnical details: ";
const NOT_ENOUGH: &str = "Not enough LGO";
/// Of this transaction only: what was sent before it in the same work stays sent, and paid.
const NOTHING: &str = "This transaction was not sent and cost nothing.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsent {
    /// The cause in a few words, for a title: "Not enough LGO".
    cause: String,
    /// What happened and what to do, in sentences.
    text: String,
    technical: String,
}

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{TECHNICAL}{}", self.plain(), self.technical)
    }
}

/// The account that signs a refused send and pays its fee (hex), and what it holds, when that could be read.
pub struct Payer<'a> {
    pub account: &'a str,
    pub balance: Option<u128>,
}

impl Payer<'_> {
    fn holds(&self) -> String {
        let account = account_short(self.account);
        match self.balance {
            Some(b) => format!("Account {account} holds {}", units(b, Some(&native_meta()))),
            None => format!("Account {account} holds too little"),
        }
    }
}

impl Unsent {
    fn new(cause: &str, text: &str, technical: &str) -> Unsent {
        Unsent { cause: cause.to_owned(), text: format!("{text} {NOTHING}"), technical: technical.to_owned() }
    }

    /// The account cannot pay: `text` says what it holds and what was asked of it.
    pub fn not_enough(text: &str, technical: &str) -> Unsent {
        Unsent::new(NOT_ENOUGH, text, technical)
    }

    /// The wallet's refusal `raw` (it starts with [`REFUSED`]) of a send `payer` signs. `reverts` is the
    /// simulator's message, when the wallet refused because the transaction would fail.
    pub fn refused(raw: &str, payer: &Payer, reverts: Option<&str>) -> Unsent {
        let technical = reverts.map_or_else(|| raw.to_owned(), |why| format!("{raw} ({why})"));
        let is = |code| wallet_refused_with(raw, code);
        // The native token program names the sender that is short: another account than the payer is not the person's.
        let short = reverts.is_some_and(|why| {
            why.contains("holds less than the transferred amount")
                && why.contains(&address::account_address(payer.account))
        });
        if short {
            let text = format!(
                "{}: not enough for what this sends and the LEZ fee. Send less, or add LGO to the account.",
                payer.holds()
            );
            Unsent::not_enough(&text, &technical)
        } else if is("26") {
            let why = reverts.map_or_else(String::new, |why| format!(" LEZ said: {}.", why.trim_end_matches('.')));
            let text = format!(
                "LEZ tried the transaction first, and it would fail. What it relies on may have just changed: try \
                 again in a moment.{why}"
            );
            Unsent::new("The transaction would fail", &text, &technical)
        } else if is("12") {
            let text =
                format!("{}: not enough for what this sends and the LEZ fee. Add LGO to the account.", payer.holds());
            Unsent::not_enough(&text, &technical)
        } else if is("21") {
            // Too little for the fee, or the price rose past what the wallet offered: the code is the same.
            let text = format!(
                "{}. If that is too little for the fee, add LGO to the account. Otherwise the fee may have just \
                 risen: try again.",
                payer.holds()
            );
            Unsent::new("LEZ could not take its fee", &text, &technical)
        } else if is("99") {
            // The wallet's general error. The signers passed `signer::check`, so LEZ and the wallet have just answered
            // for them, and the 0.8.1 in Logos's catalogue gets it for every send: it marks no account as signing,
            // under the version number of the build that does (#46).
            let text =
                "The wallet has this account's key, so the likely cause is the installed lez_core: Logos's 0.8.1 \
                        cannot sign zXMR's transactions. Update it to 0.8.2 once Logos releases it.";
            Unsent::new("The LEZ wallet could not sign", text, &technical)
        } else {
            let why = raw.strip_prefix(REFUSED).unwrap_or(raw).trim_end_matches('.');
            Unsent::new("The LEZ wallet refused the transaction", &format!("It said only: {why}."), &technical)
        }
    }

    /// LEZ could not be read just before the send, which was then not made.
    pub fn unread(error: &str) -> Unsent {
        Unsent::new("LEZ did not answer", "The account that signs could not be read. Try again in a moment.", error)
    }

    /// The [`Unsent`] an error carries, if it is one.
    pub fn read(error: &str) -> Option<Unsent> {
        let (plain, technical) = error.split_once(TECHNICAL)?;
        let (cause, text) = plain.split_once(". ")?;
        Some(Unsent { cause: cause.to_owned(), text: text.to_owned(), technical: technical.to_owned() })
    }

    /// What the person reads, without the technical details.
    pub fn plain(&self) -> String {
        format!("{}. {}", self.cause, self.text)
    }

    /// For the page: `{ kind, cause, text, technical }`, `kind` being "funds" when the account holds too little.
    /// The cause is for the end of a title: "not enough LGO".
    pub fn view(&self) -> Value {
        let kind = if self.cause == NOT_ENOUGH { "funds" } else { "" };
        let cause = match self.cause.split_at(1) {
            _ if self.cause.starts_with("LEZ") => self.cause.clone(),
            (first, rest) => format!("{}{rest}", first.to_ascii_lowercase()),
        };
        json!({ "kind": kind, "cause": cause, "text": self.text, "technical": self.technical })
    }
}

/// An error as the person reads it: an [`Unsent`] without its technical details, any other as it is.
pub fn plain(error: &str) -> String {
    Unsent::read(error).map_or_else(|| error.to_owned(), |u| u.plain())
}

/// The error `e` of the transaction `i` (from 0) of the `n` that one action sends, with which of them it is: those
/// before it went through.
pub fn one_of(i: usize, n: usize, e: &str) -> String {
    let which = format!("Transaction {} of {n}", i + 1);
    match e.strip_prefix("refused: ") {
        Some(why) => format!("{which} was refused: {why}"),
        None if Unsent::read(e).is_some() => format!("{which} was not sent: {e}"),
        None => format!("{which}: {e}"),
    }
}

/// Whether the wallet refused a send because its simulation failed: nothing was sent and nothing was paid.
pub fn would_fail(error: &str) -> bool {
    let raw = error.split_once(TECHNICAL).map_or(error, |(_, technical)| technical);
    raw.starts_with(REFUSED) && wallet_refused_with(raw, "26")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "6060d0087b51759e8a0c646ad897664728f32dbc1acde8f339e64c81d085890b";
    const ADDRESS: &str = "7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain";

    fn refused(code: &str, reverts: Option<&str>) -> Unsent {
        let raw = format!("{REFUSED}send_generic_public_transaction: wallet FFI error {code}");
        let said = Unsent::refused(&raw, &Payer { account: HEX, balance: Some(1_000_000_000_000) }, reverts);
        // It goes through the crate as a String, and is read back as it was.
        assert_eq!(Unsent::read(&said.to_string()), Some(said.clone()));
        assert!(!said.plain().contains("FFI") || code == "7", "{said}");
        assert!(said.technical.contains(&raw), "{said}");
        said
    }

    #[test]
    fn one_transaction_of_several_says_which() {
        assert_eq!(
            one_of(0, 3, "refused: The fee is too high."),
            "Transaction 1 of 3 was refused: The fee is too high."
        );
        let short = one_of(1, 3, &Unsent::not_enough("Account ab holds 0 LGO.", "wallet FFI error 21").to_string());
        assert_eq!(
            plain(&short),
            "Transaction 2 of 3 was not sent: Not enough LGO. Account ab holds 0 LGO. This transaction was not sent and \
             cost nothing."
        );
        assert_eq!(one_of(2, 3, "LEZ did not answer"), "Transaction 3 of 3: LEZ did not answer");
    }

    #[test]
    fn a_transfer_the_payer_cannot_cover_says_what_it_holds() {
        let why = format!("Invalid native transfer: sender {ADDRESS} holds less than the transferred amount 1000");
        let said = refused("26", Some(&why));
        assert_eq!(
            said.plain(),
            "Not enough LGO. Account 7VDm7Y…oain holds 1,000 LGO: not enough for what this sends and the LEZ fee. \
             Send less, or add LGO to the account. This transaction was not sent and cost nothing."
        );
        assert_eq!((&said.view()["kind"], &said.view()["cause"]), (&json!("funds"), &json!("not enough LGO")));
        assert!(said.technical.contains(&why), "the simulator's message is kept: {said}");
        assert!(would_fail(&said.to_string()));
        // Another account is short, such as a market's escrow: the person's balance is not blamed.
        let other =
            refused("26", Some("Invalid native transfer: sender 1111 holds less than the transferred amount 5"));
        assert_eq!(other.view()["kind"], "");
        assert!(other.plain().contains("LEZ said: Invalid native transfer"), "a page without details has it: {other}");
    }

    #[test]
    fn each_known_code_has_its_cause_and_the_others_show_the_code() {
        let cause = |code: &str| refused(code, None).cause;
        assert_eq!(cause("26"), "The transaction would fail");
        assert_eq!((cause("12").as_str(), cause("21").as_str()), (NOT_ENOUGH, "LEZ could not take its fee"));
        assert_eq!(cause("99"), "The LEZ wallet could not sign");
        let unknown = refused("7", None).plain();
        assert!(unknown.contains("It said only: send_generic_public_transaction: wallet FFI error 7."), "{unknown}");
    }

    #[test]
    fn only_a_failed_simulation_would_fail() {
        assert!(would_fail(&format!("{REFUSED}wallet FFI error 26")));
        assert!(!would_fail(&refused("21", None).to_string()));
        assert!(!would_fail(
            "Failed: included in LEZ block 4, but the program refused it there (ab): wallet FFI error 26"
        ));
    }
}
