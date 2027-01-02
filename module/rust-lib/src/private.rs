//! Acting as a private LEZ account (docs/private-accounts.md).
//!
//! The role `user` may be a private account of the LEZ wallet. What it sends is then a privacy-preserving
//! transaction: the account's own actor under the bridge takes [`Message::ProveChecks`], the wallet runs it inside
//! a proof, and it hands the bridge's root the instruction with the account's grants. The root, the records and
//! the token accounts are public and run on the chain as ever.
//!
//! The wallet needs the code of each program it runs inside the proof. LEZ has it: the loader keeps a program's
//! bytecode in segments, which [`program_binary`] reads back.
//!
//! [`Message::ProveChecks`]: zxmr_program_types::Message::ProveChecks

use std::collections::BTreeSet;

use borsh::BorshDeserialize;
use monero_attestation_types::loader::program_header;
use risc0_zkos_v1compat::V1COMPAT_ELF;
use serde_json::{json, Value};
use zxmr_program_types::tokens::NATIVE_TOKEN_PROGRAM;

use crate::{verify, AccountId, Lez, Result};

/// How an account takes part in a private transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A private account of the wallet: its run and its state stay in the proof.
    Private,
    /// A public account of the wallet, which signs.
    Signer,
    /// A public account that signs nothing.
    Public,
}

impl Part {
    /// `lez_core`'s name for it.
    fn kind(self) -> &'static str {
        match self {
            Part::Private => "private_owned",
            Part::Signer => "public",
            Part::Public => "public_no_sign",
        }
    }
}

/// An account of a private transaction, under the program whose state of it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mention {
    pub account: AccountId,
    pub program: AccountId,
    pub part: Part,
}

/// A program the wallet runs inside the proof, and its binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guest {
    pub program: AccountId,
    pub binary: Vec<u8>,
}

/// A privacy-preserving transaction: `message` delivered to the actor `mentions[root]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateSend {
    pub mentions: Vec<Mention>,
    pub root: u64,
    pub message: Vec<u8>,
    /// The root's program.
    pub program: Guest,
    /// The other programs that private actors run.
    pub dependencies: Vec<Guest>,
}

impl PrivateSend {
    /// `message` to `caller`'s own actor under `program`, `caller` being a private account, with the `actors` the
    /// transaction touches (each account, its program, and whether it signs). `binary` reads a program's.
    pub fn new(
        program: AccountId,
        caller: AccountId,
        actors: &[(AccountId, AccountId, bool)],
        message: Vec<u8>,
        binary: impl Fn(&AccountId) -> Result<Vec<u8>>,
    ) -> Result<PrivateSend> {
        let part = |account: AccountId, signs: bool| match signs {
            _ if account == caller => Part::Private,
            true => Part::Signer,
            false => Part::Public,
        };
        let mentions: Vec<Mention> = actors
            .iter()
            .map(|&(account, program, signs)| Mention { account, program, part: part(account, signs) })
            .collect();
        let root = mentions
            .iter()
            .position(|m| m.part == Part::Private && m.program == program)
            .and_then(|i| u64::try_from(i).ok())
            .ok_or("the private account is not part of its own transaction")?;
        // The native token's program is LEZ's own code: it has no binary.
        let others: BTreeSet<AccountId> = mentions
            .iter()
            .filter(|m| m.part == Part::Private && m.program != program && m.program != NATIVE_TOKEN_PROGRAM)
            .map(|m| m.program)
            .collect();
        let guest = |program: AccountId| Ok(Guest { program, binary: binary(&program)? });
        Ok(PrivateSend {
            program: guest(program)?,
            dependencies: others.into_iter().map(guest).collect::<Result<_>>()?,
            mentions,
            root,
            message,
        })
    }

    /// The private account it is sent as: the one whose actor takes the message.
    pub fn sender(&self) -> Result<AccountId> {
        let root = usize::try_from(self.root).ok().and_then(|i| self.mentions.get(i));
        root.filter(|m| m.part == Part::Private)
            .map(|m| m.account)
            .ok_or_else(|| "a private transaction starts at a private account".to_owned())
    }

    /// Each account as `lez_core` takes it.
    pub fn accounts(&self) -> Vec<String> {
        let one = |m: &Mention| json!({ "kind": m.part.kind(), "account_id": hex::encode(m.account) }).to_string();
        self.mentions.iter().map(one).collect()
    }

    /// The program of each mention, hex.
    pub fn programs(&self) -> Vec<String> {
        self.mentions.iter().map(|m| hex::encode(m.program)).collect()
    }
}

/// A program as `lez_core` names one whose identity the transaction shows.
pub fn disclosed(program: &AccountId) -> String {
    json!({ "kind": "disclosed", "account_id": hex::encode(program) }).to_string()
}

/// The private accounts in `lez_core`'s `list_accounts`, hex.
pub fn listed<'a>(rows: impl IntoIterator<Item = &'a Value>) -> Vec<String> {
    rows.into_iter()
        .filter(|r| r["is_public"].as_bool() == Some(false))
        .filter_map(|r| r["account_id"].as_str())
        .map(str::to_ascii_lowercase)
        .collect()
}

#[derive(BorshDeserialize)]
enum LoaderEntry {
    #[allow(dead_code)]
    Header([u32; 8], AccountId, bool),
    Segment {
        bytecode: Vec<u8>,
        next: Option<AccountId>,
    },
}

/// The most segments a program is read in: 6 MB, several times the largest there is.
const MAX_SEGMENTS: usize = 64;

