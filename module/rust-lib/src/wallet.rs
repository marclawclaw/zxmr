//! What the module needs from a Monero wallet.
//!
//! `monero_wallet_core_module` keeps the keys. Upstream it offers transfers,
//! balances, addresses and the secret view key ([`Wallet::view_secret`]);
//! the transaction key, received outputs and signed key images were asked for
//! in logos-co/logos-monero-wallet-core-module#25, and marclawclaw's fork of
//! the module adds them, and spend-key signatures (`revealTxKey`,
//! `receivedOutputs`, `exportSignedKeyImages`, `signMessage`). The parsers
//! below read their replies.

use serde_json::Value;
use zxmr_core::monero::Hash;

use crate::{hash, Result};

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
    /// A `SigV2` signature of `message` with the spend key of `address`, one
    /// of the wallet's (wallet RPC `sign` with `signature_type: "spend"`).
    fn sign_with_spend_key(&self, address: &str, message: &str) -> Result<String>;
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

    fn sign_with_spend_key(&self, address: &str, message: &str) -> Result<String> {
        (**self).sign_with_spend_key(address, message)
    }

    fn view_secret(&self) -> Result<Hash> {
        (**self).view_secret()
    }
}

/// `revealTxKey`'s `{ txid, txKey }`: the key's bytes.
pub fn parse_tx_key(reply: &Value) -> Result<Vec<u8>> {
    let key = reply["txKey"].as_str().ok_or("no txKey in the wallet's reply")?;
    let bytes = hex::decode(key).map_err(|e| format!("tx key: {e}"))?;
    if bytes.is_empty() || bytes.len() % 32 != 0 {
        return Err(format!("tx key: {} bytes, not a multiple of 32", bytes.len()));
    }
    Ok(bytes)
}

/// `receivedOutputs`' `[{ pubKey, keyImage, amount, spent, … }]`. An output
/// whose key image the wallet does not know (empty) is left out: no key image
/// proof can be built for it.
pub fn parse_received_outputs(reply: &Value) -> Result<Vec<ReceivedOutput>> {
    let list = reply.as_array().ok_or("receivedOutputs: not a list")?;
    let mut out = Vec::with_capacity(list.len());
    for (i, o) in list.iter().enumerate() {
        let field = |k: &str| o[k].as_str().ok_or_else(|| format!("output {i}: no {k}"));
        let key_image = field("keyImage")?;
        if key_image.is_empty() {
            continue;
        }
        out.push(ReceivedOutput {
            one_time_key: hash(field("pubKey")?).map_err(|e| format!("output {i}: pubKey: {e}"))?,
            key_image: hash(key_image).map_err(|e| format!("output {i}: keyImage: {e}"))?,
            amount: field("amount")?.parse().map_err(|e| format!("output {i}: amount: {e}"))?,
            spent: o["spent"].as_bool().ok_or_else(|| format!("output {i}: no spent"))?,
        });
    }
    Ok(out)
}

/// `exportSignedKeyImages`' `{ offset, signedKeyImages: [{ keyImage, signature }] }`.
pub fn parse_signed_key_images(reply: &Value) -> Result<Vec<(Hash, [u8; 64])>> {
    let list = reply["signedKeyImages"].as_array().ok_or("no signedKeyImages in the wallet's reply")?;
    list.iter()
        .enumerate()
        .map(|(i, k)| {
            let key_image = hash(k["keyImage"].as_str().ok_or_else(|| format!("key image {i}: none"))?)
                .map_err(|e| format!("key image {i}: {e}"))?;
            let sig = hex::decode(k["signature"].as_str().ok_or_else(|| format!("key image {i}: no signature"))?)
                .map_err(|e| format!("key image {i}: signature: {e}"))?;
            let sig: [u8; 64] = sig.try_into().map_err(|_| format!("key image {i}: a signature is 64 bytes"))?;
            Ok((key_image, sig))
        })
        .collect()
}

