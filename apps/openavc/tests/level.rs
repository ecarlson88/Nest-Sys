//! A level's travel, scaling and send rate.

use openavc::level::{Scale, Sender};
use serde_json::{json, Value};

fn scale(v: Value) -> Scale {
    Scale::from_json(&v)
}

#[test]
fn follows_openavcs_scale_cases() {
    let all: Value = serde_json::from_str(include_str!("data/level_scale_cases.json")).unwrap();
    for c in all["cases"].as_array().unwrap() {
        let s = Scale::from_json(&c["element"]);
        for pair in c["pairs"].as_array().unwrap() {
            let (shown, device) = (pair[0].as_f64().unwrap(), &pair[1]);
            let got = s.reading(Some(device)).unwrap();
            assert!((got - shown).abs() < 1e-6, "{}: {device} reads {got}, not {shown}", c["name"]);
        }
        let start = c["pairs"][0][0].as_f64().unwrap();
        let ends = [s.turn(start, -1000), s.turn(start, 1000)];
        assert_eq!(json!(ends), json!([c["ends"][0].as_f64(), c["ends"][1].as_f64()]), "{}", c["name"]);
    }
}

#[test]
fn a_detent_is_a_hundredth_of_the_travel_and_at_least_a_step() {
    let fine = scale(json!({"type": "slider", "min": 0, "max": 100, "step": 1}));
    assert_eq!(fine.turn(50.0, 1), 51.0);
    assert_eq!(fine.turn(50.0, -3), 47.0);
    let coarse = scale(json!({"type": "slider", "min": 0, "max": 10, "step": 1}));
    assert_eq!(coarse.turn(5.0, 1), 6.0);
    assert_eq!(coarse.turn(5.0, -1), 4.0);
    assert_eq!(coarse.turn(10.0, 1), 10.0);
}

#[test]
fn a_logarithmic_level_moves_finely_at_the_bottom() {
    let s = scale(json!({"type": "fader", "min": 0, "max": 100, "step": 0.1, "response": "logarithmic"}));
    assert!((s.fraction(100.0) - 1.0).abs() < 1e-6);
    assert!(s.fraction(3.1) > 0.45 && s.fraction(3.1) < 0.55);
    assert!(s.turn(1.0, 1) - 1.0 < s.turn(80.0, 1) - 80.0);
    assert!(s.turn(0.0, 1) > 0.0);
}

#[test]
fn a_reading_that_is_no_number_is_unknown() {
    let s = scale(json!({"type": "slider"}));
    assert_eq!(s.reading(None), None);
    assert_eq!(s.reading(Some(&json!(true))), None);
    assert_eq!(s.reading(Some(&json!("loud"))), None);
    assert_eq!(s.reading(Some(&json!(" 12.5 "))), Some(12.5));
}

#[test]
fn survives_a_range_of_nothing() {
    let flat = scale(json!({"type": "fader", "min": 5, "max": 5, "step": 0}));
    assert_eq!(flat.turn(5.0, 3), 5.0);
    assert!(flat.fraction(5.0).is_finite());
    let odd = scale(json!({"type": "slider", "min": 0, "max": 100, "step": -1, "response_db_range": 1e9,
        "response": "logarithmic", "display_decimals": 4000}));
    assert!(odd.turn(50.0, 1).is_finite());
    assert!(odd.text(50.0).len() < 40);
}

#[test]
fn says_its_value_with_its_unit() {
    let mut e = json!({"type": "slider", "step": 1, "unit": "%"});
    assert_eq!(scale(e.clone()).text(33.4), "33 %");
    e["display_decimals"] = json!(2);
    assert_eq!(scale(e).text(33.4), "33.40 %");
    assert_eq!(scale(json!({"type": "fader", "unit": "dB"})).text(-12.5), "-12.5 dB");
    assert_eq!(scale(json!({"type": "fader"})).text(-0.01), "0.0");
}

#[test]
fn sends_at_the_rate_and_always_the_last() {
    let mut tx = Sender::new(100, false);
    tx.set(1.0, 0);
    assert_eq!(tx.due(0), Some(1.0));
    tx.set(2.0, 10);
    tx.set(3.0, 20);
    assert_eq!(tx.due(20), None);
    assert_eq!(tx.due(100), Some(3.0));
    assert_eq!(tx.due(300), None);
    tx.set(4.0, 310);
    assert_eq!(tx.finish(), Some(4.0));
    assert_eq!(tx.finish(), None);
}

#[test]
fn waits_for_the_ring_to_rest() {
    let mut rest = Sender::new(100, true);
    rest.set(1.0, 0);
    rest.set(2.0, 300);
    assert_eq!(rest.due(600), None);
    assert_eq!(rest.due(700), Some(2.0));
    rest.set(3.0, 800);
    assert_eq!(rest.finish(), Some(3.0));
    assert_eq!(rest.due(5000), None);
}
