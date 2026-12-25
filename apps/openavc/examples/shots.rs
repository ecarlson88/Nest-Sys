//! Saves a picture of every screen, to look at:
//!
//!     cargo run -p openavc --example shots -- OUT_DIR

use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Event};
use openavc::app::App;
use openavc::draw::Drawer;
use openavc::net::FromServer;
use openavc::page::pages;
use serde_json::Value;
use std::path::PathBuf;

struct Shots {
    app: App,
    now: u64,
    dir: PathBuf,
    n: usize,
}

impl Shots {
    fn shot(&mut self, name: &str, url: Option<&str>) {
        self.app.tick(self.now);
        let mut canvas = Canvas::new(FACE);
        Drawer::new().frame(&self.app, url, &mut canvas, self.now);
        self.n += 1;
        let file = self.dir.join(format!("{:02}-{name}.png", self.n));
        std::fs::write(file, canvas.to_png()).expect("the folder can be written");
    }

    fn give(&mut self, m: FromServer) {
        self.app.take(m, self.now);
    }

    fn click(&mut self) {
        let mut b = Button::default();
        for ev in b.down(self.now).into_iter().chain(b.up(self.now)) {
            self.app.handle(ev, self.now);
        }
    }

    fn hold(&mut self) {
        for ev in [Event::Down, Event::Hold, Event::Up] {
            self.app.handle(ev, self.now);
        }
    }
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("a folder for the pictures"));
    std::fs::create_dir_all(&dir).expect("the folder can be made");
    let project: Value = serde_json::from_str(include_str!("../tools/project.avc")).expect("the project is JSON");
    let mut s = Shots { app: App::new(None, None, None, 0), now: 0, dir, n: 0 };
    s.shot("setup", Some("http://192.168.1.50:8480/?k=0123456789abcdef0123456789abcdef"));
    s.app.set_server("192.168.1.5:8080".into(), 0);
    s.shot("connecting", None);
    s.give(FromServer::Waiting { code: "562-103".into(), space: "Nest test room".into() });
    s.shot("waiting", None);
    s.give(FromServer::Denied);
    s.shot("denied", None);
    s.give(FromServer::Connected);
    let variables = project["variables"].as_array().into_iter().flatten();
    let mut state: openavc::rules::State =
        variables.map(|v| (format!("var.{}", v["id"].as_str().unwrap_or("")), v["default"].clone())).collect();
    state.insert("var.power".into(), "on".into());
    s.give(FromServer::Snapshot(state));
    s.give(FromServer::Pages(Vec::new()));
    s.shot("no-pages", None);
    let found = pages(&project["ui"]);
    let controls: Vec<String> = found[0].controls.iter().map(|c| c.id.clone()).collect();
    s.give(FromServer::Pages(found));
    s.app.handle(Event::Turn(2), 0);
    for id in &controls {
        s.shot(id, None);
        if ["sld_level", "sel_source"].contains(&id.as_str()) {
            s.click();
            s.app.handle(Event::Turn(2), 0);
            s.shot(&format!("{id}-open"), None);
            s.hold();
        }
        s.app.handle(Event::Turn(2), 0);
    }
    s.shot("pages-stop", None);
    s.give(FromServer::Refused { control: None, message: "The amplifier is offline, so nothing was sent.".into() });
    s.shot("refused", None);
    s.now = 4_000;
    s.app.tick(s.now);
    s.hold();
    s.shot("list", None);
    s.app.handle(Event::Down, s.now);
    s.app.handle(Event::Hold, s.now);
    s.now += 1_500;
    s.shot("leaving", None);
    s.app.handle(Event::Up, s.now);
    s.app.handle(Event::Turn(2), s.now);
    s.click();
    s.shot("volume", None);
    s.give(FromServer::Changed(vec![("var.mute".into(), true.into())]));
    s.shot("volume-muted", None);
    s.give(FromServer::Changed(vec![("var.volume".into(), Value::Null)]));
    s.shot("volume-unknown", None);
}
