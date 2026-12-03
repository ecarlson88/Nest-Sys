//! A fake Core speaking QRC on 127.0.0.1, for tests. Its design is the one
//! Designer's emulation described in tests/data/designer (the controls of
//! Other_ Gain were not captured, so it has none); how it
//! answers Set, Get and change groups is assumed from what Designer printed.

// Shared by qsys's tests and surface's (tests/runner.rs); each uses a part.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

type Key = (String, String);

/// What a wrong login is answered with: QSC's documentation does not say.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Wrong {
    #[default]
    Error,
    /// Logon is answered well, and the next request is not.
    ErrorLater,
    HangUp,
    HangUpLater,
    /// Nothing at all.
    Silent,
}

/// A change group: its controls, and those changed since its last poll.
#[derive(Default)]
struct Group {
    members: BTreeSet<Key>,
    dirty: BTreeSet<Key>,
}

#[derive(Default)]
struct State {
    /// (component, control) -> the control's GetControls description.
    controls: BTreeMap<Key, Value>,
    components: Vec<Value>,
    groups: BTreeMap<String, Group>,
    /// Combo boxes' options, which only Get and Poll report.
    choices: BTreeMap<Key, Value>,
    password: Option<String>,
    wrong: Wrong,
    /// Logons tried, and whether it is the backup of a pair.
    logons: usize,
    standby: bool,
    /// The code "logon required" is answered with.
    refusal: Option<i64>,
    /// The connections open, to cut.
    conns: Vec<TcpStream>,
    /// How long each answer takes, as over a slow network.
    delay: std::time::Duration,
}

pub struct MockCore {
    pub port: u16,
    state: Arc<Mutex<State>>,
}

impl MockCore {
    pub fn start() -> MockCore {
        let mut s = State::default();
        let components: Value = serde_json::from_str(include_str!("../data/designer/components.json")).unwrap();
        s.components = components.as_array().unwrap().clone();
        for fixture in [
            include_str!("../data/designer/controls_NEST_Panel.json"),
            include_str!("../data/designer/controls_NEST_Zone1.json"),
            include_str!("../data/designer/controls_Nest_Combo.json"),
        ] {
            let list: Value = serde_json::from_str(fixture).unwrap();
            let name = list["Name"].as_str().unwrap();
            for c in list["Controls"].as_array().unwrap() {
                s.controls.insert((name.into(), c["Name"].as_str().unwrap().into()), c.clone());
            }
        }
        let get: Value = serde_json::from_str(include_str!("../data/designer/get_Nest_Combo_Control.json")).unwrap();
        for c in get["Controls"].as_array().unwrap() {
            s.choices.insert(("Nest_Combo".into(), c["Name"].as_str().unwrap().into()), c["Choices"].clone());
        }
        let state = Arc::new(Mutex::new(s));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = state.clone();
        thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let st = shared.clone();
                if let Ok(c) = conn.try_clone() {
                    st.lock().unwrap().conns.push(c);
                }
                thread::spawn(move || serve(conn, st));
            }
        });
        MockCore { port, state }
    }

    /// Requires Logon with this password before anything else.
    pub fn require_password(&self, password: &str) {
        self.state.lock().unwrap().password = Some(password.into());
    }

    pub fn no_password(&self) {
        self.state.lock().unwrap().password = None;
    }

    pub fn answer_wrong_logins(&self, how: Wrong) {
        self.state.lock().unwrap().wrong = how;
    }

    /// How many logins were tried.
    pub fn logons(&self) -> usize {
        self.state.lock().unwrap().logons
    }

    pub fn refuse_with(&self, code: i64) {
        self.state.lock().unwrap().refusal = Some(code);
    }

    pub fn set_standby(&self, standby: bool) {
        self.state.lock().unwrap().standby = standby;
    }

    /// Makes every answer from now on take this long.
    pub fn slow_down(&self, delay: std::time::Duration) {
        self.state.lock().unwrap().delay = delay;
    }

    /// A control's value as the Core holds it.
    pub fn value(&self, component: &str, control: &str) -> Value {
        self.state.lock().unwrap().controls[&(component.to_owned(), control.to_owned())]["Value"].clone()
    }

    /// Cuts every connection open, as a Core going away would; new ones
    /// are still taken.
    pub fn drop_connections(&self) {
        for c in self.state.lock().unwrap().conns.drain(..) {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
    }

    /// A change made on the Core's side (a UCI, another client, a script).
    pub fn change(&self, component: &str, control: &str, value: Value) {
        set_value(&mut self.state.lock().unwrap(), component, control, value).unwrap();
    }
}

fn set_value(s: &mut State, component: &str, control: &str, value: Value) -> Result<(), &'static str> {
    let key = (component.to_owned(), control.to_owned());
    let c = s.controls.get_mut(&key).ok_or("unknown control")?;
    c["String"] = match &value {
        Value::String(t) => Value::String(t.clone()),
        v => Value::String(v.to_string()),
    };
    // Text controls have no Value, only String.
    if c.get("Value").is_some() {
        c["Value"] = value;
    }
    for group in s.groups.values_mut() {
        if group.members.contains(&key) {
            group.dirty.insert(key.clone());
        }
    }
    Ok(())
}

/// A control's state as Get and Poll report it: no Type, a Boolean's Value
/// as 0.0/1.0, a Text control's as 0.0, and Choices for a combo box.
fn state(s: &State, key: &Key) -> Value {
    let c = &s.controls[key];
    let value = match (c["Type"].as_str(), &c["Value"]) {
        (Some("Boolean"), Value::Bool(b)) => json!(if *b { 1.0 } else { 0.0 }),
        (Some("Text"), _) => json!(0.0),
        (_, v) => v.clone(),
    };
    let mut out = json!({"Component": key.0, "Name": key.1, "String": c["String"], "Value": value});
    if let Some(choices) = s.choices.get(key) {
        out["Choices"] = choices.clone();
    }
    out
}

