//! What a control shows now, worked out from the server's state. A reading
//! from a device that is away is unknown, never the last one: "--", off or
//! unlit, as in OpenAVC's own panel.

use crate::page::{press, Control, Kind};
use crate::rules::{as_number, away, cut, pick_key, same, words, State};
use serde_json::Value;

const UNKNOWN: &str = "--";
/// The most rows a list takes from the state.
const ROWS_MAX: usize = 500;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// What the control is called now.
    pub label: String,
    /// A button or light that is on.
    pub on: bool,
    /// The color its state gives it.
    pub color: Option<u32>,
    /// A level's or meter's value as shown; None when it is unknown.
    pub value: Option<f64>,
    /// The value in words.
    pub text: String,
    /// What can be chosen: each one's name, and the value to send.
    pub choices: Vec<(String, Value)>,
    pub chosen: Option<usize>,
}

/// `#rrggbb` or `#rgb`.
fn color(v: &Value) -> Option<u32> {
    let hex = v.as_str()?.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(n),
        3 => Some(((n >> 8 & 15) * 0x11) << 16 | ((n >> 4 & 15) * 0x11) << 8 | ((n & 15) * 0x11)),
        _ => None,
    }
}

fn some_text(v: &Value) -> Option<&str> {
    v.as_str().filter(|t| !t.is_empty())
}

/// What a key reads: None when it has not arrived or its device is away.
fn believed<'a>(c: &Control, key: &str, state: &'a State) -> Option<&'a Value> {
    if away(key, state, &c.wakes) {
        return None;
    }
    state.get(key).filter(|v| !v.is_null())
}

fn is_away(c: &Control, binding: &Value, state: &State) -> bool {
    binding["key"].as_str().is_some_and(|k| away(k, state, &c.wakes))
}

fn bound<'a>(c: &Control, binding: &Value, state: &'a State) -> Option<&'a Value> {
    believed(c, binding["key"].as_str()?, state)
}

/// The entry a look picks: its words, its color, and whether it is the
/// active one of two. Nothing while its device is away.
fn look(c: &Control, state: &State) -> (Option<String>, Option<u32>, bool) {
    let look = &c.element["bindings"]["show"]["look"];
    if !look["key"].is_string() || is_away(c, look, state) {
        return (None, None, false);
    }
    let value = bound(c, look, state);
    let (entry, label, active) = if let Some(states) = look["states"].as_object() {
        let keys: Vec<&str> = states.keys().map(String::as_str).collect();
        let picked = pick_key(&keys, value).or(look["default_state"].as_str()).unwrap_or("");
        let entry = states.get(picked).unwrap_or(&Value::Null);
        (entry, &entry["label"], false)
    } else {
        let active = same(value, &look["condition"]["equals"]);
        let entry = &look[if active { "style_active" } else { "style_inactive" }];
        let own = &look[if active { "label_active" } else { "label_inactive" }];
        (entry, if own.is_string() { own } else { &entry["label"] }, active)
    };
    (some_text(label).map(str::to_string), color(&entry["bg_color"]), active)
}

/// A label's bound value: set into its format, or one of two words.
fn sentence(c: &Control, state: &State) -> Option<String> {
    let binding = &c.element["bindings"]["show"]["value"];
    binding["key"].as_str()?;
    let value = bound(c, binding, state);
    let equals = &binding["condition"]["equals"];
    if binding["condition"].is_object() && !is_away(c, binding, state) {
        let text = &binding[if same(value, equals) { "text_true" } else { "text_false" }];
        return Some(text.as_str().unwrap_or("").to_string());
    }
    let shown = match (value, as_number(&c.element["display_decimals"])) {
        (None, _) => UNKNOWN.to_string(),
        (Some(Value::Number(n)), Some(d)) => format!("{:.*}", d.clamp(0.0, 10.0) as usize, n.as_f64().unwrap_or(0.0)),
        (Some(v), _) => words(v),
    };
    Some(some_text(&binding["format"]).map_or(shown.clone(), |f| f.replace("{value}", &shown)))
}

/// What the first `*` of a pattern stands for in `text`, when it matches.
fn starred<'a>(parts: &[&str], text: &'a str) -> Option<&'a str> {
    let text = text.strip_prefix(parts[0])?;
    match parts.len() {
        1 => text.is_empty().then_some(text),
        2 => text.strip_suffix(parts[1]).filter(|t| !t.is_empty()),
        _ => (1..=text.len())
            .rev()
            .filter(|i| text.is_char_boundary(*i))
            .find(|i| starred(&parts[1..], &text[*i..]).is_some())
            .map(|i| &text[..i]),
    }
}

