//! A market's parameters: each one's label, help and kind, how a value is
//! read from what a person typed and written back, and what the program
//! refuses (`MarketParams::validate_for`) in words.
//!
//! STUB: the signatures other files use. Filled in by the plans work.

use serde_json::Value;
use zxmr_core::MarketParams;

use super::model::SourceHint;

/// How a parameter is typed and read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A percentage, typed with up to 2 decimals, held in basis points.
    Bps,
    /// A time, typed in hours (or days, where `days`), held in milliseconds.
    Time,
    /// A whole number.
    Count,
    /// XMR, held in piconero.
    Xmr,
}

/// One parameter of `MarketParams`.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// A time typed in days, not hours.
    pub days: bool,
    pub help: &'static str,
}

/// The parameters in the order the pages show them, by group.
pub fn groups() -> &'static [(&'static str, &'static [Field])] {
    todo!()
}

pub fn field(_key: &str) -> Option<&'static Field> {
    todo!()
}

/// A parameter's value, whatever its type.
pub fn get(_p: &MarketParams, _key: &str) -> u128 {
    todo!()
}

/// Set a parameter; refused if the value does not fit its type.
pub fn set(_p: &mut MarketParams, _key: &str, _v: u128) -> Result<(), String> {
    todo!()
}

/// The value as it reads on a page: "10%", "3 days", "0.001 XMR", "30".
pub fn text(_f: &Field, _p: &MarketParams) -> String {
    todo!()
}

/// The value as a field starts with it: "0.1", "3", "0.001".
pub fn input(_f: &Field, _p: &MarketParams) -> String {
    todo!()
}

/// What follows the field: "%", "days", "hours", "XMR", "".
pub fn suffix(_f: &Field) -> &'static str {
    todo!()
}

/// What a person typed as the parameter's value, or why not (in words).
pub fn parse(_f: &Field, _text: &str) -> Result<u128, String> {
    todo!()
}

/// What the program refuses in `p` (and in words), or `Ok`. `source`: the
/// market's attestation, if known.
pub fn validate(_p: &MarketParams, _source: Option<&SourceHint>) -> Result<(), String> {
    todo!()
}

/// `MarketParams::with_defaults(1000)`: a start for the form.
pub fn defaults() -> MarketParams {
    MarketParams::with_defaults(1000)
}

/// `curate_meta`'s answer.
pub fn meta() -> Value {
    todo!()
}
