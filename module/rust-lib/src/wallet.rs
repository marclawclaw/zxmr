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
use serde_json::{json, Value};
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

/// A grant that has ended, as `automation_status`' `expired` lists it. It gives no access. A backend
/// that predates `expired` lists none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpiredGrant {
    pub wallet: String,
    pub module: String,
    pub scope: String,
    /// Unix seconds.
    #[serde(default)]
    pub granted_at: u64,
    /// Unix seconds: when it ended.
    pub expires_at: u64,
}

/// What `automation_status` says: the live grants and the ended ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Automation {
    pub grants: Vec<Grant>,
    pub expired: Vec<ExpiredGrant>,
}

/// `automation_status`' `expired`: absent (an older backend) or not a list is none; an entry that is not
/// one (no wallet, no end) is left out, since the banner it feeds is advice, not a gate.
pub fn parse_expired(reply: &Value) -> Vec<ExpiredGrant> {
    reply
        .get("expired")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect())
        .unwrap_or_default()
}

/// `automation_status`, whole.
pub fn parse_automation(reply: &Value) -> Result<Automation> {
    Ok(Automation { grants: parse_automation_status(reply)?, expired: parse_expired(reply) })
}

/// The grants the backend holds for `module`.
pub fn grants_for<'a>(grants: &'a [Grant], module: &str) -> Vec<&'a Grant> {
    grants.iter().filter(|g| g.module == module).collect()
}

// ---------------------------------------------------------------------------
// When the access ends, for the person: the one the banner and the cards say.

/// From this long before the end, the access is "soon" to end.
pub const SOON_SECS: u64 = 14 * 86_400;
/// From this long before the end, it is "urgent".
pub const URGENT_SECS: u64 = 3 * 86_400;

/// A moment as the person reads it, in UTC (no locale, no time zone of the machine): `12 Jan 2027, 14:05 UTC`.
pub fn utc_text(secs: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let rest = secs % 86_400;
    format!("{day} {} {year}, {:02}:{:02} UTC", MONTHS[(month - 1) as usize], rest / 3_600, rest % 3_600 / 60)
}

/// How long is left, rounded up: `in 14 days`, `in 1 day`, `in 5 hours`.
pub fn in_text(remaining: u64) -> String {
    fn count(n: u64, unit: &str) -> String {
        format!("in {n} {unit}{}", if n == 1 { "" } else { "s" })
    }
    if remaining >= 86_400 {
        count(remaining.div_ceil(86_400), "day")
    } else {
        count(remaining.div_ceil(3_600).max(1), "hour")
    }
}

/// What one grant says of its end: `no end date`, `until 12 Jan 2027, 14:05 UTC (in 60 days)` or `ended 12 Jan…`.
pub fn until_text(expires_at: Option<u64>, now: u64) -> String {
    match expires_at {
        None => "no end date".to_owned(),
        Some(e) if now < e => format!("until {} ({})", utc_text(e), in_text(e - now)),
        Some(e) => format!("ended {}", utc_text(e)),
    }
}

/// How the end of a wallet's access stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    NoEnd,
    Ok,
    Soon,
    Urgent,
    Expired,
}

struct Candidate {
    wallet: String,
    standing: Standing,
    expires_at: Option<u64>,
    open: bool,
}

/// The wallets `module` holds access to, or held until lately, each as it stands at `now`. A wallet with a
/// live grant is live whatever its ended ones say (a wallet renewed since); a grant whose end has passed
/// by `now` is ended even if the backend still lists it live.
fn candidates(grants: &[Grant], expired: &[ExpiredGrant], module: &str, now: u64) -> Vec<Candidate> {
    let mut wallets: Vec<&str> = Vec::new();
    for w in grants
        .iter()
        .filter(|g| g.module == module)
        .map(|g| &g.wallet)
        .chain(expired.iter().filter(|e| e.module == module).map(|e| &e.wallet))
    {
        if !wallets.contains(&w.as_str()) {
            wallets.push(w);
        }
    }
    wallets
        .into_iter()
        .map(|w| {
            let mine: Vec<&Grant> = grants.iter().filter(|g| g.module == module && g.wallet == w).collect();
            // The access that reaches furthest: no end, else the latest.
            let live = mine
                .iter()
                .filter(|g| g.expires_at.is_none_or(|e| now < e))
                .max_by_key(|g| g.expires_at.map_or((1, 0), |e| (0, e)));
            let open = mine.iter().any(|g| g.open);
            match live {
                Some(g) => {
                    let standing = match g.expires_at {
                        None => Standing::NoEnd,
                        Some(e) if e - now <= URGENT_SECS => Standing::Urgent,
                        Some(e) if e - now <= SOON_SECS => Standing::Soon,
                        Some(_) => Standing::Ok,
                    };
                    Candidate { wallet: w.to_owned(), standing, expires_at: g.expires_at, open }
                }
                None => {
                    let ended = mine
                        .iter()
                        .filter_map(|g| g.expires_at)
                        .chain(expired.iter().filter(|e| e.module == module && e.wallet == w).map(|e| e.expires_at))
                        .max();
                    Candidate { wallet: w.to_owned(), standing: Standing::Expired, expires_at: ended, open }
                }
            }
        })
        .collect()
}

