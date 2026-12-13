//! The Open a market wizard's rules.
//!
//! STUB: filled in by the view work.

use serde_json::Value;

use super::model::Env;

pub fn build(_request: &Value, _env: &Env) -> Result<Value, String> {
    todo!()
}

/// The wizard's constants, merged into `curate_meta`'s answer: `wizardSteps`,
/// `networks`, `wizardRatios` (`{ secure, liq }`, the texts a collateral row
/// starts with).
pub fn meta() -> Value {
    todo!()
}
