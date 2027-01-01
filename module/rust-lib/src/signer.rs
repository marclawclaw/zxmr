//! Whether an account can sign as a role. The LEZ wallet names accounts that cannot: a program's own (a deploy from
//! the wallet makes the program's accounts there), and ones it holds no key of. Asked when a role's account is
//! chosen, and again before a send: what the wallet answers to a send it cannot sign is only `wallet FFI error 99`.

use monero_attestation_types::loader::program_header;

use crate::{account_short, verify, AccountId, Lez, Result};

/// Why a role cannot act as `account`, in a sentence; `None` when nothing says it cannot. `bridge` is the configured
/// program's id (hex). An account LEZ does not have yet is no program: a new one is chosen before it is funded.
pub fn unusable(lez: &impl Lez, bridge: &str, account: &AccountId) -> Option<String> {
    let id = hex::encode(account);
    if bridge.trim().eq_ignore_ascii_case(&id) {
        return Some("This is the bridge program's address, not an account to sign with.".to_owned());
    }
    match verify::loader_state(lez, account) {
        Ok(data) if program_header(&data).is_some() => {
            return Some("This is a program's address, not an account to sign with.".to_owned())
        }
        Ok(data) if !data.is_empty() => {
            return Some("This holds a part of a program, it is not an account to sign with.".to_owned())
        }
        _ => {}
    }
    match lez.holds_key(&id) {
        Ok(false) => Some("Your LEZ wallet has no key for this account, so it cannot sign.".to_owned()),
        _ => None,
    }
}

/// An error, in words, unless the LEZ wallet can sign as each of `signers` (hex).
pub fn check<'a>(lez: &impl Lez, signers: impl IntoIterator<Item = &'a str>) -> Result<()> {
    for id in signers {
        if lez.holds_key(id)? {
            continue;
        }
        if lez.own_accounts()?.is_empty() {
            return Err("Nothing was sent: unlock your LEZ wallet (the LEZ App) first, then try again.".to_owned());
        }
        return Err(format!(
            "Nothing was sent: your LEZ wallet has no key for {}, so it cannot sign. Choose another account for this role.",
            account_short(id)
        ));
    }
    Ok(())
}
