//! The attestation program as this module runs it itself, for what `monero_attestation_module` has no call
//! for: a false header ([`crate::forge`]) and finalizing by hand ([`crate::finalize`]).

use monero_attestation_types::{
    dry_run, record_account, state_account, Attestation, AttestationHead, AttestationMessage, Claim,
};
use zxmr_program_types::tokens::NATIVE_TOKEN_PROGRAM;

use crate::{AccountId, Lez, Result};

/// The attestation's root, with the codes of an attestation that is not set
/// up ([`crate::absent_code`]).
pub(crate) fn attestation_head(lez: &impl Lez, program: &AccountId, account: &str) -> Result<AttestationHead> {
    let data = crate::actor_state_of(lez, &state_account(program), program)?.ok_or_else(|| {
        let id = hex::encode(program);
        match crate::deploy::absent(lez, program, account) {
            crate::NOT_DEPLOYED => format!("attestation_{}: no program is deployed at {id}", crate::NOT_DEPLOYED),
            crate::NOT_INITIALIZED => {
                format!("attestation_{}: the attestation {id} is deployed but not initialized", crate::NOT_INITIALIZED)
            }
            code => format!("{code}: LEZ gave no account at {id}: is the LEZ wallet unlocked and synced?"),
        }
    })?;
    borsh::from_slice(&data).map_err(|e| format!("attestation root: {e}"))
}

/// Dry-run `f` on the attestation's records, fetching each it asks for from
/// LEZ: what it returned and the claims a message running it carries.
pub(crate) fn dry<T>(
    lez: &impl Lez,
    program: &AccountId,
    head: &AttestationHead,
    f: impl FnMut(&mut Attestation) -> T,
) -> Result<(T, Vec<Claim>)> {
    let fetch = |key: &[u8]| crate::actor_state_of(lez, &record_account(program, key), program);
    let (out, _, claims) = dry_run(head, fetch, f).map_err(|e| format!("dry run: {e:?}"))?;
    Ok((out, claims))
}

/// Send `m` to the attestation's root: its records declared, `signer`
/// signing as its actor under the attestation and, with `deposit`, paying
/// from its native balance into the attestation's vault (a stake).
pub(crate) fn send(
    lez: &impl Lez,
    program: &AccountId,
    signer: &AccountId,
    m: &AttestationMessage,
    deposit: bool,
) -> Result<()> {
    let vault = state_account(program);
    let mut actors = vec![(vault, *program, false)];
    actors.extend(m.declared_records().iter().map(|k| (record_account(program, k), *program, false)));
    actors.push((*signer, *program, true));
    if deposit {
        actors.push((vault, NATIVE_TOKEN_PROGRAM, false));
        actors.push((*signer, NATIVE_TOKEN_PROGRAM, true));
    }
    lez.send(
        actors.iter().map(|a| hex::encode(a.0)).collect(),
        0,
        actors.iter().map(|a| a.2).collect(),
        borsh::to_vec(m).map_err(|e| e.to_string())?,
        actors.iter().map(|a| hex::encode(a.1)).collect(),
    )?;
    Ok(())
}

