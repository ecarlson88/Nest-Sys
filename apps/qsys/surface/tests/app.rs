//! The app on the design Designer's emulation described
//! (apps/qsys/qsys/tests/data/designer), driven as the ring and click would.

use qsys::{Change, Component, Control, Discovered, Widget, PREFIX};
use serde_json::{json, Value};
use surface::app::{App, Layout, Mode, Set, Settings, SETTINGS};
use surface::canvas::{Canvas, FACE};
use surface::input::Event::{self, *};
use surface::render::render;

fn load(fixture: &str) -> Value {
    serde_json::from_str(fixture).unwrap()
}

fn design() -> App {
    let comps = load(include_str!("../../qsys/tests/data/designer/components.json"));
    let kind = |name: &str| {
        comps.as_array().unwrap().iter().find(|c| c["Name"] == name).unwrap()["Type"].as_str().map(str::to_owned)
    };
    let controls = |fixture: &str| -> Vec<Control> {
        load(fixture)["Controls"].as_array().unwrap().iter().map(|c| Control::from_json(c).unwrap()).collect()
    };
    let mut combo = controls(include_str!("../../qsys/tests/data/designer/controls_Nest_Combo.json"));
    // As Transport::list fills it in from Component.Get.
    let get = load(include_str!("../../qsys/tests/data/designer/get_Nest_Combo_Control.json"));
    let choices: Vec<String> = serde_json::from_value(get["Controls"][0]["Choices"].clone()).unwrap();
    combo.iter_mut().find(|c| c.name == "Control").unwrap().choices = Some(choices);
    let found = vec![
        Discovered {
            component: Component { name: "NEST_Panel".into(), kind: kind("NEST_Panel") },
            controls: controls(include_str!("../../qsys/tests/data/designer/controls_NEST_Panel.json")),
        },
        Discovered {
            component: Component { name: "NEST_Zone1".into(), kind: kind("NEST_Zone1") },
            controls: controls(include_str!("../../qsys/tests/data/designer/controls_NEST_Zone1.json")),
        },
        Discovered { component: Component { name: "Nest_Combo".into(), kind: kind("Nest_Combo") }, controls: combo },
    ];
    App::new(found, PREFIX)
}

fn run(app: &mut App, events: &[Event]) -> Vec<Set> {
    let now = app.last_input_ms;
    events.iter().flat_map(|e| app.handle(*e, now)).collect()
}

fn set(component: &str, control: &str, value: Value) -> Set {
    Set { component: component.into(), control: control.into(), value }
}

fn focused(app: &App) -> &str {
    &app.focused().unwrap().control.name
}

/// Opens a screen through the list of components.
fn open(app: &mut App, title: &str) {
    run(app, &[Down, Hold, Up]);
    let Mode::Menu { focus } = app.mode else { panic!("no menu") };
    let target = app.screens.iter().position(|s| s.title == title).unwrap() as i32;
    run(app, &[Turn(target - focus as i32), Down, Up, Click]);
    assert_eq!(app.current().unwrap().title, title);
    assert_eq!(app.mode, Mode::Browse);
}

#[test]
fn has_a_screen_per_component_without_script_internals() {
    let app = design();
    let titles: Vec<&str> = app.screens.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Panel", "Zone1", "Combo"]);
    let combo: Vec<(&str, &Widget)> =
        app.screens[2].items.iter().map(|i| (i.control.name.as_str(), &i.widget)).collect();
    assert_eq!(combo.len(), 1);
    assert_eq!(combo[0].0, "Control");
    assert!(matches!(combo[0].1, Widget::Picker { .. }));
    // A gain is a volume knob: its gain and mute, its bypass followed.
    assert!(matches!(app.screens[1].layout, Layout::Volume { .. }));
    assert_eq!(app.watched()[1], ("NEST_Zone1".into(), vec!["gain".into(), "mute".into(), "bypass".into()]));
}

#[test]
fn the_ring_moves_between_controls_and_wraps() {
    let mut app = design();
    assert_eq!(focused(&app), "led.1");
    run(&mut app, &[Turn(1)]);
    assert_eq!(focused(&app), "meter.1");
    run(&mut app, &[Turn(-2)]);
    assert!(app.focused().is_none() && app.on_components_stop(), "after the last control");
    run(&mut app, &[Turn(-1)]);
    assert_eq!(focused(&app), "trigger.1");
    run(&mut app, &[Turn(2)]);
    assert_eq!(focused(&app), "led.1", "wraps past the Components stop");
}

#[test]
fn the_components_stop_opens_the_list() {
    let mut app = design();
    run(&mut app, &[Turn(-1)]);
    assert!(app.on_components_stop());
    assert!(run(&mut app, &[Down, Up, Click]).is_empty());
    assert_eq!(app.mode, Mode::Menu { focus: 0 });
}

