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
//! at once          lower_cap, raise_min_stake, retire_collateral,
//!                  remove_operator; add_stake (anyone)
//! on the timelock  propose { ApproveOperator | SetParams | ListCollateral |
//!                  SetFeed | Unstake }, then anyone's execute once it is due
//!                  and before it expires (a second timelock later);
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

pub mod changes;
pub mod duties;
pub mod fmt;
pub mod health;
pub mod model;
pub mod params;
pub mod plans;
pub mod view;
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
    /// The market's zXMR token is made first (an OpenMarket).
    #[serde(rename = "createToken", skip_serializing_if = "std::ops::Not::not")]
    pub create_token: bool,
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
        Plan {
            instruction: json.to_string(),
            pretty: serde_json::to_string_pretty(&json).expect("JSON"),
            mode,
            title: title.to_owned(),
            summary,
            effect,
            caveats,
            create_token: false,
        }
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
/// steps and defaults. The same for every call.
pub fn meta() -> Value {
    let mut m = params::meta();
    if let (Some(o), Value::Object(w)) = (m.as_object_mut(), wizard::meta()) {
        o.extend(w);
    }
    m
}

/// The answer of `curate_wizard`: a draft's problems step by step, what it
/// comes to in words and, once asked, the plan that opens the market.
pub fn wizard(request: &Value, env: &Env) -> Result<Value, String> {
    wizard::build(request, env)
}
