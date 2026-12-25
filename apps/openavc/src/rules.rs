//! OpenAVC's own rules for reading its state: when two values are equal,
//! which of a map's keys a reading picks, whether a condition holds, and
//! whether the device behind a key can be believed. They follow the web
//! panel's (`compare.js`, `readings.js` and `availability.js` in OpenAVC's
//! `openavc/web/panel/modules`), and tests/rules.rs runs OpenAVC's cases.
//!
//! A reading that has not arrived (no key, or null) equals nothing, and
//! differs from everything.

use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;

pub type State = HashMap<String, Value>;

/// The `device.<id>.<name>` keys OpenAVC writes itself: true while the
/// device is away (`device_keys.gen.js`).
const DEVICE_KEYS: [&str; 18] = [
    "asleep",
    "connected",
    "driver_not_loaded",
    "enabled",
    "name",
    "offline_detail",
    "offline_reason",
    "orphan_reason",
    "orphaned",
    "paused",
    "paused_for",
    "presence",
    "reconnect_attempt",
    "reconnect_failed",
    "restart_seconds",
    "restarting",
    "wake_command",
    "web_ui_url",
];
/// The same for `device.<id>.<type>.<local>.<name>`.
const CHILD_KEYS: [&str; 4] = ["label", "offline_detail", "offline_reason", "online"];

fn arrived(v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| !v.is_null())
}

/// A number, or text that spells one; never a boolean, `0x10`, `inf` or a blank.
pub fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let s = s.trim();
            let spelled = s.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b));
            spelled.then(|| s.parse::<f64>().ok()).flatten()
        }
        _ => None,
    }
    .filter(|n| n.is_finite())
}

/// A value as words. Numbers are written as JavaScript writes them: a whole
/// one without its point, a very small or large one with an exponent.
pub fn words(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f != 0.0 && f.abs() < 1e-6 => format!("{f:e}"),
            Some(f) if f.abs() >= 1e21 => format!("{f:e}").replace('e', "e+"),
            Some(f) if n.is_f64() => f.to_string(),
            _ => n.to_string(),
        },
        v => v.to_string(),
    }
}

/// The most characters of a text that a screen has room for. Fitting a text
/// to the screen takes longer the longer it is, and the ring would wait.
const TEXT_MAX: usize = 100;

/// A text from the server, cut to what a screen holds.
pub fn cut(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(TEXT_MAX) {
        text.truncate(end);
    }
    text
}

fn truth(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => return Some(*b),
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "on" | "true" | "yes" | "enabled" => return Some(true),
            "off" | "false" | "no" | "disabled" => return Some(false),
            _ => {}
        },
        _ => {}
    }
    as_number(v).map(|n| n != 0.0)
}

/// For ordering, a boolean is 1 or 0.
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        v => as_number(v),
    }
}

fn equal(a: &Value, b: &Value) -> bool {
    if a.is_boolean() || b.is_boolean() {
        if let (Some(a), Some(b)) = (truth(a), truth(b)) {
            return a == b;
        }
    }
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.to_lowercase() == b.to_lowercase(),
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (a, b) => matches!((number(a), number(b)), (Some(a), Some(b)) if a == b),
    }
}

/// Whether a reading equals an authored value.
pub fn same(actual: Option<&Value>, target: &Value) -> bool {
    match arrived(actual) {
        Some(a) if !target.is_null() => equal(a, target),
        _ => false,
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match arrived(v) {
        None | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(_) => true,
    }
}

fn order(a: &Value, b: &Value) -> Option<Ordering> {
    if let (Some(a), Some(b)) = (number(a), number(b)) {
        return a.partial_cmp(&b);
    }
    match (a, b) {
        (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
        _ => None,
    }
}

/// Whether `actual op target` holds, for a control that shows or hides. An
/// operator nobody knows never holds.
pub fn compare(op: &str, actual: Option<&Value>, target: &Value) -> bool {
    let ordered = |holds: fn(Ordering) -> bool| {
        arrived(actual).filter(|_| !target.is_null()).and_then(|a| order(a, target)).is_some_and(holds)
    };
    match op {
        "eq" | "equals" | "==" | "equal" => same(actual, target),
        "ne" | "not_equals" | "!=" | "not_equal" => !target.is_null() && !same(actual, target),
        "gt" | ">" | "greater_than" => ordered(Ordering::is_gt),
        "lt" | "<" | "less_than" => ordered(Ordering::is_lt),
        "gte" | ">=" | "greater_or_equal" => ordered(Ordering::is_ge),
        "lte" | "<=" | "less_or_equal" => ordered(Ordering::is_le),
        "truthy" => truthy(actual),
        "falsy" => !truthy(actual),
        _ => false,
    }
}

/// The key a reading picks: the exact one, then one apart from case, then
/// one it equals as a boolean or number; the first in order of several.
pub fn pick_key<'a>(keys: &[&'a str], reading: Option<&Value>) -> Option<&'a str> {
    let reading = arrived(reading)?;
    let text = words(reading);
    let first = |matches: &dyn Fn(&str) -> bool| keys.iter().copied().filter(|k| matches(k)).min();
    first(&|k| k == text)
        .or_else(|| first(&|k| k.to_lowercase() == text.to_lowercase()))
        .or_else(|| first(&|k| equal(reading, &Value::from(k))))
}

fn condition_holds(c: &Value, state: &State) -> bool {
    let actual = c["key"].as_str().and_then(|k| state.get(k));
    let op = c["operator"].as_str().filter(|o| !o.is_empty()).unwrap_or("eq");
    match c["value"].as_str().and_then(|v| v.strip_prefix('$')) {
        None => compare(op, actual, &c["value"]),
        Some(named) => match arrived(state.get(named)) {
            Some(target) => compare(op, actual, target),
            // Unequal to a value that has not arrived either.
            None => match op {
                "ne" | "not_equals" | "!=" | "not_equal" => true,
                "truthy" | "falsy" => compare(op, actual, &Value::Null),
                _ => false,
            },
        },
    }
}

/// Whether a `visible_when` holds: its own condition, every one in `all`,
/// and at least one in `any`, of those it has.
pub fn block_holds(block: &Value, state: &State) -> bool {
    let group = |name: &str| -> Vec<&Value> {
        block[name].as_array().map(|g| g.iter().filter(|c| c.is_object()).collect()).unwrap_or_default()
    };
    let (all, any) = (group("all"), group("any"));
    if all.is_empty() && any.is_empty() {
        return condition_holds(block, state);
    }
    let own = !block["key"].is_null() && block["key"] != "";
    (!own || condition_holds(block, state))
        && all.iter().all(|c| condition_holds(c, state))
        && (any.is_empty() || any.iter().any(|c| condition_holds(c, state)))
}

/// Whether the device `key` reports from is away, so that its reading cannot
/// be believed. `wakes` are the devices the control wakes: one of those
/// asleep keeps its reading.
pub fn away(key: &str, state: &State, wakes: &[String]) -> bool {
    let parts: Vec<&str> = key.split('.').collect();
    let ["device", id, rest @ ..] = parts.as_slice() else { return false };
    let own = match rest {
        [] => true,
        [name] => DEVICE_KEYS.contains(name),
        [_, _, name] => CHILD_KEYS.contains(name),
        _ => false,
    };
    if own {
        return false;
    }
    match state.get(&format!("device.{id}.presence")).and_then(Value::as_str) {
        None | Some("online") => false,
        Some("asleep") => !wakes.iter().any(|w| w == id),
        Some(_) => true,
    }
}
