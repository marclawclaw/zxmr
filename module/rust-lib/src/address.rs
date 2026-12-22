//! The text of a LEZ account or program id.
//!
//! LEZ shows an id as the base58 (the Bitcoin alphabet) of its 32 bytes
//! (`Display` and `FromStr` of `AccountId`, logos-execution-zone
//! `lee/state_machine/core/src/account.rs`); the all-zero id is
//! `11111111111111111111111111111111`. Everything this module sends or reads
//! stays 64 hexadecimal digits; this is the text a person sees and types.
//! A person may still type 64 hexadecimal digits (an older config, a script):
//! they are taken as the same id.

use serde_json::{json, Value};

/// The base58 text of the 32 bytes of `id`.
pub fn encode(id: &[u8; 32]) -> String {
    bs58::encode(id).into_string()
}

/// The base58 text of the id written as 64 hexadecimal digits (a `0x` and any case
/// are taken), or `None` when `hex` is not an id.
pub fn of_hex(hex: &str) -> Option<String> {
    parse(hex).ok().map(|id| encode(&id))
}

/// The id `text` names: 64 hexadecimal digits (with or without `0x`, any case), or the base58 of
/// its 32 bytes. The error is a sentence for the person.
pub fn parse(text: &str) -> Result<[u8; 32], String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Enter an address.".into());
    }
    let digits = t.strip_prefix("0x").unwrap_or(t);
    if digits.len() == 64 && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut id = [0u8; 32];
        hex::decode_to_slice(digits, &mut id).map_err(|e| e.to_string())?;
        return Ok(id);
    }
    // A base58 id is at most 44 characters: a longer text is not one, whatever it decodes to.
    if t.len() > 44 {
        return Err(not_an_address());
    }
    match bs58::decode(t).into_vec() {
        Ok(bytes) => bytes.try_into().map_err(|_| not_an_address()),
        Err(_) => Err(not_an_address()),
    }
}

fn not_an_address() -> String {
    "That is not an address: a LEZ address is about 44 letters and digits (base58); 64 hexadecimal digits work too."
        .into()
}

/// `text` as 64 lower-case hexadecimal digits, as the module's calls take an id.
pub fn hex_of(text: &str) -> Result<String, String> {
    parse(text).map(hex::encode)
}

/// An account's whole base58 address (hex in, the LEZ App's form out); the text itself when it is not a 32-byte id.
pub fn account_address(account: &str) -> String {
    match hex::decode(account.trim()) {
        Ok(b) if b.len() == 32 => bs58::encode(b).into_string(),
        _ => account.to_owned(),
    }
}

/// An account as the LEZ App shows its address: base58 (not the hex the modules keep), cut to its first 6 and
/// last 4 characters, `7VDm7Y…oain`. Anything that is not a 32-byte id is cut as it is. The hex of an account is
/// never in a sentence a person reads.
pub fn account_short(account: &str) -> String {
    short(&account_address(account))
}

/// An address as the LEZ App shortens it: the first 6 and the last 4 characters.
pub fn short(address: &str) -> String {
    let chars: Vec<char> = address.chars().collect();
    if chars.len() <= 11 {
        return address.to_owned();
    }
    format!("{}…{}", chars[..6].iter().collect::<String>(), chars[chars.len() - 4..].iter().collect::<String>())
}

