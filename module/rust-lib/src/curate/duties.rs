//! What each duty on a vault is now, and why not.
//!
//! STUB: the signatures other files use. Filled in by the plans work.

use super::model::{Env, Market, Vault};

/// What each duty on a vault is now: "" if it can be done, otherwise why not
/// and, where time is the reason, when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    pub flag: String,
    pub liquidate: String,
    pub liquidate_exited: String,
}

pub fn vault_actions(_v: &Vault, _market: &Market, _env: &Env) -> Actions {
    todo!()
}

/// Why a vault's price cannot be used now, or "". `what` is the duty ("flagging").
pub fn price_reason(_market: &Market, _index: usize, _env: &Env, _what: &str) -> String {
    todo!()
}
