//! Sending a market's zXMR to another LEZ account (Use · zXMR Balances).
//!
//! [`read`] asks LEZ what a request depends on, [`plan`] decides from that alone what may be sent and the words the
//! person confirms, and [`send`] makes the transactions. A recipient's zXMR sits in its associated holding, which a
//! token transfer does not create: a first send to an account creates it, in a transaction of its own that the sender
//! pays. The ATA program keeps a holding that exists, so a send that stopped between the two can be made again.
//!
//! [`Journal`] is what this node sent, in `sends.json`: written before the first transaction goes out, so a send cut
//! short by a crash is listed with an outcome nobody knows instead of not at all.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zxmr_core::{AccountId, MarketId};
use zxmr_program_types::tokens::{AtaMessage, TokenPrograms};

use crate::curate::fmt::{native_meta, parse_xmr, units, when_text, xmr};
use crate::jobs::{included_text, Progress, Tx};
use crate::roles::Role;
use crate::spending::{estimate, kept_for, lgo, FeeState, Spend};
use crate::{account_short, address, service, signer, Chain, Lez, Result, Token, Wallet, Zxmr};

/// How the person named the recipient. The review says it: a picked account is the wallet's word, a typed one the
/// person's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Wallet,
    #[default]
    Typed,
}

/// What the page asks: `from` (hex) is the account the page shows as the sender, so that a name is never put to
/// another account's address.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub market: MarketId,
    #[serde(default)]
    pub from: String,
    /// The name the person's wallet gives the sending account.
    #[serde(default)]
    pub from_label: String,
    /// An address as [`address::parse`] takes it.
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub to_label: String,
    #[serde(default)]
    pub to_via: Via,
    /// In zXMR, as typed.
    #[serde(default)]
    pub amount: String,
}

impl Request {
    pub fn parse(json: &str) -> Result<Request> {
        serde_json::from_str(json).map_err(|e| format!("bad send request: {e}"))
    }
}

/// What LEZ says of a request.
pub struct Facts {
    /// The account that sends and pays, and its zXMR of the market. None while none is chosen.
    pub from: Option<(AccountId, u128)>,
    /// What the sender holds of LEZ's native token, for the fee.
    pub lgo: Option<u128>,
    pub fees: Option<FeeState>,
    /// The recipient's account; None while the text names none.
    pub to: Option<Recipient>,
}

pub struct Recipient {
    pub account: AccountId,
    /// It can hold this market's zXMR already.
    pub has_holding: bool,
    /// Why zXMR sent there would be out of anyone's reach, if it would.
    pub misuse: Option<String>,
    /// LEZ has nothing there and the wallet holds no key for it: an account never used, or the address of a
    /// holding that was never made, which looks the same and whose zXMR nobody could move.
    pub unseen: bool,
}

/// A send as the page shows it. `reason` is why it cannot be made now, "" when it can.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub reason: String,
    /// The sending account (hex), for the request that is confirmed.
    pub from: String,
    /// The recipient (hex), "" while there is none.
    pub to: String,
    /// "Oracle · 6kh4g6…iZ4j".
    pub to_text: String,
    /// What is wrong with the recipient, under its field; "" while it is empty or fine.
    pub to_error: String,
    /// In piconero.
    #[serde(serialize_with = "as_text")]
    pub amount: u128,
    /// The whole balance, as the amount is typed.
    pub max: String,
    pub review: String,
    /// How the recipient was named.
    pub source: String,
    /// What others can see of it.
    pub privacy: String,
    /// Said when the recipient has no holding yet, "" otherwise.
    pub creates: String,
    /// What to check of the recipient before sending, "" when nothing.
    pub warning: String,
}

fn as_text<S: serde::Serializer>(n: &u128, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.collect_str(n)
}

pub fn symbol(market: MarketId) -> String {
    format!("zXMR-{market}")
}

/// "Oracle · 6kh4g6…iZ4j", or the address alone.
fn named(label: &str, account: &str) -> String {
    match label.trim() {
        "" => account_short(account),
        label => format!("{label} · {}", account_short(account)),
    }
}

/// The same within a sentence: "Oracle (6kh4g6…iZ4j)".
fn in_sentence(label: &str, account: &str) -> String {
    match label.trim() {
        "" => account_short(account),
        label => format!("{label} ({})", account_short(account)),
    }
}

