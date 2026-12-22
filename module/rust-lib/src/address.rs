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

/// The chain and id a CAIP-10 account names, `<namespace>:<reference>:<base58 id>` (`lez:local:3eHk…`), when the namespace is
/// `namespace` (`lez`): the chain is `<namespace>:<reference>` (CAIP-2). Strict: the id is 32 bytes of base58. Which
/// reference is the wallet's own network is for the app to say (it reads the sequencer); the module takes the one it was
/// given. The error is a sentence for the person.
pub fn parse_caip10(text: &str, namespace: &str) -> Result<(String, [u8; 32]), String> {
    // CAIP-10: namespace `[-a-z0-9]{3,8}`, reference `[-_a-zA-Z0-9]{1,32}`, account `[-.%a-zA-Z0-9]{1,128}`; at most 128 in all.
    let malformed =
        || format!("\"{}\" is not a CAIP-10 account (<chain>:<address>).", text.chars().take(60).collect::<String>());
    let parts: Vec<&str> = text.split(':').collect();
    let [ns, reference, address] = parts[..] else { return Err(malformed()) };
    let word = |s: &str, lo: usize, hi: usize, ok: fn(char) -> bool| (lo..=hi).contains(&s.len()) && s.chars().all(ok);
    if text.len() > 128
        || !word(ns, 3, 8, |c| c == '-' || c.is_ascii_lowercase() || c.is_ascii_digit())
        || !word(reference, 1, 32, |c| c == '-' || c == '_' || c.is_ascii_alphanumeric())
        || !word(address, 1, 128, |c| c.is_ascii_alphanumeric())
    {
        return Err(malformed());
    }
    if ns != namespace {
        return Err(format!("It is an account of {ns}:{reference}, and this is a {namespace} account."));
    }
    match bs58::decode(address).into_vec() {
        Ok(bytes) if bytes.len() == 32 => Ok((format!("{ns}:{reference}"), bytes.try_into().expect("32 bytes"))),
        _ => Err(format!(
            "\"{}\" is not an account address (32 bytes in base58).",
            address.chars().take(60).collect::<String>()
        )),
    }
}

/// `id` as the CAIP-10 account `<chain>:<base58 id>`.
pub fn caip10(chain: &str, id: &[u8; 32]) -> String {
    format!("{chain}:{}", encode(id))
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

/// The fields of the module's JSON that hold a LEZ account or program id (64 hexadecimal digits) a person
/// may read: each gets a sibling `<field>Address`, `{ address, short, name }` (see [`decorate`]). Hashes and
/// image ids (a Monero block hash, a transaction id, an image id, a config hash) are not in it: they stay hex.
const ACCOUNT_FIELDS: &[&str] = &[
    "id",
    "curator",
    "operator",
    "oracle",
    "user",
    "reporter",
    "caller",
    "account",
    "program",
    "token",
    "feed",
    "feed_program",
    "feedProgram",
    "definition",
    "holding",
    "escrow",
    "tokenProgram",
    "ataProgram",
    "authority",
    "quote",
    "source",
    "forger",
    "funder",
    "programId",
    "stateAccount",
];

/// `{ address, short, name }` for the 32-byte id written as `hex`: the base58 the LEZ App shows, its short form and
/// the name the LEZ App gives an account nobody labelled (`Account 7VDm`, the address's first 4 characters).
/// `None` when `hex` is not an id.
pub fn tagged(hex: &str) -> Option<Value> {
    let address = of_hex(hex)?;
    Some(json!({ "address": address, "short": short(&address), "name": default_name(&address) }))
}

/// The LEZ App's name for an account with no label: `Account 7VDm`.
pub fn default_name(address: &str) -> String {
    format!("Account {}", address.chars().take(4).collect::<String>())
}

/// The name of the field that says the address of the field `key`: `curator` is `curatorAddress`,
/// `feed_program` is `feedProgramAddress`.
fn address_field(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 7);
    let mut up = false;
    for c in key.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out + "Address"
}

/// Give every account or program id in `value` (the fields of [`ACCOUNT_FIELDS`] that hold 64 hexadecimal
/// digits, at any depth) an address next to it: `{ "curator": "ab…", "curatorAddress": { "address", "short", "name" } }`.
/// The hex stays: it is what the module's calls take and what the views compare by; the address is what a person
/// reads, shortens and copies, so that no view works it out. A map keyed by hex keeps its keys.
pub fn decorate(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(decorate),
        Value::Object(map) => {
            let mut added = Vec::new();
            for (key, v) in map.iter_mut() {
                match v {
                    Value::String(s) if ACCOUNT_FIELDS.contains(&key.as_str()) => {
                        if let Some(t) = tagged(s) {
                            added.push((address_field(key), t));
                        }
                    }
                    other => decorate(other),
                }
            }
            map.extend(added);
        }
        _ => {}
    }
}

