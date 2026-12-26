//! The app driven as the ring and click drive it.
#![allow(dead_code)]

use nest_ui::input::{Button, Event};
use openavc::app::{App, Stop, View};
use openavc::net::{FromServer, ToServer};
use openavc::page::pages;
use openavc::rules::State;
use serde_json::{json, Value};

pub struct Hand {
    pub app: App,
    pub now: u64,
    button: Button,
}

impl Hand {
    pub fn new(server: Option<&str>, page: Option<&str>, screen_off_ms: Option<u64>) -> Hand {
        let app = App::new(server.map(str::to_string), page.map(str::to_string), screen_off_ms, 0);
        Hand { app, now: 0, button: Button::default() }
    }

    /// Connected, on a page of these controls placed in order.
    pub fn on(elements: Value, state: Value) -> Hand {
        Hand::with(json!([ui_page("nest_a", elements)]), state)
    }

    pub fn with(ui_pages: Value, state: Value) -> Hand {
        let mut h = Hand::new(Some("av:8080"), None, None);
        h.connect(ui_pages, state);
        h
    }

    pub fn connect(&mut self, ui_pages: Value, s: Value) {
        self.take(FromServer::Connected);
        self.take(FromServer::Snapshot(state(s)));
        self.edit(ui_pages);
    }

    pub fn edit(&mut self, ui_pages: Value) {
        self.take(FromServer::Pages(pages(&json!({"pages": ui_pages}))));
    }

    pub fn take(&mut self, m: FromServer) {
        self.app.take(m, self.now);
        self.app.tick(self.now);
    }

    pub fn change(&mut self, key: &str, value: Value) {
        self.take(FromServer::Changed(vec![(key.into(), value)]));
    }

    /// Time passes, 10 ms a round.
    pub fn wait(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + 10).min(end);
            if let Some(ev) = self.button.tick(self.now) {
                self.app.handle(ev, self.now);
            }
            self.app.tick(self.now);
        }
    }

    fn give(&mut self, events: Vec<Event>) {
        for ev in events {
            self.app.handle(ev, self.now);
        }
        self.app.tick(self.now);
    }

    pub fn down(&mut self) {
        let events = self.button.down(self.now);
        self.give(events);
    }

    pub fn up(&mut self) {
        let events = self.button.up(self.now);
        self.give(events);
    }

    pub fn click(&mut self) {
        self.down();
        self.wait(100);
        self.up();
    }

    pub fn hold(&mut self, ms: u64) {
        self.down();
        self.wait(ms);
        self.up();
    }

    pub fn turn(&mut self, detents: i32) {
        self.give(vec![Event::Turn(detents)]);
    }

    /// To the next stop.
    pub fn step(&mut self, steps: i32) {
        self.turn(steps * nest_ui::input::LIST_DETENTS);
    }

    pub fn sent(&mut self) -> Vec<ToServer> {
        self.app.take_sent()
    }

    /// The ID of the control the ring is on; "" on the Pages stop.
    pub fn focus(&self) -> String {
        match self.app.view() {
            View::Page { page, stop: Stop::Control(i) } => self.app.pages()[page].controls[i].id.clone(),
            View::Page { stop: Stop::Pages, .. } => String::new(),
            v => panic!("not on a control: {v:?}"),
        }
    }

    pub fn title(&self) -> String {
        match self.app.view() {
            View::Page { page, .. } => self.app.pages()[page].title.clone(),
            v => panic!("not on a page: {v:?}"),
        }
    }
}

pub fn state(v: Value) -> State {
    v.as_object().unwrap().clone().into_iter().collect()
}

pub fn ui_page(id: &str, elements: Value) -> Value {
    let placements: serde_json::Map<String, Value> = elements
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, e)| (e["id"].as_str().unwrap().to_string(), json!({"x": 0, "y": i * 10})))
        .collect();
    json!({"id": id, "name": id.to_uppercase(), "elements": elements,
        "layouts": [{"primary": true, "placements": placements}]})
}

pub fn tap(id: &str) -> Value {
    json!({"id": id, "type": "button", "bindings": {"do": {"press": [{"action": "macro"}]}}})
}

pub fn toggle(id: &str, key: &str) -> Value {
    json!({"id": id, "type": "button", "bindings": {"do": {"press": [
        {"mode": "toggle", "toggle_key": key, "toggle_value": true}]}}})
}

pub fn level(id: &str, kind: &str, key: &str) -> Value {
    json!({"id": id, "type": kind, "min": 0, "max": 100, "step": 1,
        "bindings": {"show": {"value": {"key": key}}}})
}

pub fn press(id: &str) -> ToServer {
    ToServer::Press(id.into())
}

pub fn release(id: &str) -> ToServer {
    ToServer::Release(id.into())
}
