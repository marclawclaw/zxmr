//! What the curator's pages need beyond the records: the curator's
//! instructions with what each does and when (`plan`), a market's pending
//! changes, health, operators and duties (`view`), the parameters' labels,
//! help and validation (`meta`), and the rules of the Open a market wizard
//! (`wizard`).
//!
//! Everything is a function of the records the module last read
//! ([`model::Records`], exact integers) and what the view adds
//! ([`model::Env`]: the clock, names, tokens' symbols, the price feeds), and
//! answers JSON. The view shows the strings it is given; it computes nothing
//! of its own. An instruction is built from the program's own types
//! ([`zxmr_core::Instruction`]) and written as `submit` reads it, so no amount
//! passes through a double.
//!
//! The program's curator operations (`crates/zxmr-core/src/market.rs`):
//!
//! ```text
//! at once          raise_min_stake, lower_max_per_operator, retire_collateral,
//!                  remove_operator; add_stake (anyone)
//! on the timelock  propose { ApproveOperator | SetParams | ListCollateral |
//!                  SetFeed | SetMinCollateral | Unstake }, then anyone's execute once it is due
//!                  (whenever after that: a change does not expire; a SetParams made before
//!                  the parameters last changed is refused, `StaleParams`);
//!                  cancel_change (curator) drops a proposal
//! the feed's own   a collateral's price is a feed account of its own (the
//!                  price-feed program's, Relay · Oracle), read by the bridge
//!                  at every use; a curator names it (ListCollateral,
//!                  SetFeed), nobody sets a price here
//! fixed            the market's attestation and exposure cap (ChainSource),
//!                  a listing's ratios (retire it and list the token again)
//! ```

use serde::Serialize;
use serde_json::Value;
use zxmr_core::Instruction;

use crate::view as records_view;

pub mod attestations;
pub mod changes;
pub mod duties;
pub mod fmt;
pub mod health;
pub mod model;
pub mod operators;
pub mod params;
pub mod plans;
pub mod view;
pub mod waiting;
pub mod wizard;

use model::{Env, Market, Records};

/// Why the effect of an instruction that applies at once is worded so.
pub const EFFECT_NOW: &str = "Takes effect at once, when the transaction is on LEZ.";

/// A curator's instruction, with what it does and when.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Plan {
    /// Exactly what `zxmr_module.submit` is given (compact JSON).
    pub instruction: String,
    /// The same, indented for reading.
    pub pretty: String,
    /// `"now"` or `"timelock"`.
    pub mode: &'static str,
    pub title: String,
    pub summary: String,
    /// When it takes effect.
    pub effect: String,
    pub caveats: Vec<String>,
    /// What the person should know, under short headings: what happens, what
    /// is fixed, what comes next, who signs. The view lists them in order.
    pub sections: Vec<Section>,
    /// What the instruction did once it is in a block, said as the end of
    /// "Included in LEZ block 1234: …": "the market is open".
    pub outcome: String,
    /// The same when the instruction returned an id (`{id}` stands for it):
    /// "market {id} is open".
    #[serde(rename = "outcomeWithId", skip_serializing_if = "String::is_empty")]
    pub outcome_with_id: String,
    /// The market's zXMR token is made first (an OpenMarket).
    #[serde(rename = "createToken", skip_serializing_if = "std::ops::Not::not")]
    pub create_token: bool,
}

/// A short heading over a few lines of a plan's notes.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    /// A line before the items, when they need one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lead: String,
    /// The lines; numbered, in the order they happen, when `numbered`.
    pub items: Vec<String>,
    pub numbered: bool,
}

impl Section {
    pub fn list(title: &str, items: Vec<String>) -> Section {
        Section { title: title.to_owned(), lead: String::new(), items, numbered: false }
    }

    pub fn steps(title: &str, items: Vec<String>) -> Section {
        Section { title: title.to_owned(), lead: String::new(), items, numbered: true }
    }

    pub fn led(mut self, lead: &str) -> Section {
        self.lead = lead.to_owned();
        self
    }
}