#[test]
fn a_screen_of_only_a_momentary_can_still_be_left() {
    let momentary = Control::from_json(&json!({"Name": "momentary.1", "Type": "Boolean", "Value": false,
                                               "Direction": "Read/Write"}))
    .unwrap();
    let found = vec![Discovered {
        component: Component { name: "NEST_Talk".into(), kind: Some("custom_controls".into()) },
        controls: vec![momentary],
    }];
    let mut app = App::new(found, PREFIX);
    assert!(run(&mut app, &[Down, Hold]).len() == 1, "pressed, and the hold keeps it pressed");
    assert_eq!(app.mode, Mode::Browse);
    run(&mut app, &[Up, Turn(1)]);
    assert!(app.on_components_stop());
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.mode, Mode::Menu { focus: 0 });
}

#[test]
fn a_click_flips_a_toggle_and_fires_a_trigger() {
    let mut app = design();
    run(&mut app, &[Turn(5)]);
    assert_eq!(focused(&app), "toggle.1");
    assert_eq!(run(&mut app, &[Down, Up, Click]), [set("NEST_Panel", "toggle.1", json!(true))]);
    assert!(app.focused().unwrap().control.is_on());
    assert_eq!(run(&mut app, &[Down, Up, Click]), [set("NEST_Panel", "toggle.1", json!(false))]);
    run(&mut app, &[Turn(1)]);
    app.handle(Click, 1_000);
    assert!(app.flash.is_some(), "a fired trigger flashes");
    assert!(!app.tick(1_100));
    assert!(app.tick(1_000 + surface::app::FLASH_MS));
    assert!(app.flash.is_none());
    assert_eq!(app.handle(Click, 2_000), [set("NEST_Panel", "trigger.1", json!(1))]);
}

#[test]
fn indicators_do_nothing_when_clicked() {
    let mut app = design();
    for _ in 0..2 {
        assert!(run(&mut app, &[Down, Up, Click]).is_empty(), "{}", focused(&app));
        run(&mut app, &[Turn(1)]);
    }
}

#[test]
fn a_gain_turns_with_the_ring_and_mutes_with_a_click() {
    let mut app = design();
    open(&mut app, "Zone1");
    // 0 dB in the fixture of -100..20 dB is 83%; a detent is 1% (1.2 dB),
    // sent at once.
    let gain = |app: &App| surface::app::percent(&app.current().unwrap().items[0].control);
    assert_eq!(gain(&app), Some(83));
    assert_eq!(run(&mut app, &[Turn(-1)]), [set("NEST_Zone1", "gain", json!(-1.6))]);
    assert_eq!(gain(&app), Some(82));
    assert_eq!(run(&mut app, &[Turn(3)]), [set("NEST_Zone1", "gain", json!(2.0))]);
    assert_eq!(run(&mut app, &[Turn(500)]), [set("NEST_Zone1", "gain", json!(20.0))]);
    assert_eq!(gain(&app), Some(100));
    assert_eq!(run(&mut app, &[Down, Up, Click]), [set("NEST_Zone1", "mute", json!(true))]);
    assert!(app.current().unwrap().muted());
    assert_eq!(run(&mut app, &[Down, Up, Click]), [set("NEST_Zone1", "mute", json!(false))]);
    // Muted, a turn unmutes and leaves the level; the next turn moves it.
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(run(&mut app, &[Turn(-1)]), [set("NEST_Zone1", "mute", json!(false))]);
    assert!(!app.current().unwrap().muted());
    assert_eq!(run(&mut app, &[Turn(-1)]), [set("NEST_Zone1", "gain", json!(18.8))]);
    assert_eq!(app.mode, Mode::Browse, "no editing on a volume screen");
    run(&mut app, &[Down, Hold, Up]);
    assert_eq!(app.mode, Mode::Menu { focus: 1 });
}

fn knobs() -> App {
    let knob = Control::from_json(&json!({"Name": "knob.1", "Type": "Float", "Value": 5.0, "ValueMin": 0.0,
                                          "ValueMax": 10.0, "Direction": "Read/Write"}))
    .unwrap();
    let led = Control::from_json(&json!({"Name": "led.1", "Type": "Boolean", "Value": false,
                                         "Direction": "Read/Write"}))
    .unwrap();
    App::new(
        vec![Discovered {
            component: Component { name: "NEST_Knobs".into(), kind: Some("custom_controls".into()) },
            controls: vec![knob, led],
        }],
        PREFIX,
    )
}

#[test]
fn a_dial_steps_while_editing_and_stays_in_range() {
    let mut app = knobs();
    assert_eq!(focused(&app), "knob.1");
    assert!(run(&mut app, &[Turn(1), Turn(-1)]).is_empty(), "not editing yet");
    run(&mut app, &[Down, Up, Click]);
    assert!(matches!(app.mode, Mode::Edit { .. }));
    // A range of 10: steps of 0.1.
    assert_eq!(run(&mut app, &[Turn(-1)]), [set("NEST_Knobs", "knob.1", json!(4.9))]);
    assert_eq!(run(&mut app, &[Turn(500)]), [set("NEST_Knobs", "knob.1", json!(10.0))]);
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.mode, Mode::Browse);
    run(&mut app, &[Turn(1)]);
    assert_eq!(focused(&app), "led.1", "the ring moves on again");
}

