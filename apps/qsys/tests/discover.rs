//! Hearing Cores announce themselves (qsys::qrc::discover).

use std::net::{IpAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use qsys::qrc::discover::{igmp_reports, parse, receive, Announced, Heard, CORES_MAX};

/// As Designer 10.4's emulation announced itself on 2026-12-01, names changed.
const EMULATOR: &str = "<QDP><device><type>emulator</type><ref>device.emulator.PC-1</ref><name>PC-1</name>\
<http_port>57828</http_port><lan_a_ip>10.0.0.90</lan_a_ip><lan_b_ip>172.23.48.1</lan_b_ip></device>\
<control><ref>control.abc.emulator.primary</ref><device_ref>device.emulator.PC-1</device_ref>\
<design_code>abc</design_code><design_pretty>Main Hall</design_pretty><primary>1</primary></control></QDP>";

fn named(name: &str) -> String {
    format!("<QDP><device><type>core</type><name>{name}</name></device></QDP>")
}

fn announced(name: &str) -> Announced {
    parse(named(name).as_bytes()).unwrap()
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn reads_what_designer_announces() {
    let a = parse(EMULATOR.as_bytes()).unwrap();
    assert_eq!((a.name.as_str(), a.design.as_str(), a.design_code.as_str()), ("PC-1", "Main Hall", "abc"));
    assert!(a.emulator && a.primary);
}

#[test]
fn a_device_with_no_design_is_heard() {
    let a = announced("Core-1");
    assert_eq!((a.design.as_str(), a.emulator, a.primary), ("", false, true));
}

#[test]
fn a_backup_says_so() {
    assert!(!parse(EMULATOR.replace("<primary>1<", "<primary>0<").as_bytes()).unwrap().primary);
}

#[test]
fn entities_are_decoded_and_control_characters_dropped() {
    assert_eq!(announced("A &amp; B &lt;1&gt; &#233;&#x41; &quot;&apos;").name, "A & B <1> éA \"'");
    assert_eq!(announced("a\u{7}b\nc&#10;d").name, "abcd");
    assert_eq!(announced("R&D &nope; &#xzz; &#99999999;").name, "R&D &nope; &#xzz; &#99999999;");
}

#[test]
fn malformed_or_oversized_datagrams_are_dropped() {
    let long = named(&"x".repeat(65));
    let mut big = named("ok");
    big = big.replace("</QDP>", &format!("{}</QDP>", " ".repeat(8193 - big.len())));
    assert_eq!(big.len(), 8193);
    for bad in [
        "",
        "hello",
        "<QDP>",
        "<QDP><device><name>x</QDP>",
        "<QDP><name>x</name></QDP>",
        &named(""),
        &named("\n"),
        &long,
        &big,
    ] {
        assert_eq!(parse(bad.as_bytes()), None, "{}", &bad[..bad.len().min(60)]);
    }
    assert_eq!(parse(b"<QDP><device><name>\xff\xfe</name></device></QDP>"), None);
    assert!(parse(named(&"x".repeat(64)).as_bytes()).is_some());
    // A design's name too long to be one is left out, not the Core.
    let design = EMULATOR.replace("Main Hall", &"d".repeat(300));
    assert_eq!(parse(design.as_bytes()).unwrap().design, "");
}

#[test]
fn heard_by_name_then_address_and_gone_after_10_s() {
    let mut h = Heard::default();
    h.hear(announced("b"), ip("10.0.0.2"), 0);
    h.hear(announced("a"), ip("10.0.0.9"), 0);
    h.hear(announced("a"), ip("10.0.0.1"), 5_000);
    let list = |h: &mut Heard, t| h.cores(t).iter().map(|c| format!("{} {}", c.said.name, c.addr)).collect::<Vec<_>>();
    assert_eq!(list(&mut h, 5_000), ["a 10.0.0.1", "a 10.0.0.9", "b 10.0.0.2"]);
    h.hear(announced("b"), ip("10.0.0.2"), 9_000);
    assert_eq!(list(&mut h, 10_000), ["a 10.0.0.1", "b 10.0.0.2"], "silent for 10 s: gone");
    assert_eq!(list(&mut h, 18_999), ["b 10.0.0.2"]);
    assert!(list(&mut h, 19_000).is_empty());
}

#[test]
fn no_more_than_so_many_cores_are_kept() {
    let mut h = Heard::default();
    for i in 0..CORES_MAX + 8 {
        h.hear(announced(&format!("c{i:03}")), IpAddr::from([10, 0, 1, i as u8]), 0);
    }
    assert_eq!(h.cores(0).len(), CORES_MAX);
    // One known is still heard, and room made by one leaving is used.
    h.hear(announced("c000"), ip("10.0.1.0"), 9_000);
    h.hear(announced("new"), ip("10.0.0.1"), 10_000);
    assert_eq!(h.cores(10_000).iter().map(|c| c.said.name.as_str()).collect::<Vec<_>>(), ["c000", "new"]);
}

#[test]
fn what_arrives_is_passed_on_and_it_stops_when_told() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let to = socket.local_addr().unwrap();
    let (tx, rx) = mpsc::sync_channel(4);
    let stop = Arc::new(AtomicBool::new(false));
    // More than there is room for is dropped, and holds nothing up.
    let s = stop.clone();
    let thread = std::thread::spawn(move || receive(&socket, &tx, &s, Duration::from_secs(60)));
    let from = UdpSocket::bind("127.0.0.1:0").unwrap();
    from.send_to(b"rubbish", to).unwrap();
    from.send_to(EMULATOR.as_bytes(), to).unwrap();
    let (a, addr) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((a.name.as_str(), addr), ("PC-1", ip("127.0.0.1")));
    let began = Instant::now();
    stop.store(true, Ordering::SeqCst);
    thread.join().unwrap();
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[test]
fn the_igmp_reports_are_those_that_worked_on_the_unit() {
    let [(v3, to3), (v2, to2)] = igmp_reports();
    assert_eq!((to3.octets(), to2.octets()), ([224, 0, 0, 22], [224, 0, 23, 175]));
    assert_eq!(v3[..2], [0x22, 0]);
    assert_eq!(v3[4..], [0, 0, 0, 1, 4, 0, 0, 0, 224, 0, 23, 175]);
    assert_eq!((&v2[..2], &v2[4..]), (&[0x16, 0][..], &[224, 0, 23, 175][..]));
    for m in [v3, v2] {
        let sum: u32 = m.chunks(2).map(|c| u32::from(u16::from_be_bytes([c[0], c[1]]))).sum();
        assert_eq!((sum & 0xffff) + (sum >> 16), 0xffff, "the checksum");
    }
}

#[test]
fn says_whether_it_is_a_core() {
    let of = |t: &str| {
        let a = parse(format!("<QDP><device><type>{t}</type><name>x</name></device></QDP>").as_bytes()).unwrap();
        (a.core, a.emulator)
    };
    assert_eq!([of("core"), of("emulator"), of("touchscreen")], [(true, false), (false, true), (false, false)]);
    assert!(!parse(b"<QDP><device><name>x</name></device></QDP>").unwrap().core);
}

#[test]
fn one_sender_cannot_crowd_the_others_out() {
    let mut h = Heard::default();
    let fake = |h: &mut Heard, t| (0..40).for_each(|i| h.hear(announced(&format!("f{i:02}")), ip("10.0.0.66"), t));
    fake(&mut h, 0);
    assert_eq!(h.cores(0).len(), 4);
    h.hear(announced("real"), ip("10.0.0.1"), 0);
    assert_eq!(h.cores(0).len(), 5);
    // Nor can many the one that is wanted.
    let mut h = Heard::default();
    h.wanted = Some("real".into());
    for i in 0..CORES_MAX {
        h.hear(announced(&format!("c{i:03}")), IpAddr::from([10, 0, 1, i as u8]), 0);
    }
    h.hear(announced("real"), ip("10.0.0.1"), 0);
    assert!(h.cores(0).iter().any(|c| c.said.name == "real"));
    // Which is not a way to fill it either.
    for i in 0..=255 {
        h.hear(announced("real"), IpAddr::from([10, 0, 2, i]), 0);
    }
    assert!(h.cores(0).len() <= CORES_MAX + 8);
}

#[test]
fn names_that_only_look_alike_are_made_alike() {
    for c in ['\u{200b}', '\u{200e}', '\u{202e}', '\u{2060}', '\u{2066}', '\u{feff}', '\u{ad}'] {
        assert_eq!(announced(&format!("A{c}")).name, "A", "{c:?}");
    }
}

#[test]
fn a_hostile_datagram_takes_no_longer_than_another() {
    let nested = format!(
        "<QDP><device><type><name>{}</name></type></device><control><design_pretty></design_pretty></control></QDP>",
        "&".repeat(8000)
    );
    let began = Instant::now();
    for _ in 0..200 {
        assert_eq!(parse(nested.as_bytes()), None);
    }
    assert!(began.elapsed() < Duration::from_millis(200), "{:?}", began.elapsed());
    // An entity near the end, and letters of several bytes after an "&".
    assert_eq!(announced("a&ééééééééééé;b&amp;").name, "a&ééééééééééé;b&");
}
