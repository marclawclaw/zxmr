//! Deploying the programs zXMR runs on (the bridge, the attestation, the two
//! token programs and the testnet price feed), and starting the two that keep
//! state: what `deploy_status`, `deploy` and `initialize` do, without the
//! Logos glue.
//!
//! The programs are LEZ's program loader's: a header account (the program's
//! id) and one write-once segment account per 96 KiB of the user ELF, all
//! made with `lez_core`'s `create_account_public` so that the wallet holds
//! their keys, then one `send_program_deployment_transaction` that writes the
//! segments last to first and creates the header, immutable ([`Lez::upload`]).
//! The binary comes from a file the person names (the programs' reviewed
//! Docker builds, or a devnet's own); the loader recomputes its image id, and
//! [`status`] says whether it is the one the module expects.
//!
//! `lez_core` offers the upload as one call, so the module keeps a [`Record`]
//! of each program's accounts (`deploy.json`) and the chain says what is
//! deployed: a header on the header account. A deploy that stopped halfway
//! has no header; the loader refuses to write a segment twice, so the next
//! `deploy` of that program makes new accounts and the written segments stay
//! as dead weight. Programs that are deployed are never touched again.

use std::collections::BTreeMap;

use monero_attestation_types::loader::program_header;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::able::needs;
use crate::spending::{estimate, needed_for, Spend};
use crate::{hash, signer, verify, AccountId, Config, Lez, Result};

/// The data each segment account holds at most: the loader's
/// `MAX_SEGMENT_DATA_LEN`.
pub const SEGMENT_DATA_LEN: usize = 96 * 1024;

/// The programs a zXMR deployment is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Program {
    /// The bridge.
    Zxmr,
    /// logos-monero-attestation's attestation, the markets' Monero source.
    Attestation,
    /// lez-programs' token program, which holds the zXMR tokens and collateral.
    Token,
    /// lez-programs' associated token account program.
    Ata,
    /// The manual price feed (testnet only): the accounts markets read the
    /// price of XMR from.
    Feed,
}

impl Program {
    pub const ALL: [Program; 5] = [Program::Zxmr, Program::Attestation, Program::Token, Program::Ata, Program::Feed];

    pub fn parse(s: &str) -> Result<Program> {
        Program::ALL
            .into_iter()
            .find(|p| p.name() == s)
            .ok_or_else(|| format!("no program {s:?}: one of zxmr, attestation, token, ata, feed"))
    }

    /// The name the calls and the records use.
    pub fn name(self) -> &'static str {
        match self {
            Program::Zxmr => "zxmr",
            Program::Attestation => "attestation",
            Program::Token => "token",
            Program::Ata => "ata",
            Program::Feed => "feed",
        }
    }

    /// What the page calls it.
    pub fn label(self) -> &'static str {
        match self {
            Program::Zxmr => "zXMR bridge",
            Program::Attestation => "Monero attestation",
            Program::Token => "Token program",
            Program::Ata => "Associated token account program",
            Program::Feed => "Price feed (manual, testnet only)",
        }
    }
}

/// The accounts of one program's deploy, kept in `deploy.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Record {
    /// The header account, hex: the program's id.
    pub header: String,
    /// The segment accounts, in chain order, hex.
    pub segments: Vec<String>,
    /// The file the binary was read from.
    pub path: String,
    /// `uploading`, `done` or `failed`, as the module last knew it; the
    /// chain has the last word ([`status`]).
    pub phase: String,
    /// Why the last attempt failed.
    pub error: String,
    /// When the upload started and when it ended (ms since the epoch).
    pub started_ms: u64,
    pub finished_ms: u64,
}

/// Every program's record, by [`Program::name`].
pub type Records = BTreeMap<String, Record>;