fn choices(c: &Control, state: &State) -> Vec<(String, Value)> {
    let e = &c.element;
    if let Some(pattern) = some_text(&e["bindings"]["show"]["items"]["key_pattern"]) {
        let parts: Vec<&str> = pattern.split('*').collect();
        // More stars than any project needs would take long to match.
        if parts.len() <= 4 {
            let mut found: Vec<(&String, &str, String)> = state
                .iter()
                .filter_map(|(k, v)| {
                    let label = words(v);
                    let value = starred(&parts, k)?;
                    Some((k, value, label))
                })
                .collect();
            found.sort();
            found.truncate(ROWS_MAX);
            if !found.is_empty() {
                let row = |(_, value, label): (&String, &str, String)| {
                    let value = if value.is_empty() { label.clone() } else { value.to_string() };
                    (cut(label), Value::String(value))
                };
                return found.into_iter().map(row).collect();
            }
        }
    }
    let own = if c.kind == Kind::Select { &e["options"] } else { &e["items"] };
    let own = own.as_array().or(e["options"].as_array());
    let rows = own.map(Vec::as_slice).unwrap_or_default().iter().filter(|o| o.is_object());
    rows.take(ROWS_MAX)
        .map(|o| {
            let value = &o["value"];
            let label = some_text(&o["label"]).map_or_else(|| words(value), str::to_string);
            // A web page's dropdown sends its options' values as text.
            let value = if c.kind == Kind::Select { Value::String(words(value)) } else { value.clone() };
            (cut(label), value)
        })
        .collect()
}

/// `**bold**` and `*italic*` without their marks, where OpenAVC draws them.
fn plain(c: &Control, text: String) -> String {
    if c.element["style"]["white_space"].is_string() {
        text.replace('*', "")
    } else {
        text
    }
}

pub fn read(c: &Control, state: &State) -> Reading {
    let e = &c.element;
    let shown = &e["bindings"]["show"]["value"];
    let mut r = Reading { label: some_text(&e["label"]).unwrap_or(&c.id).to_string(), ..Reading::default() };
    match &c.kind {
        Kind::Tap | Kind::Held { .. } | Kind::Toggle | Kind::Nav { .. } => {
            let (label, color, active) = look(c, state);
            (r.color, r.on) = (color, active);
            if c.kind == Kind::Toggle {
                let press = press(e);
                let value = press["toggle_key"].as_str().and_then(|k| believed(c, k, state));
                r.on = same(value, &press["toggle_value"]);
                let words = some_text(&press[if r.on { "on_label" } else { "off_label" }]);
                let gone = press["toggle_key"].as_str().is_some_and(|k| away(k, state, &c.wakes));
                if let Some(words) = words.filter(|_| !gone) {
                    r.label = words.to_string();
                }
            }
            r.label = label.unwrap_or(r.label);
        }
        Kind::Level(scale) | Kind::Meter(scale) => {
            r.value = scale.reading(bound(c, shown, state));
            r.text = r.value.map_or(scale.with_unit(UNKNOWN), |v| scale.text(v));
        }
        Kind::Select | Kind::List { .. } => {
            let value = bound(c, shown, state);
            r.choices = choices(c, state);
            let keys: Vec<String> = r.choices.iter().map(|(_, v)| words(v)).collect();
            let picked = pick_key(&keys.iter().map(String::as_str).collect::<Vec<_>>(), value);
            r.chosen = picked.and_then(|p| keys.iter().position(|k| k == p));
            r.text = match r.chosen {
                Some(i) => r.choices[i].0.clone(),
                // Only there to be read: all of it.
                None if c.kind == (Kind::List { read_only: true }) && shown["key"].is_null() && !keys.is_empty() => {
                    r.choices.iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>().join(", ")
                }
                None => value.map_or(UNKNOWN.to_string(), words),
            };
        }
        Kind::Light => {
            let look = &e["bindings"]["show"]["look"];
            let value = bound(c, look, state);
            let map = look["map"].as_object();
            let keys: Vec<&str> = map.map(|m| m.keys().map(String::as_str).collect()).unwrap_or_default();
            r.color = pick_key(&keys, value).and_then(|k| color(&look["map"][k])).or_else(|| color(&look["default"]));
            r.text = value.map_or(UNKNOWN.to_string(), words);
            let off = ["", "off", "false", "0", "no"];
            r.on = value.is_some() && !off.contains(&r.text.trim().to_lowercase().as_str());
        }
        Kind::Label => {
            r.label = some_text(&e["label"]).unwrap_or("").to_string();
            let own = e["text"].as_str().unwrap_or("").to_string();
            let (label, color, _) = look(c, state);
            r.color = color;
            r.text = plain(c, label.or_else(|| sentence(c, state)).unwrap_or(own));
        }
    }
    if let Some(v) = state.get(&format!("ui.{}.label", c.id)).filter(|v| !v.is_null()) {
        *(if c.kind == Kind::Label { &mut r.text } else { &mut r.label }) = words(v);
    }
    (r.label, r.text) = (cut(r.label), cut(r.text));
    r
}
