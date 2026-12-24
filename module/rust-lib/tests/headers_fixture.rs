//! The answers of `ui/tests/fixtures/headers_calls.json`: what the view's fixture
//! (tests and screenshots, in place of zxmr_module) says to Relay · Headers' calls
//! (`headers_view`, `headers_times`, `headers_push_text`, `headers_answers`), made by this
//! crate's own code. Each entry holds the call's `args` as the view asks them (the JSON
//! texts parsed) and the `answer`; the view finds one by its arguments as canonical JSON.
//! A question a view test asks that is not listed is printed by the view as
//! `headers fixture miss: <call> <key>`: add `{ "args": <key> }` to the call's list, then
//! run `UPDATE_HEADERS_FIXTURE=1 cargo test --no-default-features --test headers_fixture`.
//!
//! Without the variable, the test checks every answer is current.

use std::path::PathBuf;

use std::sync::Mutex;

use serde_json::{json, Map, Value};
use zxmr_module::{
    headers,
    headers_store::{Source, Store},
};

fn path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/tests/fixtures/headers_calls.json")
}

/// Every object's keys in order, whether or not the crate keeps insertion order (a build's
/// features decide): the file reads the same from any `cargo test`.
fn sorted(v: &Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            Value::Object(keys.into_iter().map(|k| (k.clone(), sorted(&m[k]))).collect())
        }
        other => other.clone(),
    }
}

/// What the fixture's node and attestation hold (`ui/tests/fixtures/demo.json`), as the view's
/// fixture chain `scenario` says it: "" the chain as it is; "ahead" Monero ten blocks ahead of
/// the newest header; "short" a chain of nine blocks; "future-times" blocks mined after the
/// clock (regtest allows it); "lez-failed" an attestation that does not answer; "different" a
/// final block on LEZ that is not Monero's; "finalizing" every claim's challenge window over a minute ago,
/// and the attestation holds no final block for it.
struct Demo {
    node_height: u64,
    tip: u64,
    monero: Vec<Value>,
    lez: Vec<Value>,
    lez_error: Option<&'static str>,
}

impl Demo {
    fn new(env: &Value) -> Self {
        let text = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/tests/fixtures/demo.json"),
        )
        .expect("demo.json");
        let demo: Value = serde_json::from_str(&text).expect("JSON");
        let node = &demo["modules"]["monero_node_module"];
        let mut monero = node["raw_json_rpc"]["headers"].as_array().expect("headers").clone();
        let mut node_height = node["get_info"]["height"].as_u64().expect("height");
        // A FraudProof attestation holds pending headers; a test one none.
        let lez = if env["fraud"].as_bool().unwrap_or(false) {
            demo["fraudProof"]["headers"].clone()
        } else {
            demo["modules"]["monero_attestation_module"]["headers"].clone()
        };
        let mut lez = lez.as_array().expect("headers").clone();
        let mut lez_error = None;
        match env["scenario"].as_str().unwrap_or("") {
            "" => {}
            "ahead" => node_height += 10,
            "short" => node_height = 9,
            "future-times" => {
                let at = env["now"].as_u64().unwrap_or(0) / 1000 + 240;
                for h in &mut monero {
                    h["timestamp"] = json!(at);
                }
            }
            "lez-failed" => lez_error = Some("lez_core: timeout"),
            "busy" => lez_error = Some("busy: sending headers"),
            "different" => {
                // The attestation holds another final block at 3,412,082.
                for e in &mut lez {
                    if e["height"] == 3_412_082 {
                        e["block"]["hash"] = json!("ab".repeat(32));
                    }
                }
            }
            "finalizing" => {
                // Every window that runs ended a minute before the view's clock; nothing was finalized.
                let ended = env["now"].as_u64().expect("now") - 60_000;
                for e in &mut lez {
                    for c in e["claims"].as_array_mut().expect("claims") {
                        if !c["windowEndsAt"].is_null() {
                            c["windowEndsAt"] = json!(ended);
                        }
                    }
                }
            }
            other => panic!("headers fixture scenario {other}: not one the test knows"),
        }
        Demo { node_height, tip: env["tip"]["height"].as_u64().expect("the view's tip"), monero, lez, lez_error }
    }
}

fn in_range(list: &[Value], from: u64, to: u64) -> Vec<Value> {
    list.iter().filter(|h| (from..=to).contains(&h["height"].as_u64().unwrap_or(0))).cloned().collect()
}

impl Source for Demo {
    fn scope(&self) -> Result<String, String> {
        Ok("regtest|813a".into())
    }
    fn node_height(&self) -> Result<u64, String> {
        Ok(self.node_height)
    }
    fn tip(&self) -> Result<u64, String> {
        Ok(self.tip)
    }
    fn monero(&self, from: u64, to: u64) -> Result<Vec<Value>, String> {
        Ok(in_range(&self.monero, from, to.min(self.node_height - 1)))
    }
    fn lez(&self, from: u64, to: u64) -> Result<Vec<Value>, String> {
        self.lez_error.map_or_else(|| Ok(in_range(&self.lez, from, to)), |e| Err(e.to_owned()))
    }
}

/// The view's answer once the worker has read everything it would: what the page settles on.
fn view(env: &Value) -> Result<Value, String> {
    let now = env["now"].as_u64().expect("now");
    let source = Demo::new(env);
    let store = Mutex::new(Store::new());
    store.lock().expect("lock").view(env, now)?;
    while Store::step(&store, &source, now) {}
    let mut v = store.lock().expect("lock").view(env, now)?;
    // How many reads it took is the worker's business, not the page's.
    v.as_object_mut().expect("object").remove("reads");
    Ok(v)
}

fn answer(method: &str, args: &[Value]) -> Value {
    let made = match method {
        "headers_view" => view(&args[0]),
        "headers_times" => headers::times(args[0].as_u64().expect("now"), &args[1]),
        "headers_push_text" => headers::push_text(&args[0]),
        "headers_answers" => zxmr_module::answers::view(&args[0]),
        other => panic!("{other} is not a headers call"),
    };
    made.unwrap_or_else(|e| json!({ "error": e }))
}

#[test]
fn the_views_fixture_answers_are_the_modules() {
    // The fixture's times are UTC's, whatever the zone of the machine that writes or checks it.
    zxmr_module::timefmt::apply("UTC");
    let file = path();
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut doc: Map<String, Value> = serde_json::from_str(&text).expect("JSON");
    for method in ["headers_view", "headers_times", "headers_push_text", "headers_answers"] {
        let entries =
            doc.entry(method).or_insert_with(|| json!([])).as_array_mut().unwrap_or_else(|| panic!("{method}: a list"));
        for entry in entries.iter_mut() {
            let args = entry["args"].as_array().expect("args").clone();
            entry["answer"] = answer(method, &args);
        }
    }
    let now = serde_json::to_string_pretty(&sorted(&Value::Object(doc))).expect("JSON") + "\n";
    if std::env::var_os("UPDATE_HEADERS_FIXTURE").is_some() {
        std::fs::write(&file, now).expect("write the fixture");
        return;
    }
    assert!(
        text == now,
        "{} is out of date: run `UPDATE_HEADERS_FIXTURE=1 cargo test --no-default-features --test headers_fixture` and commit it",
        file.display()
    );
}