/// How many segments `binary` (a RISC Zero program binary: `R0BF`, a format
/// version, a header, the user ELF, the kernel) splits into: the user ELF
/// only, in [`SEGMENT_DATA_LEN`] chunks.
pub fn segments_of(binary: &[u8]) -> Result<usize> {
    let bad = || "not a RISC Zero program binary".to_string();
    let word = |at: usize| -> Result<usize> {
        let b: [u8; 4] = binary.get(at..at + 4).ok_or_else(bad)?.try_into().map_err(|_| bad())?;
        Ok(u32::from_le_bytes(b) as usize)
    };
    if binary.get(..4) != Some(b"R0BF") || word(4)? != 1 {
        return Err(bad());
    }
    let header = word(8)?;
    let user = word(12usize.checked_add(header).ok_or_else(bad)?)?;
    let end = 16usize.checked_add(header).and_then(|n| n.checked_add(user)).ok_or_else(bad)?;
    if user == 0 || end >= binary.len() {
        return Err(bad());
    }
    Ok(user.div_ceil(SEGMENT_DATA_LEN))
}

/// A program's id on the chain: its header, if the account holds one.
pub(crate) fn header_on_chain(
    lez: &impl Lez,
    account: &str,
) -> Result<Option<monero_attestation_types::loader::ProgramHeader>> {
    let data = verify::loader_state(lez, &hash(account)?)?;
    Ok(program_header(&data))
}

/// Does LEZ answer nothing for the wallet's own `account`? lez_core answers
/// nothing while no wallet is open, and for an account it does not hold alike:
/// the wallet's own account tells them apart. With no account configured to
/// ask about (no role has chosen one yet), the wallet's own list says it: it
/// is empty, or unreadable, while no wallet is open.
fn wallet_is_closed(lez: &impl Lez, account: &str) -> bool {
    match hash(account) {
        Ok(a) => lez.account(&hex::encode(a)).map_or(true, |v| v.is_null()),
        Err(_) => lez.own_accounts().map_or(true, |list| list.is_empty()),
    }
}

/// Why `program`'s root account holds no state: [`crate::NOT_INITIALIZED`]
/// when its header is on LEZ (it is deployed), [`crate::NOT_DEPLOYED`] when
/// LEZ has an account there that is no program, or nothing there while it
/// does answer for `account`, and [`crate::WALLET_CLOSED`] when LEZ answers
/// nothing for `account` (lez_core answers nothing while no wallet is open,
/// and for an account it does not hold alike: the wallet's own account tells
/// them apart). A closed wallet is told before "not initialized": the header
/// may read while the wallet is locked, and a program that is started would
/// be reported as not.
pub fn absent(lez: &impl Lez, program: &AccountId, account: &str) -> &'static str {
    match header_on_chain(lez, &hex::encode(program)) {
        Ok(Some(_)) if wallet_is_closed(lez, account) => crate::WALLET_CLOSED,
        Ok(Some(_)) => crate::NOT_INITIALIZED,
        Ok(None) => crate::NOT_DEPLOYED,
        // LEZ answers for the account (the wallet is open), or there is no
        // account configured to ask about: nothing at the program.
        Err(_) if wallet_is_closed(lez, account) => crate::WALLET_CLOSED,
        Err(_) => crate::NOT_DEPLOYED,
    }
}

/// The program binary at `path`, and how many segments it splits into.
fn binary_at(path: &str) -> Result<(Vec<u8>, usize)> {
    let binary = std::fs::read(path).map_err(|e| {
        eprintln!("zxmr_module: {path}: {e}");
        format!("The file {path} can't be read. Check the folder.")
    })?;
    let segments = segments_of(&binary).map_err(|e| format!("The file {path} is {e}. Check the folder."))?;
    Ok((binary, segments))
}