fn send(conn: &mut TcpStream, msg: Value) {
    // In two writes, so a reader sees a message split across reads.
    let mut bytes = serde_json::to_vec(&msg).unwrap();
    bytes.push(0);
    let half = bytes.len() / 2;
    let _ = conn.write_all(&bytes[..half]);
    let _ = conn.flush();
    let _ = conn.write_all(&bytes[half..]);
}

fn serve(mut conn: TcpStream, state: Arc<Mutex<State>>) {
    send(
        &mut conn,
        json!({"jsonrpc": "2.0", "method": "EngineStatus",
                           "params": {"State": "Active", "DesignName": "mock", "IsEmulator": true}}),
    );
    let mut logged_on = false;
    let mut asked = false;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = match conn.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(end) = buf.iter().position(|&b| b == 0) {
            let frame: Vec<u8> = buf.drain(..=end).collect();
            let msg: Value = serde_json::from_slice(&frame[..end]).unwrap();
            let Some(id) = msg.get("id").cloned() else { continue };
            let delay = state.lock().unwrap().delay;
            thread::sleep(delay);
            {
                let mut s = state.lock().unwrap();
                let logon = msg["method"] == "Logon";
                s.logons += usize::from(logon);
                let wrong = logon && s.password.as_deref().is_some_and(|pw| msg["params"]["Password"] != pw);
                let hang_up =
                    wrong && s.wrong == Wrong::HangUp || !logon && !logged_on && asked && s.wrong == Wrong::HangUpLater;
                asked |= logon;
                if hang_up && s.password.is_some() {
                    let _ = conn.shutdown(std::net::Shutdown::Both);
                    return;
                }
                if wrong && s.wrong == Wrong::Silent {
                    continue;
                }
                if s.standby {
                    let e = json!({"code": -32604, "message": "Core is on Standby"});
                    send(&mut conn, json!({"jsonrpc": "2.0", "id": id, "error": e}));
                    continue;
                }
                if wrong && matches!(s.wrong, Wrong::ErrorLater | Wrong::HangUpLater) {
                    send(&mut conn, json!({"jsonrpc": "2.0", "id": id, "result": true}));
                    continue;
                }
            }
            let reply = match dispatch(&mut state.lock().unwrap(), &msg, &mut logged_on) {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err((code, message)) => json!({"jsonrpc": "2.0", "id": id,
                                               "error": {"code": code, "message": message}}),
            };
            send(&mut conn, reply);
        }
    }
}

fn dispatch(s: &mut State, msg: &Value, logged_on: &mut bool) -> Result<Value, (i64, &'static str)> {
    let p = &msg["params"];
    let method = msg["method"].as_str().unwrap_or("");
    if method == "Logon" {
        if s.password.as_deref().is_some_and(|pw| p["Password"] != pw) {
            return Err((10, "Logon required"));
        }
        *logged_on = true;
        return Ok(json!(true));
    }
    if s.password.is_some() && !*logged_on {
        return Err((s.refusal.unwrap_or(10), "Logon required"));
    }
    let name = p["Name"].as_str().unwrap_or("").to_owned();
    match method {
        "Component.GetComponents" => Ok(Value::Array(s.components.clone())),
        "Component.GetControls" => {
            if !s.components.iter().any(|c| c["Name"] == name) {
                return Err((8, "unknown component"));
            }
            let controls: Vec<Value> =
                s.controls.iter().filter(|((c, _), _)| *c == name).map(|(_, v)| v.clone()).collect();
            Ok(json!({"Name": name, "Controls": controls}))
        }
        "Component.Get" => {
            let mut out = Vec::new();
            for c in p["Controls"].as_array().ok_or((-32602, "bad params"))? {
                let key = (name.clone(), c["Name"].as_str().unwrap_or("").to_owned());
                if !s.controls.contains_key(&key) {
                    return Err((8, "unknown control"));
                }
                let mut v = state(s, &key);
                v.as_object_mut().unwrap().remove("Component");
                out.push(v);
            }
            Ok(json!({"Name": name, "Controls": out}))
        }
        "Component.Set" => {
            for c in p["Controls"].as_array().ok_or((-32602, "bad params"))? {
                let control = c["Name"].as_str().unwrap_or("");
                set_value(s, &name, control, c["Value"].clone()).map_err(|m| (8, m))?;
            }
            Ok(json!(true))
        }
        "ChangeGroup.AddComponentControl" => {
            let id = p["Id"].as_str().unwrap_or("").to_owned();
            let comp = p["Component"]["Name"].as_str().unwrap_or("").to_owned();
            let group = s.groups.entry(id.clone()).or_default();
            let mut count = 0;
            for c in p["Component"]["Controls"].as_array().ok_or((-32602, "bad params"))? {
                let key = (comp.clone(), c["Name"].as_str().unwrap_or("").to_owned());
                // A control's first poll reports its current value.
                group.members.insert(key.clone());
                group.dirty.insert(key);
                count += 1;
            }
            Ok(json!({"Id": id, "Count": count}))
        }
        "ChangeGroup.Poll" => {
            let id = p["Id"].as_str().unwrap_or("").to_owned();
            let dirty = s.groups.get_mut(&id).map(|g| std::mem::take(&mut g.dirty)).unwrap_or_default();
            let changes: Vec<Value> = dirty.iter().map(|key| state(s, key)).collect();
            Ok(json!({"Id": id, "Changes": changes}))
        }
        _ => Err((-32601, "Method not found")),
    }
}
