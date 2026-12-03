//! Which Core to connect to (surface::link), rule by rule
//! (apps/qsys/DISCOVERY.md).

use qsys::discover::{Announced, Core};
use surface::input::Event::{self, *};
use surface::link::{load, save, Failed, Link, Saved, Target, View, DELETE, DONE};

fn core(name: &str, addr: &str) -> Core {
    let said = Announced {
        name: name.into(),
        design: format!("Design of {name}"),
        design_code: String::new(),
        core: true,
        emulator: false,
        primary: true,
    };
    Core { said, addr: addr.parse().unwrap() }
}

fn emulator(name: &str, addr: &str) -> Core {
    let mut c = core(name, addr);
    c.said.emulator = true;
    c.said.core = false;
    c
}

fn a() -> Core {
    core("A", "10.0.0.1")
}
fn b() -> Core {
    core("B", "10.0.0.2")
}

fn remembered(name: &str) -> Option<Saved> {
    Some(Saved { name: name.into(), user: String::new(), pin: String::new() })
}

fn with_login() -> Option<Saved> {
    Some(Saved { name: "A".into(), user: "nest".into(), pin: "42".into() })
}

fn to(name: &str, host: &str) -> Option<Target> {
    Some(Target { name: name.into(), host: host.parse().unwrap(), login: None })
}

/// Time passing from `from` to `until`, a quarter of a second at a time, with
/// these Cores heard; what it wants to connect to, each time it does.
fn pass(l: &mut Link, cores: &[Core], from: u64, until: u64) -> Vec<Target> {
    let mut out = Vec::new();
    let mut t = from;
    while t <= until {
        l.tick(cores, t);
        out.extend(l.take_target());
        t += 250;
    }
    out
}

fn press(l: &mut Link, t: u64) {
    for ev in [Down, Up, Click] {
        l.handle(ev, t);
    }
}

fn hold(l: &mut Link, t: u64) {
    for ev in [Down, Hold, Up] {
        l.handle(ev, t);
    }
}

fn turn_to(l: &mut Link, key: char, t: u64) {
    for _ in 0..200 {
        if matches!(l.view(), View::Name { key: k, .. } | View::Pin { key: k, .. } if k == key) {
            return;
        }
        l.handle(Turn(1), t);
    }
    panic!("no {key:?} on the wheel: {:?}", l.view());
}

fn enter(l: &mut Link, text: &str, t: u64) {
    for c in text.chars() {
        turn_to(l, c, t);
        press(l, t);
    }
    turn_to(l, DONE, t);
    press(l, t);
}

fn names(l: &Link) -> Vec<String> {
    match l.view() {
        View::List { rows, .. } => rows.into_iter().map(|r| r.name).collect(),
        other => panic!("not the list: {other:?}"),
    }
}

fn at(l: &Link) -> usize {
    match l.view() {
        View::List { at, .. } => at,
        other => panic!("not the list: {other:?}"),
    }
}

/// A link connected to A, with nothing remembered before.
fn connected() -> Link {
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[a()], 0, 5_000), vec![to("A", "10.0.0.1").unwrap()]);
    l.connected(0);
    l
}

/// At the PIN page for A, the name "nest" entered.
fn at_the_pin() -> Link {
    let mut l = Link::new(None);
    pass(&mut l, &[a()], 0, 5_000);
    l.failed(Failed::LoginNeeded, 5_000);
    enter(&mut l, "nest", 5_000);
    assert!(matches!(l.view(), View::Pin { len: 0, .. }), "{:?}", l.view());
    l
}

#[test]
fn never_another_core_by_itself() {
    for others in [vec![b()], vec![b(), core("C", "10.0.0.3")], vec![emulator("E", "10.0.0.4")], vec![]] {
        let mut l = Link::new(remembered("A"));
        assert_eq!(pass(&mut l, &others, 0, 3_600_000), vec![], "{others:?}");
        assert_eq!(l.view(), View::Waiting("A".into()));
        // And once it was connected, and lost.
        let mut l = connected();
        l.lost(6_000);
        assert_eq!(pass(&mut l, &others, 6_000, 3_600_000), vec![], "{others:?}");
        assert_eq!(l.view(), View::Waiting("A".into()));
    }
}

