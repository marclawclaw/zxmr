//! The answers of `ui/tests/fixtures/headers_calls.json`: what the view's fixture
//! (tests and screenshots, in place of zxmr_module) says to Relay · Headers' calls
//! (`headers_plan`, `headers_rows`, `headers_times`, `headers_push_text`, `headers_answers`), made by this
//! crate's own code. Each entry holds the call's `args` as the view asks them (the JSON
//! texts parsed) and the `answer`; the view finds one by its arguments as canonical JSON.
//! A question a view test asks that is not listed is printed by the view as
//! `headers fixture miss: <call> <key>`: add `{ "args": <key> }` to the call's list, then
//! run `UPDATE_HEADERS_FIXTURE=1 cargo test --no-default-features --test headers_fixture`.
//!
//! Without the variable, the test checks every answer is current.

use std::path::PathBuf;

use serde_json::{json, Map, Value};
use zxmr_module::headers;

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

fn answer(method: &str, args: &[Value]) -> Value {
    let made = match method {
        "headers_plan" => headers::plan(&args[0]),
        "headers_rows" => headers::rows(&args[0]),
        "headers_times" => headers::times(args[0].as_u64().expect("now"), &args[1]),
        "headers_push_text" => headers::push_text(&args[0]),
        "headers_answers" => zxmr_module::answers::view(&args[0]),
        other => panic!("{other} is not a headers call"),
    };
    made.unwrap_or_else(|e| json!({ "error": e }))
}

#[test]
fn the_views_fixture_answers_are_the_modules() {
    let file = path();
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut doc: Map<String, Value> = serde_json::from_str(&text).expect("JSON");
    for method in ["headers_plan", "headers_rows", "headers_times", "headers_push_text", "headers_answers"] {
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
