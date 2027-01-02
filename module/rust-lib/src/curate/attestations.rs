//! The attestations the Open a market wizard offers, found on chain.
//!
//! A market names its attestation for life (`ChainSource`), and the program takes any attestation
//! per market. The attestation `monero_attestation_module` is set to is a different thing: the one
//! this node's relayer pushes headers to and watches. So the wizard lists what exists: the
//! attestation named by each market the bridge holds, and the one this node relays for. Each is
//! known by its LEZ address (base58, [`crate::address`]), its image id (hex), whether it is the
//! reviewed build and, if it is, that this node relays for it. Nothing is chosen for the person
//! unless exactly one is known.
//!
//! The draft's `att` is `{ pick, other, program, image, network }`: `pick` the key of the known
//! attestation chosen, `other` the person asked to paste one (`program` as typed, base58 or 64
//! hex digits, its `image` id and its Monero address-format `network`).

use serde_json::{json, Value};

use super::fmt;
use super::model::{Records, SourceHint};
use crate::address;

/// What this node's attestation module is set to (`relayed` of the wizard's request).
#[derive(Clone, Debug)]
pub struct Relayed {
    /// Its program (hex).
    pub program: String,
    /// Its image id as the program check read it (hex); empty before the check.
    pub image: String,
    /// The Monero network it reads; empty before it is read.
    pub network: String,
    /// `program_check`'s answer, if read.
    pub check: Option<Check>,
    /// What it lets a market's parameters be, if read.
    pub source: Option<SourceHint>,
}

/// The attestation module's check of its program (`attestation().programCheck`).
#[derive(Clone, Debug, Default)]
pub struct Check {
    pub ok: bool,
    pub code: String,
    pub reason: String,
    /// The image id found deployed (hex), if any.
    pub image_id: String,
    /// The image id required (hex).
    pub expected: String,
    /// `shipped` (the reviewed build) or `override` (a devnet's own).
    pub expected_from: String,
    pub immutable: Option<bool>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

impl Relayed {
    /// From the request's `relayed`: `null` (the node relays for none) or
    /// `{ program, image, network, check, source }`.
    pub fn from_json(v: &Value) -> Option<Relayed> {
        let program = fmt::hex(v["program"].as_str()?);
        if !fmt::is_account(&program) {
            return None;
        }
        let check = v["check"].is_object().then(|| {
            let c = &v["check"];
            Check {
                ok: c["ok"] == Value::Bool(true),
                code: text(&c["code"]),
                reason: text(&c["reason"]),
                image_id: fmt::hex(&text(&c["imageId"])),
                expected: fmt::hex(&text(&c["expected"])),
                expected_from: text(&c["expectedFrom"]),
                immutable: c["immutable"].as_bool(),
            }
        });
        let image = Some(fmt::hex(&text(&v["image"])))
            .filter(|i| !i.is_empty())
            .or_else(|| check.as_ref().map(|c| c.image_id.clone()).filter(|i| !i.is_empty()))
            .unwrap_or_default();
        Some(Relayed {
            program,
            image,
            network: text(&v["network"]),
            check,
            source: serde_json::from_value(v["source"].clone()).ok(),
        })
    }
}

/// How an attestation's build stands (`Known::build`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// This node read the program on chain: the reviewed build, immutable.
    Reviewed,
    /// Its image id is the reviewed build's, as its deployer published it: nothing here read the program.
    Published,
    /// This node read it on chain: a build of the network's own (a devnet), or one that can still change.
    Own,
    /// Not the reviewed build: another image id, or the one recorded is not the one deployed.
    Other,
    /// This node tried to check it and could not verify it.
    Unverified,
    /// Nothing here says which build it is.
    Unchecked,
}

impl Build {
    fn name(self) -> &'static str {
        match self {
            Build::Reviewed => "reviewed",
            Build::Published => "published",
            Build::Own => "own",
            Build::Other => "other",
            Build::Unverified => "unverified",
            Build::Unchecked => "unchecked",
        }
    }
}

/// An attestation that exists: named by a market, or relayed for by this node.
#[derive(Clone, Debug)]
pub struct Known {
    /// What the draft's `pick` names it by: its program and image id.
    pub key: String,
    /// Its program (hex).
    pub program: String,
    /// Its image id (hex).
    pub image: String,
    /// The Monero network it reads (`Mainnet`, ...); empty when not known.
    pub network: String,
    /// This node's attestation module relays for it.
    pub relayed: bool,
    /// The markets that name it.
    pub markets: Vec<u64>,
    pub build: Build,
    pub build_text: String,
}