#[test]
fn the_remembered_core_is_connected_to_when_heard() {
    let mut l = Link::new(remembered("A"));
    assert_eq!(pass(&mut l, &[b()], 0, 60_000), vec![]);
    assert_eq!(pass(&mut l, &[a(), b()], 60_250, 60_250), vec![to("A", "10.0.0.1").unwrap()]);
    assert_eq!(l.view(), View::Connecting("A".into()));
    assert_eq!(pass(&mut l, &[a(), b()], 60_500, 120_000), vec![], "once, until it is told how that went");
}

#[test]
fn waits_and_a_click_opens_the_list() {
    let mut l = Link::new(remembered("A"));
    pass(&mut l, &[b()], 0, 1_000);
    press(&mut l, 1_000);
    assert_eq!(names(&l), ["B"]);
    // Opened, it is for the person to say: even the remembered one waits.
    assert_eq!(pass(&mut l, &[a(), b()], 1_250, 30_000), vec![]);
    assert_eq!(names(&l), ["A", "B"]);
    // Left alone for a minute, it goes back to waiting, and to A.
    assert_eq!(pass(&mut l, &[a(), b()], 30_250, 61_250), vec![to("A", "10.0.0.1").unwrap()]);
}

#[test]
fn one_core_is_taken_after_5_s() {
    let mut l = Link::new(None);
    assert_eq!(l.view(), View::Looking);
    assert_eq!(pass(&mut l, &[a()], 0, 4_750), vec![]);
    assert_eq!(l.view(), View::Looking);
    assert_eq!(pass(&mut l, &[a()], 5_000, 5_000), vec![to("A", "10.0.0.1").unwrap()]);
    // Heard late, it is not taken at once: another may be about to be.
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[], 0, 60_000), vec![]);
    assert_eq!(pass(&mut l, &[a()], 60_250, 65_000), vec![]);
    assert_eq!(pass(&mut l, &[a()], 65_250, 65_250), vec![to("A", "10.0.0.1").unwrap()]);
}

#[test]
fn a_second_one_opens_the_list_at_once() {
    let mut l = Link::new(None);
    pass(&mut l, &[a()], 0, 4_000);
    assert_eq!(pass(&mut l, &[a(), b()], 4_250, 4_250), vec![]);
    assert_eq!(names(&l), ["A", "B"]);
    assert_eq!(pass(&mut l, &[a(), b()], 4_500, 600_000), vec![], "and stays: none is remembered");
    assert_eq!(names(&l), ["A", "B"]);
}

#[test]
fn one_emulator_alone_is_taken() {
    let mut l = Link::new(None);
    let e = emulator("E", "10.0.0.4");
    assert_eq!(pass(&mut l, std::slice::from_ref(&e), 0, 5_000), vec![to("E", "10.0.0.4").unwrap()]);
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[e, emulator("F", "10.0.0.5")], 0, 60_000), vec![]);
    assert_eq!(names(&l), ["E", "F"]);
}

#[test]
fn an_emulator_beside_a_core_is_not() {
    let mut l = Link::new(None);
    let both = [a(), emulator("E", "10.0.0.4"), emulator("F", "10.0.0.5")];
    assert_eq!(pass(&mut l, &both, 0, 5_000), vec![to("A", "10.0.0.1").unwrap()]);
}

#[test]
fn two_by_one_name_are_never_taken() {
    let two = [a(), core("A", "10.0.0.66")];
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &two, 0, 60_000), vec![]);
    assert_eq!(names(&l), ["A", "A"]);
    // An emulator by a Core's name makes it no clearer.
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[a(), emulator("A", "10.0.0.66")], 0, 60_000), vec![]);
    // Remembered: waits (after a change of address the old one goes by
    // itself), unless someone says which.
    let mut l = Link::new(with_login());
    assert_eq!(pass(&mut l, &two, 0, 60_000), vec![]);
    assert_eq!(l.view(), View::Waiting("A".into()));
    press(&mut l, 60_000);
    let View::List { rows, .. } = l.view() else { panic!() };
    assert_ne!(rows[0].note, rows[1].note, "they can be told apart");
    l.handle(Turn(1), 60_000);
    press(&mut l, 60_000);
    let chosen = l.take_target().unwrap();
    assert_eq!(chosen.host.to_string(), "10.0.0.66");
    l.connected(0);
    l.lost(61_000);
    let again = pass(&mut l, &two, 61_000, 70_000);
    assert_eq!(
        again.first().map(|t| t.host.to_string()).as_deref(),
        Some("10.0.0.66"),
        "the one chosen, not the other"
    );
}

#[test]
fn a_backup_is_not_taken() {
    let mut backup = a();
    backup.said.primary = false;
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[backup], 0, 60_000), vec![]);
    assert_eq!(names(&l), ["A"]);
}

