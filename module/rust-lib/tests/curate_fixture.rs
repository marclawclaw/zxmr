//! The answers of `ui/tests/fixtures/curate_calls.json`: what the view's
//! fixture (tests and screenshots, in place of zxmr_module) says to the
//! curator's calls (and the operator's `operate_view`), made by this crate's own code from the fixture's records
//! (`demo.json`; `overview`'s from `overview_records.json` too). The questions are `curate_requests.json`; each is the
//! call's arguments but its context, as the view asks them (`Z.canonicalJson`
//! of them is the key). A view test that asks something not listed gets an
//! error and a `curate fixture miss:` line naming the question to add.
//!
//! `cargo test --no-default-features --test curate_fixture` checks the
//! answers are current; `UPDATE_CURATE_FIXTURE=1` writes them.

use std::path::PathBuf;

use serde_json::{json, Map, Value};
use zxmr_module::{
    curate::{
        self,
        model::{Env, Records},
    },
    sends::{self, Facts, Recipient, Request},
    spending::FeeState,
};

fn ui_fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/tests/fixtures")
}

fn read(name: &str) -> Value {
    let path = ui_fixtures().join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// JSON with every object's keys sorted and no spaces (`Z.canonicalJson`).
fn canonical(v: &Value) -> String {
    match v {
        Value::Array(a) => format!("[{}]", a.iter().map(canonical).collect::<Vec<_>>().join(",")),
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            format!(
                "{{{}}}",
                keys.iter()
                    .map(|k| format!("{}:{}", Value::String((*k).clone()), canonical(&m[*k])))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        other => other.to_string(),
    }
}

/// The demo's markets with `overview_records.json`'s vaults and requests: the demo's own vaults issued far more
/// than its few deposits minted, which no bridge can, and Overview adds them all up.
fn overview_records(demo: &Value) -> Records {
    let mut records = read("overview_records.json");
    records["market"] = demo["calls"]["records"]["market"].clone();
    Records::from_json(&records).expect("the overview's records")
}

fn answers() -> Value {
    let demo = read("demo.json");
    let records = Records::from_json(&demo["calls"]["records"]).expect("the fixture's records");
    let env = Env::from_json(
        &json!({ "now": demo["now"], "names": demo["extras"]["names"], "meta": demo["extras"]["tokens"],
                 "oracle": demo["calls"]["oracle_status"], "account": demo["personas"]["curate"],
                 "network": demo["calls"]["get_config"]["network"] })
        .to_string(),
    )
    .expect("the fixture's context");
    let asked = read("curate_requests.json");
    let questions = |method: &str| asked[method].as_array().cloned().unwrap_or_default();

    let mut out = Map::new();
    out.insert("curate_meta".into(), curate::meta(env.net()));

    let mut views = Map::new();
    for q in questions("curate_view") {
        let market = q[0].as_u64().expect("a market id");
        let a = curate::view(&records, market, &env).unwrap_or_else(|e| json!({ "$error": e }));
        views.insert(canonical(&q), a);
    }
    out.insert("curate_view".into(), views.into());

    let mut plans = Map::new();
    for q in questions("curate_plan") {
        let (action, market) = (q[0].as_str().expect("an action"), q[1].as_u64().expect("a market id"));
        plans.insert(canonical(&q), curate::plan(&records, action, market, &q[2], &env));
    }
    out.insert("curate_plan".into(), plans.into());

    let mut wizards = Map::new();
    for q in questions("curate_wizard") {
        let a = curate::wizard(&q[0], &env, &records).unwrap_or_else(|e| json!({ "$error": e }));
        wizards.insert(canonical(&q), a);
    }
    out.insert("curate_wizard".into(), wizards.into());

    // The text of an id (address_of): Settings' attestation, as typed or as stored.
    let mut addresses = Map::new();
    for q in questions("address_of") {
        addresses.insert(canonical(&q), zxmr_module::address::answer(q[0].as_str().expect("a text")));
    }
    out.insert("address_of".into(), addresses.into());

    // The Operate pages' question (operate_view): the request names the account.
    let mut operates = Map::new();
    for q in questions("operate_view") {
        let a = zxmr_module::operate::view(&records, &q[0], &env).unwrap_or_else(|e| json!({ "$error": e }));
        operates.insert(canonical(&q), a);
    }
    out.insert("operate_view".into(), operates.into());

    // The holder's side (use_view): the liquidated vaults it may redeem from.
    let mut uses = Map::new();
    for q in questions("use_view") {
        uses.insert(canonical(&q), json!({ "liquidations": zxmr_module::exits::liquidations(&records, &env) }));
    }
    out.insert("use_view".into(), uses.into());

    // A send (send_plan), from the demo's token balance: the entry's second part is what LEZ says of the recipient and
    // of the sender's LGO, and no part of the key.
    let mut sends = Map::new();
    for q in questions("send_plan") {
        let (request, lez) = (&q[0], &q[1]);
        let r = Request::parse(&request.to_string()).expect("a request");
        let token = &demo["calls"]["token"][r.market.to_string()];
        let account = zxmr_module::account_id(token["holder"].as_str().expect("a holder")).expect("an account");
        let facts = Facts {
            from: Some((account, token["balance"].as_str().expect("a balance").parse().expect("piconero"))),
            lgo: Some(lez["lgo"].as_u64().map_or(1_000_000_000_000, u128::from)),
            fees: Some(FeeState { exec: 8, stor: 8 }),
            to: zxmr_module::address::parse(&r.to).ok().map(|account| Recipient {
                account,
                has_holding: lez["hasHolding"].as_bool().unwrap_or(true),
                misuse: None,
                unseen: lez["unseen"].as_bool().unwrap_or(false),
            }),
        };
        sends.insert(canonical(&json!([request])), serde_json::to_value(sends::plan(&r, &facts)).expect("JSON"));
    }
    out.insert("send_plan".into(), sends.into());

    // The Overview page (overview): it takes no argument but its context.
    let bridge = overview_records(&demo);
    let mut overviews = Map::new();
    for q in questions("overview") {
        overviews.insert(canonical(&q), zxmr_module::overview::view(&bridge, &env));
    }
    out.insert("overview".into(), overviews.into());
    Value::Object(out)
}

#[test]
fn the_views_fixture_answers_are_the_modules() {
    // The fixture's times are UTC's, whatever the zone of the machine that writes or checks it.
    zxmr_module::timefmt::apply("UTC");
    let path = ui_fixtures().join("curate_calls.json");
    let now = serde_json::to_string_pretty(&answers()).expect("JSON") + "\n";
    if std::env::var_os("UPDATE_CURATE_FIXTURE").is_some() {
        std::fs::write(&path, now).expect("write the fixture");
        return;
    }
    let had = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        had == now,
        "{} is out of date: run `UPDATE_CURATE_FIXTURE=1 cargo test --no-default-features --test curate_fixture` and commit it",
        path.display()
    );
}