/// "1", "1 and 4", "1, 5 and 8".
pub(crate) fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn key_of(program: &str, image: &str) -> String {
    format!("{program}:{image}")
}

/// The attestations that exist, the one this node relays for first, then those the markets name
/// in the order of the first market that does. The same program with the same image id is
/// listed once; the same program under another image id is another entry (a market records
/// the image id its curator published, and that is what the entry would record).
pub fn known(records: &Records, relayed: Option<&Relayed>) -> Vec<Known> {
    let mut out: Vec<Known> = vec![];
    let blank = || Known {
        key: String::new(),
        program: String::new(),
        image: String::new(),
        network: String::new(),
        relayed: false,
        markets: vec![],
        build: Build::Unchecked,
        build_text: String::new(),
    };
    if let Some(r) = relayed {
        out.push(Known {
            program: r.program.clone(),
            image: r.image.clone(),
            network: r.network.clone(),
            relayed: true,
            ..blank()
        });
    }
    for m in &records.markets {
        let (program, image) = (fmt::hex(&m.source.program), fmt::hex(&m.source.image_id));
        if !fmt::is_account(&program) {
            continue;
        }
        match out
            .iter_mut()
            .find(|k| k.program == program && (k.image == image || k.image.is_empty() || image.is_empty()))
        {
            Some(k) => {
                if k.image.is_empty() {
                    k.image = image;
                }
                if k.network.is_empty() {
                    k.network = m.source.network.clone();
                }
                k.markets.push(m.id);
            }
            None => {
                out.push(Known { program, image, network: m.source.network.clone(), markets: vec![m.id], ..blank() })
            }
        }
    }
    for k in &mut out {
        k.key = key_of(&k.program, &k.image);
        (k.build, k.build_text) = assess(k, relayed);
    }
    out
}

/// Which build `k` is, in words: from this node's check of the program it relays for, and, for any
/// other, from its image id against the reviewed build's.
fn assess(k: &Known, relayed: Option<&Relayed>) -> (Build, String) {
    let Some(r) = relayed else {
        return (
            Build::Unchecked,
            "Not checked: this node relays for no attestation, so nothing here says which build it is.".into(),
        );
    };
    if k.program == r.program {
        let Some(c) = &r.check else {
            return (Build::Unchecked, "Not checked yet: your node has not read the program.".into());
        };
        if !c.ok {
            let why =
                [c.reason.as_str(), c.code.as_str()].into_iter().find(|s| !s.is_empty()).unwrap_or("it did not pass");
            return (Build::Unverified, format!("Not verified: {why}"));
        }
        if !c.image_id.is_empty() && !k.image.is_empty() && c.image_id != k.image {
            return (
                Build::Other,
                "The image id recorded for it is not the one deployed on chain: do not trust it for a market.".into(),
            );
        }
        return match (c.expected_from.as_str(), c.immutable) {
            ("shipped", Some(true)) => (Build::Reviewed, "The reviewed build, verified on chain, immutable.".into()),
            ("override", _) => {
                (Build::Own, "This network's own build, not the reviewed one: verified on chain.".into())
            }
            _ => (
                Build::Own,
                "Verified on chain, but the program can still be changed: accepted for a test network.".into(),
            ),
        };
    }
    // Another program: only its image id, as published, can be told from the reviewed build's.
    match r.check.as_ref().filter(|c| c.ok && c.expected_from == "shipped" && !c.expected.is_empty()) {
        Some(c) if c.expected == k.image => (
            Build::Published,
            "Its image id is the reviewed build's, as its deployer published it: your node did not read this program, so check it yourself.".into(),
        ),
        Some(_) => (Build::Other, "Its image id is not the reviewed build's.".into()),
        None => (Build::Unchecked, "Not checked: your node reads another attestation, so nothing here says which build it is.".into()),
    }
}

/// How the section shows itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Only the fields to paste an attestation into: none is known, or the person chose another.
    Paste,
    /// One is known and shown as the choice.
    One,
    /// Several are known, and the person picks.
    Pick,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Paste => "paste",
            Mode::One => "one",
            Mode::Pick => "pick",
        }
    }
}

/// The draft's `att`.
#[derive(Clone, Debug, Default)]
pub struct Att {
    pub pick: String,
    pub other: bool,
    pub program: String,
    pub image: String,
    pub network: String,
}

impl Att {
    pub fn from_json(v: &Value) -> Att {
        Att {
            pick: text(&v["pick"]),
            other: v["other"] == Value::Bool(true),
            program: text(&v["program"]),
            image: text(&v["image"]),
            network: text(&v["network"]),
        }
    }
}