#[test]
fn a_new_address_is_used() {
    let mut l = Link::new(remembered("A"));
    assert_eq!(pass(&mut l, &[core("A", "10.0.0.77")], 0, 0), vec![to("A", "10.0.0.77").unwrap()]);
    l.connected(0);
    l.lost(10_000);
    let both = [core("A", "10.0.0.77"), core("A", "10.0.0.88")];
    pass(&mut l, &both, 10_000, 10_000);
    let after = pass(&mut l, &[core("A", "10.0.0.88")], 20_000, 24_000);
    assert_eq!(after.first(), to("A", "10.0.0.88").as_ref());
}

#[test]
fn the_list_keeps_its_place() {
    let mut l = Link::new(None);
    pass(&mut l, &[a(), b()], 0, 250);
    l.handle(Turn(1), 250);
    assert_eq!(at(&l), 1);
    pass(&mut l, &[a(), core("AA", "10.0.0.9"), b()], 500, 500);
    assert_eq!((at(&l), names(&l)[2].as_str()), (2, "B"), "still on B");
    l.handle(Turn(5), 500);
    assert_eq!(at(&l), 2, "it does not wrap");
    l.handle(Turn(-9), 500);
    assert_eq!(at(&l), 0);
}

#[test]
fn the_chosen_one_leaving_moves_to_the_next() {
    let mut l = Link::new(None);
    pass(&mut l, &[a(), b(), core("C", "10.0.0.3")], 0, 250);
    l.handle(Turn(1), 250);
    pass(&mut l, &[a(), core("C", "10.0.0.3")], 500, 500);
    assert_eq!(names(&l)[at(&l)], "C");
    pass(&mut l, &[a()], 750, 750);
    assert_eq!(names(&l)[at(&l)], "A");
    assert_eq!(pass(&mut l, &[a()], 1_000, 60_000), vec![], "the one left is not taken");
}

#[test]
fn a_click_on_one_just_gone_does_nothing() {
    // Pressed on B; by the time it is let go, B has left the list.
    let mut l = Link::new(None);
    pass(&mut l, &[a(), b()], 0, 250);
    l.handle(Turn(1), 250);
    l.handle(Down, 250);
    l.tick(&[a()], 500);
    l.handle(Up, 500);
    l.handle(Click, 500);
    assert_eq!(l.take_target(), None, "not A in its place");
    // Nor with none left at all.
    let mut l = Link::new(remembered("A"));
    pass(&mut l, &[], 0, 250);
    press(&mut l, 250);
    press(&mut l, 300);
    assert_eq!(l.take_target(), None);
}

#[test]
fn choosing_connects_and_is_remembered_once_connected() {
    let mut l = Link::new(None);
    pass(&mut l, &[a(), b()], 0, 250);
    l.handle(Turn(1), 250);
    press(&mut l, 250);
    assert_eq!(l.take_target(), to("B", "10.0.0.2"));
    assert_eq!(l.connected(5_000), remembered("B"));
    assert_eq!(l.view(), View::Connecting("B".into()));
}

#[test]
fn what_is_remembered_already_is_not_written_again() {
    let mut l = Link::new(with_login());
    let t = pass(&mut l, &[a()], 0, 0);
    assert_eq!(t[0].login, Some(("nest".into(), "42".into())));
    assert_eq!(l.connected(5_000), None);
}

#[test]
fn asks_for_a_login_only_when_refused_for_want_of_one() {
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[a()], 0, 5_000)[0].login, None, "tried without first");
    l.failed(Failed::LoginNeeded, 5_000);
    assert!(matches!(l.view(), View::Name { ref text, key: DONE, .. } if text.is_empty()), "{:?}", l.view());
    enter(&mut l, "nest", 5_000);
    assert_eq!(l.take_target(), None, "not before the PIN");
    enter(&mut l, "42", 5_000);
    let t = l.take_target().unwrap();
    assert_eq!((t.name.as_str(), t.login), ("A", Some(("nest".into(), "42".into()))));
    assert_eq!(l.connected(5_000), with_login());
}

#[test]
fn nothing_entered_is_not_sent() {
    let mut l = Link::new(None);
    pass(&mut l, &[a()], 0, 5_000);
    l.failed(Failed::LoginNeeded, 5_000);
    press(&mut l, 5_000);
    assert!(matches!(l.view(), View::Name { .. }));
    enter(&mut l, "n", 5_000);
    press(&mut l, 5_000);
    assert!(matches!(l.view(), View::Pin { .. }));
    assert_eq!(l.take_target(), None);
}

