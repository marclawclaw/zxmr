//! Is the zXMR program this module talks to the reviewed build, and can
//! nobody replace it? And does each market read the attestation
//! `monero_attestation_module` verified?
//!
//! LEZ's program loader keeps each program's header (its image id and
//! whether it is immutable) on the program's account
//! (`monero_attestation_types::loader`). The module reads the bridge's once,
//! when the program is known (at startup or `configure`), and passes it only
//! if its image id is [`ZXMR_IMAGE_ID`] (the reproducible build of
//! `program/methods/guest` at this release, which CI checks) and it is
//! immutable. A devnet that deploys its own build names its image id
//! (`expectedImageId`) and may accept a mutable program (`allowMutable`);
//! the check then says so, it is never skipped.
//!
//! A market names its attestation and the image id its curator checked
//! ([`zxmr_core::ChainSource`]). It is verified when that attestation is
//! the one `monero_attestation_module` verified (its `program_check`) and
//! the image ids agree; otherwise it is flagged.

use monero_attestation_types::loader::{check_header, HeaderMismatch, PROGRAM_LOADER};
use serde::Serialize;
use serde_json::Value;

use crate::{AccountId, Config, Hash, Lez, Result};

/// The image id of the bridge guest this module ships with: the
/// reproducible (risc0 Docker) build of `program/methods/guest` at this
/// commit, as hex of its eight little-endian words. CI's `guest-docker` job
/// rebuilds it and fails if it differs.
pub const ZXMR_IMAGE_ID: &str = "82eea315d784e2abf5ac0ac79b7d7493e9118dc98bf0b6cfa88263907ef1a05e";

/// What the check of a program found (`verification().program`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramCheck {
    /// The program checked, hex.
    pub program: String,
    /// Passed: the module sends to it.
    pub ok: bool,
    /// `ok`, `not_a_program`, `wrong_image_id`, `mutable`, or `unreadable`
    /// (LEZ could not be read: checked again on the next call).
    pub code: String,
    /// Why it failed, in words; empty if it passed.
    pub reason: String,
    /// The deployed image id, hex, if there is a header.
    pub image_id: Option<String>,
    /// The image id required, hex.
    pub expected: String,
    /// `shipped` (this module's reviewed build) or `override`
    /// (`expectedImageId`, a devnet's own build).
    pub expected_from: String,
    /// Whether the deployed header is immutable, if there is one.
    pub immutable: Option<bool>,
    /// A mutable program accepted (`allowMutable`, a devnet).
    pub allow_mutable: bool,
}

impl ProgramCheck {
    /// Final: anything but an unreadable LEZ.
    pub fn settled(&self) -> bool {
        self.code != "unreadable"
    }

    /// Whether this check is of `config`'s program, under its settings.
    pub fn is_for(&self, config: &Config) -> bool {
        self.program.eq_ignore_ascii_case(&config.program_id)
            && self.expected.eq_ignore_ascii_case(&expected(config).map(|(e, _)| hex::encode(e)).unwrap_or_default())
            && self.allow_mutable == config.allow_mutable
    }
}

/// The image id `config` requires of the bridge, and where it comes from.
pub fn expected(config: &Config) -> Result<(Hash, &'static str)> {
    if config.expected_image_id.is_empty() {
        Ok((crate::hash(ZXMR_IMAGE_ID)?, "shipped"))
    } else {
        Ok((crate::hash(&config.expected_image_id)?, "override"))
    }
}

/// The loader's state on `program`'s account, if any.
fn loader_state(lez: &impl Lez, program: &AccountId) -> Result<Vec<u8>> {
    let a = lez.account(&hex::encode(program))?;
    let loader = hex::encode(PROGRAM_LOADER);
    let Some(states) = a["actor_states"].as_array() else { return Ok(Vec::new()) };
    let Some(s) = states.iter().find(|s| s["program"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&loader))) else {
        return Ok(Vec::new());
    };
    hex::decode(s["data"].as_str().unwrap_or_default()).map_err(|e| e.to_string())
}

/// Check the bridge program `program` through `lez` against `config`.
pub fn check_program(lez: &impl Lez, program: &AccountId, config: &Config) -> Result<ProgramCheck> {
    let (want, from) = expected(config)?;
    let mut c = ProgramCheck {
        program: hex::encode(program),
        ok: false,
        code: String::new(),
        reason: String::new(),
        image_id: None,
        expected: hex::encode(want),
        expected_from: from.into(),
        immutable: None,
        allow_mutable: config.allow_mutable,
    };
    let data = match loader_state(lez, program) {
        Ok(d) => d,
        Err(e) => {
            c.code = "unreadable".into();
            c.reason = format!("cannot read the program's header from LEZ yet: {e}");
            return Ok(c);
        }
    };
    let (header, verdict) = check_header(&data, &want, config.allow_mutable);
    c.image_id = header.map(|h| hex::encode(h.image_id_bytes()));
    c.immutable = header.map(|h| h.immutable);
    let which = if from == "shipped" { "this module's reviewed build" } else { "the configured expectedImageId" };
    (c.code, c.reason) = match verdict {
        Ok(()) => ("ok".into(), String::new()),
        Err(HeaderMismatch::NotAProgram) => {
            ("not_a_program".into(), format!("no program is deployed at {}", c.program))
        }
        Err(HeaderMismatch::WrongImageId) => (
            "wrong_image_id".into(),
            format!(
                "the zXMR program at {} runs other code: image id {}, not {which}'s {}",
                c.program,
                c.image_id.as_deref().unwrap_or("?"),
                c.expected
            ),
        ),
        Err(HeaderMismatch::Mutable) => (
            "mutable".into(),
            format!("the zXMR program at {} is mutable: its deployer can replace its code", c.program),
        ),
    };
    c.ok = c.code == "ok";
    Ok(c)
}

