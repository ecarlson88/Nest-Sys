//! A UI definition read into pages, and what their controls show.

use openavc::page::{pages, Kind, Page};
use openavc::reading::{read, Reading};
use openavc::rules::State;
use serde_json::{json, Value};

/// One page, `nest_a`, of these elements, placed down the page in order.
fn page(elements: Value) -> Page {
    let placements: serde_json::Map<String, Value> = elements
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, e)| (e["id"].as_str().unwrap().to_string(), json!({"x": 0, "y": i * 10, "w": 100, "h": 10})))
        .collect();
    let ui = json!({"pages": [{"id": "nest_a", "name": "A", "elements": elements,
        "layouts": [{"id": "l", "primary": true, "placements": placements}]}]});
    pages(&ui).remove(0)
}

fn state(pairs: Value) -> State {
    pairs.as_object().unwrap().clone().into_iter().collect()
}

fn one(element: Value, s: Value) -> Reading {
    read(&page(json!([element])).controls[0], &state(s))
}

fn ids(p: &Page) -> Vec<&str> {
    p.controls.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn takes_only_nest_pages() {
    let ui = json!({"pages": [
        {"id": "main", "name": "Main"}, {"id": "nest_a", "name": "Room"}, {"id": "NEST_B", "name": ""},
        {"id": "nest_c", "name": "C", "render_mode": "custom"}]});
    let found: Vec<(String, String)> = pages(&ui).into_iter().map(|p| (p.id, p.title)).collect();
    assert_eq!(found, [("nest_a".into(), "Room".into()), ("NEST_B".into(), "NEST_B".into())]);
}

#[test]
fn orders_controls_as_read() {
    let b = |id: &str, parent: Value| json!({"id": id, "type": "button", "parent": parent});
    let ui = json!({"pages": [{"id": "nest_a", "name": "A",
        "elements": [b("a", json!(null)), b("b", json!(null)), b("c", json!(null)),
            {"id": "g", "type": "group"}, b("d", json!("g"))],
        "layouts": [{"id": "x", "placements": {}}, {"id": "l", "primary": true, "placements": {
            "a": {"x": 50, "y": 0}, "b": {"x": 0, "y": 1}, "c": {"x": 0, "y": 50},
            "g": {"x": 0, "y": 25, "w": 100, "h": 50}, "d": {"x": 0, "y": 0}}}]}]});
    assert_eq!(ids(&pages(&ui)[0]), ["b", "a", "d", "c"]);
}

#[test]
fn leaves_out_what_cannot_change_or_be_shown() {
    let ui = json!({"pages": [{"id": "main"}, {"id": "nest_b"}, {"id": "nest_a", "elements": [
        {"id": "fixed", "type": "label", "text": "Room"},
        {"id": "bound", "type": "label", "bindings": {"show": {"value": {"key": "var.x"}}}},
        {"id": "keys", "type": "keypad"}, {"id": "odd", "type": "hologram"}, {"id": "", "type": "button"},
        {"id": "to_main", "type": "page_nav", "target_page": "main"},
        {"id": "to_b", "type": "page_nav", "target_page": "nest_b"},
        {"id": "hid", "type": "button"}, {"id": "box", "type": "group"},
        {"id": "in_box", "type": "button", "parent": "box"}],
        "layouts": [{"primary": true, "hidden": ["hid", "box"]}]}]});
    assert_eq!(ids(&pages(&ui)[1]), ["bound", "to_b"]);
}

#[test]
fn sorts_buttons_by_how_they_are_pressed() {
    let kind =
        |bindings: Value| page(json!([{"id": "b", "type": "button", "bindings": bindings}])).controls.remove(0).kind;
    let press = |p: Value| kind(json!({"do": {"press": [p]}}));
    assert_eq!(press(json!({"action": "macro"})), Kind::Tap);
    assert_eq!(press(json!({"mode": "toggle", "toggle_key": "var.a"})), Kind::Toggle);
    assert_eq!(press(json!({"mode": "toggle"})), Kind::Tap);
    assert_eq!(press(json!({"mode": "tap_hold"})), Kind::Tap);
    assert_eq!(press(json!({"mode": "hold_repeat"})), Kind::Held { repeat_ms: Some(200) });
    assert_eq!(press(json!({"mode": "hold_repeat", "hold_repeat_ms": 500})), Kind::Held { repeat_ms: Some(500) });
    assert_eq!(
        kind(json!({"do": {"press": {"mode": "hold_repeat", "hold_repeat_ms": 1}}})),
        Kind::Held { repeat_ms: Some(50) },
        "no faster than 20 a second"
    );
    assert_eq!(kind(json!({"do": {"press": [{}], "release": [{"action": "macro"}]}})), Kind::Held { repeat_ms: None });
    assert_eq!(kind(json!({"do": {"press": [{}], "release": []}})), Kind::Tap);
    assert_eq!(kind(json!(null)), Kind::Tap);
}

#[test]
fn hides_as_its_state_says() {
    let p = page(json!([
        {"id": "box", "type": "group", "bindings": {"show": {"visible_when": {"key": "var.on", "value": true}}}},
        {"id": "in_box", "type": "button", "parent": "box"},
        {"id": "cond", "type": "button", "bindings": {"show": {"visible_when": {"key": "var.on", "value": true}}}},
        {"id": "always", "type": "button"}]));
    let shown = |s: Value| p.shown(&state(s)).into_iter().map(|i| p.controls[i].id.clone()).collect::<Vec<_>>();
    assert_eq!(shown(json!({"var.on": true})), ["in_box", "cond", "always"]);
    assert_eq!(shown(json!({"var.on": false})), ["always"]);
    assert_eq!(shown(json!({"var.on": false, "ui.cond.visible": true})), ["cond", "always"]);
    assert_eq!(shown(json!({"var.on": true, "ui.always.visible": "false", "ui.box.visible": false})), ["cond"]);
}

#[test]
fn a_level_and_a_mute_are_a_volume_knob() {
    let toggle = |id: &str, label: &str| {
        json!({"id": id, "type": "button", "label": label,
        "bindings": {"do": {"press": [{"mode": "toggle", "toggle_key": "var.m", "toggle_value": true}]}}})
    };
    let fader = json!({"id": "f", "type": "fader"});
    let knob = |e: Value| page(e).volume(&State::new());
    assert_eq!(knob(json!([fader, toggle("btn_MUTE", "x")])), Some((0, Some(1))));
    assert_eq!(knob(json!([toggle("b", "Mute mic"), fader])), Some((1, Some(0))));
    assert_eq!(knob(json!([fader])), Some((0, None)));
    assert_eq!(knob(json!([fader, toggle("b", "Lights")])), None);
    assert_eq!(knob(json!([fader, {"id": "g", "type": "slider"}])), None);
    assert_eq!(knob(json!([fader, toggle("mute", ""), {"id": "b", "type": "button"}])), None);
    assert_eq!(knob(json!([toggle("mute", "")])), None);
}

#[test]
fn a_toggle_is_on_as_its_key_says() {
    let e = json!({"id": "b", "type": "button", "label": "Lights", "bindings": {"do": {"press": [
        {"mode": "toggle", "toggle_key": "var.l", "toggle_value": true, "on_label": "Lit", "off_label": ""}]}}});
    let on = one(e.clone(), json!({"var.l": "ON"}));
    assert_eq!((on.on, on.label.as_str()), (true, "Lit"));
    let off = one(e.clone(), json!({"var.l": 0}));
    assert_eq!((off.on, off.label.as_str()), (false, "Lights"));
    assert_eq!(one(e, json!({"ui.b.label": "Script says"})).label, "Script says");
}

#[test]
fn a_look_gives_a_button_its_words_and_color() {
    let two = json!({"id": "b", "type": "button", "label": "Power", "bindings": {"show": {"look": {
        "key": "var.p", "condition": {"equals": "on"}, "label_active": "Running",
        "style_active": {"bg_color": "#4CAF50"}, "style_inactive": {"bg_color": "#424"}}}}});
    let r = one(two.clone(), json!({"var.p": "on"}));
    assert_eq!((r.on, r.label.as_str(), r.color), (true, "Running", Some(0x4CAF50)));
    let r = one(two, json!({}));
    assert_eq!((r.on, r.label.as_str(), r.color), (false, "Power", Some(0x442244)));
    let states = json!({"id": "b", "type": "button", "bindings": {"show": {"look": {"key": "var.p",
        "states": {"warming": {"label": "Warming", "bg_color": "#FF9800"}, "off": {"label": "Off"}},
        "default_state": "off"}}}});
    assert_eq!(one(states.clone(), json!({"var.p": "Warming"})).label, "Warming");
    assert_eq!(one(states, json!({"var.p": "cooling"})).label, "Off");
}

#[test]
fn reads_nothing_from_a_device_that_is_away() {
    let gone = json!({"device.amp.presence": "offline", "device.amp.x": true, "device.amp.level": 50});
    let level = one(
        json!({"id": "f", "type": "fader", "unit": "dB",
        "bindings": {"show": {"value": {"key": "device.amp.level"}}}}),
        gone.clone(),
    );
    assert_eq!((level.value, level.text.as_str()), (None, "-- dB"));
    let toggle = one(
        json!({"id": "b", "type": "button", "bindings": {"do": {"press": [
        {"mode": "toggle", "toggle_key": "device.amp.x", "toggle_value": true}]}}}),
        gone.clone(),
    );
    assert!(!toggle.on);
    let light = one(
        json!({"id": "l", "type": "status_led", "bindings": {"show": {"look": {
        "key": "device.amp.x", "map": {"true": "#00FF00"}, "default": "#111111"}}}}),
        gone.clone(),
    );
    assert_eq!((light.on, light.color), (false, Some(0x111111)));
    let list = one(
        json!({"id": "s", "type": "select", "options": [{"label": "A", "value": 50}],
        "bindings": {"show": {"value": {"key": "device.amp.level"}}}}),
        gone,
    );
    assert_eq!((list.chosen, list.text.as_str()), (None, "--"));
}

#[test]
fn a_label_says_its_value() {
    let label = |value: Value, s: Value| {
        one(json!({"id": "l", "type": "label", "display_decimals": 1, "bindings": {"show": {"value": value}}}), s).text
    };
    assert_eq!(label(json!({"key": "var.t", "format": "{value} °C"}), json!({"var.t": 21.54})), "21.5 °C");
    assert_eq!(label(json!({"key": "var.t", "format": "{value} °C"}), json!({})), "-- °C");
    assert_eq!(label(json!({"key": "var.t"}), json!({"var.t": "2.10"})), "2.10");
    let cond = json!({"key": "var.t", "condition": {"equals": "on"}, "text_true": "Live", "text_false": "Idle"});
    assert_eq!(label(cond.clone(), json!({"var.t": 1})), "Idle");
    assert_eq!(label(cond, json!({"var.t": true})), "Live");
    let look = json!({"id": "l", "type": "label", "text": "**Room**", "style": {"white_space": "pre"},
        "bindings": {"show": {"look": {"key": "var.t", "states": {"on": {"label": "In use"}}}}}});
    assert_eq!(one(look.clone(), json!({"var.t": "on"})).text, "In use");
    assert_eq!(one(look, json!({})).text, "Room");
}

#[test]
fn choices_come_from_options_items_or_state() {
    let select = one(
        json!({"id": "s", "type": "select", "options": [{"label": "One", "value": 1}, {"value": "b"}],
        "bindings": {"show": {"value": {"key": "var.s"}}}}),
        json!({"var.s": 1}),
    );
    assert_eq!(select.choices, [("One".to_string(), json!("1")), ("b".to_string(), json!("b"))]);
    assert_eq!((select.chosen, select.text.as_str()), (Some(0), "One"));
    let list = json!({"id": "l", "type": "list", "items": [{"label": "Kept", "value": 0}],
        "bindings": {"show": {"items": {"key_pattern": "var.src.*"}, "value": {"key": "var.s"}}}});
    let rows = one(list.clone(), json!({"var.src.b": "Beta", "var.src.a": "Alpha", "var.other": 1, "var.s": "B"}));
    assert_eq!(rows.choices, [("Alpha".to_string(), json!("a")), ("Beta".to_string(), json!("b"))]);
    assert_eq!(rows.chosen, Some(1));
    assert_eq!(one(list, json!({})).choices, [("Kept".to_string(), json!(0))]);
}

#[test]
fn survives_a_container_inside_itself() {
    let p = page(json!([{"id": "g", "type": "group", "parent": "h"}, {"id": "h", "type": "group", "parent": "g"},
        {"id": "b", "type": "button", "parent": "g"}, {"id": "c", "type": "button"}]));
    assert_eq!(ids(&p), ["c"]);
}

#[test]
fn survives_rubbish() {
    for ui in [json!(null), json!([]), json!({"pages": 3}), json!({"pages": [null, {"id": 5}]})] {
        assert!(pages(&ui).is_empty());
    }
    let p = pages(&json!({"pages": [{"id": "nest_a", "elements": [7, {"id": "f", "type": "fader", "bindings": [1]},
        {"id": "s", "type": "select", "options": [null, 4]}, {"id": "b", "type": "button", "bindings": {"do": {"press": "x"},
        "show": {"look": 9}}}], "layouts": "none"}]}));
    for c in &p[0].controls {
        read(c, &State::new());
    }
    assert_eq!(p[0].controls.len(), 3);
}

#[test]
fn reads_the_recording() {
    let line = |n: usize| -> Value {
        serde_json::from_str(include_str!("data/session.jsonl").lines().nth(n).unwrap()).unwrap()
    };
    let s = state(line(0)["frame"]["state"].clone());
    let found = pages(&line(1)["frame"]["ui"]);
    assert_eq!(found.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["nest_room", "nest_volume"]);
    let room = &found[0];
    assert_eq!(
        ids(room),
        [
            "btn_on",
            "btn_lights",
            "btn_zoom",
            "btn_screen",
            "sld_level",
            "fad_mic",
            "sel_source",
            "lst_preset",
            "lst_zones",
            "nav_volume",
            "lbl_status",
            "led_power",
            "gau_temp",
            "mtr_out",
            "btn_off",
            "btn_shade_up",
            "btn_shade_down"
        ]
    );
    let shows = |id: &str| read(room.controls.iter().find(|c| c.id == id).unwrap(), &s);
    assert_eq!(shows("sld_level").text, "20 %");
    assert_eq!(shows("btn_lights").label, "Lights off");
    assert_eq!(shows("sel_source").text, "HDMI 1");
    assert_eq!(shows("lst_zones").choices.len(), 2);
    assert_eq!(shows("lbl_status").text, "21.5 °C");
    assert_eq!(shows("led_power").color, Some(0xF44336));
    assert!(!room.shown(&s).iter().any(|i| room.controls[*i].id == "btn_off"));
    assert_eq!(found[1].volume(&s), Some((0, Some(1))));
}

#[test]
fn a_read_only_list_with_no_selection_shows_its_rows() {
    let list = json!({"id": "l", "type": "list", "list_style": "static",
        "bindings": {"show": {"items": {"key_pattern": "var.zone_*"}}}});
    let r = one(list.clone(), json!({"var.zone_b": "Stage", "var.zone_a": "Lobby"}));
    assert_eq!((r.text.as_str(), r.chosen), ("Lobby, Stage", None));
    assert_eq!(one(list, json!({})).text, "--");
}

#[test]
fn text_from_the_server_is_cut_to_what_a_screen_holds() {
    let long = "é".repeat(20_000);
    let short = |t: &str| t.chars().count() <= 100;
    let ui = json!({"pages": [{"id": "nest_a", "name": long, "elements": [
        {"id": "s", "type": "slider", "label": long, "unit": long, "bindings": {"show": {"value": {"key": "var.n"}}}},
        {"id": "l", "type": "label", "bindings": {"show": {"value": {"key": "var.t"}}}},
        {"id": "o", "type": "select", "options": [{"label": long, "value": "x"}]},
        {"id": "z", "type": "list", "list_style": "static", "items":
            (0..500).map(|i| json!({"label": format!("Conference Room {i:03}"), "value": i})).collect::<Vec<_>>()}]}]});
    let p = pages(&ui).remove(0);
    let s = state(json!({"var.n": 5, "var.t": long, "ui.s.label": long}));
    assert!(short(&p.title));
    for c in &p.controls {
        let r = read(c, &s);
        assert!(short(&r.label) && short(&r.text), "{}", c.id);
        assert!(r.choices.iter().all(|(label, _)| short(label)), "{}", c.id);
    }
}
