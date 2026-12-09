//! What the module needs from a Monero wallet.
//!
//! `monero_wallet_core_module` keeps the keys and offers transfers, balances,
//! addresses and the secret view key ([`Wallet::view_secret`]), but not the
//! rest yet. They are asked for in
//! logos-co/logos-monero-wallet-core-module#25; until then [`Unsupported`]
//! stands in, and the module's builders also take each value as an argument,
//! so a user can paste what `monero-wallet-cli` or `monero-wallet-rpc` prints.

use zxmr_core::monero::Hash;

use crate::Result;

/// The issue that asks the wallet module for these calls.
pub const ISSUE: &str = "https://github.com/logos-co/logos-monero-wallet-core-module/issues/25";

/// An output the wallet received.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceivedOutput {
    /// Its one-time key.
    pub one_time_key: Hash,
    /// Its key image.
    pub key_image: Hash,
    /// Its amount, in piconero.
    pub amount: u64,
    /// Whether the wallet has spent it.
    pub spent: bool,
}

/// The wallet calls the module needs.
pub trait Wallet {
    /// The secret key of a transaction the wallet sent: the main key followed
    /// by any additional keys, 32 bytes each (wallet RPC `get_tx_key`).
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>>;
    /// The outputs the wallet received, with their one-time keys and key
    /// images (wallet RPC `incoming_transfers`).
    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>>;
    /// Every key image with its signature, `c` then `r` (wallet RPC
    /// `export_key_images`).
    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>>;
    /// A `SigV2` signature of `message` with the primary address's spend key
    /// (wallet RPC `sign` with `signature_type: "spend"`).
    fn sign_with_spend_key(&self, message: &str) -> Result<String>;
    /// The secret view key (the wallet module's `revealViewKey`), to prove the
    /// reserve's change.
    fn view_secret(&self) -> Result<Hash>;
}

impl<W: Wallet + ?Sized> Wallet for Box<W> {
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>> {
        (**self).tx_key(txid)
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        (**self).received_outputs()
    }

    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
        (**self).signed_key_images()
    }

    fn sign_with_spend_key(&self, message: &str) -> Result<String> {
        (**self).sign_with_spend_key(message)
    }

    fn view_secret(&self) -> Result<Hash> {
        (**self).view_secret()
    }
}

/// The wallet module as it is today: none of the calls exist.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unsupported;

fn missing<T>(call: &str) -> Result<T> {
    Err(format!(
        "monero_wallet_core_module has no {call} yet ({ISSUE}); pass the value from monero-wallet-cli or monero-wallet-rpc instead"
    ))
}

impl Wallet for Unsupported {
    fn tx_key(&self, _txid: &str) -> Result<Vec<u8>> {
        missing("tx key export (get_tx_key)")
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        missing("received outputs with key images (incoming_transfers)")
    }

    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
        missing("signed key image export (export_key_images)")
    }

    fn sign_with_spend_key(&self, _message: &str) -> Result<String> {
        missing("message signing (sign)")
    }

    fn view_secret(&self) -> Result<Hash> {
        Err("no wallet: the view key needs the wallet module and its password".into())
    }
}