#[test]
fn a_lone_combo_box_scrolls_at_once_and_a_click_selects() {
    let mut app = design();
    open(&mut app, "Combo");
    assert_eq!(app.current().unwrap().layout, Layout::Selector { item: 0 });
    assert!(run(&mut app, &[Down, Up, Click]).is_empty(), "a click at rest does nothing");
    // Streaming in the fixture: three on is Laptop, nothing sent yet.
    assert!(run(&mut app, &[Turn(3)]).is_empty());
    assert_eq!(app.mode, Mode::Edit { choice: 2 });
    assert_eq!(run(&mut app, &[Down, Up, Click]), [set("Nest_Combo", "Control", json!("Laptop"))]);
    assert_eq!(app.mode, Mode::Browse);
    assert_eq!(app.focused().unwrap().control.string.as_deref(), Some("Laptop"));
    // Scrolling again starts from Laptop; a hold drops it and opens the list.
    run(&mut app, &[Turn(1)]);
    assert_eq!(app.mode, Mode::Edit { choice: 3 });
    assert!(run(&mut app, &[Down, Hold, Up]).is_empty());
    assert_eq!(app.mode, Mode::Menu { focus: 2 });
    assert_eq!(app.screens[2].items[0].control.string.as_deref(), Some("Laptop"));
}

/// A text controller with a combo box and a button beside it.
fn combo_and_button() -> App {
    let mut combo = Control::from_json(&json!({"Name": "source", "Type": "Text", "String": "B",
                                               "Direction": "Read/Write"}))
    .unwrap();
    combo.choices = Some(vec!["A".into(), "B".into(), "C".into()]);
    let go = Control::from_json(&json!({"Name": "go", "Type": "Trigger", "Value": 0.0,
                                        "Direction": "Read/Write"}))
    .unwrap();
    App::new(
        vec![Discovered {
            component: Component { name: "NEST_Room".into(), kind: Some("device_controller_script".into()) },
            controls: vec![combo, go],
        }],
        PREFIX,
    )
}

#[test]
fn a_combo_box_beside_other_controls_opens_with_a_click() {
    let mut app = combo_and_button();
    assert_eq!(app.current().unwrap().layout, Layout::Controls);
    assert_eq!(focused(&app), "source");
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.mode, Mode::Edit { choice: 1 }, "on the current choice, B");
    assert!(run(&mut app, &[Turn(1)]).is_empty(), "nothing sent while choosing");
    assert_eq!(run(&mut app, &[Down, Up, Click]), [set("NEST_Room", "source", json!("C"))]);
    run(&mut app, &[Down, Up, Click, Turn(1), Down, Hold, Up]);
    assert_eq!(app.mode, Mode::Browse, "a hold cancels");
    assert_eq!(app.focused().unwrap().control.string.as_deref(), Some("C"));
    run(&mut app, &[Turn(1)]);
    assert_eq!(focused(&app), "go", "the ring moves between controls");
}

#[test]
fn a_momentary_is_on_while_held_and_never_left_on() {
    let mut app = design();
    run(&mut app, &[Turn(2)]);
    assert_eq!(focused(&app), "momentary.1");
    assert_eq!(run(&mut app, &[Down]), [set("NEST_Panel", "momentary.1", json!(true))]);
    // Held long: still pressed, no menu.
    assert!(run(&mut app, &[Hold]).is_empty());
    assert_eq!(app.mode, Mode::Browse);
    assert_eq!(run(&mut app, &[Up]), [set("NEST_Panel", "momentary.1", json!(false))]);
    // Pressed, then the ring turned away: the release still turns it off.
    run(&mut app, &[Down, Turn(1)]);
    assert_eq!(run(&mut app, &[Up]), [set("NEST_Panel", "momentary.1", json!(false))]);
}

#[test]
fn the_list_of_components_opens_and_closes() {
    let mut app = design();
    run(&mut app, &[Down, Hold, Up]);
    assert_eq!(app.mode, Mode::Menu { focus: 0 });
    // The list stops at its ends, bouncing: nothing before the first...
    run(&mut app, &[Turn(-1)]);
    assert_eq!(app.mode, Mode::Menu { focus: 0 });
    assert_eq!(app.bump.map(|(dir, _)| dir), Some(-1));
    // ...and Settings last, after Combo.
    run(&mut app, &[Turn(3)]);
    assert_eq!(app.mode, Mode::Menu { focus: SETTINGS });
    run(&mut app, &[Turn(1)]);
    assert_eq!(app.mode, Mode::Menu { focus: SETTINGS });
    assert_eq!(app.bump.map(|(dir, _)| dir), Some(1));
    run(&mut app, &[Turn(-1)]);
    assert_eq!(app.mode, Mode::Menu { focus: 2 });
    run(&mut app, &[Down, Hold, Up]);
    assert_eq!(app.mode, Mode::Menu { focus: 2 }, "a hold does nothing in the list");
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.mode, Mode::Browse);
    assert_eq!(app.current().unwrap().title, "Combo");
}

