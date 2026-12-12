//! What the module needs from a Monero wallet.
//!
//! `monero_wallet_core_module` keeps the keys. Upstream it offers transfers,
//! balances, addresses and the secret view key ([`Wallet::view_secret`]);
//! the transaction key, received outputs and signed key images were asked for
//! in logos-co/logos-monero-wallet-core-module#25, and marclawclaw's fork of
//! the module adds them, and spend-key signatures (`revealTxKey`,
//! `receivedOutputs`, `exportSignedKeyImages`, `signMessage`). The parsers
//! below read their replies.
//!
//! The engine asks for the wallet's password for every secret. A wallet's
//! owner can instead grant this module **automation** on one wallet in the
//! Monero wallet app: `monero_wallet_backend` (marclawclaw's fork, branch
//! `automation`, `docs/automation.md`) then answers the same duties for that
//! wallet, while it is open, without the password ([`BackendWallet`], over a
//! [`Backend`]). Testnet only: a granted wallet is hot.

use serde::{Deserialize, Serialize};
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

/// The module the automation calls go to, and the name this module holds
/// grants under.
pub const BACKEND_MODULE: &str = "monero_wallet_backend";
pub const THIS_MODULE: &str = "zxmr_module";

/// `monero_wallet_backend`, as a call taking strings and answering its flat
/// JSON (`{ ok: true, … }` or `{ ok: false, error }`). The glue calls the
/// module; the tests, a fake.
pub trait Backend {
    fn call(&self, method: &str, args: &[&str]) -> Result<Value>;
}

impl<B: Backend + ?Sized> Backend for &B {
    fn call(&self, method: &str, args: &[&str]) -> Result<Value> {
        (**self).call(method, args)
    }
}

/// A backend reply: the object itself when `ok`, its `error` otherwise. A
/// refusal by the backend's gate (`not authorized`) says what would admit
/// the call.
pub fn backend_reply(method: &str, reply: Value) -> Result<Value> {
    match reply["ok"].as_bool() {
        Some(true) => Ok(reply),
        Some(false) => {
            let error = reply["error"].as_str().map(str::to_owned).unwrap_or_else(|| reply["error"].to_string());
            if error == "not authorized" {
                Err(format!(
                    "{BACKEND_MODULE}.{method}: not authorized: {THIS_MODULE} holds no automation grant on this \
                     wallet (grant it in the Monero wallet app), or the grant has expired"
                ))
            } else {
                Err(format!("{BACKEND_MODULE}.{method}: {error}"))
            }
        }
        None => Err(format!("{BACKEND_MODULE}.{method}: unexpected reply {reply}")),
    }
}

/// One automation grant, as `automation_status` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    /// The wallet's name in the backend's registry.
    pub wallet: String,
    /// The module it is granted to.
    pub module: String,
    /// `duties`, or `duties+payouts`.
    pub scope: String,
    /// Unix seconds.
    #[serde(default)]
    pub granted_at: u64,
    /// Unix seconds, if it expires.
    #[serde(default)]
    pub expires_at: Option<u64>,
    /// Every live grant is hot: its wallet's funds are at risk from the module.
    #[serde(default)]
    pub hot: bool,
    /// Its wallet is the one open now, which is when the grant can act.
    #[serde(default)]
    pub open: bool,
}

/// `automation_status`' `{ ok, grants: [...] }`.
pub fn parse_automation_status(reply: &Value) -> Result<Vec<Grant>> {
    serde_json::from_value(reply.get("grants").cloned().ok_or("automation_status: no grants")?)
        .map_err(|e| format!("automation_status: {e}"))
}

/// The grants the backend holds for `module`.
pub fn grants_for<'a>(grants: &'a [Grant], module: &str) -> Vec<&'a Grant> {
    grants.iter().filter(|g| g.module == module).collect()
}

