//! Saves the app's main screens as PNGs, run against the made-up household:
//!
//!     cargo run -p sonos --example shots -- OUT_DIR
use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::Event;
use sonos::app::{App, Screen};
use sonos::fake::Household;
use sonos::settings::Settings;
use sonos::worker::{Config, Worker};
use std::time::{Duration, Instant};

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "shots".into()));
    std::fs::create_dir_all(&out).unwrap();
    let house = Household::start(&["Living Room", "Kitchen", "Office"]).unwrap();
    house.room(2).radio = true;
    let worker = Worker::spawn(Config { port: house.rooms[0].0.port(), ssdp: false, sweep: false });
    let mut app = App::new(Settings { hosts: vec![std::net::Ipv4Addr::LOCALHOST], ..Settings::default() }, None, 0);
    let start = Instant::now();
    let mut canvas = Canvas::new(FACE);
    let now = |s: &Instant| s.elapsed().as_millis() as u64;
    let run = |app: &mut App, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            let t = now(&start);
            for r in worker.replies() {
                app.reply(r, t);
            }
            app.tick(t);
            for s in app.out.drain(..) {
                worker.send(s);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let mut shot = |app: &App, name: &str| {
        sonos::draw::draw(app, &mut canvas, now(&start));
        std::fs::write(out.join(format!("{name}.png")), canvas.to_png()).unwrap();
        println!("{name}: {:?}", app.screen());
    };
    let ev = |app: &mut App, e: Event| app.handle(e, now(&start));
    shot(&app, "1-finding");
    run(&mut app, 600);
    ev(&mut app, Event::Turn(2));
    shot(&app, "2-rooms");
    ev(&mut app, Event::Click);
    run(&mut app, 1200);
    shot(&app, "3-playing");
    ev(&mut app, Event::Turn(-4));
    ev(&mut app, Event::Click);
    for _ in 0..12 {
        ev(&mut app, Event::Turn(1));
    }
    run(&mut app, 300);
    shot(&app, "4-volume");
    ev(&mut app, Event::Click);
    ev(&mut app, Event::Turn(8));
    shot(&app, "5-rooms-control");
    ev(&mut app, Event::Click);
    ev(&mut app, Event::Turn(2));
    ev(&mut app, Event::Click);
    run(&mut app, 1200);
    shot(&app, "6-radio");
    // Back to Living Room, into remote mode.
    ev(&mut app, Event::Turn(2));
    ev(&mut app, Event::Click);
    ev(&mut app, Event::Turn(-2));
    ev(&mut app, Event::Click);
    run(&mut app, 1200);
    ev(&mut app, Event::Down);
    ev(&mut app, Event::Hold);
    let held = now(&start);
    while now(&start) < held + 1300 {
        std::thread::sleep(Duration::from_millis(10));
    }
    shot(&app, "7-hold");
    ev(&mut app, Event::Up);
    run(&mut app, 800);
    assert_eq!(app.screen(), Screen::Remote);
    shot(&app, "8-remote");
    ev(&mut app, Event::Click);
    ev(&mut app, Event::Click);
    shot(&app, "9-remote-double-press");
    for _ in 0..6 {
        ev(&mut app, Event::Turn(1));
    }
    shot(&app, "10-remote-volume");
    run(&mut app, 1500);
    ev(&mut app, Event::Down);
    ev(&mut app, Event::Hold);
    let held = now(&start);
    while now(&start) < held + 900 {
        std::thread::sleep(Duration::from_millis(10));
    }
    shot(&app, "11-remote-hold");
}
