//! Levels, choices and the volume knob.

mod common;

use common::*;
use nest_ui::Sound;
use openavc::app::{Edit, Stop, View};
use openavc::net::{FromServer, ToServer};
use serde_json::{json, Value};

fn change(id: &str, v: Value) -> ToServer {
    ToServer::Change(id.into(), v)
}

fn knob(volume: Value, mute: bool) -> Hand {
    Hand::on(
        json!([level("f", "fader", "var.v"), toggle("btn_mute", "var.m")]),
        json!({"var.v": volume, "var.m": mute}),
    )
}

#[test]
fn the_volume_knob_turns_at_once() {
    let mut h = knob(json!(50), false);
    assert_eq!(h.app.view(), View::Page { page: 0, stop: Stop::Volume });
    h.turn(1);
    assert_eq!(h.sent(), [change("f", json!(51))]);
    h.click();
    assert_eq!(h.sent(), [press("btn_mute"), release("btn_mute")]);
}

#[test]
fn the_first_turn_unmutes_and_no_more() {
    let mut h = knob(json!(50), true);
    h.turn(2);
    let off = ToServer::ToggleOff("btn_mute".into());
    assert_eq!(h.sent(), [off, release("btn_mute")]);
    assert_eq!(h.app.level(0), Some(50.0));
    // The server has not said so yet, and the ring goes on.
    h.wait(50);
    h.turn(1);
    assert_eq!(h.sent(), [change("f", json!(51))]);
}

#[test]
fn an_echo_does_not_pull_the_level_back() {
    let mut h = knob(json!(50), false);
    h.turn(5);
    h.wait(300);
    h.change("var.v", json!(51));
    assert_eq!(h.app.level(0), Some(55.0));
    h.wait(510);
    assert_eq!(h.app.level(0), Some(51.0));
}

#[test]
fn an_unknown_level_does_not_turn() {
    let mut h = knob(Value::Null, false);
    h.turn(3);
    h.wait(1000);
    assert_eq!(h.sent(), []);
    assert_eq!(h.app.take_sounds(), [Sound::End]);
    assert_eq!(h.app.level(0), None);
}

#[test]
fn a_fast_spin_lands_on_the_last_value() {
    let mut h = knob(json!(10), false);
    let mut sent = Vec::new();
    for _ in 0..50 {
        h.turn(1);
        h.wait(10);
        sent.extend(h.sent());
    }
    h.wait(50);
    sent.extend(h.sent());
    assert!(sent.len() <= 12, "{} sent", sent.len());
    assert_eq!(sent.last(), Some(&change("f", json!(60))));
    h.wait(3000);
    assert_eq!(h.sent(), []);
}

#[test]
fn a_level_opens_with_a_click_and_closes_by_itself() {
    let mut h = Hand::on(json!([tap("a"), level("s", "slider", "var.v")]), json!({"var.v": 20}));
    h.step(1);
    h.click();
    assert_eq!(h.app.open(), Some(&Edit::Level { control: 1 }));
    h.turn(2);
    assert_eq!(h.sent(), [change("s", json!(22))]);
    h.wait(4900);
    assert!(h.app.open().is_some());
    h.wait(200);
    assert_eq!(h.app.open(), None);
    assert_eq!(h.focus(), "s");
    h.click();
    h.click();
    assert_eq!(h.app.open(), None);
    h.click();
    h.hold(800);
    assert_eq!(h.app.open(), None);
    assert_eq!(h.focus(), "s");
}

#[test]
fn closing_sends_what_was_held_back() {
    let mut s = level("s", "slider", "var.v");
    s["send_on_release"] = json!(true);
    let mut h = Hand::on(json!([tap("a"), s]), json!({"var.v": 20}));
    h.step(1);
    h.click();
    h.turn(5);
    assert_eq!(h.sent(), []);
    h.click();
    assert_eq!(h.sent(), [change("s", json!(25))]);
    h.wait(1000);
    assert_eq!(h.sent(), []);
}

fn chooser(kind: &str) -> Value {
    let rows =
        json!([{"label": "One", "value": "1"}, {"label": "Two", "value": "2"}, {"label": "Three", "value": "3"}]);
    json!({"id": "c", "type": kind, "options": rows, "items": rows, "bindings": {"show": {"value": {"key": "var.c"}}}})
}

#[test]
fn a_choice_is_sent_by_a_click_only() {
    for (kind, sent) in [("select", change("c", json!("3"))), ("list", ToServer::Select("c".into(), json!("3")))] {
        let mut h = Hand::on(json!([chooser(kind)]), json!({"var.c": "2"}));
        h.click();
        assert_eq!(h.app.open(), Some(&Edit::Choice { control: 0, at: 1 }));
        h.step(1);
        assert_eq!(h.sent(), []);
        h.click();
        assert_eq!(h.sent(), [sent]);
        assert_eq!(h.app.open(), None);
        h.click();
        h.step(-1);
        h.wait(5100);
        assert_eq!(h.app.open(), None);
        assert_eq!(h.sent(), []);
    }
}

#[test]
fn a_read_only_or_empty_list_does_not_open() {
    let mut fixed = chooser("list");
    fixed["list_style"] = json!("static");
    let empty = json!({"id": "e", "type": "select", "options": []});
    let mut h = Hand::on(json!([fixed, empty]), json!({}));
    h.click();
    assert_eq!(h.app.open(), None);
    h.step(1);
    h.click();
    assert_eq!(h.app.open(), None);
}