/// The attestation the draft names, as the form takes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Effective {
    /// Its program as hex, or what was typed if that is not an address.
    pub program: String,
    pub image: String,
    pub network: String,
    /// This node relays for it.
    pub relayed: bool,
}

/// What the wizard shows of the attestation section, and the attestation it comes to.
#[derive(Clone, Debug)]
pub struct Section {
    pub mode: Mode,
    pub known: Vec<Known>,
    /// The key of the attestation chosen, or "".
    pub selected: String,
    /// `None` until one is chosen (or typed).
    pub effective: Option<Effective>,
}

/// Which attestation `att` chooses among `known`, and how the section shows itself.
pub fn resolve(att: &Att, known: Vec<Known>, relayed: Option<&Relayed>) -> Section {
    let mode = if att.other || known.is_empty() {
        Mode::Paste
    } else if known.len() == 1 {
        Mode::One
    } else {
        Mode::Pick
    };
    let chosen = match mode {
        Mode::Paste => None,
        Mode::One => known.first(),
        Mode::Pick => known.iter().find(|k| k.key == att.pick),
    };
    let effective = match (mode, chosen) {
        (_, Some(k)) => Some(Effective {
            program: k.program.clone(),
            image: k.image.clone(),
            network: k.network.clone(),
            relayed: k.relayed,
        }),
        (Mode::Paste, None) => {
            let program = address::hex_of(&att.program).unwrap_or_else(|_| att.program.clone());
            let relayed = relayed.is_some_and(|r| r.program == program);
            Some(Effective { program, image: att.image.clone(), network: att.network.clone(), relayed })
        }
        (_, None) => None,
    };
    let selected = chosen.map(|k| k.key.clone()).unwrap_or_default();
    Section { mode, known, selected, effective }
}

impl Known {
    fn to_json(&self) -> Value {
        let address = address::of_hex(&self.program).unwrap_or_default();
        let used = match self.markets.as_slice() {
            [] => String::new(),
            [one] => format!("Named by market {one}."),
            many => {
                let ids: Vec<String> = many.iter().map(u64::to_string).collect();
                format!("Named by markets {}.", join_and(&ids))
            }
        };
        json!({
            "key": self.key,
            "program": self.program,
            "address": address,
            "short": address::short(&address),
            "image": self.image,
            "imageShort": if self.image.is_empty() { "unknown".to_owned() } else { fmt::short(&self.image, 6) },
            "network": self.network,
            "relayed": self.relayed,
            "relayedText": if self.relayed { "Your node relays for this one." } else { "" },
            "markets": self.markets,
            "usedBy": used,
            "build": self.build.name(),
            "buildText": self.build_text,
        })
    }
}

