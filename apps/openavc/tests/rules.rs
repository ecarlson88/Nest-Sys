//! OpenAVC's comparison rules, over its own cases (tests/data).

use openavc::rules::{away, block_holds, compare, pick_key, State};
use serde_json::{json, Value};

fn cases() -> Value {
    serde_json::from_str(include_str!("data/condition_parity_cases.json")).unwrap()
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().unwrap()
}

#[test]
fn follows_openavcs_condition_cases() {
    let all = cases();
    for c in list(&all, "cases") {
        let expected = c.get("surface").unwrap_or(&c["expected"]).as_bool().unwrap_or(false);
        let got = compare(c["op"].as_str().unwrap_or(""), c.get("actual"), &c["target"]);
        assert_eq!(got, expected, "{}", c["name"]);
    }
}

#[test]
fn picks_a_key_as_openavc_does() {
    let all = cases();
    for c in list(&all, "keys") {
        let keys: Vec<&str> = list(c, "keys").iter().filter_map(Value::as_str).collect();
        assert_eq!(pick_key(&keys, c.get("reading")), c["expected"].as_str(), "{}", c["name"]);
    }
}

#[test]
fn judges_a_block_as_openavc_does() {
    let all = cases();
    for c in list(&all, "blocks") {
        let state: State = c["state"].as_object().unwrap().clone().into_iter().collect();
        let expected = c.get("surface").unwrap_or(&c["expected"]).as_bool().unwrap_or(false);
        assert_eq!(block_holds(&c["block"], &state), expected, "{}", c["name"]);
    }
}

#[test]
fn compares_with_the_value_of_a_named_key() {
    let block = json!({"key": "var.a", "value": "$var.b"});
    let state = |a: Value, b: Value| State::from([("var.a".into(), a), ("var.b".into(), b)]);
    assert!(block_holds(&block, &state(json!("x"), json!("X"))));
    assert!(!block_holds(&block, &state(json!("x"), json!("y"))));
    assert!(!block_holds(&block, &state(json!("x"), Value::Null)));
}

#[test]
fn knows_a_device_that_is_away() {
    let state = |word: &str| State::from([("device.amp.presence".into(), json!(word))]);
    assert!(!away("device.amp.level", &state("online"), &[]));
    assert!(away("device.amp.level", &state("offline"), &[]));
    assert!(away("device.amp.output.1.level", &state("paused"), &[]));
    assert!(away("device.amp.level", &state("asleep"), &[]));
    assert!(!away("device.amp.level", &state("asleep"), &["amp".into()]));
    assert!(!away("device.amp.connected", &state("offline"), &[]));
    assert!(!away("device.amp.output.1.online", &state("offline"), &[]));
    assert!(!away("device.amp.level", &State::new(), &[]));
    assert!(!away("var.level", &state("offline"), &[]));
}
