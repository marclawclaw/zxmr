//! What a curator watches: the stake against its minimum, each price against
//! the oldest the market accepts, the vaults by state, each vault's next duty,
//! the operators, the market's activity and the fees earned.
//!
//! STUB: filled in by the view work.

use super::model::{Env, Market, Records, Vault};

/// The next thing the rules give the curator to do for a vault, and when it
/// is due: `tone` is `bad`, `wait`, `info` or `ok`; `due` the time from which
/// it can be done (none: nothing is due).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    pub text: String,
    pub tone: &'static str,
    pub due: Option<u64>,
}

pub fn next_action(_v: &Vault, _market: &Market, _env: &Env) -> Next {
    todo!()
}

#[allow(dead_code)]
fn _uses(_r: &Records) {}