/// `signMessage`'s `{ address, signature }`: the signature.
pub fn parse_signature(reply: &Value) -> Result<String> {
    let s = reply["signature"].as_str().ok_or("no signature in the wallet's reply")?;
    if !s.starts_with("SigV2") {
        return Err(format!("not a SigV2 signature: {s}"));
    }
    Ok(s.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zxmr_core::monero::{
        key_image::KeyImageProof,
        keys::{Address, Network},
        message::MessageSignature,
    };

    use super::*;

    // An output's one-time key and key image, from the regtest wallet of
    // tests/data/wallet_module_export.json.
    const PUB_KEY: &str = "a2e83173d1734aa3a4e590060f78fcbdb416af7b1c6d888ba4de6fc98752bcab";
    const KEY_IMAGE: &str = "6e8a856c8960a6e9550bcc8193c732f3c122d8e184f0390d5b74ad94393d50fa";

    #[test]
    fn reads_a_tx_key_with_additional_keys() {
        let key = format!("{}{}", "11".repeat(32), "22".repeat(32));
        assert_eq!(parse_tx_key(&json!({ "txid": "00", "txKey": key })).unwrap().len(), 64);
        assert!(parse_tx_key(&json!({ "txKey": "1122" })).is_err());
        assert!(parse_tx_key(&json!({})).is_err());
    }

    #[test]
    fn reads_received_outputs_and_skips_unknown_key_images() {
        let reply = json!([
            { "index": 0, "txid": "aa", "outputIndex": 1, "pubKey": PUB_KEY, "keyImage": KEY_IMAGE,
              "amount": "35184372088832", "account": 0, "subaddrIndex": 0, "spent": true },
            { "index": 1, "pubKey": PUB_KEY, "keyImage": "", "amount": "1", "spent": false },
        ]);
        let outs = parse_received_outputs(&reply).unwrap();
        assert_eq!(outs.len(), 1);
        assert_eq!(outs[0].one_time_key, hash(PUB_KEY).unwrap());
        assert_eq!(outs[0].key_image, hash(KEY_IMAGE).unwrap());
        assert_eq!(outs[0].amount, 35_184_372_088_832);
        assert!(outs[0].spent);
        assert!(parse_received_outputs(&json!({})).is_err());
    }

    #[test]
    fn reads_signed_key_images() {
        let sig = "ab".repeat(64);
        let reply = json!({ "offset": 0, "signedKeyImages": [{ "keyImage": KEY_IMAGE, "signature": sig }] });
        let ski = parse_signed_key_images(&reply).unwrap();
        assert_eq!(ski, vec![(hash(KEY_IMAGE).unwrap(), [0xab; 64])]);
        let short = json!({ "signedKeyImages": [{ "keyImage": KEY_IMAGE, "signature": "ab" }] });
        assert!(parse_signed_key_images(&short).is_err());
    }

    /// The wallet module's export, from a regtest wallet, verifies as the
    /// bridge's key image proof.
    #[test]
    fn the_wallet_modules_signature_is_a_key_image_proof() {
        let reply: Value = serde_json::from_str(include_str!("../tests/data/wallet_module_export.json")).unwrap();
        let outputs = parse_received_outputs(&reply["receivedOutputs"]).unwrap();
        let signed = parse_signed_key_images(&reply["exportSignedKeyImages"]).unwrap();
        assert!(!signed.is_empty());
        for (out, (ki, sig)) in outputs.iter().zip(&signed) {
            assert_eq!(out.key_image, *ki);
            KeyImageProof::from_bytes(sig).verify(&out.one_time_key, ki).unwrap();
        }
        let (ki, mut sig) = signed[0];
        sig[0] ^= 1;
        assert!(KeyImageProof::from_bytes(&sig).verify(&outputs[0].one_time_key, &ki).is_err());
    }

    /// The wallet module's signatures, by a regtest wallet's primary address
    /// and a subaddress, verify as the bridge's reserve ownership proof.
    #[test]
    fn the_wallet_modules_signature_proves_ownership() {
        let reply: Value = serde_json::from_str(include_str!("../tests/data/wallet_module_export.json")).unwrap();
        let message = reply["signMessage"]["message"].as_str().unwrap();
        for signed in reply["signMessage"]["signatures"].as_array().unwrap() {
            // Regtest addresses use mainnet's prefixes.
            let address = Address::parse(Network::Mainnet, signed["address"].as_str().unwrap()).unwrap();
            let sig = MessageSignature::parse(&parse_signature(signed).unwrap()).unwrap();
            sig.verify(&address, message.as_bytes()).unwrap();
            assert!(sig.verify(&address, format!("{message}.").as_bytes()).is_err());
        }
        assert!(parse_signature(&json!({ "signature": "SigV1abc" })).is_err());
    }
}