/// What the transactions of a send cost.
fn fee(creates: bool, fees: &FeeState) -> u128 {
    let create = if creates { estimate(Spend::CreateHolding, 1, fees) } else { 0 };
    create.saturating_add(estimate(Spend::SendToken, 1, fees))
}

pub fn plan(r: &Request, facts: &Facts) -> Plan {
    let symbol = symbol(r.market);
    // "0,05" is not taken for 5.
    let amount = parse_xmr(&r.amount).filter(|_| !r.amount.contains(',')).map(u128::from);
    let from = facts.from.map(|(a, _)| hex::encode(a)).unwrap_or_default();
    let balance = facts.from.map_or(0, |(_, b)| b);
    let to = facts.to.as_ref().map(|t| hex::encode(t.account)).unwrap_or_default();
    let to_error = match &facts.to {
        None if r.to.trim().is_empty() => String::new(),
        None => address::parse(&r.to).err().unwrap_or_default(),
        Some(_) if to == from => "This is the account you send from.".to_owned(),
        Some(t) => t.misuse.clone().unwrap_or_default(),
    };
    let creates = facts.to.as_ref().is_some_and(|t| !t.has_holding);
    let fee = facts.fees.as_ref().map(|f| fee(creates, f));
    let payer = match r.from_label.trim() {
        "" => account_short(&from),
        label => label.to_owned(),
    };
    let short_of_lgo = fee.zip(facts.lgo).filter(|(fee, lgo)| *lgo < kept_for(*fee));
    let reason = if from.is_empty() {
        "Select the account to send from first.".to_owned()
    } else if !r.from.eq_ignore_ascii_case(&from) {
        "The account to send from changed: check it first.".to_owned()
    } else if balance == 0 {
        format!("This account holds no {symbol}.")
    } else if r.to.trim().is_empty() {
        "Choose who to send it to.".to_owned()
    } else if !to_error.is_empty() {
        "That recipient can't be used: see above.".to_owned()
    } else if r.amount.trim().is_empty() || amount == Some(0) {
        format!("Enter an amount of {symbol}.")
    } else if amount.is_none() {
        "That is not an amount: write it as 0.05, with up to 12 decimals.".to_owned()
    } else if amount > Some(balance) {
        format!("You hold {} {symbol}, less than that.", xmr(balance, 12))
    } else if let Some((fee, held)) = short_of_lgo {
        let held = units(held, Some(&native_meta()));
        format!("{payer} holds {held} and the LEZ fee is about {}: add LGO to it first.", lgo(fee, 2))
    } else {
        String::new()
    };
    let amount = amount.unwrap_or(0);
    let cost = fee.map_or_else(
        || format!("LEZ charges {payer} a fee; the price could not be read."),
        |fee| format!("Fee about {}, paid by {payer}.", lgo(fee, 2)),
    );
    let review = format!(
        "Send {} {symbol} to {} from {}. {cost}",
        xmr(amount, 12),
        in_sentence(&r.to_label, &to),
        in_sentence(&r.from_label, &from),
    );
    Plan {
        review: if reason.is_empty() { review } else { String::new() },
        source: match r.to_via {
            Via::Wallet => "Recipient picked in your LEZ wallet.",
            Via::Typed => "Recipient typed: check it, a send can't be undone.",
        }
        .to_owned(),
        privacy: "Public: anyone can see the amount and both accounts.".to_owned(),
        creates: if creates {
            format!("The recipient has never held {symbol}, so this also creates its holding account. {payer} pays for that too.")
        } else {
            String::new()
        },
        warning: if facts.to.as_ref().is_some_and(|t| t.unseen) {
            "LEZ has nothing at this address yet. Make sure it is the recipient's account, not a holding's address: what a holding's address is sent can't be recovered.".to_owned()
        } else {
            String::new()
        },
        to_text: if to.is_empty() { String::new() } else { named(&r.to_label, &to) },
        max: xmr(balance, 12).replace(',', ""),
        reason,
        from,
        to,
        to_error,
        amount,
    }
}

/// Read what `r` depends on. Only what could not be read of the fee is left open: the send itself is refused by LEZ if
/// the account cannot pay.
pub fn read<C: Chain, W: Wallet, L: Lez>(z: &Zxmr<C, W, L>, r: &Request) -> Result<Facts> {
    let from = z.config.account_of(Role::User).ok();
    let token = z.token(r.market, from)?;
    let to = match address::parse(&r.to) {
        Err(_) => None,
        Ok(account) => Some(Recipient {
            account,
            has_holding: z.actor_state(&holding(&token, &account), &token.token_program)?.is_some(),
            misuse: misuse(z, &token.token_program, &account)?,
            unseen: unseen(z, &account)?,
        }),
    };
    Ok(Facts {
        from: from.zip(token.balance),
        lgo: from.and_then(|f| z.lez.native_balance(&hex::encode(f)).ok()),
        fees: z.lez.fee_state().ok(),
        to,
    })
}