/// What `address_of` answers (`{ text, ok, hex, address, short, name, error }`): the id `text` names,
/// as hexadecimal (what the module's calls take) and as the address shown. `text` is echoed, trimmed,
/// so an answer is told from the one for an earlier text.
pub fn answer(text: &str) -> Value {
    let t = text.trim();
    match parse(t) {
        Ok(id) => {
            let address = encode(&id);
            json!({ "text": t, "ok": true, "hex": hex::encode(id), "address": address, "short": short(&address), "name": default_name(&address), "error": "" })
        }
        Err(e) => json!({ "text": t, "ok": false, "hex": "", "address": "", "short": "", "name": "", "error": e }),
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
    fn a_caip10_account_is_strict_about_namespace_and_id() {
        let id = [0xab; 32];
        let ref_ = caip10("lez:local", &id);
        assert_eq!(parse_caip10(&ref_, "lez"), Ok(("lez:local".to_owned(), id)));
        // Any LEZ network is read as given; another namespace is not an account of LEZ.
        assert_eq!(parse_caip10(&caip10("lez:testnet", &id), "lez").unwrap().0, "lez:testnet");
        assert!(parse_caip10(&caip10("eip155:1", &id), "lez").unwrap_err().contains("eip155:1"));
        // Malformed: no chain, hex, a hex id on the chain, empty parts, a space, a longer or shorter id.
        for bad in [
            String::new(),
            "garbage".to_owned(),
            "lez:local".to_owned(),
            "lez:local:".to_owned(),
            encode(&id),
            hex::encode(id),
            format!("lez:local:{}", hex::encode(id)),
            format!("lez::{}", encode(&id)),
            format!("lez:lo cal:{}", encode(&id)),
            format!(" {ref_}"),
            format!("{ref_}:x"),
            format!("lez:local:{}", bs58::encode([7u8; 33]).into_string()),
            format!("lez:local:{}", bs58::encode([7u8; 31]).into_string()),
            format!("lez:local:{}", "2".repeat(129)),
            "lez:local:0OIl0OIl".to_owned(),
        ] {
            let e = parse_caip10(&bad, "lez").unwrap_err();
            assert!(e.contains("not a CAIP-10") || e.contains("not an account address"), "{bad}: {e}");
        }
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
    fn every_account_gets_its_address_and_a_hash_stays_hex() {
        let acct = "ab".repeat(32);
        let mut v = json!({
            "curator": acct, "feed_program": acct, "tx_hash": acct, "image_id": acct,
            "market": { "source": { "program": acct, "config": acct }, "approvals": { acct.clone(): 1 } },
            "list": [{ "operator": acct }, { "operator": "" }],
            "token": "native",
        });
        decorate(&mut v);
        let b58 = encode(&[0xab; 32]);
        let want = json!({ "address": b58, "short": short(&b58), "name": default_name(&b58) });
        assert_eq!(v["curatorAddress"], want);
        assert_eq!(v["feedProgramAddress"], want);
        assert_eq!(v["market"]["source"]["programAddress"], want);
        assert_eq!(v["list"][0]["operatorAddress"], want);
        // A hash, an image id, a map's keys, an empty or non-id value get none.
        for none in [
            &v["tx_hashAddress"],
            &v["image_idAddress"],
            &v["market"]["source"]["configAddress"],
            &v["list"][1]["operatorAddress"],
            &v["tokenAddress"],
        ] {
            assert!(none.is_null(), "{none}");
        }
        assert_eq!(v["market"]["approvals"].as_object().unwrap().keys().next().unwrap(), &acct);
        // Deciding it twice changes nothing.
        let once = v.clone();
        decorate(&mut v);
        assert_eq!(v, once);
        assert_eq!(tagged(&"00".repeat(32)).unwrap()["address"], "11111111111111111111111111111111");
    }

    /// What the view's fixture says the module replied (`ui/tests/fixtures/demo.json`) carries the addresses the module
    /// gives: without them, [`decorate`] makes the same.
    #[test]
    fn the_views_fixture_has_the_addresses_the_module_gives() {
        fn bare(v: &mut Value) {
            match v {
                Value::Array(a) => a.iter_mut().for_each(bare),
                Value::Object(m) => {
                    m.retain(|k, v| !(k.ends_with("Address") && v.get("address").is_some()));
                    m.values_mut().for_each(bare);
                }
                _ => {}
            }
        }
        let f: Value = serde_json::from_str(include_str!("../../../ui/tests/fixtures/demo.json")).unwrap();
        let mut decorated = 0;
        for call in [
            "records",
            "token",
            "collateral",
            "oracle_status",
            "get_config",
            "feed_create",
            "token_info",
            "feed_check",
            "deploy_status",
            "create_token",
            "verification",
        ] {
            let have = &f["calls"][call];
            let mut want = have.clone();
            bare(&mut want);
            decorate(&mut want);
            assert_eq!(*have, want, "calls.{call} of demo.json is without or with other addresses than the module's");
            decorated += have.to_string().matches("Address\":{\"address\"").count();
        }
        assert!(decorated > 100, "{decorated}");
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