#[test]
fn applies_the_cores_changes_as_designer_sends_them() {
    let mut app = design();
    let poll = load(include_str!("../../qsys/tests/data/designer/poll_combo.json"));
    app.apply(&Change::from_json(&poll[0]).unwrap());
    let combo = &app.screens[2].items[0].control;
    assert_eq!(combo.value, json!("Mic 2"), "text from String, not the 0.0 Value");

    let on = json!({"Component": "NEST_Zone1", "Name": "mute", "String": "muted", "Value": 1.0, "Legend": "Mute"});
    app.apply(&Change::from_json(&on).unwrap());
    let mute = app.screens[1].items.iter().find(|i| i.control.name == "mute").unwrap();
    assert!(mute.control.is_on());
    assert_eq!(mute.label, "Mute");

    let new_list =
        json!({"Component": "Nest_Combo", "Name": "Control", "String": "A", "Value": 0.0, "Choices": ["A", "B"]});
    app.apply(&Change::from_json(&new_list).unwrap());
    assert_eq!(app.screens[2].items[0].widget, Widget::Picker { choices: vec!["A".into(), "B".into()] });
}

#[test]
fn renders_every_control_in_every_mode() {
    let mut app = design();
    let mut canvas = Canvas::new(FACE);
    for screen in 0..app.screens.len() {
        app.screen = screen;
        // Every control and the Components stop.
        for focus in 0..=app.screens[screen].items.len() {
            app.focus = focus;
            for mode in [Mode::Browse, Mode::Edit { choice: 1 }, Mode::Menu { focus: screen }] {
                app.mode = mode;
                render(&app, &mut canvas);
                assert_eq!(canvas.get(0, 0), 0, "outside the circle stays black");
            }
        }
    }
    app.screens.clear();
    render(&app, &mut canvas);
}

#[test]
fn a_gain_snaps_an_odd_value_onto_whole_percents() {
    let mut app = design();
    open(&mut app, "Zone1");
    // -59.36 dB is 33.9%, shown 34%; a detent down is 33%, -60.4 dB.
    let gain = json!({"Component": "NEST_Zone1", "Name": "gain", "String": "-59.4dB", "Value": -59.36000061});
    app.apply(&Change::from_json(&gain).unwrap());
    assert_eq!(surface::app::percent(&app.current().unwrap().items[0].control), Some(34));
    assert_eq!(run(&mut app, &[Turn(-1)]), [set("NEST_Zone1", "gain", json!(-60.4))]);
}

#[test]
fn editing_ends_after_five_seconds_without_input() {
    let mut app = knobs();
    app.handle(Click, 1_000);
    assert!(matches!(app.mode, Mode::Edit { .. }));
    assert!(!app.tick(5_999), "turns and clicks keep it open");
    app.handle(Turn(1), 5_000);
    assert!(!app.tick(9_999));
    assert!(app.tick(10_000));
    assert_eq!(app.mode, Mode::Browse);
    // Turning now moves to the next control instead of changing the knob.
    assert!(app.handle(Turn(1), 10_500).is_empty());
    assert_eq!(focused(&app), "led.1");
    assert!(!app.tick(30_000), "browsing does not time out");
}

#[test]
fn a_timed_out_picker_sends_nothing() {
    let mut app = design();
    open(&mut app, "Combo");
    app.handle(Turn(1), 100);
    assert!(matches!(app.mode, Mode::Edit { .. }));
    assert!(app.tick(5_100));
    assert_eq!(app.mode, Mode::Browse);
    assert_eq!(app.focused().unwrap().control.string.as_deref(), Some("Streaming"));
}

fn change(v: Value) -> Change {
    Change::from_json(&v).unwrap()
}

#[test]
fn invisible_and_disabled_controls_are_skipped() {
    let mut app = design();
    let hide = |name: &str, flag: &str, on: bool| {
        change(json!({"Component": "NEST_Panel", "Name": name, "String": "false", "Value": 0.0, flag: on}))
    };
    app.apply(&hide("meter.1", "Invisible", true));
    app.apply(&hide("momentary.1", "Disabled", true));
    run(&mut app, &[Turn(1)]);
    assert_eq!(focused(&app), "text.1", "meter and momentary skipped");
    // The focused control hidden: the focus moves on to the next.
    app.apply(&hide("text.1", "Invisible", true));
    assert_eq!(focused(&app), "text.display.1");
    app.apply(&hide("meter.1", "Invisible", false));
    run(&mut app, &[Turn(-1)]);
    assert_eq!(focused(&app), "meter.1", "shown again");
}