/// What deploying the file at `path` sends, before it is confirmed: `{ segments, transactions, text, reason }`
/// (its fee: `segments` of [`Spend::DeploySegment`]). `reason` is why `account`, which pays, cannot: it holds too
/// little for all of them. What LEZ does not answer stops nothing.
pub fn plan(lez: &impl Lez, account: &str, path: &str) -> Result<Value> {
    let (_, segments) = binary_at(path)?;
    let transactions = segments + 1;
    let parts = if segments == 1 { "1 part".to_owned() } else { format!("{segments} parts") };
    let text = format!(
        "It goes up in {parts}, in {transactions} LEZ transactions: one for each part and one that finishes it."
    );
    let reason = short("The curator's account", lez, account, Spend::DeploySegment, segments as u64);
    Ok(
        json!({ "segments": segments, "transactions": transactions, "text": text, "reason": reason.unwrap_or_default() }),
    )
}

/// Make the accounts of a deploy of `program` from the file `path` and keep
/// them: a [`Record`] in `uploading`, and the binary to send. Refuses a
/// program that is deployed. Whether an upload runs is the caller's to say (it
/// holds the reservation): a record in `uploading` with no worker is an
/// upload the module lost in a restart, and is made again with new accounts.
pub fn prepare(
    lez: &impl Lez,
    program: Program,
    path: &str,
    records: &Records,
    now_ms: u64,
) -> Result<(Record, Vec<u8>)> {
    let (binary, segments) = binary_at(path)?;
    if let Some(r) = records.get(program.name()) {
        if !r.header.is_empty() && header_on_chain(lez, &r.header)?.is_some() {
            return Err(format!("{} is deployed at {}", program.name(), r.header));
        }
    }
    let header = lez.new_account()?;
    let mut ids = Vec::with_capacity(segments);
    for _ in 0..segments {
        ids.push(lez.new_account()?);
    }
    // The wallet's keys for them, before anything is paid for.
    lez.persist()?;
    let record = Record {
        header,
        segments: ids,
        path: path.to_owned(),
        phase: "uploading".into(),
        error: String::new(),
        started_ms: now_ms,
        finished_ms: 0,
    };
    Ok((record, binary))
}

/// What a finished upload leaves in `record`.
pub fn finished(mut record: Record, outcome: Result<()>, now_ms: u64) -> Record {
    record.finished_ms = now_ms;
    match outcome {
        Ok(()) => {
            record.phase = "done".into();
            record.error.clear();
        }
        Err(e) => {
            record.phase = "failed".into();
            record.error = e;
        }
    }
    record
}

/// Why `who`'s `account` cannot pay for `count` of `spend`, when LEZ says what it holds and what they cost.
fn short(who: &str, lez: &impl Lez, account: &str, spend: Spend, count: u64) -> Option<String> {
    let (held, fees) = (lez.native_balance(account).ok()?, lez.fee_state().ok()?);
    let fee = estimate(spend, count, &fees);
    (held < needed_for(fee)).then(|| needs(who, held, fee))
}

/// What the page needs to know to offer a deploy or an initialize, in words
/// when it cannot: the wallet is open, the account funded and one that can sign.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Readiness {
    pub ok: bool,
    pub reason: String,
}

/// The wallet and the `account` (hex) that signs, as far as LEZ says. The curator's deploys the programs and
/// starts the bridge (it becomes the bridge's admin); the `relayer`'s starts the attestation.
pub fn readiness(config: &Config, lez: &impl Lez, relayer: bool, account: &str) -> Readiness {
    let no = |reason: String| Readiness { ok: false, reason };
    let (role, page, spend) =
        if relayer { ("relayer", "Relay", Spend::StartAttestation) } else { ("curator", "Curate", Spend::StartBridge) };
    let who = format!("The {role}'s account");
    let silent = |e: String| {
        eprintln!("zxmr_module: the {role}'s account: {e}");
        no("LEZ does not answer. Check that your LEZ wallet is unlocked and its network is running.".into())
    };
    if crate::roles::is_none(account) {
        return no(format!("Select the {role}'s account first ({page}, top of the page)."));
    }
    match lez.native_balance(account) {
        Ok(0) => no(format!("{who} holds no LGO to pay fees with. Fund it first.")),
        Ok(_) => match hash(account).and_then(|a| signer::unusable(lez, &config.program_id, &a)) {
            Ok(None) => match short(&who, lez, account, spend, 1) {
                None => Readiness { ok: true, reason: String::new() },
                Some(why) => no(why),
            },
            Ok(Some(why)) => no(format!("{who} cannot be used. {why} Select another one ({page}, top of the page).")),
            Err(e) => silent(e),
        },
        Err(e) => silent(e),
    }
}

