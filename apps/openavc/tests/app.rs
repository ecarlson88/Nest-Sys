//! Moving through pages, and pressing buttons.

mod common;

use common::*;
use nest_ui::Sound;
use openavc::app::{Stop, View};
use openavc::net::{FromServer, ToServer};
use serde_json::json;

#[test]
fn a_click_presses_and_lets_go() {
    let mut h = Hand::on(json!([tap("a"), tap("b")]), json!({}));
    h.click();
    assert_eq!(h.sent(), [press("a"), release("a")]);
    h.step(1);
    h.click();
    assert_eq!(h.sent(), [press("b"), release("b")]);
}

#[test]
fn a_hold_goes_to_the_list_and_never_presses() {
    let mut h = Hand::on(json!([tap("a"), tap("b")]), json!({}));
    h.hold(900);
    assert_eq!(h.app.view(), View::List { at: 0 });
    assert_eq!(h.sent(), []);
    h.click();
    assert_eq!(h.title(), "NEST_A");
    assert_eq!(h.sent(), []);
}

#[test]
fn the_last_stop_opens_the_list_and_the_stops_go_round() {
    let mut h = Hand::on(json!([tap("a"), tap("b")]), json!({}));
    h.step(2);
    assert_eq!(h.focus(), "");
    h.step(1);
    assert_eq!(h.focus(), "a");
    h.step(-1);
    h.click();
    assert_eq!(h.app.view(), View::List { at: 0 });
}

#[test]
fn a_toggle_goes_by_its_light() {
    let away = json!({"device.d.on": true, "device.d.presence": "offline"});
    for (state, first) in [
        (json!({"device.d.on": false}), press("t")),
        (json!({"device.d.on": true}), ToServer::ToggleOff("t".into())),
        (away, press("t")),
    ] {
        let mut h = Hand::on(json!([toggle("t", "device.d.on")]), state);
        h.click();
        assert_eq!(h.sent(), [first, release("t")]);
    }
}

#[test]
fn a_held_button_is_down_while_the_click_is() {
    let b = json!({"id": "up", "type": "button", "bindings": {"do": {"press": [{}], "release": [{}]}}});
    let mut h = Hand::on(json!([b]), json!({}));
    h.down();
    assert_eq!(h.sent(), [press("up")]);
    assert_eq!(h.app.held(), Some("up"));
    h.wait(5000);
    assert_eq!(h.sent(), []);
    h.up();
    assert_eq!(h.sent(), [release("up")]);
    assert_eq!((h.focus().as_str(), h.app.quit(), h.app.held()), ("up", false, None));
    h.click();
    assert_eq!(h.sent(), [press("up"), release("up")]);
}

#[test]
fn a_repeating_button_presses_again_while_held() {
    let b = json!({"id": "z", "type": "button", "bindings": {"do": {"press": [
        {"mode": "hold_repeat", "hold_repeat_ms": 200}]}}});
    let mut h = Hand::on(json!([b]), json!({}));
    h.hold(700);
    assert_eq!(h.sent(), [press("z"), press("z"), press("z"), press("z"), release("z")]);
    h.wait(1000);
    assert_eq!(h.sent(), []);
}

#[test]
fn three_seconds_leaves_from_everywhere() {
    let waiting = FromServer::Waiting { code: "562-103".into(), space: "Room".into() };
    let mut screens = vec![
        ("setup", Hand::new(None, None, None)),
        ("connecting", Hand::new(Some("av:8080"), None, None)),
        ("a page", Hand::on(json!([tap("a")]), json!({}))),
        ("no pages", Hand::with(json!([]), json!({}))),
    ];
    let mut h = Hand::new(Some("av:8080"), None, None);
    h.take(waiting);
    screens.push(("waiting", h));
    let mut h = Hand::on(json!([tap("a")]), json!({}));
    h.take(FromServer::Lost);
    h.wait(3000);
    assert_eq!(h.app.view(), View::Reconnecting);
    screens.push(("reconnecting", h));
    for (name, mut h) in screens {
        h.down();
        h.wait(2900);
        assert!(!h.app.quit(), "{name}");
        assert!(h.app.exit_progress() > 0.8, "{name}");
        h.wait(110);
        assert!(h.app.quit(), "{name}");
        assert_eq!(h.sent(), [], "{name}");
    }
}

#[test]
fn letting_go_early_stays() {
    let mut h = Hand::on(json!([tap("a")]), json!({}));
    h.hold(2000);
    h.wait(5000);
    assert!(!h.app.quit());
    assert_eq!(h.app.exit_progress(), 0.0);
}