#[test]
fn a_bypassed_component_is_left_out() {
    let mut app = design();
    open(&mut app, "Zone1");
    let bypass = |on: f64| change(json!({"Component": "NEST_Zone1", "Name": "bypass", "String": "", "Value": on}));
    app.apply(&bypass(1.0));
    assert_eq!(app.current().unwrap().title, "Panel", "moved off the bypassed screen");
    assert_eq!(app.shown_screens(), [0, 2]);
    run(&mut app, &[Down, Hold, Up, Turn(1)]);
    assert_eq!(app.mode, Mode::Menu { focus: 2 }, "the list skips it");
    app.apply(&bypass(0.0));
    assert_eq!(app.shown_screens(), [0, 1, 2]);
}

#[test]
fn nothing_shown_when_everything_is_hidden() {
    let mut app = knobs();
    for name in ["knob.1", "led.1"] {
        app.apply(&change(
            json!({"Component": "NEST_Knobs", "Name": name, "String": "", "Value": 0.0, "Invisible": true}),
        ));
    }
    assert!(app.current().is_none());
    assert!(run(&mut app, &[Turn(1), Down, Up, Click]).is_empty());
    render(&app, &mut Canvas::new(FACE));
}

#[test]
fn settings_close_the_list_and_switch_the_hints() {
    let mut app = design();
    run(&mut app, &[Down, Hold, Up]);
    assert_eq!(*app.menu_entries().last().unwrap(), SETTINGS, "Settings ends the list");
    run(&mut app, &[Turn(3)]);
    assert_eq!(app.mode, Mode::Menu { focus: SETTINGS });
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.mode, Mode::Settings { focus: 0 });
    assert!(app.settings.hints);
    run(&mut app, &[Down, Up, Click]);
    assert!(!app.settings.hints, "a click switches the helper text");
    // The idle delay steps 1 min, 5 min, never, 30 s; the clock switches.
    assert_eq!(app.settings.idle_s, Some(60));
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert_eq!(app.settings.idle_s, Some(300));
    run(&mut app, &[Down, Up, Click, Down, Up, Click]);
    assert_eq!(app.settings.idle_s, Some(30));
    // Screen off steps 15 min, never, 1 min, 5 min; brightness 25%, 50%.
    assert_eq!(app.settings.screen_off_s, Some(300));
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert_eq!(app.settings.screen_off_s, Some(900));
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.settings.screen_off_s, None);
    assert_eq!(app.settings.brightness, 100);
    run(&mut app, &[Turn(1), Down, Up, Click, Down, Up, Click]);
    assert_eq!(app.settings.brightness, 50);
    assert!(app.settings.sounds);
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert!(!app.settings.sounds, "a click switches the sounds");
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert!(app.settings.clock24);
    // Network, and back.
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert_eq!(app.mode, Mode::Network);
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.mode, Mode::Settings { focus: 6 });
    // The last row, and a hold, go back to the list.
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert_eq!(app.mode, Mode::Menu { focus: SETTINGS });
    run(&mut app, &[Down, Up, Click, Down, Hold, Up]);
    assert_eq!(app.mode, Mode::Menu { focus: SETTINGS });
}

#[test]
fn settings_are_reachable_with_nothing_to_show() {
    let mut app = App::new(Vec::new(), PREFIX);
    assert!(app.current().is_none());
    run(&mut app, &[Down, Hold, Up]);
    assert_eq!(app.mode, Mode::Menu { focus: SETTINGS });
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert_eq!(app.mode, Mode::Settings { focus: 0 });
    let mut canvas = Canvas::new(FACE);
    for mode in [Mode::Menu { focus: SETTINGS }, Mode::Settings { focus: 2 }, Mode::Network] {
        app.mode = mode;
        render(&app, &mut canvas);
    }
}

#[test]
fn settings_survive_a_round_trip_through_json() {
    let s = Settings { hints: false, idle_s: None, clock24: true, screen_off_s: None, brightness: 50, sounds: false };
    assert_eq!(Settings::from_json(&s.to_json()), s);
    let s = Settings {
        hints: true,
        idle_s: Some(300),
        clock24: false,
        screen_off_s: Some(900),
        brightness: 100,
        sounds: true,
    };
    assert_eq!(Settings::from_json(&s.to_json()), s);
    assert_eq!(Settings::from_json(&json!({})), Settings::default(), "missing fields keep defaults");
}

#[test]
fn goes_idle_after_the_delay_and_the_first_input_only_wakes() {
    let mut app = design();
    open(&mut app, "Zone1");
    app.handle(Turn(1), 1_000);
    assert!(!app.tick(60_999));
    assert!(app.tick(61_000), "a minute without input");
    assert!(app.idle);
    // A turn wakes it and changes nothing.
    assert!(app.handle(Turn(5), 70_000).is_empty());
    assert!(!app.idle);
    assert_eq!(app.current().unwrap().title, "Zone1", "back where it was");
    // Idle again: a click wakes it, and its release and click are dropped.
    app.tick(200_000);
    assert!(app.idle);
    assert!(app.handle(Down, 200_100).is_empty());
    assert!(app.handle(Up, 200_200).is_empty());
    assert!(app.handle(Click, 200_200).is_empty(), "the waking click does not mute");
    assert!(!app.current().unwrap().muted());
    // The next click acts.
    assert_eq!(app.handle(Click, 201_000), [set("NEST_Zone1", "mute", json!(true))]);
}