/// The wallet `module` does its duties on: the one of its granted wallets
/// that is open (the engine holds one open wallet at a time). Granted but
/// none open, or not granted at all, is an error that says what to do.
pub fn duty_wallet(grants: &[Grant], module: &str) -> Result<String> {
    let mine = grants_for(grants, module);
    if let Some(g) = mine.iter().find(|g| g.open) {
        return Ok(g.wallet.clone());
    }
    match mine.as_slice() {
        [] => Err(format!(
            "{module} has no automation grant in {BACKEND_MODULE}: grant it on the reserve wallet in the Monero \
             wallet app, or give the wallet password"
        )),
        granted => Err(format!(
            "the wallet granted to {module} ({}) is not open: open it in the Monero wallet app",
            granted.iter().map(|g| g.wallet.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The wallet calls through `monero_wallet_backend`'s automation, on wallet
/// `wallet`: no password, only the grant its owner made in the wallet app.
pub struct BackendWallet<B> {
    pub backend: B,
    pub wallet: String,
}

impl<B: Backend> BackendWallet<B> {
    fn call(&self, method: &str, rest: &[&str]) -> Result<Value> {
        let mut args = vec![self.wallet.as_str()];
        args.extend_from_slice(rest);
        backend_reply(method, self.backend.call(method, &args)?)
    }
}

impl<B: Backend> Wallet for BackendWallet<B> {
    fn tx_key(&self, txid: &str) -> Result<Vec<u8>> {
        parse_tx_key(&self.call("tx_key", &[txid])?)
    }

    fn received_outputs(&self) -> Result<Vec<ReceivedOutput>> {
        parse_received_outputs(&self.call("received_outputs", &[])?["outputs"])
    }

    fn signed_key_images(&self) -> Result<Vec<(Hash, [u8; 64])>> {
        parse_signed_key_images(&self.call("signed_key_images", &[])?)
    }

    fn sign_with_spend_key(&self, address: &str, message: &str) -> Result<String> {
        parse_signature(&self.call("sign_message", &[address, message])?)
    }

    fn view_secret(&self) -> Result<Hash> {
        let r = self.call("view_secret", &[])?;
        hash(r["viewKey"].as_str().ok_or("view_secret: no viewKey")?)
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

    /// `monero_wallet_backend` as docs/automation.md describes it: grants per
    /// (wallet, module), one open wallet, the gate's `not authorized`, flat
    /// replies. Its duty answers are the regtest wallet's export.
    struct FakeBackend {
        grants: Vec<(String, String)>,
        open: String,
        calls: std::cell::RefCell<Vec<(String, Vec<String>)>>,
    }

    const CALLER: &str = THIS_MODULE;

    impl FakeBackend {
        fn new(grants: &[(&str, &str)], open: &str) -> Self {
            FakeBackend {
                grants: grants.iter().map(|(w, m)| (w.to_string(), m.to_string())).collect(),
                open: open.to_owned(),
                calls: Default::default(),
            }
        }
    }

    impl Backend for FakeBackend {
        fn call(&self, method: &str, args: &[&str]) -> Result<Value> {
            self.calls.borrow_mut().push((method.to_owned(), args.iter().map(|a| a.to_string()).collect()));
            let export: Value = serde_json::from_str(include_str!("../tests/data/wallet_module_export.json")).unwrap();
            if method == "automation_status" {
                let grants: Vec<Value> = self
                    .grants
                    .iter()
                    .map(|(w, m)| {
                        json!({ "wallet": w, "module": m, "scope": "duties", "grantedAt": 1_797_000_000u64,
                                          "expiresAt": null, "hot": true, "open": *w == self.open })
                    })
                    .collect();
                return Ok(json!({ "ok": true, "grants": grants }));
            }
            let wallet = args[0];
            if !self.grants.iter().any(|(w, m)| w == wallet && m == CALLER) {
                return Ok(json!({ "ok": false, "error": "not authorized" }));
            }
            if wallet != self.open {
                return Ok(json!({ "ok": false, "error": format!("wallet {wallet} is not open") }));
            }
            Ok(match method {
                "tx_key" => json!({ "ok": true, "txid": args[1], "txKey": "11".repeat(32) }),
                "received_outputs" => json!({ "ok": true, "outputs": export["receivedOutputs"] }),
                "signed_key_images" => {
                    let mut r = export["exportSignedKeyImages"].clone();
                    r["ok"] = json!(true);
                    r
                }
                "sign_message" => {
                    let signed = export["signMessage"]["signatures"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|s| s["address"] == args[1])
                        .cloned();
                    match signed {
                        Some(s) if args[2] == export["signMessage"]["message"] => {
                            json!({ "ok": true, "address": args[1], "signature": s["signature"] })
                        }
                        _ => json!({ "ok": false, "error": "not one of this wallet's addresses" }),
                    }
                }
                "view_secret" => json!({ "ok": true, "viewKey": "22".repeat(32), "address": "4…" }),
                _ => json!({ "ok": false, "error": format!("no method {method}") }),
            })
        }
    }

    fn reserve_wallet(b: &FakeBackend) -> BackendWallet<&FakeBackend> {
        let grants = parse_automation_status(&b.call("automation_status", &[]).unwrap()).unwrap();
        BackendWallet { backend: b, wallet: duty_wallet(&grants, THIS_MODULE).unwrap() }
    }

    /// Granted and open: every duty through the backend, on the named
    /// wallet, and what comes back verifies as the bridge's proofs.
    #[test]
    fn a_granted_wallet_does_the_duties_without_a_password() {
        let b = FakeBackend::new(&[("reserve", THIS_MODULE), ("savings", "other_module")], "reserve");
        let w = reserve_wallet(&b);
        assert_eq!(w.wallet, "reserve");

        assert_eq!(w.tx_key(&"ab".repeat(32)).unwrap(), vec![0x11; 32]);
        let outputs = w.received_outputs().unwrap();
        let signed = w.signed_key_images().unwrap();
        assert!(!signed.is_empty());
        for (out, (ki, sig)) in outputs.iter().zip(&signed) {
            assert_eq!(out.key_image, *ki);
            KeyImageProof::from_bytes(sig).verify(&out.one_time_key, ki).unwrap();
        }
        let export: Value = serde_json::from_str(include_str!("../tests/data/wallet_module_export.json")).unwrap();
        let message = export["signMessage"]["message"].as_str().unwrap();
        let address = export["signMessage"]["signatures"][0]["address"].as_str().unwrap();
        let sig = MessageSignature::parse(&w.sign_with_spend_key(address, message).unwrap()).unwrap();
        sig.verify(&Address::parse(Network::Mainnet, address).unwrap(), message.as_bytes()).unwrap();
        assert_eq!(w.view_secret().unwrap(), [0x22; 32]);

        // Each call names the wallet first; none carries a password.
        let calls = b.calls.borrow();
        let duties: Vec<&str> = calls.iter().skip(1).map(|(m, _)| m.as_str()).collect();
        assert_eq!(duties, ["tx_key", "received_outputs", "signed_key_images", "sign_message", "view_secret"]);
        assert!(calls.iter().skip(1).all(|(_, a)| a[0] == "reserve"));
        assert_eq!(calls[4].1, vec!["reserve".to_owned(), address.to_owned(), message.to_owned()]);
    }

    #[test]
    fn the_open_grant_is_the_duty_wallet() {
        let grant = |w: &str, m: &str, open| Grant {
            wallet: w.into(),
            module: m.into(),
            scope: "duties".into(),
            granted_at: 0,
            expires_at: None,
            hot: true,
            open,
        };
        let grants =
            vec![grant("old", THIS_MODULE, false), grant("reserve", THIS_MODULE, true), grant("x", "other", true)];
        assert_eq!(duty_wallet(&grants, THIS_MODULE).unwrap(), "reserve");
        assert_eq!(grants_for(&grants, THIS_MODULE).len(), 2);
        // Granted but closed: say which, and to open it.
        let e = duty_wallet(&grants[..1], THIS_MODULE).unwrap_err();
        assert!(e.contains("(old) is not open"), "{e}");
        // Another module's grant is not this module's.
        let e = duty_wallet(&grants[2..], THIS_MODULE).unwrap_err();
        assert!(e.contains("no automation grant"), "{e}");
        assert!(duty_wallet(&[], THIS_MODULE).is_err());
    }

    /// The backend's refusals come back as errors that say why: the gate's
    /// (no grant, revoked), a closed wallet, a malformed reply.
    #[test]
    fn refusals_are_errors() {
        let b = FakeBackend::new(&[("reserve", THIS_MODULE)], "reserve");
        let other = BackendWallet { backend: &b, wallet: "savings".to_owned() };
        let e = other.tx_key("00").unwrap_err();
        assert!(e.contains("not authorized") && e.contains("grant it in the Monero wallet app"), "{e}");

        let closed = FakeBackend::new(&[("reserve", THIS_MODULE)], "savings");
        let e = BackendWallet { backend: &closed, wallet: "reserve".to_owned() }.view_secret().unwrap_err();
        assert_eq!(e, "monero_wallet_backend.view_secret: wallet reserve is not open");
        let grants = parse_automation_status(&closed.call("automation_status", &[]).unwrap()).unwrap();
        assert!(duty_wallet(&grants, THIS_MODULE).unwrap_err().contains("not open"));

        assert!(backend_reply("tx_key", json!({ "txKey": "11" })).is_err());
        assert!(parse_automation_status(&json!({ "ok": true })).is_err());
        let w = BackendWallet { backend: &b, wallet: "reserve".to_owned() };
        assert!(w.sign_with_spend_key("41jZ…", "hello").unwrap_err().contains("not one of this wallet's addresses"));
    }

    /// `automation_status` as the backend writes it, `expiresAt` absent or null.
    #[test]
    fn reads_automation_status() {
        let reply = json!({ "ok": true, "grants": [
            { "wallet": "reserve", "module": "zxmr_module", "scope": "duties+payouts", "grantedAt": 1797000000u64,
              "expiresAt": 1797600000u64, "hot": true, "open": true },
            { "wallet": "w2", "module": "zxmr_module", "scope": "duties", "grantedAt": 1, "hot": true, "open": false }
        ]});
        let g = parse_automation_status(&reply).unwrap();
        assert_eq!(g[0].scope, "duties+payouts");
        assert_eq!(g[0].expires_at, Some(1_797_600_000));
        assert_eq!(g[1].expires_at, None);
        assert_eq!(serde_json::to_value(&g[0]).unwrap()["grantedAt"], 1_797_000_000u64);
    }

    struct NoChain;
    impl crate::Chain for NoChain {
        fn evidence(&self, _: &str) -> Result<crate::Evidence> {
            Err("no chain here".into())
        }
    }

    struct NoLez;
    impl crate::Lez for NoLez {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            Err("no LEZ here".into())
        }
        fn account(&self, _: &str) -> Result<Value> {
            Ok(Value::Null)
        }
    }

    /// The module's own logic over the seam: a key image proof built from
    /// the backend's duty calls, as `register_deposit_key_image` builds it.
    #[test]
    fn the_module_proves_a_key_image_through_the_backend() {
        let b = FakeBackend::new(&[("reserve", THIS_MODULE)], "reserve");
        let z = crate::Zxmr { chain: NoChain, wallet: reserve_wallet(&b), lez: NoLez, config: Default::default() };
        let (ki, proof) = z.key_image_of(&hash(PUB_KEY).unwrap()).unwrap();
        assert_eq!(ki, hash(KEY_IMAGE).unwrap());
        proof.verify(&hash(PUB_KEY).unwrap(), &ki).unwrap();
        // Revoked: the same call is refused, and says why.
        let revoked = FakeBackend::new(&[], "reserve");
        let z = crate::Zxmr {
            chain: NoChain,
            wallet: BackendWallet { backend: &revoked, wallet: "reserve".to_owned() },
            lez: NoLez,
            config: Default::default(),
        };
        assert!(z.key_image_of(&hash(PUB_KEY).unwrap()).unwrap_err().contains("not authorized"));
    }
}