/// Whether a market reads the attestation `monero_attestation_module`
/// verified (`verification().markets`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketCheck {
    /// The market.
    pub market: u64,
    /// Verified.
    pub ok: bool,
    /// `ok`, `attestation_unverified` (the attestation module has not
    /// verified its attestation, or none), `other_attestation` (the market
    /// names another attestation than the verified one) or `wrong_image_id`
    /// (the market records another image id than the verified one).
    pub code: String,
    /// Why it is not verified, in words; empty if it is.
    pub reason: String,
    /// The attestation the market names, hex.
    pub attestation: String,
    /// The image id the market records for it, hex.
    pub image_id: String,
}

/// Check `market`'s chain source against `verified`, the attestation
/// module's `program_check()` (null if it has none, or could not be asked).
pub fn check_market(market: u64, attestation: &AccountId, image_id: &Hash, verified: &Value) -> MarketCheck {
    let attestation = hex::encode(attestation);
    let image_id = hex::encode(image_id);
    let (code, reason) = if verified["ok"].as_bool() != Some(true) {
        let why = verified["reason"].as_str().filter(|r| !r.is_empty()).unwrap_or("no attestation configured there");
        ("attestation_unverified", format!("monero_attestation_module has not verified an attestation: {why}"))
    } else if !verified["program"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(&attestation)) {
        (
            "other_attestation",
            format!(
                "market {market} reads attestation {attestation}, not {}, the one monero_attestation_module verified",
                verified["program"].as_str().unwrap_or("?")
            ),
        )
    } else if !verified["imageId"].as_str().is_some_and(|i| i.eq_ignore_ascii_case(&image_id)) {
        (
            "wrong_image_id",
            format!(
                "market {market} records image id {image_id} for its attestation, which runs {}",
                verified["imageId"].as_str().unwrap_or("?")
            ),
        )
    } else {
        ("ok", String::new())
    };
    MarketCheck { market, ok: code == "ok", code: code.into(), reason, attestation, image_id }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    struct OneProgram(Option<Vec<u8>>);

    impl Lez for OneProgram {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            Err("no sends".into())
        }
        fn account(&self, _: &str) -> Result<Value> {
            Ok(match &self.0 {
                Some(d) => json!({ "nonce": "0", "actor_states": [
                    { "program": hex::encode(PROGRAM_LOADER), "data": hex::encode(d) },
                ] }),
                None => Value::Null,
            })
        }
    }

    fn header(id: &Hash, immutable: bool) -> Vec<u8> {
        let mut v = vec![0u8];
        v.extend_from_slice(id);
        v.extend_from_slice(&[9; 32]);
        v.push(u8::from(immutable));
        v
    }

    #[test]
    fn the_program_must_be_the_expected_immutable_build() {
        let program = [0x5a; 32];
        let shipped = crate::hash(ZXMR_IMAGE_ID).unwrap();
        let config = Config { program_id: hex::encode(program), ..Config::default() };
        let run = |lez: OneProgram, config: &Config| check_program(&lez, &program, config).unwrap();
        assert!(run(OneProgram(Some(header(&shipped, true))), &config).ok);
        assert_eq!(run(OneProgram(Some(header(&shipped, false))), &config).code, "mutable");
        let devnet = Config { allow_mutable: true, ..config.clone() };
        assert!(run(OneProgram(Some(header(&shipped, false))), &devnet).ok);
        let other = [0x11; 32];
        assert_eq!(run(OneProgram(Some(header(&other, true))), &config).code, "wrong_image_id");
        let own = Config { expected_image_id: hex::encode(other), ..config.clone() };
        let c = run(OneProgram(Some(header(&other, true))), &own);
        assert!(c.ok && c.expected_from == "override" && c.is_for(&own) && !c.is_for(&config));
        assert_eq!(run(OneProgram(None), &config).code, "not_a_program");
    }

    #[test]
    fn a_market_is_verified_against_the_attestation_module() {
        let (att, id) = ([0xa7; 32], [0x3c; 32]);
        let verified = json!({ "program": hex::encode(att), "ok": true, "imageId": hex::encode(id) });
        assert!(check_market(1, &att, &id, &verified).ok);
        assert_eq!(check_market(1, &[0xb0; 32], &id, &verified).code, "other_attestation");
        assert_eq!(check_market(1, &att, &[0; 32], &verified).code, "wrong_image_id");
        let refused = json!({ "program": hex::encode(att), "ok": false, "reason": "mutable" });
        assert_eq!(check_market(1, &att, &id, &refused).code, "attestation_unverified");
        assert_eq!(check_market(1, &att, &id, &Value::Null).code, "attestation_unverified");
    }
}