#[test]
fn never_idle_when_set_so_or_while_a_momentary_is_held() {
    let mut app = design();
    app.settings.idle_s = None;
    app.settings.screen_off_s = None;
    assert!(!app.tick(10_000_000));
    app.settings.screen_off_s = Some(60);
    app.settings.idle_s = Some(30);
    run(&mut app, &[Turn(2), Down]);
    assert_eq!(focused(&app), "momentary.1");
    assert!(!app.tick(100_000), "held down, it stays awake");
}

#[test]
fn renders_the_home_screen() {
    let mut app = design();
    app.idle = true;
    app.clock = surface::app::Clock { hour: 15, minute: 7, date: "Thursday 13 November".into() };
    let mut canvas = Canvas::new(FACE);
    render(&app, &mut canvas);
    app.settings.clock24 = true;
    render(&app, &mut canvas);
}

#[test]
fn names_controls_readably() {
    use surface::app::pretty_name;
    let panel = ["led.1", "meter.1", "momentary.1", "text.1", "text.display.1", "toggle.1", "trigger.1"];
    let names: Vec<String> = panel.iter().map(|n| pretty_name(n, &panel)).collect();
    assert_eq!(names, ["LED", "Meter", "Momentary", "Text", "Display", "Toggle", "Trigger"]);
    let two = ["toggle.1", "toggle.2"];
    assert_eq!(pretty_name("toggle.2", &two), "Toggle 2", "the index kept when shared");
    assert_eq!(pretty_name("gain", &["gain"]), "Gain");
    assert_eq!(pretty_name("Control", &["Control"]), "Control");
    assert_eq!(pretty_name("input_level", &[]), "Input Level");
    // The design's Legend wins.
    let mut app = design();
    let legend =
        json!({"Component": "NEST_Panel", "Name": "toggle.1", "String": "false", "Value": 0.0, "Legend": "Lights"});
    app.apply(&Change::from_json(&legend).unwrap());
    assert_eq!(app.screens[0].items.iter().find(|i| i.control.name == "toggle.1").unwrap().label, "Lights");
}

/// A text controller like apps/qsys/tools/test_bed.lua's: a Level with its Mute.
fn test_bed(extra: Vec<Control>) -> App {
    let c = |v: Value| Control::from_json(&v).unwrap();
    let mut controls = vec![
        c(json!({"Name": "Lights", "Type": "Boolean", "Value": false, "Direction": "Read/Write"})),
        c(json!({"Name": "Level", "Type": "Float", "Value": 0.0, "ValueMin": -100.0, "ValueMax": 20.0,
                 "String": "0dB", "Direction": "Read/Write"})),
        c(json!({"Name": "Mute", "Type": "Boolean", "Value": false, "Direction": "Read/Write"})),
        c(json!({"Name": "Doorbell", "Type": "Trigger", "Value": 0.0, "Direction": "Read/Write"})),
    ];
    controls.extend(extra);
    App::new(
        vec![Discovered {
            component: Component { name: "NEST_Test_Bed".into(), kind: Some("device_controller_script".into()) },
            controls,
        }],
        PREFIX,
    )
}

#[test]
fn a_mute_folds_into_the_level_beside_it() {
    let app = test_bed(Vec::new());
    let s = app.current().unwrap();
    let names: Vec<&str> = s.stops().iter().filter_map(|&i| s.items.get(i)).map(|i| i.control.name.as_str()).collect();
    assert_eq!(names, ["Lights", "Level", "Doorbell"], "Mute is not a stop of its own");
    let level = s.items.iter().find(|i| i.control.name == "Level").unwrap();
    assert_eq!(level.mute.map(|m| s.items[m].control.name.as_str()), Some("Mute"));
}

#[test]
fn a_level_turns_in_percent_mutes_with_a_click_and_closes_with_a_hold() {
    let mut app = test_bed(Vec::new());
    run(&mut app, &[Turn(1)]);
    assert_eq!(focused(&app), "Level");
    assert!(run(&mut app, &[Turn(1), Turn(-1)]).is_empty(), "browsing passes over it");
    run(&mut app, &[Down, Up, Click]);
    assert!(matches!(app.mode, Mode::Edit { .. }));
    // 0 dB of -100..20 is 83%; a detent is 1%.
    assert_eq!(run(&mut app, &[Turn(-1)]), [set("NEST_Test_Bed", "Level", json!(-1.6))]);
    assert_eq!(run(&mut app, &[Down, Up, Click]), [set("NEST_Test_Bed", "Mute", json!(true))]);
    assert!(matches!(app.mode, Mode::Edit { .. }), "a click mutes, and stays");
    assert!(app.current().unwrap().level_muted(app.focus));
    // Muted, a turn unmutes and leaves the level.
    assert_eq!(run(&mut app, &[Turn(3)]), [set("NEST_Test_Bed", "Mute", json!(false))]);
    assert_eq!(run(&mut app, &[Turn(3)]), [set("NEST_Test_Bed", "Level", json!(2.0))]);
    run(&mut app, &[Down, Hold, Up]);
    assert_eq!(app.mode, Mode::Browse, "a hold closes it");
    run(&mut app, &[Turn(1)]);
    assert_eq!(focused(&app), "Doorbell");
}