/// Where `owner` keeps the token.
fn holding(token: &Token, owner: &AccountId) -> AccountId {
    TokenPrograms { token: token.token_program, ata: token.ata_program }.ata_holding(owner, &token.definition)
}

/// A holding's address is on the page beside the account's own, and a program's in every wallet that deployed one:
/// what either is sent lands in a holding of its own that no key moves. So do the accounts the bridge keeps its
/// records in.
fn misuse<C: Chain, W: Wallet, L: Lez>(
    z: &Zxmr<C, W, L>,
    token: &AccountId,
    account: &AccountId,
) -> Result<Option<String>> {
    if let Some(what) = signer::program_part(&z.lez, &z.config.program_id, account)? {
        return Ok(Some(format!("This {what}: nobody could use zXMR sent there.")));
    }
    if z.actor_state(account, &z.config.program()?)?.is_some() {
        return Ok(Some("This is one of the bridge's own accounts: nobody could use zXMR sent there.".to_owned()));
    }
    Ok(z.actor_state(account, token)?
        .map(|_| "This is a token's holding address. Use the address of the account that owns it.".to_owned()))
}

fn unseen<C: Chain, W: Wallet, L: Lez>(z: &Zxmr<C, W, L>, account: &AccountId) -> Result<bool> {
    let id = hex::encode(account);
    let states = z.lez.account(&id)?["actor_states"].as_array().map_or(0, Vec::len);
    Ok(states == 0 && !z.lez.holds_key(&id)?)
}

/// Why a send ended without its transfer in a block, and whether LEZ may still have it.
pub struct Stopped {
    pub why: String,
    pub unknown: bool,
}

/// A transaction: each actor as `(account, program, signs)`, the first receiving the message.
type Transaction = (Vec<(AccountId, AccountId, bool)>, AtaMessage);

/// The sender's holding and the recipient's, and who keeps them.
struct Route {
    programs: TokenPrograms,
    definition: AccountId,
    from: AccountId,
    source: AccountId,
    to: AccountId,
    holding: AccountId,
}

impl Route {
    /// The recipient's holding, made and paid for by the sender.
    fn create(&self) -> Transaction {
        let TokenPrograms { token, ata } = self.programs;
        (
            vec![(self.from, ata, true), (self.holding, token, false), (self.definition, token, false)],
            AtaMessage::Create { token_program_id: token, owner: self.to, definition: self.definition },
        )
    }

    fn transfer(&self, amount: u128) -> Transaction {
        let TokenPrograms { token, ata } = self.programs;
        (
            vec![(self.from, ata, true), (self.source, token, false), (self.holding, token, false)],
            AtaMessage::Transfer { token_program_id: token, definition: self.definition, to: self.holding, amount },
        )
    }
}

