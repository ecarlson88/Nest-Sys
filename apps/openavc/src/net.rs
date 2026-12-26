//! What the screen and the network thread say to each other.

use crate::page::Page;
use crate::rules::State;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum FromServer {
    /// Not approved yet: the code to look for in the Programmer.
    Waiting {
        code: String,
        space: String,
    },
    Denied,
    /// Too many panels are waiting for approval.
    Full,
    NeedsHttps,
    /// Something answers at the address, but not OpenAVC.
    NotOpenAvc,
    Connected,
    Lost,
    Snapshot(State),
    Pages(Vec<Page>),
    Changed(Vec<(String, Value)>),
    Deleted(Vec<String>),
    /// The server moves this panel to a page.
    Go(String),
    /// A command did not go through: the control it came from, and why.
    Refused {
        control: Option<String>,
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToServer {
    Press(String),
    ToggleOff(String),
    Release(String),
    Change(String, Value),
    Select(String, Value),
}

impl ToServer {
    pub fn frame(&self) -> Value {
        match self {
            ToServer::Press(id) => json!({"type": "ui.press", "element_id": id}),
            ToServer::ToggleOff(id) => json!({"type": "ui.toggle_off", "element_id": id}),
            ToServer::Release(id) => json!({"type": "ui.release", "element_id": id}),
            ToServer::Change(id, value) => json!({"type": "ui.change", "element_id": id, "value": value}),
            ToServer::Select(id, value) => json!({"type": "ui.select", "element_id": id, "value": value}),
        }
    }
}