/// What `address_of` answers (`{ text, ok, hex, address, short, error }`): the id `text` names,
/// as hexadecimal (what the module's calls take) and as the address shown. `text` is echoed, trimmed,
/// so an answer is told from the one for an earlier text.
pub fn answer(text: &str) -> Value {
    let t = text.trim();
    match parse(t) {
        Ok(id) => {
            let address = encode(&id);
            json!({ "text": t, "ok": true, "hex": hex::encode(id), "address": address, "short": short(&address), "error": "" })
        }
        Err(e) => json!({ "text": t, "ok": false, "hex": "", "address": "", "short": "", "error": e }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_all_zero_id_is_thirty_two_ones() {
        assert_eq!(encode(&[0; 32]), "11111111111111111111111111111111");
        assert_eq!(parse("11111111111111111111111111111111"), Ok([0; 32]));
    }

    #[test]
    fn known_ids_in_base58() {
        // The program account the bridge's state account is derived from (lib.rs's test).
        let id: [u8; 32] =
            bs58::decode("EwornqWAmnEj7yDozvNjSASzFdUmsmCZ5gBxen8JTUPu").into_vec().unwrap().try_into().unwrap();
        assert_eq!(encode(&id), "EwornqWAmnEj7yDozvNjSASzFdUmsmCZ5gBxen8JTUPu");
        assert_eq!(of_hex(&hex::encode(id)).unwrap(), "EwornqWAmnEj7yDozvNjSASzFdUmsmCZ5gBxen8JTUPu");
        // The highest id has no leading ones.
        assert_eq!(encode(&[0xff; 32]), "JEKNVnkbo3jma5nREBBJCDoXFVeKkD56V3xKrvRmWxFG");
        assert_eq!(parse("JEKNVnkbo3jma5nREBBJCDoXFVeKkD56V3xKrvRmWxFG"), Ok([0xff; 32]));
    }

    #[test]
    fn hexadecimal_is_taken_in_any_case_with_or_without_0x() {
        let id = [0xab; 32];
        let h = "ab".repeat(32);
        for text in [h.clone(), h.to_uppercase(), format!("0x{h}"), format!("  {h}\n")] {
            assert_eq!(parse(&text), Ok(id), "{text}");
        }
        assert_eq!(hex_of(&encode(&id)).unwrap(), h);
        assert_eq!(hex_of(&format!("0x{}", h.to_uppercase())).unwrap(), h);
    }

    #[test]
    fn a_text_that_is_not_an_id_is_refused_in_words() {
        assert_eq!(parse("  "), Err("Enter an address.".into()));
        // Characters base58 has not (0, O, I, l), a short or a long id, a hex id a digit short or with a bad one.
        for bad in [
            "0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl",
            "1111",
            "1111111111111111111111111111111111111111111111111",
            &"ab".repeat(31),
            &format!("{}g", "ab".repeat(31)),
            &"a".repeat(65),
        ] {
            let e = parse(bad).unwrap_err();
            assert!(e.starts_with("That is not an address"), "{bad}: {e}");
        }
        // 33 bytes of base58 is not 32.
        assert!(parse(&bs58::encode([7u8; 33]).into_string()).is_err());
    }

    #[test]
    fn an_account_in_a_sentence_is_its_short_address() {
        assert_eq!(account_short(&"ab".repeat(32)), short(&encode(&[0xab; 32])));
        assert_eq!(account_address(&hex::encode([0xff; 32])), "JEKNVnkbo3jma5nREBBJCDoXFVeKkD56V3xKrvRmWxFG");
        // What is not a 32-byte id is the text itself.
        assert_eq!(account_address("abcd"), "abcd");
        assert_eq!(account_short("abcd"), "abcd");
    }

    #[test]
    fn the_short_form_is_the_lez_apps() {
        assert_eq!(short("EwornqWAmnEj7yDozvNjSASzFdUmsmCZ5gBxen8JTUPu"), "Ewornq…TUPu");
        assert_eq!(short("abc"), "abc");
    }

    #[test]
    fn the_answer_names_both_forms() {
        let h = "ab".repeat(32);
        let a = answer(&format!(" {h} "));
        assert_eq!(a["ok"], true);
        assert_eq!(a["text"], h);
        assert_eq!(a["hex"], h);
        let address = a["address"].as_str().unwrap().to_owned();
        assert_eq!(answer(&address)["hex"], h);
        assert_eq!(answer(&address)["short"], a["short"]);
        let bad = answer("nope");
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["hex"], "");
        assert!(bad["error"].as_str().unwrap().starts_with("That is not an address"));
    }
}