/// Make the send `plan` allows: the recipient's holding if it has none, then the transfer.
pub fn send<C: Chain, W: Wallet, L: Lez>(
    z: &Zxmr<C, W, L>,
    market: MarketId,
    plan: &Plan,
    p: &Progress,
) -> std::result::Result<(), Stopped> {
    let unsent = |why: String| Stopped { why, unknown: false };
    let from = crate::hash(&plan.from).map_err(unsent)?;
    let to = crate::hash(&plan.to).map_err(unsent)?;
    let t = z.token(market, Some(to)).map_err(unsent)?;
    let route = Route {
        programs: TokenPrograms { token: t.token_program, ata: t.ata_program },
        definition: t.definition,
        from,
        source: holding(&t, &from),
        to,
        holding: holding(&t, &to),
    };
    let creates = !t.holding_exists;
    if creates {
        p.stage("Transaction 1 of 2, the recipient's holding account");
        let (actors, message) = route.create();
        z.send(actors, &message).map_err(|why| {
            unsent(format!(
                "No zXMR was sent: the recipient's holding account had to be made first, and that failed. {why}"
            ))
        })?;
        p.stage("Transaction 2 of 2, the transfer");
    }
    let (actors, message) = route.transfer(plan.amount);
    z.send(actors, &message).map_err(|why| Stopped {
        why: if creates {
            crate::unsent::adding(&why, "The recipient's holding account was made and paid for before that.")
        } else {
            why
        },
        unknown: p.is_unsure(),
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// What was sent.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Sending,
    Sent,
    Failed,
    /// LEZ may have it: no answer came, or the node stopped before one did.
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// The bridge program (hex): another deployment's sends are not listed with this one's.
    pub program: String,
    pub market: MarketId,
    pub from: String,
    pub to: String,
    pub to_label: String,
    /// In piconero, as decimal text.
    pub amount: String,
    /// Wall clock, milliseconds.
    pub at: u64,
    pub outcome: Outcome,
    /// The blocks and the fee, or why it failed.
    pub detail: String,
}

/// The sends kept: older ones are dropped.
const KEPT: usize = 200;

#[derive(Default)]
pub struct Journal {
    entries: Vec<Entry>,
    path: Option<PathBuf>,
}

impl Journal {
    /// The journal in `path`. A file that cannot be read is set aside: it holds no key, so nothing waits for it. What was being sent when the node stopped has an unknown outcome.
    pub fn open(path: PathBuf) -> Journal {
        let read = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        };
        let mut entries: Vec<Entry> = read.unwrap_or_else(|e| {
            let kept = service::spare_name(&path);
            eprintln!("zxmr_module: {} could not be read and is kept as {}: {e}", path.display(), kept.display());
            let _ = std::fs::rename(&path, kept);
            Vec::new()
        });
        for e in entries.iter_mut().filter(|e| e.outcome == Outcome::Sending) {
            e.outcome = Outcome::Unknown;
            e.detail = "zXMR stopped while this was being sent.".to_owned();
        }
        Journal { entries, path: Some(path) }
    }

    /// Note a send about to start; its id, for [`Journal::end`].
    pub fn begin(&mut self, program: &str, r: &Request, plan: &Plan, at: u64) -> u64 {
        let id = self.entries.last().map_or(1, |e| e.id + 1);
        self.entries.push(Entry {
            id,
            program: program.to_owned(),
            market: r.market,
            from: plan.from.clone(),
            to: plan.to.clone(),
            to_label: r.to_label.trim().to_owned(),
            amount: plan.amount.to_string(),
            at,
            outcome: Outcome::Sending,
            detail: String::new(),
        });
        let extra = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..extra);
        self.save();
        id
    }

    pub fn end(&mut self, id: u64, txs: &[Tx], stopped: Option<&Stopped>) {
        let Some(e) = self.entries.iter_mut().find(|e| e.id == id) else { return };
        (e.outcome, e.detail) = match stopped {
            None => (Outcome::Sent, included_text(txs)),
            Some(s) => (if s.unknown { Outcome::Unknown } else { Outcome::Failed }, crate::unsent::plain(&s.why)),
        };
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let text = serde_json::to_string_pretty(&self.entries).expect("serializable");
        if let Err(e) = service::write_atomically(path, &text) {
            eprintln!("zxmr_module: cannot save {}: {e}", path.display());
        }
    }

    /// The sends of `from` on `program`, newest first, as the page lists them.
    pub fn view(&self, program: &str, from: &str) -> Value {
        let mine = self.entries.iter().rev().filter(|e| e.program == program && e.from == from);
        Value::Array(mine.map(Entry::view).collect())
    }
}