/// The decision for the banner: of the wallets this module holds access to, or held, the one that matters
/// most, and the words for it, at `now` (Unix seconds, passed in).
///
/// `{ state, wallet, expiresAt, when, title, text, kicker, canRenew, reason }`; `state`: `none` (no access,
/// none ended), `no_end` (only access with no end date), `ok`, `soon` (14 days or less before the end),
/// `urgent` (3 days or less) and `expired` (from the end on). Several wallets: the worst standing wins (a
/// missed deadline costs collateral, so a warning is better than silence); among equals the open wallet,
/// the one the duties run on, then the earlier end. `title` names the wallet, and `text` ends with the others that are `soon` or worse. `canRenew` is for
/// the states that have an end; `reason` says why not otherwise.
pub fn expiry(grants: &[Grant], expired: &[ExpiredGrant], module: &str, now: u64) -> Value {
    let mut all = candidates(grants, expired, module, now);
    all.sort_by(|a, b| {
        b.standing
            .cmp(&a.standing)
            .then(b.open.cmp(&a.open))
            .then(a.expires_at.unwrap_or(u64::MAX).cmp(&b.expires_at.unwrap_or(u64::MAX)))
            .then(a.wallet.cmp(&b.wallet))
    });
    let kicker = "The operator's reserve wallet";
    let mut all = all.into_iter();
    let Some(c) = all.next() else {
        return json!({
            "state": "none", "wallet": null, "expiresAt": null, "when": "", "title": "", "text": "", "kicker": kicker,
            "canRenew": false, "reason": "Your node has no access to a reserve wallet.",
        });
    };
    let w = &c.wallet;
    let (state, title, mut text) = match (c.standing, c.expires_at) {
        (Standing::NoEnd, _) => ("no_end", format!("Your node's access to {w} has no end date"), String::new()),
        (Standing::Expired, ended) => {
            let when = ended.map(utc_text).unwrap_or_default();
            (
                "expired",
                format!("Your node's access to {w} has ended"),
                format!(
                    "It ended on {when}. Your node no longer signs for the reserve, so you have to do the duties yourself, \
                     before their deadlines: a missed one costs collateral. Renew it to let your node do them again."
                ),
            )
        }
        (standing, Some(e)) => (
            match standing {
                Standing::Urgent => "urgent",
                Standing::Soon => "soon",
                _ => "ok",
            },
            format!("Your node's access to {w} ends {}", in_text(e - now)),
            // Far from the end, the date is enough.
            if standing == Standing::Ok {
                format!("It ends on {}.", utc_text(e))
            } else {
                format!(
                    "It ends on {}. After that your node stops signing for the reserve, so you would have to do the \
                     duties yourself, before their deadlines: a missed one costs collateral.",
                    utc_text(e)
                )
            },
        ),
        (_, None) => ("no_end", format!("Your node's access to {w} has no end date"), String::new()),
    };
    // The others that need the person too: the one said first must not hide them.
    for o in all.filter(|o| o.standing >= Standing::Soon) {
        match o.expires_at {
            Some(e) if now < e => text += &format!(" Access to {} ends {} too.", o.wallet, in_text(e - now)),
            _ => text += &format!(" Access to {} has ended too.", o.wallet),
        }
    }
    let renewable = !matches!(state, "no_end");
    json!({
        "state": state, "wallet": c.wallet, "expiresAt": c.expires_at,
        "when": c.expires_at.map(utc_text).unwrap_or_default(),
        "title": title, "text": text, "kicker": kicker,
        "canRenew": renewable,
        "reason": if renewable { "" } else { "The access has no end date: there is nothing to renew." },
    })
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

    // ── When the access ends ────────────────────────────────────────────

    /// 2027-01-12 14:05:00 UTC.
    const END: u64 = 1_799_762_700;
    const DAY: u64 = 86_400;

    fn grant(wallet: &str, expires_at: Option<u64>, open: bool) -> Grant {
        Grant {
            wallet: wallet.into(),
            module: THIS_MODULE.into(),
            scope: "duties".into(),
            granted_at: 1,
            expires_at,
            hot: true,
            open,
        }
    }

    fn ended(wallet: &str, expires_at: u64) -> ExpiredGrant {
        ExpiredGrant {
            wallet: wallet.into(),
            module: THIS_MODULE.into(),
            scope: "duties".into(),
            granted_at: 1,
            expires_at,
        }
    }

    fn at(grants: &[Grant], expired: &[ExpiredGrant], now: u64) -> Value {
        expiry(grants, expired, THIS_MODULE, now)
    }

    fn state_at(now: u64) -> String {
        at(&[grant("reserve", Some(END), true)], &[], now)["state"].as_str().unwrap().to_owned()
    }

    #[test]
    fn utc_text_is_the_same_everywhere() {
        assert_eq!(utc_text(0), "1 Jan 1970, 00:00 UTC");
        assert_eq!(utc_text(END), "12 Jan 2027, 14:05 UTC");
        // A leap day, and the last minute of a year.
        assert_eq!(utc_text(1_709_164_800), "29 Feb 2024, 00:00 UTC");
        assert_eq!(utc_text(1_798_761_599), "31 Dec 2026, 23:59 UTC");
        assert_eq!(utc_text(951_782_400), "29 Feb 2000, 00:00 UTC");
    }

    #[test]
    fn how_long_is_left_rounds_up() {
        assert_eq!(in_text(14 * DAY), "in 14 days");
        assert_eq!(in_text(13 * DAY + 1), "in 14 days");
        assert_eq!(in_text(DAY), "in 1 day");
        assert_eq!(in_text(DAY - 1), "in 24 hours");
        assert_eq!(in_text(3_600), "in 1 hour");
        assert_eq!(in_text(3_601), "in 2 hours");
        assert_eq!(in_text(1), "in 1 hour");
        assert_eq!(until_text(None, 5), "no end date");
        assert_eq!(until_text(Some(END), END - 60 * DAY), "until 12 Jan 2027, 14:05 UTC (in 60 days)");
        assert_eq!(until_text(Some(END), END), "ended 12 Jan 2027, 14:05 UTC");
    }

    /// Every boundary: more than 14 days is ok, exactly 14 is soon, exactly 3 is urgent, one second before
    /// the end is urgent, the end itself is expired.
    #[test]
    fn the_states_change_at_14_days_3_days_and_the_end() {
        assert_eq!(state_at(END - 90 * DAY), "ok");
        assert_eq!(state_at(END - 14 * DAY - 1), "ok");
        assert_eq!(state_at(END - 14 * DAY), "soon");
        assert_eq!(state_at(END - 3 * DAY - 1), "soon");
        assert_eq!(state_at(END - 3 * DAY), "urgent");
        assert_eq!(state_at(END - 1), "urgent");
        assert_eq!(state_at(END), "expired");
        assert_eq!(state_at(END + 1), "expired");
        assert_eq!(state_at(END + 400 * DAY), "expired");
    }

    #[test]
    fn the_words_say_what_ends_when_and_what_it_costs() {
        let e = at(&[grant("reserve-north", Some(END), true)], &[], END - 10 * DAY);
        assert_eq!(e["state"], "soon");
        assert_eq!(e["wallet"], "reserve-north");
        assert_eq!(e["expiresAt"], END);
        assert_eq!(e["when"], "12 Jan 2027, 14:05 UTC");
        assert_eq!(e["title"], "Your node's access to reserve-north ends in 10 days");
        assert_eq!(
            e["text"],
            "It ends on 12 Jan 2027, 14:05 UTC. After that your node stops signing for the reserve, so you would \
             have to do the duties yourself, before their deadlines: a missed one costs collateral."
        );
        assert_eq!(e["kicker"], "The operator's reserve wallet");
        assert_eq!(e["canRenew"], true);
        assert_eq!(e["reason"], "");
        // More than 14 days before, only the date.
        let far = at(&[grant("reserve-north", Some(END), true)], &[], END - 60 * DAY);
        assert_eq!(far["state"], "ok");
        assert_eq!(far["text"], "It ends on 12 Jan 2027, 14:05 UTC.");

        let e = at(&[grant("reserve-north", Some(END), true)], &[], END + 5);
        assert_eq!(e["state"], "expired");
        assert_eq!(e["title"], "Your node's access to reserve-north has ended");
        assert!(e["text"]
            .as_str()
            .unwrap()
            .starts_with("It ended on 12 Jan 2027, 14:05 UTC. Your node no longer signs"));
        assert!(e["text"].as_str().unwrap().contains("a missed one costs collateral"));
        assert_eq!(e["canRenew"], true);
        // One day left reads as a day, and the last hours as hours.
        assert_eq!(
            at(&[grant("r", Some(END), true)], &[], END - DAY)["title"],
            "Your node's access to r ends in 1 day"
        );
        assert_eq!(
            at(&[grant("r", Some(END), true)], &[], END - 7_200)["title"],
            "Your node's access to r ends in 2 hours"
        );
    }

    #[test]
    fn no_access_and_no_end_say_nothing_to_renew() {
        let none = at(&[], &[], END);
        assert_eq!(none["state"], "none");
        assert_eq!(none["wallet"], Value::Null);
        assert_eq!(none["canRenew"], false);
        assert_eq!(none["title"], "");
        // Another module's access is not this module's.
        let mut other = grant("x", Some(END + 1), true);
        other.module = "other_module".into();
        assert_eq!(at(&[other], &[], END)["state"], "none");

        let no_end = at(&[grant("reserve", None, true)], &[], END);
        assert_eq!(no_end["state"], "no_end");
        assert_eq!(no_end["wallet"], "reserve");
        assert_eq!(no_end["expiresAt"], Value::Null);
        assert_eq!(no_end["canRenew"], false);
        assert_eq!(no_end["reason"], "The access has no end date: there is nothing to renew.");
    }

    #[test]
    fn a_backend_that_lists_no_expired_works() {
        let reply = json!({ "ok": true, "grants": [
            { "wallet": "reserve", "module": "zxmr_module", "scope": "duties", "grantedAt": 1, "hot": true, "open": true }
        ]});
        let a = parse_automation(&reply).unwrap();
        assert_eq!(a.grants.len(), 1);
        assert!(a.expired.is_empty());
        assert_eq!(expiry(&a.grants, &a.expired, THIS_MODULE, END)["state"], "no_end");
        // Not a list, or null: none. An entry without an end or a wallet is left out.
        assert!(parse_expired(&json!({ "expired": null })).is_empty());
        assert!(parse_expired(&json!({ "expired": "x" })).is_empty());
        let mixed = json!({ "expired": [
            { "wallet": "a", "module": "zxmr_module", "scope": "duties", "grantedAt": 1, "expiresAt": 7 },
            { "wallet": "b", "module": "zxmr_module", "scope": "duties" },
            { "module": "zxmr_module", "expiresAt": 9 }
        ]});
        assert_eq!(parse_expired(&mixed), vec![ended("a", 7)]);
        // And its status is wrong, not ok: still an error.
        assert!(parse_automation(&json!({ "ok": true })).is_err());
    }

    /// A grant the backend moved to `expired` gives no access: the banner says it ended.
    #[test]
    fn an_ended_grant_is_expired() {
        let e = at(&[], &[ended("reserve", END)], END + DAY);
        assert_eq!(e["state"], "expired");
        assert_eq!(e["wallet"], "reserve");
        assert_eq!(e["expiresAt"], END);
        assert_eq!(e["canRenew"], true);
        // Another module's ended grant is not this module's.
        let mut other = ended("reserve", END);
        other.module = "other_module".into();
        assert_eq!(at(&[], &[other], END + DAY)["state"], "none");
        // Two ended grants of one wallet: the latest end is said.
        let e = at(&[], &[ended("reserve", END - DAY), ended("reserve", END)], END + DAY);
        assert_eq!(e["expiresAt"], END);
    }

    /// A wallet granted again after its grant ended, or one with a live grant, is not expired.
    #[test]
    fn a_renewed_wallet_is_not_expired() {
        let old = [ended("reserve", END - 100 * DAY)];
        let renewed = at(&[grant("reserve", Some(END), true)], &old, END - 60 * DAY);
        assert_eq!(renewed["state"], "ok");
        assert_eq!(renewed["expiresAt"], END);
        let renewed_no_end = at(&[grant("reserve", None, true)], &old, END);
        assert_eq!(renewed_no_end["state"], "no_end");
        // Renewed for a wallet that is closed: still not expired.
        assert_eq!(at(&[grant("reserve", Some(END), false)], &old, END - 60 * DAY)["state"], "ok");
        // Another wallet's live grant does not renew this one.
        let e = at(&[grant("other", Some(END), true)], &old, END - 60 * DAY);
        assert_eq!(e["state"], "expired");
        assert_eq!(e["wallet"], "reserve");
    }

    /// A backend that still lists a grant live after its end (its clock is not ours): the end is ours.
    #[test]
    fn a_grant_past_its_end_is_expired_even_when_listed_live() {
        let e = at(&[grant("reserve", Some(END), true)], &[], END);
        assert_eq!(e["state"], "expired");
        assert_eq!(e["expiresAt"], END);
        // With a later grant of the wallet alongside, it is live.
        let e = at(&[grant("reserve", Some(END), true), grant("reserve", Some(END + 30 * DAY), true)], &[], END);
        assert_eq!(e["state"], "ok");
        assert_eq!(e["expiresAt"], END + 30 * DAY);
    }

    /// Several wallets: the one that matters most, and the title names it.
    #[test]
    fn of_several_wallets_the_worst_is_said() {
        let now = END - 100 * DAY;
        // Expired beats urgent beats soon beats ok beats no end.
        let grants = [
            grant("none", None, true),
            grant("ok", Some(now + 60 * DAY), false),
            grant("soon", Some(now + 10 * DAY), false),
            grant("urgent", Some(now + 2 * DAY), false),
        ];
        let pick = |extra: &[ExpiredGrant], n: usize| at(&grants[..n], extra, now);
        assert_eq!(pick(&[], 1)["wallet"], "none");
        assert_eq!(pick(&[], 2)["wallet"], "ok");
        assert_eq!(pick(&[], 3)["wallet"], "soon");
        let e = pick(&[], 4);
        assert_eq!((e["state"].as_str(), e["wallet"].as_str()), (Some("urgent"), Some("urgent")));
        assert!(e["title"].as_str().unwrap().contains("access to urgent ends in 2 days"));
        let e = pick(&[ended("gone", now - 1)], 4);
        assert_eq!((e["state"].as_str(), e["wallet"].as_str()), (Some("expired"), Some("gone")));
        assert!(e["title"].as_str().unwrap().contains("access to gone has ended"));
        // The others that need the person are said after it, and only those.
        let text = e["text"].as_str().unwrap();
        assert!(text.ends_with(" Access to urgent ends in 2 days too. Access to soon ends in 10 days too."), "{text}");
        let e = pick(&[ended("gone", now - 1), ended("old", now - 2)], 2);
        assert!(e["text"].as_str().unwrap().ends_with(" Access to gone has ended too."), "{e}");
        assert!(!pick(&[], 3)["text"].as_str().unwrap().contains("too."));
        // A wallet with no end date is not the one to say when another has an end.
        assert_eq!(at(&[grant("a", None, true), grant("b", Some(END), false)], &[], END - 60 * DAY)["wallet"], "b");
    }

    /// Equal standing: the open wallet (the duties run on it), then the earlier end, then the name.
    #[test]
    fn equals_are_told_by_the_open_wallet_then_the_end() {
        let now = END - 100 * DAY;
        let pick = |grants: &[Grant]| at(grants, &[], now)["wallet"].as_str().unwrap().to_owned();
        assert_eq!(pick(&[grant("a", Some(now + 30 * DAY), false), grant("b", Some(now + 40 * DAY), true)]), "b");
        assert_eq!(pick(&[grant("a", Some(now + 40 * DAY), false), grant("b", Some(now + 30 * DAY), false)]), "b");
        assert_eq!(pick(&[grant("b", Some(now + 30 * DAY), false), grant("a", Some(now + 30 * DAY), false)]), "a");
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
