//! The curator's instructions.
//!
//! STUB: filled in by the plans work.

use serde_json::Value;

use super::model::{Env, Records};
use super::Planned;

/// `action` is one of `param`, `approve`, `cap`, `remove`, `add_stake`,
/// `unstake`, `retire`, `list`, `feed`, `cancel`, `execute`, `flag`,
/// `liquidate`, `liquidate_exited`; `args` is its object (see the README).
pub fn build(_records: &Records, _action: &str, _market: u64, _args: &Value, _env: &Env) -> Planned {
    todo!()
}