#[test]
fn choices_that_shrink_while_open_stay_in_range() {
    let list = json!({"id": "l", "type": "list", "bindings": {"show": {"items": {"key_pattern": "var.s.*"}}}});
    let mut h = Hand::on(json!([list]), json!({"var.s.a": "A", "var.s.b": "B"}));
    h.click();
    h.step(1);
    h.take(FromServer::Deleted(vec!["var.s.b".into()]));
    h.click();
    assert_eq!(h.sent(), [ToServer::Select("l".into(), json!("a"))]);
    h.click();
    h.take(FromServer::Deleted(vec!["var.s.a".into()]));
    h.click();
    assert_eq!(h.sent(), []);
}

#[test]
fn a_refusal_puts_it_back() {
    let mut h = knob(json!(50), false);
    h.turn(5);
    h.app.take_sounds();
    h.take(FromServer::Refused { control: Some("f".into()), message: "Amp is offline".into() });
    assert_eq!(h.app.level(0), Some(50.0));
    assert_eq!(h.app.message(), Some("Amp is offline"));
    assert_eq!(h.app.take_sounds(), [Sound::End]);
    h.wait(2900);
    assert!(h.app.message().is_some());
    h.wait(200);
    assert_eq!(h.app.message(), None);
}

#[test]
fn an_edit_of_the_project_closes_a_level_that_is_gone() {
    let mut h = Hand::on(json!([tap("a"), level("s", "slider", "var.v")]), json!({"var.v": 20}));
    h.step(1);
    h.click();
    h.turn(1);
    h.sent();
    h.turn(1);
    h.edit(json!([ui_page("nest_a", json!([tap("a")]))]));
    assert_eq!(h.app.open(), None);
    h.wait(1000);
    assert_eq!(h.sent(), []);
    // Still there, it stays open.
    let mut h = Hand::on(json!([tap("a"), level("s", "slider", "var.v")]), json!({"var.v": 20}));
    h.step(1);
    h.click();
    h.edit(json!([ui_page("nest_a", json!([level("s", "slider", "var.v"), tap("a")]))]));
    assert_eq!(h.app.open(), Some(&Edit::Level { control: 0 }));
}

#[test]
fn nothing_is_sent_after_a_lost_connection() {
    let held = json!({"id": "up", "type": "button", "bindings": {"do": {"press": [{}], "release": [{}]}}});
    let page = json!([ui_page("nest_a", json!([held, level("s", "slider", "var.v")]))]);
    let mut h = Hand::with(page.clone(), json!({"var.v": 20}));
    h.step(1);
    h.click();
    h.turn(1);
    h.turn(1);
    h.sent();
    h.take(FromServer::Lost);
    assert_eq!(h.app.open(), None);
    h.wait(1000);
    h.connect(page.clone(), json!({"var.v": 20}));
    h.wait(1000);
    assert_eq!(h.sent(), []);

    let mut h = Hand::with(page.clone(), json!({"var.v": 20}));
    h.down();
    assert_eq!(h.sent(), [press("up")]);
    h.take(FromServer::Lost);
    assert_eq!(h.app.held(), None);
    h.connect(page, json!({"var.v": 20}));
    h.up();
    h.wait(1000);
    assert_eq!(h.sent(), []);
}

/// Two faders and a button, the first fader open; `gone` hides it.
fn open_beside_another() -> Hand {
    let mut program = level("program", "fader", "var.p");
    program["bindings"]["show"]["visible_when"] = json!({"key": "var.gone", "operator": "ne", "value": true});
    let page = json!([program, level("mic", "fader", "var.m"), tap("a")]);
    let mut h = Hand::on(page, json!({"var.p": 50, "var.m": 20}));
    h.click();
    assert!(h.app.open().is_some());
    h
}

#[test]
fn a_level_that_goes_does_not_hand_the_ring_to_its_neighbor() {
    let mut h = open_beside_another();
    h.change("var.gone", json!(true));
    assert_eq!((h.app.open(), h.focus().as_str()), (None, "mic"));
    h.turn(1);
    h.wait(1000);
    assert_eq!(h.sent(), []);

    let mut h = open_beside_another();
    h.edit(json!([ui_page("nest_a", json!([level("mic", "fader", "var.m"), tap("a")]))]));
    assert_eq!(h.app.open(), None);

    let mut h = open_beside_another();
    h.edit(json!([ui_page("nest_z", json!([level("program", "fader", "var.p"), tap("a")]))]));
    assert_eq!(h.app.open(), None, "another page, whatever its controls are called");
}

#[test]
fn an_open_list_stays_on_its_choice_when_rows_move() {
    let list = json!({"id": "l", "type": "list", "bindings": {"show": {"items": {"key_pattern": "var.s.*"}}}});
    let mut h = Hand::on(json!([list]), json!({"var.s.a": "A", "var.s.b": "B", "var.s.c": "C"}));
    h.click();
    h.step(1);
    h.take(FromServer::Deleted(vec!["var.s.a".into()]));
    h.click();
    assert_eq!(h.sent(), [ToServer::Select("l".into(), json!("b"))]);
}

#[test]
fn nothing_turns_until_the_new_state_is_here() {
    let mut h = knob(json!(80), false);
    h.take(FromServer::Lost);
    h.take(FromServer::Connected);
    h.turn(1);
    assert_eq!(h.sent(), []);
    h.take(FromServer::Snapshot(state(json!({"var.v": 20, "var.m": false}))));
    h.turn(1);
    assert_eq!(h.sent(), [change("f", json!(21))]);
}

#[test]
fn a_refused_unmute_leaves_it_muted() {
    let mut h = knob(json!(50), true);
    h.turn(1);
    h.sent();
    h.take(FromServer::Refused { control: Some("btn_mute".into()), message: "No".into() });
    h.turn(5);
    assert_eq!(h.sent(), [ToServer::ToggleOff("btn_mute".into()), release("btn_mute")]);
}