/// One program's status, as `deploy_status` lists it.
pub struct Known<'a> {
    pub program: Program,
    /// The program's account if the module knows one beyond its record (the
    /// configured program, the bridge's token programs).
    pub configured: Option<String>,
    /// The image id it must have, hex, and where that comes from
    /// (`shipped`, `override`); none when no reviewed id is known here.
    pub expected: Option<(String, &'static str)>,
    pub allow_mutable: bool,
    /// Whether its root account holds state (for the two that have one).
    pub initialized: Option<bool>,
    /// The upload is running now.
    pub running: bool,
    pub record: Option<&'a Record>,
}

/// One program's status.
pub fn status(lez: &impl Lez, k: &Known, now_ms: u64) -> Value {
    let account = k.record.map(|r| r.header.clone()).filter(|h| !h.is_empty()).or_else(|| k.configured.clone());
    let (header, read_error) = match account.as_deref() {
        Some(a) => match header_on_chain(lez, a) {
            Ok(h) => (h, None),
            Err(e) => (None, Some(e)),
        },
        None => (None, None),
    };
    let record = k.record;
    let state = if header.is_some() {
        "deployed"
    } else if k.running {
        "deploying"
    } else if let Some(r) = record {
        match r.phase.as_str() {
            "failed" => "failed",
            "uploading" => "interrupted",
            _ => "not_deployed",
        }
    } else {
        "not_deployed"
    };
    let check = header.map(|h| {
        let want = k.expected.as_ref().and_then(|(e, _)| hash(e).ok());
        let (ok, code) = match want {
            None => (Value::Null, "unchecked"),
            Some(w) if h.image_id_bytes() != w => (Value::Bool(false), "wrong_image_id"),
            Some(_) if !h.immutable && !k.allow_mutable => (Value::Bool(false), "mutable"),
            Some(_) => (Value::Bool(true), "ok"),
        };
        json!({
            "ok": ok,
            "code": code,
            "imageId": hex::encode(h.image_id_bytes()),
            "immutable": h.immutable,
            "expected": k.expected.as_ref().map(|(e, _)| e.clone()),
            "expectedFrom": k.expected.as_ref().map(|(_, f)| *f),
        })
    });
    json!({
        "name": k.program.name(),
        "label": k.program.label(),
        "state": state,
        "program": account,
        "segments": record.map(|r| r.segments.len()),
        "path": record.map(|r| r.path.clone()),
        "startedMs": record.map(|r| r.started_ms),
        "elapsedMs": if k.running { record.map(|r| now_ms.saturating_sub(r.started_ms)) } else { None },
        // What the upload said is of no use once the chain has the header
        // (the last write is the header: it is there only if all were).
        "error": record.map(|r| r.error.clone()).filter(|e| !e.is_empty() && state != "deployed"),
        "readError": read_error,
        "check": check,
        "initialized": k.initialized,
    })
}