#[test]
fn a_level_closes_after_five_quiet_seconds() {
    let mut app = test_bed(Vec::new());
    app.handle(Turn(1), 0);
    app.handle(Click, 100);
    assert!(app.tick(5_100));
    assert_eq!(app.mode, Mode::Browse);
}

#[test]
fn a_mute_folds_into_the_dial_named_level_among_several() {
    let c = |v: Value| Control::from_json(&v).unwrap();
    let mut app = test_bed(vec![c(json!({"Name": "Bass", "Type": "Float", "Value": 0.0, "ValueMin": -12.0,
                                         "ValueMax": 12.0, "Direction": "Read/Write"}))]);
    let s = app.current().unwrap();
    let with_mute: Vec<&str> = s.items.iter().filter(|i| i.mute.is_some()).map(|i| i.control.name.as_str()).collect();
    assert_eq!(with_mute, ["Level"]);
    // Bass stays an ordinary dial.
    let bass = s.items.iter().position(|i| i.control.name == "Bass").unwrap();
    app.focus = bass;
    app.handle(Click, 0);
    assert!(app.handle(Click, 10).is_empty(), "a click closes an ordinary dial");
    assert_eq!(app.mode, Mode::Browse);
    let mut canvas = Canvas::new(FACE);
    app.focus = 1;
    for mode in [Mode::Browse, Mode::Edit { choice: 0 }] {
        app.mode = mode;
        render(&app, &mut canvas);
    }
}

#[test]
fn only_a_toggle_named_mute_folds() {
    let c = |v: Value| Control::from_json(&v).unwrap();
    let app = App::new(
        vec![Discovered {
            component: Component { name: "NEST_X".into(), kind: Some("device_controller_script".into()) },
            controls: vec![
                c(json!({"Name": "Level", "Type": "Float", "Value": 0.0, "ValueMin": 0.0, "ValueMax": 1.0,
                     "Direction": "Read/Write"})),
                c(json!({"Name": "Muted", "Type": "Boolean", "Value": false, "Direction": "Read/Write"})),
            ],
        }],
        PREFIX,
    );
    assert!(app.current().unwrap().items.iter().all(|i| i.mute.is_none() && !i.folded));
}

#[test]
fn lists_scroll_and_levels_do_not() {
    let mut app = design();
    open(&mut app, "Zone1");
    assert!(matches!(app.current().unwrap().layout, Layout::Volume { .. }));
    assert!(!app.turns_scroll_a_list(), "a volume knob takes every detent");
    open(&mut app, "Panel");
    assert!(app.turns_scroll_a_list(), "moving between a screen's controls");
    open(&mut app, "Combo");
    assert!(app.turns_scroll_a_list(), "a combo box's choices");
    run(&mut app, &[Down, Hold, Up]);
    assert!(app.turns_scroll_a_list(), "the Controls list");
}

#[test]
fn the_backlight_dims_at_home_then_goes_off() {
    let mut app = design();
    app.settings.idle_s = Some(60);
    app.settings.screen_off_s = Some(300);
    app.settings.brightness = 75;
    app.tick(0);
    assert_eq!(app.backlight(0), 0.75, "in use: the chosen brightness");
    app.tick(60_000);
    assert!(app.idle);
    assert!((app.backlight(60_000) - 0.25).abs() < 1e-6, "home: a third of it");
    app.tick(300_000);
    assert_eq!(app.backlight(300_000), 0.0, "off after the screen-off delay");
    // The first input only wakes it, at full again.
    assert!(run(&mut app, &[Turn(1)]).is_empty());
    assert!(!app.idle);
    assert_eq!(app.backlight(app.last_input_ms), 0.75);
}

/// The face as drawn at now_ms.
fn face(app: &App) -> Vec<u8> {
    let mut c = Canvas::new(FACE);
    render(app, &mut c);
    c.to_png()
}

#[test]
fn the_clock_does_not_flash_up_as_the_screen_goes_off() {
    // The backlight takes a while to fade: what was there stays till it has.
    for (idle_s, screen_off_s) in [(Some(60), 60), (None, 60), (Some(300), 60)] {
        let mut app = design();
        app.settings.idle_s = idle_s;
        app.settings.screen_off_s = Some(screen_off_s);
        app.tick(59_000);
        let before = face(&app);
        app.tick(60_000);
        assert_eq!(app.backlight(60_000), 0.0);
        assert!(face(&app) == before, "{idle_s:?}: something else was drawn going off");
        app.tick(400_000);
        assert!(face(&app) == before, "{idle_s:?}: nor later, while off");
        // Waking, then left for less than the screen-off delay: no clock.
        assert!(run(&mut app, &[Down, Up, Click]).is_empty(), "the waking click does nothing else");
        assert!(!app.idle);
    }
}