/// What precedes the user ELF's length in a RISC Zero program binary: `R0BF`, format 1, and the header every LEZ
/// program has (one entry, the ABI: V1COMPAT 1.0.0).
const BINARY_HEAD: &[u8] = b"R0BF\x01\0\0\0\x10\0\0\0\x01\0\0\0\x08\0\0\0\0\0\x051.0.0";

/// `program`'s binary, as its deployer had it. The loader keeps only the user ELF; the kernel is RISC Zero's own.
/// A reader that lies is caught by the chain: the proof must match the image id in the program's header.
pub fn program_binary(lez: &impl Lez, program: &AccountId) -> Result<Vec<u8>> {
    let id = hex::encode(program);
    let header = program_header(&verify::loader_state(lez, program)?).ok_or_else(|| format!("no program at {id}"))?;
    let mut elf = Vec::new();
    let mut next = Some(header.program_first_segment);
    for _ in 0..MAX_SEGMENTS {
        let Some(segment) = next else { return binary_of(&elf) };
        let data = verify::loader_state(lez, &segment)?;
        match borsh::from_slice(&data) {
            Ok(LoaderEntry::Segment { bytecode, next: after }) => {
                elf.extend_from_slice(&bytecode);
                next = after;
            }
            _ => return Err(format!("the code of program {id} is incomplete on LEZ")),
        }
    }
    match next {
        None => binary_of(&elf),
        Some(_) => Err(format!("the code of program {id} is longer than {MAX_SEGMENTS} segments")),
    }
}

fn binary_of(elf: &[u8]) -> Result<Vec<u8>> {
    let len = u32::try_from(elf.len()).map_err(|e| e.to_string())?;
    Ok([BINARY_HEAD, &len.to_le_bytes(), elf, V1COMPAT_ELF].concat())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use monero_attestation_types::loader::PROGRAM_LOADER;

    use super::*;
    use crate::deploy::{segments_of, SEGMENT_DATA_LEN};

    /// LEZ's accounts under the loader.
    struct Loader(BTreeMap<String, Vec<u8>>);

    impl Lez for Loader {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            unreachable!("nothing is sent")
        }

        fn account(&self, id: &str) -> Result<Value> {
            Ok(self.0.get(id).map_or(Value::Null, |data| {
                json!({ "actor_states": [{ "program": hex::encode(PROGRAM_LOADER), "data": hex::encode(data) }] })
            }))
        }
    }

    const PROGRAM: AccountId = [1; 32];

    /// `elf` deployed at [`PROGRAM`] in two segments.
    fn deployed(elf: &[u8]) -> Loader {
        let (a, b) = elf.split_at(elf.len() / 2);
        let segment = |code: &[u8], next: Option<AccountId>| [vec![1], borsh::to_vec(&(code, next)).unwrap()].concat();
        let header = [vec![0], borsh::to_vec(&([7u32; 8], [2u8; 32], true)).unwrap()].concat();
        let at = |n: u8| hex::encode([n; 32]);
        Loader([(at(1), header), (at(2), segment(a, Some([3; 32]))), (at(3), segment(b, None))].into())
    }

    #[test]
    fn a_program_is_read_back_whole_from_its_segments() {
        let elf: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let binary = program_binary(&deployed(&elf), &PROGRAM).unwrap();
        assert_eq!(segments_of(&binary).unwrap(), elf.len().div_ceil(SEGMENT_DATA_LEN), "the shape the deployer sends");
        assert!(binary.ends_with(V1COMPAT_ELF));
        assert_eq!(&binary[BINARY_HEAD.len() + 4..binary.len() - V1COMPAT_ELF.len()], elf);
    }

    #[test]
    fn a_program_with_a_part_missing_is_not_run() {
        let mut lez = deployed(&[5; 100]);
        lez.0.insert(hex::encode([3; 32]), vec![]);
        assert!(program_binary(&lez, &PROGRAM).unwrap_err().contains("incomplete"));
        assert!(program_binary(&lez, &[9; 32]).is_err());
    }

    #[test]
    fn the_callers_actors_are_private_and_only_its_programs_are_run_in_the_proof() {
        let (me, program, ata, token) = ([9; 32], [1; 32], [2; 32], [3; 32]);
        let actors = [
            ([7; 32], program, false),
            (me, program, true),
            ([8; 32], token, false),
            (me, ata, true),
            (me, NATIVE_TOKEN_PROGRAM, true),
        ];
        let tx = PrivateSend::new(program, me, &actors, vec![4], |p| Ok(vec![p[0]])).unwrap();
        assert_eq!((tx.root, tx.sender().unwrap()), (1, me));
        let parts: Vec<Part> = tx.mentions.iter().map(|m| m.part).collect();
        assert_eq!(parts, [Part::Public, Part::Private, Part::Public, Part::Private, Part::Private]);
        assert_eq!(tx.accounts()[0], json!({ "kind": "public_no_sign", "account_id": "07".repeat(32) }).to_string());
        assert_eq!(tx.accounts()[1], json!({ "kind": "private_owned", "account_id": "09".repeat(32) }).to_string());
        assert_eq!(tx.program, Guest { program, binary: vec![1] });
        assert_eq!(tx.dependencies, [Guest { program: ata, binary: vec![2] }]);
        // An account that is not in the transaction cannot send it.
        assert!(PrivateSend::new(program, [5; 32], &actors, vec![], |_| Ok(vec![])).is_err());
    }

    #[test]
    fn only_rows_that_say_private_are_private() {
        let rows = [
            json!({ "account_id": "AB", "is_public": false }),
            json!({ "account_id": "cd", "is_public": true }),
            json!({ "account_id": "ef" }),
        ];
        assert_eq!(listed(&rows), ["ab"]);
    }
}