/// The status while `busy` uploads: `lez_core` serves nothing else during an
/// upload, so this is the last status read (if any) with `busy` marked
/// `deploying`, from its record alone.
pub fn while_uploading(last: Option<&Value>, busy: Program, records: &Records, now_ms: u64) -> Value {
    let mut v = last.cloned().unwrap_or_else(|| {
        let programs: Vec<Value> = Program::ALL
            .iter()
            .map(|p| json!({ "name": p.name(), "label": p.label(), "state": "not_deployed", "program": Value::Null }))
            .collect();
        json!({ "ready": { "ok": true, "reason": "" }, "account": "", "programs": programs })
    });
    let record = records.get(busy.name());
    if let Some(programs) = v["programs"].as_array_mut() {
        for p in programs.iter_mut().filter(|p| p["name"] == busy.name()) {
            p["state"] = "deploying".into();
            p["program"] = record.map_or(Value::Null, |r| Value::String(r.header.clone()));
            p["segments"] = record.map_or(Value::Null, |r| json!(r.segments.len()));
            p["path"] = record.map_or(Value::Null, |r| Value::String(r.path.clone()));
            p["elapsedMs"] = record.map_or(Value::Null, |r| json!(now_ms.saturating_sub(r.started_ms)));
            p["error"] = Value::Null;
        }
    }
    v["busy"] = busy.name().into();
    v
}