#[test]
fn the_pins_wheel_begins_with_its_digits_and_the_last_character_shows() {
    let mut l = at_the_pin();
    let mut keys = Vec::new();
    for _ in 0..12 {
        let View::Pin { key, .. } = l.view() else { panic!() };
        keys.push(key);
        l.handle(Turn(1), 5_000);
    }
    assert_eq!(keys[..2], [DONE, DELETE]);
    assert_eq!(keys[2..].iter().collect::<String>(), "0123456789");
    turn_to(&mut l, '7', 5_000);
    press(&mut l, 5_000);
    assert!(matches!(l.view(), View::Pin { len: 1, shown: Some('7'), key: '7', .. }), "{:?}", l.view());
    l.handle(Turn(1), 5_000);
    assert!(matches!(l.view(), View::Pin { len: 1, shown: None, .. }), "hidden once the ring moves on");
    turn_to(&mut l, DELETE, 5_000);
    press(&mut l, 5_000);
    press(&mut l, 5_000);
    assert!(matches!(l.view(), View::Pin { len: 0, .. }));
    // And it does not grow without end.
    turn_to(&mut l, '1', 5_000);
    for _ in 0..100 {
        press(&mut l, 5_000);
    }
    assert!(matches!(l.view(), View::Pin { len: 32, .. }), "{:?}", l.view());
}

#[test]
fn refused_keeps_the_name_and_clears_the_pin() {
    let mut l = at_the_pin();
    enter(&mut l, "1", 5_000);
    assert!(l.take_target().is_some());
    l.failed(Failed::Refused, 6_000);
    assert!(matches!(l.view(), View::Pin { len: 0, shown: None, refused: true, .. }), "{:?}", l.view());
    enter(&mut l, "42", 6_000);
    assert_eq!(l.take_target().unwrap().login, Some(("nest".into(), "42".into())));
}

#[test]
fn a_saved_login_refused_is_not_sent_again() {
    let mut l = Link::new(with_login());
    let mut sent = 0;
    let mut t = 0;
    // An hour, refusing every login and wanting one every time.
    while t < 3_600_000 {
        l.tick(&[a()], t);
        if let Some(target) = l.take_target() {
            sent += usize::from(target.login.is_some());
            l.failed(if target.login.is_some() { Failed::Refused } else { Failed::LoginNeeded }, t);
        }
        t += 250;
    }
    assert_eq!(sent, 1);
    // Wanting one although it was given one is a refusal too.
    let mut l = Link::new(with_login());
    pass(&mut l, &[a()], 0, 0);
    l.failed(Failed::LoginNeeded, 0);
    assert!(matches!(l.view(), View::Pin { refused: true, .. }), "{:?}", l.view());
}

#[test]
fn a_saved_login_refused_is_forgotten_for_good() {
    let mut l = Link::new(with_login());
    pass(&mut l, &[a(), b()], 0, 0);
    assert_eq!(l.take_forgotten(), None);
    l.failed(Failed::Refused, 0);
    let left = l.take_forgotten().unwrap();
    assert_eq!((left.name.as_str(), left.user.as_str(), left.pin.as_str()), ("A", "nest", ""));
    assert_eq!(l.take_forgotten(), None, "once");
    // Not by going to another Core and back, nor after a restart.
    hold(&mut l, 0);
    hold(&mut l, 0);
    l.handle(Turn(1), 0);
    press(&mut l, 0);
    assert_eq!(l.take_target(), to("B", "10.0.0.2"));
    l.failed(Failed::LoginNeeded, 0);
    hold(&mut l, 0);
    l.handle(Turn(-1), 0);
    press(&mut l, 0);
    assert_eq!(l.take_target(), to("A", "10.0.0.1"));
    let mut l = Link::new(Some(left));
    assert_eq!(pass(&mut l, &[a()], 0, 0), vec![to("A", "10.0.0.1").unwrap()]);
}

#[test]
fn a_login_entered_and_refused_is_not_sent_again_by_leaving_and_coming_back() {
    let mut l = at_the_pin();
    enter(&mut l, "1", 5_000);
    l.take_target();
    l.failed(Failed::Refused, 6_000);
    hold(&mut l, 6_000);
    hold(&mut l, 6_000);
    assert_eq!(names(&l), ["A"]);
    press(&mut l, 6_000);
    assert_eq!(l.take_target().unwrap().login, None);
}