#[test]
fn the_clock_shown_before_the_screen_goes_off_stays() {
    let mut app = design();
    app.settings.idle_s = Some(60);
    app.settings.screen_off_s = Some(300);
    app.tick(59_000);
    let before = face(&app);
    app.tick(60_000);
    let clock = face(&app);
    assert!(clock != before, "the clock, after the idle delay");
    app.tick(300_000);
    assert!(face(&app) == clock);
}

#[test]
fn after_going_off_without_it_the_clock_still_comes_the_next_time() {
    let mut app = design();
    app.settings.idle_s = None;
    app.settings.screen_off_s = Some(60);
    app.tick(60_000);
    app.handle(Turn(1), 70_000);
    app.settings.idle_s = Some(30);
    app.tick(71_000);
    let before = face(&app);
    app.tick(101_000);
    assert!(face(&app) != before, "the clock, 30 s after the last input");
}

#[test]
fn going_off_before_home_still_only_wakes_on_the_first_input() {
    let mut app = design();
    app.settings.idle_s = None;
    app.settings.screen_off_s = Some(60);
    app.tick(30_000);
    assert!(!app.idle);
    app.tick(60_000);
    assert!(app.idle, "the screen going off counts as home");
    assert_eq!(app.backlight(60_000), 0.0);
    assert!(run(&mut app, &[Down, Up, Click]).is_empty(), "the waking click does nothing else");
}

#[test]
fn a_long_hold_begun_on_the_controls_list_leaves() {
    let mut app = design();
    // A hold on a screen opens the list; held on, it does not leave.
    run(&mut app, &[Down, Hold, LongHold, Up]);
    assert!(matches!(app.mode, Mode::Menu { .. }));
    assert!(!app.quit, "the hold that opened the list does not count");
    // A hold begun on the list counts down, shown as it goes...
    run(&mut app, &[Down, Hold]);
    let began = app.last_input_ms;
    assert!(app.tick(began + 1150));
    let (_, progress) = app.exit_hold.unwrap();
    assert!((progress - 0.5).abs() < 0.01, "{progress}");
    // ...letting go stops it...
    run(&mut app, &[Up]);
    assert_eq!(app.exit_hold, None);
    assert!(!app.quit);
    // ...and held to the long hold, it leaves.
    run(&mut app, &[Down, Hold, LongHold]);
    assert!(app.quit);
}

#[test]
fn turns_and_clicks_leave_sounds() {
    use surface::app::Sound;
    let mut app = design();
    // The list: a step ticks, an end makes the end sound.
    run(&mut app, &[Down, Hold, Up]);
    app.take_sounds();
    run(&mut app, &[Turn(1)]);
    assert_eq!(app.take_sounds(), [Sound::Tick]);
    run(&mut app, &[Turn(-1), Turn(-1)]);
    assert_eq!(app.take_sounds(), [Sound::Tick, Sound::End]);
    // A click acted on clicks; a hold makes none.
    run(&mut app, &[Down, Up, Click]);
    assert_eq!(app.take_sounds(), [Sound::Click]);
    // A turn that only wakes the screen is silent, and so is a click
    // whose press woke it.
    app.idle = true;
    run(&mut app, &[Turn(1)]);
    assert!(app.take_sounds().is_empty());
    app.idle = true;
    run(&mut app, &[Down, Up, Click]);
    assert!(app.take_sounds().is_empty());
    // Off in Settings, nothing.
    app.settings.sounds = false;
    run(&mut app, &[Turn(1), Down, Up, Click]);
    assert!(app.take_sounds().is_empty());
}

#[test]
fn hides_the_backlight_settings_when_the_backlight_is_not_ours() {
    use surface::app::SettingsRow;
    let mut app = design();
    assert!(app.settings_rows().contains(&SettingsRow::Brightness));
    app.owns_backlight = false;
    let rows = app.settings_rows();
    assert!(!rows.contains(&SettingsRow::Brightness) && !rows.contains(&SettingsRow::ScreenOff), "{rows:?}");
    // The rows shift up: the third is Sounds now, and a click switches it.
    run(&mut app, &[Down, Hold, Up, Turn(3), Down, Up, Click, Turn(2), Down, Up, Click]);
    assert!(!app.settings.sounds);
    // And the screen never counts as off, only the home screen delay.
    app.settings.idle_s = None;
    app.settings.screen_off_s = Some(60);
    app.tick(app.last_input_ms + 120_000);
    assert!(!app.idle);
}

#[test]
fn its_manifest_is_one_the_launcher_takes() {
    let v = load(include_str!("../../package/app.json"));
    assert_eq!(
        (v["name"].as_str(), v["exec"].as_str()),
        (Some("Q-SYS"), Some("/media/scratch/.nest-apps/nest-surface"))
    );
}
