//! Every screen draws, and only when something on it changed.

mod common;

use common::*;
use nest_ui::canvas::{Canvas, FACE};
use openavc::draw::Drawer;
use openavc::net::FromServer;
use serde_json::{json, Value};

/// Draws until nothing moves; whether it drew at all.
fn settle(d: &mut Drawer, h: &mut Hand, canvas: &mut Canvas) -> bool {
    let mut drew = false;
    for _ in 0..200 {
        if !d.frame(&h.app, None, canvas, h.now) {
            return drew;
        }
        drew = true;
        h.wait(20);
    }
    panic!("never settles");
}

#[test]
fn draws_only_when_something_changed() {
    let mut h = Hand::on(json!([toggle("t", "var.t"), tap("b")]), json!({"var.t": false}));
    let (mut d, mut canvas) = (Drawer::new(), Canvas::new(FACE));
    assert!(settle(&mut d, &mut h, &mut canvas));
    assert!(!settle(&mut d, &mut h, &mut canvas));
    h.change("var.other", json!(5));
    assert!(!settle(&mut d, &mut h, &mut canvas));
    h.change("var.t", json!(true));
    assert!(settle(&mut d, &mut h, &mut canvas));
    h.step(1);
    assert!(settle(&mut d, &mut h, &mut canvas));
    h.down();
    assert!(d.frame(&h.app, None, &mut canvas, h.now), "a press shows");
}

#[test]
fn a_button_shows_its_press_until_it_becomes_a_hold() {
    let mut h = Hand::on(json!([tap("b")]), json!({}));
    assert!(!h.app.pressing());
    h.down();
    assert!(h.app.pressing());
    h.wait(800);
    assert!(!h.app.pressing());
    h.up();
    assert!(!h.app.pressing());
}

/// Something other than black, and nothing outside the circle.
fn check(canvas: &Canvas, what: &str) {
    let mut lit = 0;
    for y in 0..FACE {
        for x in 0..FACE {
            let (dx, dy) = (x as f32 - 239.5, y as f32 - 239.5);
            let on = canvas.get(x, y) != 0;
            lit += usize::from(on);
            assert!(!on || dx * dx + dy * dy < 242.0 * 242.0, "{what}: {x}, {y} is outside the circle");
        }
    }
    assert!(lit > 100, "{what}: nothing drawn");
}

fn draw(h: &Hand, url: Option<&str>, what: &str) {
    let mut canvas = Canvas::new(FACE);
    assert!(Drawer::new().frame(&h.app, url, &mut canvas, h.now));
    check(&canvas, what);
}

#[test]
fn draws_every_view() {
    let mut h = Hand::new(None, None, None);
    draw(&h, None, "setup without an address");
    draw(&h, Some("http://192.168.100.200:8480/?k=0123456789abcdef0123456789abcdef"), "setup");
    draw(&h, Some(&"x".repeat(500)), "an address too long for a code");
    h.app.set_server("av:8080".into(), 0);
    draw(&h, None, "connecting");
    h.take(FromServer::Waiting { code: "562-103".into(), space: "A very long name of a space ".repeat(5) });
    draw(&h, None, "waiting");
    h.take(FromServer::Denied);
    draw(&h, None, "denied");
    h.connect(json!([]), json!({}));
    draw(&h, None, "no pages");
    h.take(FromServer::Lost);
    h.wait(3000);
    draw(&h, None, "reconnecting");
    h.down();
    h.wait(2000);
    draw(&h, None, "the list, on the way out");
}

#[test]
fn draws_every_kind_of_control() {
    let long = "An unreasonably long label for one control ".repeat(5);
    let mut all = json!([
        tap("tap"), toggle("toggle", "var.t"), level("level", "slider", "var.v"), level("gauge", "gauge", "var.v"),
        {"id": "held", "type": "button", "bindings": {"do": {"press": [{"mode": "hold_repeat"}]}}},
        {"id": "select", "type": "select", "options": [{"label": long, "value": "1"}],
            "bindings": {"show": {"value": {"key": "var.c"}}}},
        {"id": "empty", "type": "list"},
        {"id": "nav", "type": "page_nav", "target_page": "nest_a"},
        {"id": "light", "type": "status_led", "bindings": {"show": {"look": {"key": "var.t", "map": {"on": "#00ff00"}}}}},
        {"id": "label", "type": "label", "bindings": {"show": {"value": {"key": "var.l"}}}}]);
    for e in all.as_array_mut().unwrap() {
        e["label"] = json!(long);
    }
    let n = all.as_array().unwrap().len();
    for state in [json!({}), json!({"var.t": true, "var.v": 1e30, "var.c": "1", "var.l": long})] {
        let mut h = Hand::on(all.clone(), state);
        for _ in 0..=n {
            draw(&h, None, &h.focus());
            h.step(1);
        }
        for i in [2, 5] {
            h.step(i);
            h.click();
            draw(&h, None, "open");
            h.click();
            h.step(-i);
        }
        h.take(FromServer::Refused { control: None, message: long.clone() });
        draw(&h, None, "refused");
    }
}

#[test]
fn draws_the_volume_knob() {
    for (volume, mute) in [(json!(40), false), (json!(40), true), (Value::Null, false)] {
        let page = json!([level("f", "fader", "var.v"), toggle("mute", "var.m")]);
        draw(&Hand::on(page, json!({"var.v": volume, "var.m": mute})), None, "volume");
    }
}