impl Section {
    /// `{ mode, known, selected, effective, back, pasted }` (the answer's `attestations`): `back` is
    /// whether there is a known one to go back to from the paste fields; `pasted` what the typed
    /// program comes to as an address, "" when it is none.
    pub fn to_json(&self, att: &Att) -> Value {
        let pasted = match self.mode {
            Mode::Paste => address::parse(&att.program).map(|id| address::encode(&id)).unwrap_or_default(),
            _ => String::new(),
        };
        json!({
            "mode": self.mode.name(),
            "known": self.known.iter().map(Known::to_json).collect::<Vec<_>>(),
            "selected": self.selected,
            "back": !self.known.is_empty(),
            "pasted": pasted,
            "effective": self.effective.as_ref().map(|e| {
                let address = address::of_hex(&e.program).unwrap_or_default();
                json!({ "program": e.program, "address": address, "short": address::short(&address),
                        "image": e.image, "network": e.network, "relayed": e.relayed })
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const A: &str = "813a89a296973e35545cfa74fe3efd172a7d19443c97c625d699e9737229b0a2";
    const B: &str = "b29814cf5792e684cd75d6a7fce7a67a11887e312f87ca2ac2496d81f365ff72";

    fn hex_of(byte: u8) -> String {
        hex::encode([byte; 32])
    }

    fn market(id: u64, program: &str, image: &str) -> Value {
        json!({ "id": id, "curator": hex_of(1), "stake_index": 0, "stake": "1",
                "source": { "program": program, "image_id": image, "network": "Mainnet", "max_fork_depth": 60,
                            "retention": 20000, "block_time": 120000 },
                "params": params(), "collaterals": [] })
    }

    fn params() -> Value {
        let f: Value = serde_json::from_str(include_str!("../../../../ui/tests/fixtures/demo.json")).unwrap();
        f["calls"]["records"]["market"][0]["params"].clone()
    }

    fn records(markets: Vec<Value>) -> Records {
        Records::from_json(&json!({ "market": markets })).unwrap()
    }

    fn relayed(program: &str, image: &str, check: Value) -> Relayed {
        Relayed::from_json(
            &json!({ "program": program, "image": image, "network": "Mainnet", "check": check, "source": null }),
        )
        .unwrap()
    }

    fn reviewed_check(program: &str, image: &str) -> Value {
        json!({ "program": program, "ok": true, "code": "ok", "reason": "", "imageId": image, "expected": image,
                "expectedFrom": "shipped", "immutable": true, "allowMutable": false })
    }

    #[test]
    fn nothing_exists_before_a_market_or_a_relayed_attestation() {
        assert!(known(&records(vec![]), None).is_empty());
        let s = resolve(&Att::default(), vec![], None);
        assert_eq!(s.mode, Mode::Paste);
        assert_eq!(s.selected, "");
    }

    #[test]
    fn markets_naming_the_same_attestation_list_it_once() {
        let rec = records(vec![market(1, A, B), market(5, A, B), market(6, &hex_of(7), &hex_of(8)), market(8, A, B)]);
        let k = known(&rec, None);
        assert_eq!(k.len(), 2);
        assert_eq!((k[0].program.as_str(), k[0].markets.clone()), (A, vec![1, 5, 8]));
        assert_eq!(k[1].markets, vec![6]);
        assert!(!k[0].relayed);
        assert_eq!(k[0].key, format!("{A}:{B}"));
    }

    #[test]
    fn the_relayed_attestation_is_listed_first_and_joined_with_the_market_that_names_it() {
        let rec = records(vec![market(2, &hex_of(7), &hex_of(8)), market(3, A, B)]);
        let r = relayed(A, B, reviewed_check(A, B));
        let k = known(&rec, Some(&r));
        assert_eq!(k.len(), 2);
        assert_eq!(k[0].program, A);
        assert!(k[0].relayed);
        assert_eq!(k[0].markets, vec![3]);
        assert!(!k[1].relayed);
    }

    #[test]
    fn a_relayed_attestation_not_named_by_a_market_is_known_alone() {
        let r = relayed(A, B, reviewed_check(A, B));
        let k = known(&records(vec![]), Some(&r));
        assert_eq!(k.len(), 1);
        assert!(k[0].relayed && k[0].markets.is_empty());
        let j =
            Section { mode: Mode::One, known: k, selected: String::new(), effective: None }.to_json(&Att::default());
        assert_eq!(j["known"][0]["relayedText"], "Your node relays for this one.");
        assert_eq!(j["known"][0]["usedBy"], "");
    }

    #[test]
    fn an_image_id_not_yet_read_is_filled_from_the_market_that_names_the_program() {
        let r = Relayed::from_json(&json!({ "program": A, "image": "", "network": "", "check": null })).unwrap();
        let k = known(&records(vec![market(1, A, B)]), Some(&r));
        assert_eq!(k.len(), 1);
        assert_eq!((k[0].image.as_str(), k[0].network.as_str()), (B, "Mainnet"));
    }

    #[test]
    fn the_same_program_under_another_image_id_is_another_entry() {
        let r = relayed(A, B, reviewed_check(A, B));
        let k = known(&records(vec![market(1, A, &hex_of(9))]), Some(&r));
        assert_eq!(k.len(), 2);
        assert_eq!(k[1].build, Build::Other);
        assert!(k[1].build_text.contains("not the one deployed"));
    }

    #[test]
    fn exactly_one_known_is_the_choice_with_nothing_picked() {
        let k = known(&records(vec![market(1, A, B), market(2, A, B)]), None);
        let s = resolve(&Att::default(), k, None);
        assert_eq!(s.mode, Mode::One);
        assert_eq!(s.selected, format!("{A}:{B}"));
        let e = s.effective.unwrap();
        assert_eq!((e.program.as_str(), e.image.as_str(), e.network.as_str()), (A, B, "Mainnet"));
    }

    #[test]
    fn with_several_known_nothing_is_chosen_until_the_person_picks() {
        let rec = records(vec![market(1, A, B), market(2, &hex_of(7), &hex_of(8))]);
        let s = resolve(&Att::default(), known(&rec, None), None);
        assert_eq!(s.mode, Mode::Pick);
        assert_eq!(s.selected, "");
        assert!(s.effective.is_none());
        // A pick that names nothing known (the list changed) is nothing.
        let stale = Att { pick: "nope".into(), ..Att::default() };
        assert!(resolve(&stale, known(&rec, None), None).effective.is_none());
        let pick = Att { pick: format!("{}:{}", hex_of(7), hex_of(8)), ..Att::default() };
        let s = resolve(&pick, known(&rec, None), None);
        assert_eq!(s.selected, pick.pick);
        assert_eq!(s.effective.unwrap().program, hex_of(7));
    }

    #[test]
    fn pasting_takes_base58_or_hex_and_shows_base58() {
        let rec = records(vec![market(1, A, B)]);
        let id: [u8; 32] = hex::decode(A).unwrap().try_into().unwrap();
        let b58 = address::encode(&id);
        for typed in [b58.clone(), A.to_owned(), format!("0x{}", A.to_uppercase())] {
            let att = Att { other: true, program: typed, image: B.into(), network: "Mainnet".into(), ..Att::default() };
            let s = resolve(&att, known(&rec, None), None);
            assert_eq!(s.mode, Mode::Paste);
            assert_eq!(s.effective.as_ref().unwrap().program, A);
            let j = s.to_json(&att);
            assert_eq!(j["pasted"], b58);
            assert_eq!(j["back"], true);
            assert_eq!(j["effective"]["address"], b58);
        }
        // What is not an address stays as typed, for the field to say so.
        let att = Att { other: true, program: "zz".into(), ..Att::default() };
        let s = resolve(&att, vec![], None);
        assert_eq!(s.effective.as_ref().unwrap().program, "zz");
        assert_eq!(s.to_json(&att)["pasted"], "");
        assert_eq!(s.to_json(&att)["back"], false);
    }

    #[test]
    fn a_pasted_address_of_the_relayed_attestation_is_the_relayed_one() {
        let r = relayed(A, B, reviewed_check(A, B));
        let att = Att { other: true, program: A.into(), image: B.into(), network: "Mainnet".into(), ..Att::default() };
        assert!(resolve(&att, known(&records(vec![]), Some(&r)), Some(&r)).effective.unwrap().relayed);
    }

    #[test]
    fn the_build_is_the_reviewed_one_only_when_this_node_read_it_on_chain() {
        let r = relayed(A, B, reviewed_check(A, B));
        let other = hex_of(7);
        let rec = records(vec![market(1, A, B), market(2, &other, B), market(3, &hex_of(9), &hex_of(8))]);
        let k = known(&rec, Some(&r));
        assert_eq!(k[0].build, Build::Reviewed);
        // Another program with the reviewed image id: only as published.
        assert_eq!(k[1].build, Build::Published);
        assert!(k[1].build_text.contains("check it yourself"));
        assert_eq!(k[2].build, Build::Other);
        // A check that failed, a devnet's own build, a mutable program, none read, no relay.
        let bad = json!({ "ok": false, "code": "wrong_image_id", "reason": "runs other code", "imageId": B, "expected": B,
                          "expectedFrom": "shipped", "immutable": true });
        let r = relayed(A, B, bad);
        let k = known(&rec, Some(&r));
        assert_eq!(k[0].build, Build::Unverified);
        assert_eq!(k[0].build_text, "Not verified: runs other code");
        assert_eq!(k[1].build, Build::Unchecked);
        let own = json!({ "ok": true, "code": "ok", "imageId": B, "expected": B, "expectedFrom": "override", "immutable": true });
        assert_eq!(known(&rec, Some(&relayed(A, B, own)))[0].build, Build::Own);
        let mutable = json!({ "ok": true, "code": "ok", "imageId": B, "expected": B, "expectedFrom": "shipped", "immutable": false });
        assert_eq!(known(&rec, Some(&relayed(A, B, mutable)))[0].build, Build::Own);
        assert_eq!(known(&rec, Some(&relayed(A, B, Value::Null)))[0].build, Build::Unchecked);
        assert_eq!(known(&rec, None)[0].build, Build::Unchecked);
    }

    #[test]
    fn the_json_names_each_attestation_by_its_address_and_image_id() {
        let r = relayed(A, B, reviewed_check(A, B));
        let rec = records(vec![market(1, A, B), market(4, A, B)]);
        let s = resolve(&Att::default(), known(&rec, Some(&r)), Some(&r));
        let j = s.to_json(&Att::default());
        let k = &j["known"][0];
        let id: [u8; 32] = hex::decode(A).unwrap().try_into().unwrap();
        assert_eq!(k["address"], address::encode(&id));
        assert_eq!(k["short"].as_str().unwrap().chars().count(), 11);
        assert_eq!(k["image"], B);
        assert_eq!(k["imageShort"], "b29814…65ff72");
        assert_eq!(k["build"], "reviewed");
        assert_eq!(k["usedBy"], "Named by markets 1 and 4.");
        assert_eq!(j["mode"], "one");
        assert_eq!(j["selected"], k["key"]);
    }
}