/// Why an input is not an instruction yet, and which field to mark.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Refusal {
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

/// An instruction, or why not.
pub type Planned = Result<Plan, Refusal>;

pub fn refuse(error: impl Into<String>) -> Refusal {
    Refusal { error: error.into(), field: None }
}

pub fn refuse_field(field: &str, error: impl Into<String>) -> Refusal {
    Refusal { error: error.into(), field: Some(field.to_owned()) }
}

impl Plan {
    fn of(
        ix: &Instruction,
        mode: &'static str,
        title: &str,
        summary: String,
        effect: String,
        caveats: Vec<String>,
    ) -> Plan {
        // An instruction always writes as JSON.
        let json = records_view::to_json(ix, None).expect("an instruction is JSON");
        let sections = if caveats.is_empty() { vec![] } else { vec![Section::list("Good to know", caveats.clone())] };
        let timelock = mode == "timelock";
        Plan {
            instruction: json.to_string(),
            pretty: serde_json::to_string_pretty(&json).expect("JSON"),
            mode,
            title: title.to_owned(),
            summary,
            effect,
            caveats,
            sections,
            outcome: if timelock { "the change is waiting on the timelock".to_owned() } else { String::new() },
            outcome_with_id: if timelock {
                "change #{id} is waiting on the timelock".to_owned()
            } else {
                String::new()
            },
            create_token: false,
        }
    }

    /// What the instruction did, in a block (`outcome`'s words).
    pub fn done(mut self, outcome: impl Into<String>) -> Plan {
        self.outcome = outcome.into();
        self
    }

    /// Who signs, as the last section: the account the env names sends it
    /// (`transactions`: how many of them go out).
    pub fn signed(mut self, env: &Env) -> Plan {
        let by = if env.account.is_empty() {
            "your account".to_owned()
        } else {
            format!("your account ({})", crate::address::account_short(&env.account))
        };
        let line = if self.create_token {
            format!("Your node sends both transactions, signed by {by}.")
        } else {
            format!("Your node sends it, signed by {by}.")
        };
        self.sections.push(Section::list("Who signs", vec![line]));
        self
    }

    /// An instruction that applies at once.
    pub fn now(ix: &Instruction, title: &str, summary: String, caveats: Vec<String>) -> Plan {
        Plan::of(ix, "now", title, summary, EFFECT_NOW.to_owned(), caveats)
    }

    /// A proposal that waits out `market`'s timelock.
    pub fn timelock(
        ix: &Instruction,
        market: &Market,
        env: &Env,
        title: &str,
        summary: String,
        caveats: Vec<String>,
    ) -> Plan {
        Plan::of(ix, "timelock", title, summary, changes::timelock_effect(market, env.now), caveats)
    }
}

/// The answer of `curate_plan`: a plan, or `{ error, field? }`.
pub fn plan(records: &Records, action: &str, market: u64, args: &Value, env: &Env) -> Value {
    match plans::build(records, action, market, args, env) {
        Ok(p) => serde_json::to_value(p).expect("a plan is JSON"),
        Err(r) => serde_json::to_value(r).expect("a refusal is JSON"),
    }
}

/// The answer of `curate_view`: everything the curator's pages show of one
/// market that is not in its record.
pub fn view(records: &Records, market: u64, env: &Env) -> Result<Value, String> {
    view::build(records, market, env)
}

/// The answer of `curate_meta`: the parameters' labels and help, the wizard's
/// steps and defaults, for an app set to `net`: the form's starting values are
/// the network's ([`params::FORM_START`]), a time typed in the unit of its value.
pub fn meta(net: params::Net) -> Value {
    let mut m = params::meta(net);
    if let (Some(o), Value::Object(w)) = (m.as_object_mut(), wizard::meta(net)) {
        o.extend(w);
    }
    m
}

/// The answer of `curate_wizard`: a draft's problems step by step, what it
/// comes to in words and, once asked, the plan that opens the market.
pub fn wizard(request: &Value, env: &Env, records: &Records) -> Result<Value, String> {
    wizard::build(request, env, records)
}