/// The two programs `initialize` starts need their token programs by id.
pub fn account_of(records: &Records, program: Program) -> Option<AccountId> {
    records.get(program.name()).and_then(|r| hash(&r.header).ok())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::spending::FeeState;

    /// A header's loader state, hex-encoded as `get_account_public` has it.
    fn header_state(image: [u8; 32], immutable: bool) -> String {
        let mut v = vec![0u8];
        v.extend_from_slice(&image);
        v.extend_from_slice(&[7; 32]);
        v.push(u8::from(immutable));
        hex::encode(v)
    }

    #[derive(Default)]
    struct Chain {
        made: RefCell<u8>,
        persisted: RefCell<u32>,
        headers: RefCell<BTreeMap<String, String>>,
        balance: u128,
        fees: Option<FeeState>,
    }

    impl Lez for Chain {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            Err("no sends".into())
        }
        fn account(&self, id: &str) -> Result<Value> {
            Ok(match self.headers.borrow().get(id) {
                Some(d) => json!({ "nonce": "0", "actor_states": [
                    { "program": hex::encode(monero_attestation_types::loader::PROGRAM_LOADER), "data": d },
                ] }),
                None => json!({ "nonce": "0", "actor_states": [] }),
            })
        }
        fn native_balance(&self, _: &str) -> Result<u128> {
            Ok(self.balance)
        }
        fn fee_state(&self) -> Result<FeeState> {
            self.fees.ok_or_else(|| "no fees".into())
        }
        fn new_account(&self) -> Result<String> {
            let mut n = self.made.borrow_mut();
            *n += 1;
            Ok(hex::encode([*n; 32]))
        }
        fn persist(&self) -> Result<()> {
            *self.persisted.borrow_mut() += 1;
            Ok(())
        }
    }

    /// A RISC Zero binary whose user ELF is `user` bytes.
    fn binary(user: usize) -> Vec<u8> {
        let mut b = b"R0BF".to_vec();
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&(user as u32).to_le_bytes());
        b.extend(std::iter::repeat_n(1u8, user));
        b.extend_from_slice(&[2; 100]);
        b
    }

    fn temp(name: &str, bytes: &[u8]) -> String {
        let path = std::env::temp_dir().join(format!("zxmr-deploy-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// lez_core with no wallet open: it answers nothing, for any account, and lists none.
    struct Closed {
        open: bool,
    }

    impl Lez for Closed {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            Err("no sends".into())
        }
        fn account(&self, _: &str) -> Result<Value> {
            if self.open {
                Ok(json!({ "nonce": "0", "actor_states": [] }))
            } else {
                Ok(Value::Null)
            }
        }
        fn own_accounts(&self) -> Result<Vec<String>> {
            Ok(if self.open { vec![hex::encode([9; 32])] } else { Vec::new() })
        }
    }

    #[test]
    fn with_no_role_account_chosen_a_closed_wallet_is_told_from_the_wallets_own_list() {
        // No account is configured (a fresh setup): a closed wallet is not "not deployed".
        assert_eq!(absent(&Closed { open: false }, &[3; 32], ""), crate::WALLET_CLOSED);
        // An open wallet and nothing at the program: it is not deployed.
        assert_eq!(absent(&Closed { open: true }, &[3; 32], ""), crate::NOT_DEPLOYED);
    }

    #[test]
    fn a_binary_splits_into_segments_of_its_user_elf() {
        assert_eq!(segments_of(&binary(1)).unwrap(), 1);
        assert_eq!(segments_of(&binary(SEGMENT_DATA_LEN)).unwrap(), 1);
        assert_eq!(segments_of(&binary(SEGMENT_DATA_LEN + 1)).unwrap(), 2);
        assert_eq!(segments_of(&binary(19 * SEGMENT_DATA_LEN + 5)).unwrap(), 20);
        // Not a program binary: wrong magic, truncated, no kernel, no user ELF.
        assert!(segments_of(b"ELF\x7f").is_err());
        assert!(segments_of(&binary(1000)[..100]).is_err());
        assert!(segments_of(&binary(1000)[..1032]).is_err());
        assert!(segments_of(&binary(0)).is_err());
        assert!(segments_of(&[]).is_err());
    }

    #[test]
    fn a_deploy_says_how_many_transactions_it_is_before_it_is_confirmed() {
        let path = temp("plan.bin", &binary(2 * SEGMENT_DATA_LEN + 1));
        let me = hex::encode([3; 32]);
        let p = plan(&Chain::default(), &me, &path).unwrap();
        assert_eq!((p["segments"].clone(), p["transactions"].clone()), (3.into(), 4.into()));
        assert_eq!(
            p["text"],
            "It goes up in 3 parts, in 4 LEZ transactions: one for each part and one that finishes it."
        );
        // No fee was read: nothing is called short.
        assert_eq!(p["reason"], "");
        // The account holds the fee of one part, not of the three.
        let lez = |balance| Chain { balance, fees: Some(FeeState { exec: 8, stor: 8 }), ..Chain::default() };
        let one = estimate(Spend::DeploySegment, 1, &FeeState { exec: 8, stor: 8 });
        assert_eq!(
            plan(&lez(2 * one), &me, &path).unwrap()["reason"],
            "The curator's account has 0.004733 LGO; this needs about 0.0089 LGO for fees. Fund it first."
        );
        assert_eq!(plan(&lez(5 * one), &me, &path).unwrap()["reason"], "");
        assert_eq!(
            plan(&lez(0), &me, "/nowhere/zxmr.bin").unwrap_err(),
            "The file /nowhere/zxmr.bin can't be read. Check the folder."
        );
        let other = temp("other.bin", b"text");
        assert_eq!(
            plan(&lez(0), &me, &other).unwrap_err(),
            format!("The file {other} is not a RISC Zero program binary. Check the folder.")
        );
    }

    #[test]
    fn prepare_makes_a_header_and_a_segment_account_each_and_keeps_the_wallet() {
        let lez = Chain::default();
        let path = temp("prepare.bin", &binary(2 * SEGMENT_DATA_LEN + 1));
        let (record, bytes) = prepare(&lez, Program::Attestation, &path, &Records::new(), 5).unwrap();
        assert_eq!(bytes.len(), binary(2 * SEGMENT_DATA_LEN + 1).len());
        assert_eq!(record.segments.len(), 3);
        assert_eq!(record.header, hex::encode([1; 32]));
        assert_eq!(record.segments, (2..5).map(|n| hex::encode([n; 32])).collect::<Vec<_>>());
        assert_eq!((record.phase.as_str(), record.started_ms), ("uploading", 5));
        assert_eq!(*lez.persisted.borrow(), 1, "the wallet is saved before the upload pays for anything");
        // Not a program binary: no account is made.
        let bad = temp("bad.bin", b"nothing");
        let made = *lez.made.borrow();
        assert!(prepare(&lez, Program::Token, &bad, &Records::new(), 5).unwrap_err().contains("RISC Zero"));
        assert_eq!(*lez.made.borrow(), made);
    }

    #[test]
    fn a_deployed_program_is_not_deployed_again_but_a_failed_or_interrupted_one_is() {
        let lez = Chain::default();
        let path = temp("again.bin", &binary(10));
        let mut records = Records::new();
        let (r, _) = prepare(&lez, Program::Zxmr, &path, &records, 1).unwrap();
        records.insert("zxmr".into(), r.clone());
        // Still "uploading" and nothing on the chain: the module was restarted in the middle. (A running
        // upload is the service's reservation, refused before this.)
        let (again, _) = prepare(&lez, Program::Zxmr, &path, &records, 2).unwrap();
        assert_ne!(again.header, r.header);
        // The upload failed halfway: nothing on the header, so new accounts.
        records.insert("zxmr".into(), finished(r.clone(), Err("segment 3 did not finalize".into()), 9));
        let (second, _) = prepare(&lez, Program::Zxmr, &path, &records, 10).unwrap();
        assert_ne!(second.header, r.header);
        // The header appears (the upload finished while the module was away).
        lez.headers.borrow_mut().insert(r.header.clone(), header_state([3; 32], true));
        assert!(prepare(&lez, Program::Zxmr, &path, &records, 11).unwrap_err().contains("is deployed at"));
    }

    fn known<'a>(program: Program, record: Option<&'a Record>, expected: Option<[u8; 32]>) -> Known<'a> {
        Known {
            program,
            configured: None,
            expected: expected.map(|e| (hex::encode(e), "override")),
            allow_mutable: false,
            initialized: None,
            running: false,
            record,
        }
    }

    #[test]
    fn the_chain_says_what_is_deployed_and_whether_it_is_the_expected_build() {
        let lez = Chain::default();
        let mut record = Record { header: hex::encode([9; 32]), segments: vec!["aa".into()], ..Record::default() };
        // Nothing yet.
        let s = status(&lez, &known(Program::Zxmr, None, None), 0);
        assert_eq!((s["state"].as_str(), s["program"].is_null()), (Some("not_deployed"), true));
        // Uploading, and interrupted once the module forgot the worker.
        record.phase = "uploading".into();
        record.started_ms = 100;
        let mut k = known(Program::Zxmr, Some(&record), Some([4; 32]));
        k.running = true;
        let s = status(&lez, &k, 1100);
        assert_eq!((s["state"].as_str(), s["elapsedMs"].as_u64()), (Some("deploying"), Some(1000)));
        k.running = false;
        assert_eq!(status(&lez, &k, 1100)["state"], "interrupted");
        record.phase = "failed".into();
        record.error = "boom".into();
        let s = status(&lez, &known(Program::Zxmr, Some(&record), None), 0);
        assert_eq!((s["state"].as_str(), s["error"].as_str()), (Some("failed"), Some("boom")));
        // The header is on the chain: deployed whatever the record says.
        lez.headers.borrow_mut().insert(hex::encode([9; 32]), header_state([4; 32], true));
        let s = status(&lez, &known(Program::Zxmr, Some(&record), Some([4; 32])), 0);
        assert_eq!(
            (s["state"].as_str(), s["check"]["ok"].as_bool(), s["check"]["code"].as_str()),
            (Some("deployed"), Some(true), Some("ok"))
        );
        // An upload that reported an error but left the header there has no error to show.
        assert!(s["error"].is_null());
        let s = status(&lez, &known(Program::Zxmr, Some(&record), Some([5; 32])), 0);
        assert_eq!((s["check"]["ok"].as_bool(), s["check"]["code"].as_str()), (Some(false), Some("wrong_image_id")));
        // No id to compare with: shown, not judged.
        let s = status(&lez, &known(Program::Token, Some(&record), None), 0);
        assert_eq!((s["check"]["ok"].is_null(), s["check"]["code"].as_str()), (true, Some("unchecked")));
        assert_eq!(s["check"]["imageId"], hex::encode([4; 32]));
        // Mutable is refused unless a devnet allows it.
        lez.headers.borrow_mut().insert(hex::encode([9; 32]), header_state([4; 32], false));
        let s = status(&lez, &known(Program::Zxmr, Some(&record), Some([4; 32])), 0);
        assert_eq!(s["check"]["code"], "mutable");
        let mut k = known(Program::Zxmr, Some(&record), Some([4; 32]));
        k.allow_mutable = true;
        assert_eq!(status(&lez, &k, 0)["check"]["ok"], true);
    }

    #[test]
    fn while_a_program_uploads_the_last_status_is_marked_with_it() {
        let record = Record { header: "aa".into(), segments: vec!["b".into(); 4], started_ms: 10, ..Record::default() };
        let records: Records = [("attestation".to_owned(), record)].into();
        // Nothing read yet: every program from the records alone.
        let v = while_uploading(None, Program::Attestation, &records, 1010);
        let states: Vec<_> = v["programs"].as_array().unwrap().iter().map(|p| p["state"].as_str().unwrap()).collect();
        assert_eq!(states, ["not_deployed", "deploying", "not_deployed", "not_deployed", "not_deployed"]);
        assert_eq!(
            (v["busy"].as_str(), v["programs"][1]["elapsedMs"].as_u64(), v["programs"][1]["segments"].as_u64()),
            (Some("attestation"), Some(1000), Some(4))
        );
        // The last read, with the others as they were.
        let last = json!({ "ready": { "ok": true }, "account": "me", "programs": [
            { "name": "zxmr", "state": "deployed", "program": "zz" },
            { "name": "attestation", "state": "failed", "error": "boom" },
        ] });
        let v = while_uploading(Some(&last), Program::Attestation, &records, 1010);
        assert_eq!(
            (v["programs"][0]["state"].as_str(), v["programs"][1]["state"].as_str()),
            (Some("deployed"), Some("deploying"))
        );
        assert!(v["programs"][1]["error"].is_null() && v["account"] == "me");
    }

    #[test]
    fn a_program_the_module_was_pointed_at_is_known_without_a_record() {
        let lez = Chain::default();
        lez.headers.borrow_mut().insert(hex::encode([8; 32]), header_state([4; 32], true));
        let mut k = known(Program::Ata, None, None);
        k.configured = Some(hex::encode([8; 32]));
        let s = status(&lez, &k, 0);
        assert_eq!(
            (s["state"].as_str(), s["program"].as_str()),
            (Some("deployed"), Some(hex::encode([8; 32]).as_str()))
        );
    }

    #[test]
    fn ready_when_an_account_with_a_balance_is_configured() {
        let config = Config::default();
        let why = |lez: &Chain, relayer, n: u8| readiness(&config, lez, relayer, &hex::encode([n; 32])).reason;
        let lez = Chain { balance: 5, ..Chain::default() };
        // Each says whose account it is, and where it is selected.
        assert_eq!(
            readiness(&config, &lez, false, "").reason,
            "Select the curator's account first (Curate, top of the page)."
        );
        assert_eq!(why(&lez, true, 0), "Select the relayer's account first (Relay, top of the page).");
        assert!(readiness(&config, &lez, false, &hex::encode([3; 32])).ok);
        // An account that is a program pays for nothing, whatever it holds.
        lez.headers.borrow_mut().insert(hex::encode([3; 32]), header_state([4; 32], true));
        assert!(why(&lez, false, 3).contains("a program's address"));
        assert_eq!(
            why(&Chain::default(), false, 4),
            "The curator's account holds no LGO to pay fees with. Fund it first."
        );
        // Enough to start the bridge, too little to start the attestation.
        let some = Chain { balance: 1_000_000, fees: Some(FeeState { exec: 8, stor: 8 }), ..Chain::default() };
        assert_eq!(why(&some, false, 4), "");
        assert_eq!(
            why(&some, true, 4),
            "The relayer's account has 0.001 LGO; this needs about 0.014 LGO for fees. Fund it first."
        );
    }
}