#[test]
fn hold_goes_back_a_step() {
    let mut l = at_the_pin();
    hold(&mut l, 5_000);
    assert!(matches!(l.view(), View::Name { ref text, .. } if text == "nest"), "{:?}", l.view());
    hold(&mut l, 5_000);
    assert_eq!(names(&l), ["A"]);
}

#[test]
fn a_minute_untouched_goes_back_to_the_list() {
    let mut l = at_the_pin();
    pass(&mut l, &[a()], 5_250, 64_750);
    assert!(matches!(l.view(), View::Pin { .. }));
    l.handle(Turn(1), 64_900);
    pass(&mut l, &[a()], 65_000, 124_000);
    assert!(matches!(l.view(), View::Pin { .. }), "an input starts the minute again");
    pass(&mut l, &[a()], 124_250, 125_000);
    assert_eq!(names(&l), ["A"]);
}

#[test]
fn lost_retries_the_same_core_every_2_s() {
    let mut l = connected();
    l.lost(10_000);
    let mut times = Vec::new();
    let mut t = 10_000;
    while t <= 18_000 {
        l.tick(&[a(), b()], t);
        if let Some(target) = l.take_target() {
            assert_eq!(target, to("A", "10.0.0.1").unwrap());
            times.push(t);
            l.failed(Failed::Other("no answer".into()), t);
        }
        t += 250;
    }
    assert_eq!(times, [12_000, 14_000, 16_000, 18_000]);
}

#[test]
fn an_accepted_login_is_used_again_after_a_loss() {
    let mut l = at_the_pin();
    enter(&mut l, "42", 5_000);
    l.take_target();
    l.connected(0);
    l.lost(9_000);
    let t = pass(&mut l, &[a()], 9_000, 11_000);
    assert_eq!(t[0].login, Some(("nest".into(), "42".into())));
}

#[test]
fn an_entered_login_not_answered_is_as_one_refused() {
    let mut l = at_the_pin();
    enter(&mut l, "1", 5_000);
    assert!(l.take_target().is_some());
    l.failed(Failed::Unclear, 8_000);
    assert!(matches!(l.view(), View::Pin { refused: true, .. }), "{:?}", l.view());
    assert_eq!(l.take_target(), None);
}

#[test]
fn an_accepted_login_not_answered_is_kept_and_sent_once_a_minute() {
    let mut l = Link::new(with_login());
    let (mut times, mut t) = (Vec::new(), 0);
    while t <= 200_000 {
        l.tick(&[a()], t);
        if let Some(target) = l.take_target() {
            assert!(target.login.is_some());
            times.push(t);
            l.failed(Failed::Unclear, t);
        }
        t += 250;
    }
    assert_eq!(times, [0, 60_000, 120_000, 180_000]);
    assert_eq!(l.take_forgotten(), None);
}

#[test]
fn standby_waits_and_tries_again() {
    let mut l = Link::new(remembered("A"));
    pass(&mut l, &[a()], 0, 0);
    l.failed(Failed::Standby, 0);
    assert_eq!(pass(&mut l, &[a(), b()], 250, 4_750), vec![]);
    assert_eq!(pass(&mut l, &[a(), b()], 5_000, 5_000), vec![to("A", "10.0.0.1").unwrap()]);
}

#[test]
fn one_that_fails_and_was_never_connected_is_tried_again_not_another() {
    let mut l = Link::new(None);
    pass(&mut l, &[a()], 0, 5_000);
    l.failed(Failed::Other("refused".into()), 5_000);
    let t = pass(&mut l, &[b()], 5_250, 600_000);
    assert_eq!(t, vec![], "A was taken: B is not, by itself");
    assert_eq!(l.view(), View::Waiting("A".into()));
}

#[test]
fn choosing_from_settings_leaves_the_connection_until_one_is_chosen() {
    let mut l = connected();
    l.choose(10_000);
    l.tick(&[a(), b()], 10_000);
    assert_eq!((names(&l), at(&l)), (vec!["A".to_owned(), "B".to_owned()], 0));
    assert!(l.choosing());
    l.handle(Turn(1), 10_000);
    assert_eq!(l.take_target(), None);
    press(&mut l, 10_000);
    assert_eq!(l.take_target(), to("B", "10.0.0.2"));
    assert!(!l.choosing());
    assert_eq!(l.connected(5_000), remembered("B"));
}

