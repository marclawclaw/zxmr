//! Whether an account can sign as a role. The LEZ wallet names accounts that cannot: a program's own (a deploy from
//! the wallet makes the program's accounts there), and ones it holds no key of. Asked when a role's account is
//! chosen, and again before a send: what the wallet answers to a send it cannot sign is only `wallet FFI error 99`.
//! That code has another known cause, a `lez_core` build without upstream's mention-authorize fix (#46), which
//! `unsent.rs` names: an account that passes here is never blamed for it.

use monero_attestation_types::loader::program_header;

use crate::{account_short, verify, AccountId, Lez, Result};

/// Why a role cannot act as `account`, in a sentence; `None` when nothing says it cannot, an error when LEZ or the
/// wallet did not answer. `bridge` is the configured program's id (hex). An account LEZ has nothing of is no program:
/// a new account is chosen before it is funded.
pub fn unusable(lez: &impl Lez, bridge: &str, account: &AccountId) -> Result<Option<String>> {
    if let Some(what) = program_part(lez, bridge, account)? {
        return Ok(Some(format!("This {what}, not an account to sign with.")));
    }
    if !lez.holds_key(&hex::encode(account))? {
        return Ok(Some("Your LEZ wallet has no key for this account, so it cannot sign.".to_owned()));
    }
    Ok(None)
}

/// What `account` is of a program's, to follow "This"; `None` when nothing says it is part of one.
pub fn program_part(lez: &impl Lez, bridge: &str, account: &AccountId) -> Result<Option<&'static str>> {
    let id = hex::encode(account);
    if bridge.trim().eq_ignore_ascii_case(&id) {
        return Ok(Some("is the bridge program's address"));
    }
    let data = verify::loader_data(&lez.account(&id)?)?;
    Ok(if program_header(&data).is_some() {
        Some("is a program's address")
    } else if !data.is_empty() {
        Some("holds a part of a program")
    } else {
        None
    })
}

/// An error, in words, unless the LEZ wallet can sign as each of `signers` (hex).
pub fn check<'a>(lez: &impl Lez, signers: impl IntoIterator<Item = &'a str>) -> Result<()> {
    for id in signers {
        let Some(why) = unusable(lez, "", &crate::hash(id)?)? else { continue };
        if lez.own_accounts()?.is_empty() {
            return Err("Nothing was sent: unlock your LEZ wallet (the LEZ App) first, then try again.".to_owned());
        }
        return Err(format!("Nothing was sent as {}. {why} Choose another account for this role.", account_short(id)));
    }
    Ok(())
}
