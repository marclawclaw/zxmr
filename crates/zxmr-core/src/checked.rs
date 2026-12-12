//! Proof checks made away from the bridge's state: the curve arithmetic of a
//! payment proof or a key image proof, run where its cycles are cheaper (by
//! the caller's private actor, in a privacy-preserving transaction, whose
//! proof attests them instead of the sequencer metering them).
//!
//! Each check is a pure function of what it names: a [`CheckedPayment`]
//! binds the transaction's hash, the output proof, the address paid and the
//! message the proof is made for to the output it shows paid; a
//! [`CheckedKeyImage`] binds a one-time key to its key image. The bridge
//! takes a checked result in place of the check only when everything it
//! would have checked matches ([`Bridge::set_checked`]), and checks the rest
//! (the transaction's inclusion, the address being the vault's, the
//! message being this deposit's, the key image being free) itself. Whoever
//! hands the bridge [`Checked`] results must have made them with
//! [`Checked::check`]: the LEZ program takes them only from an actor of its
//! own code.
//!
//! [`Bridge::set_checked`]: crate::Bridge::set_checked

use alloc::vec::Vec;

use borsh::{BorshDeserialize, BorshSerialize};
use monero_lightclient::{
    key_image::KeyImageProof,
    keys::Address,
    payment::{verify_payment_to_checked, OutputProof, PaidOutput},
    tx::TxEvidence,
    Hash,
};
use serde::{Deserialize, Serialize};

use crate::Error;

/// A payment proof checked away from the bridge: `output` of the transaction
/// with hash `tx` pays `paid` to `to`, proven for `message`. Checked as the
/// bridge checks a payment to an address it validated when storing it
/// ([`verify_payment_to_checked`]): the bridge takes it only for such an
/// address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct CheckedPayment {
    /// The transaction's hash.
    pub tx: Hash,
    /// The output proof.
    pub output: OutputProof,
    /// The address paid.
    pub to: Address,
    /// The message the proof is made for.
    pub message: Hash,
    /// What the output pays.
    pub paid: PaidOutput,
}

/// A key image proof checked away from the bridge: `key_image` is the key
/// image of the output with one-time key `one_time_key`, proven by its
/// secret key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct CheckedKeyImage {
    /// The output's one-time key.
    pub one_time_key: Hash,
    /// Its key image.
    pub key_image: Hash,
}

/// A check to make away from the bridge.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub enum CheckRequest {
    /// A payment proof of `output` of `tx` to `to` for `message`.
    Payment {
        /// The transaction.
        tx: TxEvidence,
        /// The output proof.
        output: OutputProof,
        /// The address paid.
        to: Address,
        /// The message the proof is made for.
        message: Hash,
    },
    /// A key image proof.
    KeyImage {
        /// The output's one-time key.
        one_time_key: Hash,
        /// Its key image.
        key_image: Hash,
        /// The proof.
        proof: KeyImageProof,
    },
}

/// Checks made away from the bridge, which an instruction uses in place of
/// making them.
#[derive(Clone, Debug, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Checked {
    /// Payment proofs.
    pub payments: Vec<CheckedPayment>,
    /// Key image proofs.
    pub key_images: Vec<CheckedKeyImage>,
}

impl Checked {
    /// Make the checks `requests` ask for. `Err` if any is refused.
    pub fn check(requests: &[CheckRequest]) -> Result<Checked, Error> {
        let mut checked = Checked::default();
        for r in requests {
            match r {
                CheckRequest::Payment { tx, output, to, message } => {
                    let parsed = tx.parse()?;
                    let paid = verify_payment_to_checked(&parsed, output, to, message)?;
                    checked.payments.push(CheckedPayment {
                        tx: parsed.hash,
                        output: *output,
                        to: *to,
                        message: *message,
                        paid,
                    });
                }
                CheckRequest::KeyImage { one_time_key, key_image, proof } => {
                    proof.verify(one_time_key, key_image)?;
                    checked.key_images.push(CheckedKeyImage { one_time_key: *one_time_key, key_image: *key_image });
                }
            }
        }
        Ok(checked)
    }

    /// Whether nothing was checked.
    pub fn is_empty(&self) -> bool {
        self.payments.is_empty() && self.key_images.is_empty()
    }

    /// The output a checked payment proof shows paid, if one matches.
    pub(crate) fn payment(&self, tx: &Hash, output: &OutputProof, to: &Address, message: &Hash) -> Option<PaidOutput> {
        self.payments
            .iter()
            .find(|p| p.tx == *tx && p.output == *output && p.to == *to && p.message == *message)
            .map(|p| p.paid)
    }

    /// Whether a key image proof of `key_image` for `one_time_key` was checked.
    pub(crate) fn key_image(&self, one_time_key: &Hash, key_image: &Hash) -> bool {
        self.key_images.iter().any(|k| k.one_time_key == *one_time_key && k.key_image == *key_image)
    }
}