#[test]
fn leaving_the_list_keeps_the_core() {
    for how in ["hold", "a minute", "the same one"] {
        let mut l = connected();
        l.choose(10_000);
        l.tick(&[a(), b()], 10_000);
        match how {
            "hold" => hold(&mut l, 10_000),
            "a minute" => drop(pass(&mut l, &[a(), b()], 10_250, 70_500)),
            _ => press(&mut l, 10_000),
        }
        assert!(!l.choosing(), "{how}");
        assert_eq!(l.take_target(), None, "{how}");
        // Still A's, when it is lost.
        l.lost(80_000);
        assert_eq!(pass(&mut l, &[a(), b()], 80_000, 82_000), vec![to("A", "10.0.0.1").unwrap()], "{how}");
    }
}

#[test]
fn choosing_starts_on_the_core_in_use_once_it_is_heard() {
    let mut l = connected();
    l.choose(10_000);
    l.tick(&[core("0", "10.0.0.9")], 10_000);
    l.tick(&[core("0", "10.0.0.9"), a(), b()], 12_000);
    assert_eq!(names(&l)[at(&l)], "A");
    // But not from under someone who has moved.
    let mut l = connected();
    l.choose(10_000);
    l.tick(&[core("0", "10.0.0.9"), core("1", "10.0.0.8")], 10_000);
    l.handle(Turn(1), 10_000);
    l.tick(&[core("0", "10.0.0.9"), core("1", "10.0.0.8"), a()], 12_000);
    assert_eq!(names(&l)[at(&l)], "1");
}

#[test]
fn losing_the_core_while_choosing_leaves_the_list_open() {
    let mut l = connected();
    l.choose(10_000);
    l.tick(&[a(), b()], 10_000);
    l.lost(11_000);
    assert_eq!(names(&l), ["A", "B"]);
    assert!(!l.choosing(), "there is no connection to leave alone");
    assert_eq!(pass(&mut l, &[a(), b()], 71_000, 73_500), vec![to("A", "10.0.0.1").unwrap()]);
}

#[test]
fn choosing_the_same_core_after_waiting_keeps_its_login() {
    let mut l = Link::new(with_login());
    pass(&mut l, &[], 0, 250);
    press(&mut l, 250);
    l.tick(&[a()], 500);
    press(&mut l, 500);
    assert_eq!(l.take_target().unwrap().login, Some(("nest".into(), "42".into())));
}

#[test]
fn another_cores_login_is_not_sent_to_the_one_chosen() {
    let mut l = Link::new(with_login());
    pass(&mut l, &[], 0, 250);
    press(&mut l, 250);
    l.tick(&[b()], 500);
    press(&mut l, 500);
    assert_eq!(l.take_target(), to("B", "10.0.0.2"));
    l.failed(Failed::LoginNeeded, 600);
    assert!(matches!(l.view(), View::Name { ref text, .. } if text == "nest"), "the name is offered: {:?}", l.view());
}

#[test]
fn rows_say_what_they_are() {
    let mut l = Link::new(None);
    let mut backup = b();
    backup.said.primary = false;
    pass(&mut l, &[a(), backup, emulator("E", "10.0.0.4"), core("F", "10.0.0.5")], 0, 250);
    let View::List { rows, .. } = l.view() else { panic!() };
    let notes: Vec<&str> = rows.iter().map(|r| r.note.as_str()).collect();
    assert_eq!(notes, ["Design of A", "Design of B (backup)", "Design of E (emulating)", "Design of F"]);
}

