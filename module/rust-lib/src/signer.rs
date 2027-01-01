//! Whether an account can sign as a role. The LEZ wallet names accounts that cannot: a program's own (a deploy from
//! the wallet makes the program's accounts there), and ones it holds no key of. Asked when a role's account is
//! chosen, and again before a send: what the wallet answers to a send it cannot sign is only `wallet FFI error 99`.
//! That code has another known cause, a `lez_core` build without upstream's mention-authorize fix (#46), which
//! [`explained`] names: an account that passes here is never blamed for it.

use monero_attestation_types::loader::program_header;

use crate::{account_short, verify, wallet_refused_with, AccountId, Lez, Result};

/// Why a role cannot act as `account`, in a sentence; `None` when nothing says it cannot, an error when LEZ or the
/// wallet did not answer. `bridge` is the configured program's id (hex). An account LEZ has nothing of is no program:
/// a new account is chosen before it is funded.
pub fn unusable(lez: &impl Lez, bridge: &str, account: &AccountId) -> Result<Option<String>> {
    let id = hex::encode(account);
    if bridge.trim().eq_ignore_ascii_case(&id) {
        return Ok(Some("This is the bridge program's address, not an account to sign with.".to_owned()));
    }
    let data = verify::loader_data(&lez.account(&id)?)?;
    let why = if program_header(&data).is_some() {
        "This is a program's address, not an account to sign with."
    } else if !data.is_empty() {
        "This holds a part of a program, it is not an account to sign with."
    } else if !lez.holds_key(&id)? {
        "Your LEZ wallet has no key for this account, so it cannot sign."
    } else {
        return Ok(None);
    };
    Ok(Some(why.to_owned()))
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

/// The wallet's refusal of a send whose signers passed [`check`], with its likely cause when the code is 99. That is
/// the wallet's general error, but LEZ and the wallet have just answered for the signers, and the 0.8.1 in Logos's
/// catalogue gets it for every send: it marks no account as signing, under the version number of the build that does.
pub fn explained(error: String) -> String {
    if !wallet_refused_with(&error, "99") {
        return error;
    }
    format!(
        "{error}. The wallet has this account's key, so the likely cause is the installed lez_core: Logos's 0.8.1 \
         cannot sign zXMR's transactions. Update it to 0.8.2 once Logos releases it."
    )
}
