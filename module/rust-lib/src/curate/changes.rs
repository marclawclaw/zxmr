//! The market's changes on the timelock, in words.
//!
//! STUB: the signatures other files use. Filled in by the plans work.

use super::model::{Change, Env, Market};

/// Where a change on the timelock is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    /// Anyone may execute it.
    Due,
    /// Only cancelling clears it.
    Expired,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Due => "due",
            State::Expired => "expired",
        }
    }
}

/// A pending change with its timing.
#[derive(Clone, Debug)]
pub struct Pend<'a> {
    pub id: u64,
    pub change: &'a Change,
    pub executable_at: u64,
    pub expires_at: u64,
    pub state: State,
}

impl Pend<'_> {
    pub fn kind(&self) -> &'static str {
        self.change.kind()
    }
}

/// The market's changes, soonest to execute first (then by id).
pub fn pending<'a>(_market: &'a Market, _now: u64) -> Vec<Pend<'a>> {
    todo!()
}

/// A change's words, for the lists: "Approve North · abcd…wxyz with a cap of 20 XMR".
pub fn change_line(_market: &Market, _p: &Pend, _env: &Env) -> String {
    todo!()
}

/// What a proposal on the timelock does: when it is due and when it expires.
pub fn timelock_effect(_market: &Market, _now: u64) -> String {
    todo!()
}