#[test]
fn opens_where_it_was_left() {
    let two = json!([ui_page("nest_a", json!([])), ui_page("nest_b", json!([]))]);
    let mut h = Hand::new(Some("av:8080"), Some("nest_b"), None);
    h.connect(two.clone(), json!({}));
    assert_eq!(h.title(), "NEST_B");
    let mut h = Hand::new(Some("av:8080"), Some("nest_gone"), None);
    h.connect(two, json!({}));
    assert_eq!(h.title(), "NEST_A");
    assert_eq!(h.app.take_page_to_save(), None);
    h.hold(800);
    h.step(1);
    h.click();
    assert_eq!(h.title(), "NEST_B");
    assert_eq!(h.app.take_page_to_save(), Some("nest_b".into()));
    assert_eq!(h.app.take_page_to_save(), None);
}

#[test]
fn an_edit_keeps_the_page() {
    let mut h = Hand::on(json!([tap("a"), tap("b"), tap("c")]), json!({}));
    h.step(1);
    h.edit(json!([ui_page("nest_new", json!([])), ui_page("nest_a", json!([tap("a"), tap("b"), tap("c")]))]));
    assert_eq!((h.title().as_str(), h.focus().as_str()), ("NEST_A", "b"));
    h.edit(json!([ui_page("nest_a", json!([tap("a"), tap("c")]))]));
    assert_eq!(h.focus(), "c");
    h.click();
    assert_eq!(h.sent(), [press("c"), release("c")]);
    h.edit(json!([]));
    assert_eq!(h.app.view(), View::NoPages);
    h.click();
    assert_eq!(h.sent(), []);
}

#[test]
fn follows_the_server_to_a_page_it_shows() {
    let two = json!([ui_page("nest_a", json!([])), ui_page("nest_b", json!([]))]);
    let mut h = Hand::with(two, json!({}));
    h.take(FromServer::Go("main".into()));
    assert_eq!(h.title(), "NEST_A");
    h.take(FromServer::Go("nest_b".into()));
    assert_eq!(h.title(), "NEST_B");
}

#[test]
fn a_page_nav_opens_its_page_here() {
    let nav = json!({"id": "n", "type": "page_nav", "target_page": "nest_b"});
    let mut h = Hand::with(json!([ui_page("nest_a", json!([nav])), ui_page("nest_b", json!([]))]), json!({}));
    h.click();
    assert_eq!((h.title().as_str(), h.sent()), ("NEST_B", vec![]));
}

#[test]
fn the_first_touch_only_wakes() {
    let mut h = Hand::new(Some("av:8080"), None, Some(60_000));
    h.connect(json!([ui_page("nest_a", json!([tap("a"), tap("b")]))]), json!({}));
    h.wait(59_000);
    assert!(h.app.lit());
    h.wait(1_100);
    assert!(!h.app.lit());
    h.change("var.x", json!(1));
    assert!(!h.app.lit());
    h.click();
    assert!(h.app.lit());
    assert_eq!(h.sent(), []);
    h.wait(61_000);
    h.step(1);
    assert!(h.app.lit());
    assert_eq!(h.focus(), "a");
    h.click();
    assert_eq!(h.sent(), [press("a"), release("a")]);
}

#[test]
fn hides_controls_as_state_says() {
    let mut b = tap("b");
    b["bindings"]["show"] = json!({"visible_when": {"key": "var.on", "value": true}});
    let mut h = Hand::on(json!([tap("a"), b, tap("c")]), json!({"var.on": true}));
    h.step(1);
    assert_eq!(h.focus(), "b");
    h.change("var.on", json!(false));
    assert_eq!(h.focus(), "c");
    h.take(FromServer::Deleted(vec!["var.on".into()]));
    assert_eq!(h.focus(), "c");
}

#[test]
fn says_what_the_connection_is_doing() {
    let mut h = Hand::new(None, None, None);
    assert_eq!(h.app.view(), View::Setup);
    assert!(h.app.wants_setup());
    h.app.set_server("av:8080".into(), 0);
    assert_eq!(h.app.view(), View::Connecting);
    h.take(FromServer::Waiting { code: "562-103".into(), space: "Room".into() });
    assert_eq!(h.app.view(), View::Waiting { code: "562-103".into(), space: "Room".into() });
    for m in [FromServer::Denied, FromServer::Full, FromServer::NeedsHttps, FromServer::NotOpenAvc] {
        h.take(m);
        assert!(matches!(h.app.view(), View::Problem { .. }));
    }
    h.connect(json!([ui_page("nest_a", json!([tap("a")]))]), json!({}));
    assert_eq!(h.app.view(), View::Page { page: 0, stop: Stop::Control(0) });
    h.take(FromServer::Lost);
    h.wait(1900);
    assert!(matches!(h.app.view(), View::Page { .. }));
    h.wait(200);
    assert_eq!(h.app.view(), View::Reconnecting);
    h.connect(json!([ui_page("nest_a", json!([tap("a")]))]), json!({}));
    assert_eq!(h.focus(), "a");
}

#[test]
fn nothing_clicked_without_a_connection_is_sent() {
    let mut h = Hand::on(json!([tap("a")]), json!({}));
    h.take(FromServer::Lost);
    h.click();
    assert_eq!(h.sent(), []);
    assert!(h.app.take_sounds().contains(&Sound::End));
}