#[test]
fn remembers_whole_or_not_at_all() {
    let dir = std::env::temp_dir().join(format!("surface-link-{}", std::process::id()));
    let path = dir.join("core.json");
    let p = path.to_str().unwrap();
    assert_eq!(load(p), None, "none yet");
    let s = with_login().unwrap();
    save(p, &s).unwrap();
    assert_eq!(load(p), Some(s.clone()));
    save(p, &remembered("B").unwrap()).unwrap();
    assert_eq!(load(p), remembered("B"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left beside it");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        // One left by a run cut off does not lend its own.
        std::fs::write(dir.join("core.json.new"), "x").unwrap();
        save(p, &s).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let deep = "[".repeat(100_000);
    for bad in ["", "{", "[]", "null", r#"{"name": 5}"#, r#"{"name": ""}"#, r#"{"user": "x"}"#, &deep] {
        std::fs::write(&path, bad).unwrap();
        assert_eq!(load(p), None, "{:.20}", bad);
    }
    std::fs::write(&path, r#"{"name": "A"}"#).unwrap();
    assert_eq!(load(p), remembered("A"));
    // A write that cannot be made leaves the old one.
    std::fs::remove_file(dir.join("core.json.new")).ok();
    std::fs::create_dir(dir.join("core.json.new")).unwrap();
    assert!(save(p, &s).is_err());
    assert_eq!(load(p), remembered("A"));
}

#[test]
fn turns_and_presses_at_random_never_break_it() {
    // A made-up stream of everything, and the rule that matters kept.
    let mut seed = 12345u32;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) % n
    };
    let pool = [a(), b(), core("A", "10.0.0.66"), emulator("E", "10.0.0.4")];
    let mut l = Link::new(remembered("A"));
    let (mut t, mut touched) = (0u64, false);
    let mut up = false;
    for _ in 0..60_000 {
        t += u64::from(next(900));
        let cores: Vec<Core> = pool.iter().filter(|_| next(3) > 0).cloned().collect();
        l.tick(&cores, t);
        if next(4) == 0 {
            let ev: Event = [Turn(1), Turn(-3), Down, Up, Click, Hold, LongHold][next(7) as usize];
            l.handle(ev, t);
            touched = true;
        }
        if let Some(target) = l.take_target() {
            assert!(touched || target.name == "A");
            match next(6) {
                0 => l.failed(Failed::LoginNeeded, t),
                1 => l.failed(Failed::Refused, t),
                2 => l.failed(Failed::Standby, t),
                3 => l.failed(Failed::Other("x".into()), t),
                _ => {
                    l.connected(0);
                    up = true;
                }
            }
        }
        if up && next(20) == 0 {
            if next(2) == 0 {
                l.choose(t);
            } else {
                l.lost(t);
                up = false;
            }
        }
        l.view();
    }
}

fn two() -> [Core; 2] {
    [a(), core("A", "10.0.0.66")]
}

/// The list, "A" at .66 chosen of two of that name, and a login asked for.
fn asked_by_the_second() -> Link {
    let mut l = Link::new(None);
    pass(&mut l, &two(), 0, 250);
    l.handle(Turn(1), 250);
    press(&mut l, 250);
    assert_eq!(l.take_target(), to("A", "10.0.0.66"));
    l.failed(Failed::LoginNeeded, 300);
    l
}

#[test]
fn a_login_goes_only_to_the_address_that_asked_for_it() {
    let mut l = asked_by_the_second();
    enter(&mut l, "nest", 300);
    // It falls silent while the PIN is entered; the other has its name.
    l.tick(&[a()], 11_000);
    enter(&mut l, "42", 11_000);
    assert_eq!(l.take_target().unwrap().host.to_string(), "10.0.0.66");
    // Not sent (no connection): still only there.
    l.failed(Failed::Other("no route".into()), 12_000);
    assert_eq!(pass(&mut l, &[a()], 12_000, 60_000), vec![]);
    let back = pass(&mut l, &two(), 60_250, 60_250);
    assert_eq!(back[0].host.to_string(), "10.0.0.66");
    // The remembered one's, the same.
    let mut l = Link::new(remembered("A"));
    pass(&mut l, &[a()], 0, 0);
    l.failed(Failed::LoginNeeded, 0);
    enter(&mut l, "nest", 0);
    l.tick(&[core("A", "10.0.0.66")], 11_000);
    enter(&mut l, "42", 11_000);
    assert_eq!(l.take_target().unwrap().host.to_string(), "10.0.0.1");
}

#[test]
fn one_chosen_of_two_by_a_name_is_not_swapped_for_the_other() {
    let mut l = Link::new(None);
    pass(&mut l, &two(), 0, 250);
    l.handle(Turn(1), 250);
    press(&mut l, 250);
    l.take_target();
    l.failed(Failed::Other("x".into()), 300);
    assert_eq!(pass(&mut l, &[a()], 300, 120_000), vec![]);
    press(&mut l, 120_000);
    assert_eq!(names(&l), ["A"], "but it can be chosen");
}

#[test]
fn a_saved_login_is_not_sent_to_another_by_that_name() {
    // Remembered, and two there: neither is known to be it.
    for k in 0..2 {
        let mut l = Link::new(with_login());
        pass(&mut l, &two(), 0, 250);
        press(&mut l, 250);
        l.handle(Turn(k * 2 - 1), 250);
        press(&mut l, 250);
        assert_eq!(l.take_target().unwrap().login, None);
    }
    // Connected to one, the other is chosen from Settings.
    let mut l = Link::new(with_login());
    pass(&mut l, &[a()], 0, 0);
    l.connected(0);
    l.choose(1_000);
    l.tick(&two(), 1_000);
    l.handle(Turn(1), 1_000);
    press(&mut l, 1_000);
    assert_eq!(l.take_target(), to("A", "10.0.0.66"), "it can be, and gets no login");
    // And the one in use is known: going back to it has its own.
    let mut l = Link::new(with_login());
    pass(&mut l, &[a()], 0, 0);
    l.connected(0);
    l.lost(20_000);
    let again = pass(&mut l, &two(), 20_000, 23_000);
    assert_eq!((again[0].host.to_string().as_str(), again[0].login.is_some()), ("10.0.0.1", true));
}

#[test]
fn an_entered_login_is_sent_once_however_it_fails_once_sent() {
    for why in [Failed::Standby, Failed::Unclear, Failed::Refused, Failed::LoginNeeded] {
        let mut l = at_the_pin();
        enter(&mut l, "1", 5_000);
        assert!(l.take_target().unwrap().login.is_some());
        l.failed(why.clone(), 6_000);
        let mut t = 6_000;
        while t < 600_000 {
            l.tick(&[a()], t);
            if let Some(x) = l.take_target() {
                assert_eq!(x.login, None, "{why:?}");
                l.failed(Failed::LoginNeeded, t);
            }
            t += 250;
        }
    }
}

#[test]
fn a_core_lost_as_soon_as_connected_is_not_logged_in_to_again_and_again() {
    let mut l = Link::new(with_login());
    let (mut sent, mut t) = (0, 0);
    while t < 300_000 {
        l.tick(&[a()], t);
        if l.take_target().is_some() {
            sent += 1;
            l.connected(t);
            l.lost(t + 100);
        }
        t += 250;
    }
    assert!(sent <= 5, "{sent} times in five minutes");
}

#[test]
fn other_devices_are_listed_and_never_taken() {
    let panel = || {
        let mut c = core("Panel", "10.0.0.9");
        c.said.core = false;
        c
    };
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[panel()], 0, 60_000), vec![]);
    assert_eq!(names(&l), ["Panel"]);
    // They do not stand in a lone Core's way.
    let mut l = Link::new(None);
    assert_eq!(pass(&mut l, &[a(), panel()], 0, 5_000), vec![to("A", "10.0.0.1").unwrap()]);
    // The list they opened closes for a Core that comes, unless in use.
    let mut l = Link::new(None);
    pass(&mut l, &[panel()], 0, 10_000);
    assert_eq!(pass(&mut l, &[a(), panel()], 10_250, 80_000), vec![to("A", "10.0.0.1").unwrap()]);
}

