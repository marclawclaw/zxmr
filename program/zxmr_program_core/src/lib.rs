//! The zXMR LEZ program's host-side crate: everything of
//! [`zxmr_program_types`] (messages, state layout, dry runs), which it
//! re-exports, and a synthetic Monero chain for devnets and tests
//! (`devnet` feature).
//!
//! A client that must not pull in a devnet chain or LEZ, such as the Logos
//! core module, depends on `zxmr_program_types` alone.

pub use zxmr_program_types::*;

#[cfg(feature = "devnet")]
pub mod devnet;