impl Entry {
    fn view(&self) -> Value {
        let amount = self.amount.parse().map_or_else(|_| self.amount.clone(), |a| xmr(a, 12));
        let what = format!("{amount} {} to {}", symbol(self.market), named(&self.to_label, &self.to));
        let (title, detail) = match self.outcome {
            Outcome::Sending => (format!("Sending {what}"), "Waiting for LEZ.".to_owned()),
            Outcome::Sent => (format!("Sent {what}"), self.detail.clone()),
            Outcome::Failed => (format!("Not sent: {what}"), self.detail.clone()),
            Outcome::Unknown => (
                format!("May have been sent: {what}"),
                format!("{} Check your balance before you send it again.", self.detail),
            ),
        };
        json!({
            "id": self.id,
            "market": self.market,
            "outcome": self.outcome,
            "title": title,
            "detail": detail,
            "when": when_text(self.at),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: AccountId = [1; 32];
    const THEM: AccountId = [2; 32];
    const XMR: u128 = 1_000_000_000_000;

    fn request(to: &str, amount: &str) -> Request {
        Request::parse(
            &json!({ "market": 1, "from": hex::encode(ME), "fromLabel": "User", "to": to, "toLabel": "Oracle", "toVia": "wallet", "amount": amount })
                .to_string(),
        )
        .unwrap()
    }

    fn facts(to: Option<Recipient>) -> Facts {
        Facts { from: Some((ME, XMR / 10)), lgo: Some(10 * XMR), fees: Some(FeeState { exec: 8, stor: 8 }), to }
    }

    fn them() -> Option<Recipient> {
        Some(Recipient { account: THEM, has_holding: true, misuse: None, unseen: false })
    }

    fn reason(r: &Request, f: &Facts) -> String {
        plan(r, f).reason
    }

    #[test]
    fn a_send_says_who_what_from_where_and_the_fee() {
        let to = hex::encode(THEM);
        let p = plan(&request(&to, "0.05"), &facts(them()));
        let (me, them_short) = (account_short(&hex::encode(ME)), account_short(&to));
        assert_eq!(p.reason, "");
        assert!(
            p.review.starts_with(&format!("Send 0.05 zXMR-1 to Oracle ({them_short}) from User ({me}). Fee about ")),
            "{}",
            p.review
        );
        assert!(p.review.ends_with(" LGO, paid by User."), "{}", p.review);
        assert_eq!(p.to_text, format!("Oracle · {them_short}"));
        assert_eq!(p.amount, XMR / 20);
        assert_eq!(p.max, "0.1");
        assert_eq!(p.creates, "");
        assert!(p.source.contains("picked in your LEZ wallet"));
        assert_eq!(serde_json::to_value(&p).unwrap()["amount"], "50000000000");
    }

    #[test]
    fn a_first_send_says_it_makes_the_holding_and_costs_more() {
        let new = Some(Recipient { account: THEM, has_holding: false, misuse: None, unseen: false });
        let p = plan(&request(&hex::encode(THEM), "0.05"), &facts(new));
        assert!(p.creates.contains("User pays"), "{}", p.creates);
        let fees = FeeState { exec: 8, stor: 8 };
        assert!(fee(true, &fees) > fee(false, &fees));
    }

    #[test]
    fn what_cannot_be_sent_is_said_before_it_is_asked() {
        let to = hex::encode(THEM);
        let ok = facts(them());
        assert!(reason(&request("", "0.05"), &facts(None)).contains("Choose who"));
        assert!(reason(&request("nope", "0.05"), &facts(None)).contains("can't be used"));
        assert!(plan(&request("nope", "0.05"), &facts(None)).to_error.contains("not an address"));
        assert!(reason(&request(&to, ""), &ok).contains("Enter an amount"));
        assert!(reason(&request(&to, "0"), &ok).contains("Enter an amount"));
        // A comma for the decimals is no amount, and not a hundred times more.
        assert!(reason(&request(&to, "0,05"), &ok).contains("not an amount"));
        assert!(reason(&request(&to, "0.0000000000001"), &ok).contains("not an amount"));
        assert_eq!(reason(&request(&to, "0.100000000001"), &ok), "You hold 0.1 zXMR-1, less than that.");
        assert_eq!(reason(&request(&to, "0.1"), &ok), "");
        assert!(reason(&request(&to, "0.05"), &Facts { from: None, ..facts(them()) }).contains("Select the account"));
        assert!(
            reason(&request(&to, "0.05"), &Facts { from: Some((ME, 0)), ..facts(them()) }).contains("holds no zXMR-1")
        );
        assert!(reason(&request(&to, "0.05"), &Facts { lgo: Some(1), ..facts(them()) }).contains("add LGO"));
        // A balance or a price that could not be read stops nothing: LEZ decides.
        assert_eq!(reason(&request(&to, "0.05"), &Facts { lgo: None, ..facts(them()) }), "");
        assert_eq!(reason(&request(&to, "0.05"), &Facts { fees: None, ..facts(them()) }), "");
        assert_eq!(plan(&request(&to, "0.2"), &ok).review, "");
    }

    #[test]
    fn a_recipient_who_could_not_use_it_is_refused() {
        let me = Some(Recipient { account: ME, has_holding: true, misuse: None, unseen: false });
        let p = plan(&request(&hex::encode(ME), "0.05"), &facts(me));
        assert!(p.to_error.contains("you send from") && p.reason.contains("can't be used"));
        let holding =
            Some(Recipient { account: THEM, has_holding: false, misuse: Some("a holding".into()), unseen: false });
        let p = plan(&request(&hex::encode(THEM), "0.05"), &facts(holding));
        assert!(p.to_error == "a holding" && !p.reason.is_empty());
    }

    #[test]
    fn an_address_lez_has_never_seen_is_warned_about() {
        let warning = |unseen| {
            let to = Some(Recipient { account: THEM, has_holding: false, misuse: None, unseen });
            plan(&request(&hex::encode(THEM), "0.05"), &facts(to)).warning
        };
        assert!(warning(true).contains("nothing at this address yet"));
        assert_eq!(warning(false), "");
    }

    #[test]
    fn another_account_than_the_page_shows_is_not_sent_from() {
        let f = Facts { from: Some(([9; 32], XMR)), ..facts(them()) };
        assert!(reason(&request(&hex::encode(THEM), "0.05"), &f).contains("changed"));
    }

    #[test]
    fn only_the_sender_signs_and_it_is_the_one_that_pays() {
        let programs = TokenPrograms { token: [7; 32], ata: [8; 32] };
        let route = Route { programs, definition: [3; 32], from: ME, source: [4; 32], to: THEM, holding: [5; 32] };
        for (actors, _) in [route.create(), route.transfer(1)] {
            assert_eq!(actors[0], (ME, [8; 32], true));
            assert!(actors[1..].iter().all(|a| a.1 == [7; 32] && !a.2));
        }
        assert_eq!(
            route.transfer(9).1,
            AtaMessage::Transfer { token_program_id: [7; 32], definition: [3; 32], to: [5; 32], amount: 9 }
        );
        assert_eq!(
            route.create().1,
            AtaMessage::Create { token_program_id: [7; 32], owner: THEM, definition: [3; 32] }
        );
    }

    fn journal(name: &str) -> (PathBuf, Plan, Request) {
        let dir = std::env::temp_dir().join(format!("zxmr-sends-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sends.json");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(dir.join("sends.json.unreadable"));
        let r = request(&hex::encode(THEM), "0.05");
        (path, plan(&r, &facts(them())), r)
    }

    #[test]
    fn a_send_is_listed_while_it_goes_out_and_after_a_restart() {
        let (path, plan, r) = journal("listed");
        let me = hex::encode(ME);
        let mut j = Journal::open(path.clone());
        let first = j.begin("aa", &r, &plan, 1_000);
        assert_eq!(j.view("aa", &me)[0]["outcome"], "sending");
        let tx = Tx { hash: "h".into(), block: Some(12), cost: None };
        j.end(first, &[tx], None);
        j.begin("aa", &r, &plan, 2_000);
        // The node stops here.
        let j = Journal::open(path);
        let v = j.view("aa", &me);
        assert_eq!((v[0]["outcome"].as_str(), v[1]["outcome"].as_str()), (Some("unknown"), Some("sent")));
        assert!(v[0]["detail"].as_str().unwrap().contains("Check your balance"));
        assert!(v[1]["title"].as_str().unwrap().starts_with("Sent 0.05 zXMR-1 to Oracle · "));
        assert_eq!(v[1]["detail"], "Included in LEZ block 12");
        // Another account's, and another deployment's, are not this one's.
        assert_eq!(j.view("aa", &hex::encode(THEM)), json!([]));
        assert_eq!(j.view("bb", &me), json!([]));
    }

    #[test]
    fn a_send_lez_may_have_is_not_said_to_have_failed() {
        let (path, plan, r) = journal("unknown");
        let me = hex::encode(ME);
        let mut j = Journal::open(path);
        for (unknown, outcome) in [(true, "unknown"), (false, "failed")] {
            let id = j.begin("aa", &r, &plan, 1_000);
            j.end(id, &[], Some(&Stopped { why: "no answer".into(), unknown }));
            assert_eq!(j.view("aa", &me)[0]["outcome"], outcome);
        }
    }

    #[test]
    fn a_journal_that_cannot_be_read_is_set_aside() {
        let (path, plan, r) = journal("unreadable");
        std::fs::write(&path, "{").unwrap();
        let mut j = Journal::open(path.clone());
        j.begin("aa", &r, &plan, 1_000);
        assert_eq!(std::fs::read_to_string(path.with_file_name("sends.json.unreadable")).unwrap(), "{");
        assert_eq!(Journal::open(path).view("aa", &hex::encode(ME)).as_array().unwrap().len(), 1);
    }
}