#[test]
fn the_server_can_be_changed_and_the_change_dropped() {
    let mut h = Hand::with(json!([]), json!({}));
    h.hold(800);
    assert_eq!(h.app.view(), View::List { at: 0 });
    h.click();
    assert_eq!(h.app.view(), View::Setup);
    assert!(h.app.wants_setup());
    h.hold(800);
    assert!(!h.app.wants_setup());
    assert_eq!(h.app.view(), View::List { at: 0 });
    h.click();
    h.app.set_server("other:8080".into(), h.now);
    assert!(!h.app.wants_setup());
    assert_eq!(h.app.view(), View::Connecting);
}

#[test]
fn the_list_stops_at_its_ends() {
    let mut h = Hand::on(json!([]), json!({}));
    h.hold(800);
    h.app.take_sounds();
    h.step(1);
    assert_eq!(h.app.view(), View::List { at: 1 });
    assert_eq!(h.app.take_sounds(), [Sound::Tick]);
    h.step(1);
    assert_eq!(h.app.view(), View::List { at: 1 });
    assert_eq!(h.app.take_sounds(), [Sound::End]);
}

#[test]
fn a_hold_leaves_whatever_the_server_says_meanwhile() {
    let waiting = FromServer::Waiting { code: "562-103".into(), space: "Room".into() };
    let mut h = Hand::new(Some("av:8080"), None, None);
    h.take(waiting.clone());
    h.down();
    h.wait(300);
    h.take(waiting.clone());
    h.wait(1000);
    h.take(waiting);
    h.wait(1750);
    assert!(h.app.quit());

    let mut h = Hand::on(json!([tap("a")]), json!({}));
    h.down();
    h.wait(300);
    h.take(FromServer::Lost);
    h.wait(2750);
    assert!(h.app.quit());
}

#[test]
fn a_click_only_fires_what_it_was_pressed_on() {
    // The button pressed is swapped for another while the click is down.
    let shows = |id: &str, on: bool| {
        let mut b = tap(id);
        b["bindings"]["show"] = json!({"visible_when": {"key": "var.on", "value": on}});
        b
    };
    let mut h = Hand::on(json!([shows("start", false), shows("shutdown", true)]), json!({"var.on": false}));
    h.down();
    h.change("var.on", json!(true));
    h.up();
    assert_eq!(h.sent(), []);
    assert_eq!(h.focus(), "shutdown");

    // The server moves the panel to another page.
    let two = json!([ui_page("nest_a", json!([tap("a")])), ui_page("nest_b", json!([tap("b")]))]);
    let mut h = Hand::with(two.clone(), json!({}));
    h.down();
    h.take(FromServer::Go("nest_b".into()));
    h.up();
    assert_eq!((h.title().as_str(), h.sent()), ("NEST_B", vec![]));

    // The page comes up under the click.
    let mut h = Hand::new(Some("av:8080"), None, None);
    h.down();
    h.connect(two, json!({}));
    h.up();
    assert_eq!(h.sent(), []);

    // An edit that keeps the control keeps the click.
    let mut h = Hand::on(json!([tap("a"), tap("b")]), json!({}));
    h.step(1);
    h.down();
    h.edit(json!([ui_page("nest_a", json!([tap("b"), tap("a")]))]));
    h.up();
    assert_eq!(h.sent(), [press("b"), release("b")]);
}

#[test]
fn a_hold_on_the_list_goes_back_to_what_was_there() {
    let waiting = FromServer::Waiting { code: "562-103".into(), space: "Room".into() };
    let mut h = Hand::new(Some("av:8080"), None, None);
    h.take(waiting);
    h.hold(800);
    assert_eq!(h.app.view(), View::List { at: 0 });
    h.hold(800);
    assert!(matches!(h.app.view(), View::Waiting { .. }));
    let mut h = Hand::on(json!([tap("a"), tap("b")]), json!({}));
    h.step(1);
    h.hold(800);
    h.hold(800);
    assert_eq!((h.focus().as_str(), h.sent()), ("b", vec![]));
}

#[test]
fn a_repeating_button_that_goes_stops() {
    let mut z = json!({"id": "z", "type": "button", "bindings": {"do": {"press": [
        {"mode": "hold_repeat", "hold_repeat_ms": 200}]}}});
    let mut h = Hand::on(json!([z, tap("a")]), json!({}));
    h.down();
    h.sent();
    h.edit(json!([ui_page("nest_a", json!([tap("a")]))]));
    h.wait(1000);
    h.up();
    assert_eq!(h.app.held(), None);
    assert_eq!(h.sent(), []);
    // Only hidden, it is let go but not pressed again.
    z["bindings"]["show"] = json!({"visible_when": {"key": "var.gone", "operator": "ne", "value": true}});
    let mut h = Hand::on(json!([z, tap("a")]), json!({}));
    h.down();
    h.sent();
    h.change("var.gone", json!(true));
    h.wait(1000);
    h.up();
    assert_eq!(h.sent(), [release("z")]);
}