#[test]
fn a_target_does_not_show_its_pin() {
    let t = Target { name: "A".into(), host: "10.0.0.1".parse().unwrap(), login: Some(("nest".into(), "4711".into())) };
    assert!(!format!("{t:?}").contains("4711"));
}

#[test]
fn a_login_entered_waits_for_where_it_was_asked_for() {
    let mut l = Link::new(remembered("A"));
    pass(&mut l, &[a()], 0, 0);
    l.failed(Failed::LoginNeeded, 0);
    enter(&mut l, "nest", 0);
    enter(&mut l, "42", 0);
    l.take_target();
    l.failed(Failed::Other("no route".into()), 0);
    assert_eq!(pass(&mut l, &[core("A", "10.0.0.66")], 250, 60_000), vec![], "not the only one by that name");
    assert_eq!(pass(&mut l, &[a()], 60_250, 60_250)[0].host.to_string(), "10.0.0.1");
}

#[test]
fn a_saved_login_is_not_sent_to_one_of_two_after_choosing_another_core() {
    let mut l = Link::new(with_login());
    pass(&mut l, &[b()], 0, 250);
    press(&mut l, 250);
    press(&mut l, 250);
    assert_eq!(l.take_target(), to("B", "10.0.0.2"));
    l.failed(Failed::LoginNeeded, 300);
    hold(&mut l, 300);
    let all = [a(), core("A", "10.0.0.66"), b()];
    l.tick(&all, 500);
    l.handle(Turn(-9), 500);
    press(&mut l, 500);
    assert_eq!(l.take_target(), to("A", "10.0.0.1"), "which of the two is A is not known: no login");
}