/// The attestation program in memory, for the tests of what this module sends it.
#[cfg(test)]
pub(crate) mod sim {
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
    };

    use monero_attestation_types::{devnet, Checkpoint, FraudProofParams};
    use monero_lightclient::{fraud::StepMachine, store::Partial};
    use monero_randomx::fraud::RandomX;
    use serde_json::{json, Value};

    use super::*;

    pub const ATT: AccountId = [0x6b; 32];

    pub fn params() -> FraudProofParams {
        FraudProofParams {
            machine: RandomX.id(),
            challenge_window: 600_000,
            response_window: 300_000,
            stake: 20_000_000_000,
            burn_bps: 5_000,
            withdraw_delay: 60_000,
            challenger_bond: 5_000_000_000,
            split: 16,
        }
    }

    /// The devnet's checkpoint at difficulty 1, which any RandomX hash meets.
    pub fn easy_checkpoint() -> Checkpoint {
        let mut cp = devnet::checkpoint();
        for (i, e) in cp.entries.iter_mut().enumerate() {
            e.cumulative_difficulty = i as u128 + 1;
        }
        cp
    }

    /// LEZ in memory: the attestation program's root and records, which run
    /// what this module sends as the program does (each record declared, each
    /// signer signing), and native balances.
    pub struct Sim {
        pub root: RefCell<Vec<u8>>,
        pub records: RefCell<BTreeMap<Vec<u8>, Vec<u8>>>,
        pub balances: RefCell<BTreeMap<AccountId, u128>>,
        pub clock: Cell<u64>,
        /// The accounts read.
        pub reads: Cell<usize>,
        /// The most claims a `FinalizeAll` has the cycles for.
        pub fits: Cell<usize>,
        made: RefCell<u8>,
        pub log: RefCell<Vec<String>>,
    }

    impl Sim {
        /// The attestation program holding `att`, at `clock`.
        pub fn new(att: &Attestation, balances: BTreeMap<AccountId, u128>, clock: u64) -> Sim {
            Sim {
                root: RefCell::new(borsh::to_vec(&att.head()).unwrap()),
                records: RefCell::new(att.records().into_iter().filter_map(|(k, v)| Some((k, v?))).collect()),
                balances: RefCell::new(balances),
                clock: Cell::new(clock),
                reads: Cell::new(0),
                fits: Cell::new(usize::MAX),
                made: RefCell::new(0),
                log: RefCell::new(Vec::new()),
            }
        }
    }

    impl Lez for Sim {
        fn send(
            &self,
            accounts: Vec<String>,
            root: u64,
            signers: Vec<bool>,
            message: Vec<u8>,
            actor_programs: Vec<String>,
        ) -> Result<Value> {
            use monero_attestation_types::{applies, Write};
            assert_eq!(root, 0);
            let h = |s: &String| crate::hash(s).unwrap();
            let declared: Vec<(AccountId, AccountId, bool)> =
                accounts.iter().zip(&actor_programs).zip(signers).map(|((a, p), s)| (h(a), h(p), s)).collect();
            assert_eq!(declared[0], (state_account(&ATT), ATT, false), "the root first");
            let m: AttestationMessage = borsh::from_slice(&message).map_err(|e| e.to_string())?;
            let claims = m.claims().ok_or("no claims")?.to_vec();
            let mut records = self.records.borrow_mut();
            for c in &claims {
                if !declared.contains(&(record_account(&ATT, &c.key), ATT, false)) {
                    return Err(format!("record {:02x?} not declared", c.key));
                }
                if c.value.as_ref() != records.get(&c.key) {
                    return Err(format!("claim on {:02x?} is stale", c.key));
                }
            }
            let mut att = Attestation::partial(borsh::from_slice(&self.root.borrow()).unwrap());
            for c in &claims {
                att.load(&c.key, c.value.as_deref()).map_err(|e| format!("{e:?}"))?;
            }
            att.make_strict();
            let signed = |who: &AccountId| declared.contains(&(*who, ATT, true));
            let mut deposit = None;
            let e = |e| format!("{e:?}");
            let name = match m {
                AttestationMessage::Stake { relayer, now, .. } => {
                    assert!(signed(&relayer), "the staker signs");
                    deposit = Some((relayer, att.stake(&relayer, now).map_err(e)?));
                    "Stake"
                }
                AttestationMessage::ClaimCache { claimant, now, work, programs, .. } => {
                    assert!(signed(&claimant), "the claimant signs");
                    att.claim_cache(&claimant, &work, &programs, &RandomX, now).map_err(e)?;
                    "ClaimCache"
                }
                AttestationMessage::ClaimHeader { claimant, now, header, tx_root, tx_count, work, .. } => {
                    assert!(signed(&claimant), "the claimant signs");
                    att.claim_header(&claimant, &header, &tx_root, tx_count, &work, now).map_err(e)?;
                    "ClaimHeader"
                }
                AttestationMessage::FinalizeAll { now, ids, .. } => {
                    assert!(declared.iter().any(|d| d.2), "someone signs, and pays");
                    if ids.len() > self.fits.get() {
                        return Err("Refused by LEZ, nothing was sent: wallet FFI error 26".into());
                    }
                    att.finalize_all(&ids, now).map_err(e)?;
                    "FinalizeAll"
                }
                m => return Err(format!("not a message this module sends: {m:?}")),
            };
            let vault = state_account(&ATT);
            if let Some((who, amount)) = deposit {
                assert!(declared.contains(&(who, NATIVE_TOKEN_PROGRAM, true)), "the deposit's payer signs");
                assert!(declared.contains(&(vault, NATIVE_TOKEN_PROGRAM, false)), "the vault is declared");
                let mut b = self.balances.borrow_mut();
                let from = b.entry(who).or_default();
                *from = from.checked_sub(amount).ok_or("not enough to deposit")?;
                *b.entry(vault).or_default() += amount;
            }
            let mut changes = Vec::new();
            att.changes(&mut changes);
            for (key, _, write) in applies(&claims, changes).map_err(|k| format!("unclaimed {k:02x?}"))? {
                match write {
                    Write::Keep => {}
                    Write::Put(v) => {
                        records.insert(key, v);
                    }
                    Write::Delete => {
                        records.remove(&key);
                    }
                }
            }
            *self.root.borrow_mut() = borsh::to_vec(&att.head()).unwrap();
            self.log.borrow_mut().push(name.to_owned());
            Ok(json!({ "success": true }))
        }

        fn account(&self, id: &str) -> Result<Value> {
            self.reads.set(self.reads.get() + 1);
            let data = if id == hex::encode(state_account(&ATT)) {
                Some(self.root.borrow().clone())
            } else {
                self.records
                    .borrow()
                    .iter()
                    .find(|(k, _)| hex::encode(record_account(&ATT, k)) == id)
                    .map(|(_, v)| v.clone())
            };
            Ok(match data {
                Some(d) => {
                    json!({ "nonce": "0", "actor_states": [{ "program": hex::encode(ATT), "data": hex::encode(d) }] })
                }
                None => Value::Null,
            })
        }

        fn native_balance(&self, id: &str) -> Result<u128> {
            Ok(self.balances.borrow().get(&crate::hash(id)?).copied().unwrap_or(0))
        }

        fn new_account(&self) -> Result<String> {
            *self.made.borrow_mut() += 1;
            Ok(hex::encode([0xa0 + *self.made.borrow(); 32]))
        }

        fn transfer(&self, from: &str, to: &str, amount: u128) -> Result<()> {
            let (from, to) = (crate::hash(from)?, crate::hash(to)?);
            let mut b = self.balances.borrow_mut();
            let f = b.entry(from).or_default();
            *f = f.checked_sub(amount).ok_or("not enough to transfer")?;
            *b.entry(to).or_default() += amount;
            self.log.borrow_mut().push("transfer".into());
            Ok(())
        }

        fn now_ms(&self) -> Result<u64> {
            Ok(self.clock.get())
        }
    }
}
