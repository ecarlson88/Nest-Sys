//! The server's UI definition read into the pages made for the Nest: those
//! whose ID starts with `nest_`, each a list of controls in reading order.
//! What a control shows is [`crate::reading`]'s.

use crate::level::Scale;
use crate::reading::read;
use crate::rules::{as_number, block_holds, cut, State};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// What the ID of a page for the Nest starts with, in any case.
pub const PREFIX: &str = "nest_";
/// Containers in containers, at most; a control deeper is left out, as is
/// one in a container that holds itself.
const DEPTH_MAX: usize = 32;
const CONTROLS_MAX: usize = 200;
const PAGES_MAX: usize = 100;
/// A row of controls, in percent of the page's height: controls whose tops
/// are this close are read left to right.
const ROW: f64 = 5.0;
/// The default and the fastest repeat of a button that repeats while held.
const REPEAT_MS: f64 = 200.0;
const REPEAT_MIN_MS: f64 = 50.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub controls: Vec<Control>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A button fired by a click.
    Tap,
    Toggle,
    /// A button that is down while the click is, pressed again every
    /// `repeat_ms` if given.
    Held {
        repeat_ms: Option<u64>,
    },
    Level(Scale),
    Meter(Scale),
    Select,
    List {
        read_only: bool,
    },
    Nav {
        page: String,
    },
    Light,
    Label,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub id: String,
    pub kind: Kind,
    /// The control's definition, as the server sent it.
    pub(crate) element: Value,
    /// Itself and the containers it is in: an ID and a `visible_when` each.
    shown_when: Vec<(String, Value)>,
    /// The devices it wakes.
    pub(crate) wakes: Vec<String>,
}

fn is_nest(id: &str) -> bool {
    id.get(..PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(PREFIX))
}

/// A binding's list of actions, or its one action.
fn first_action(actions: &Value) -> &Value {
    actions.as_array().map_or(actions, |list| list.first().unwrap_or(&Value::Null))
}

pub(crate) fn press(element: &Value) -> &Value {
    first_action(&element["bindings"]["do"]["press"])
}

fn button(element: &Value) -> Kind {
    let press = press(element);
    let release = &element["bindings"]["do"]["release"];
    let mode = press["mode"].as_str().unwrap_or("");
    if mode == "toggle" && press["toggle_key"].as_str().is_some_and(|k| !k.is_empty()) {
        Kind::Toggle
    } else if mode == "hold_repeat" {
        let ms = as_number(&press["hold_repeat_ms"]).filter(|ms| *ms > 0.0).unwrap_or(REPEAT_MS);
        Kind::Held { repeat_ms: Some(ms.max(REPEAT_MIN_MS) as u64) }
    } else if release.is_object() || release.as_array().is_some_and(|r| !r.is_empty()) {
        Kind::Held { repeat_ms: None }
    } else {
        Kind::Tap
    }
}

/// None for a control the Nest does not show.
fn kind(element: &Value, pages: &HashSet<&str>) -> Option<Kind> {
    let show = &element["bindings"]["show"];
    Some(match element["type"].as_str()? {
        "button" => button(element),
        "slider" | "fader" => Kind::Level(Scale::from_json(element)),
        "gauge" | "level_meter" => Kind::Meter(Scale::from_json(element)),
        "select" => Kind::Select,
        "list" => Kind::List { read_only: element["list_style"] == "static" },
        "page_nav" => {
            let page = element["target_page"].as_str().filter(|p| pages.contains(p))?;
            Kind::Nav { page: page.to_string() }
        }
        "status_led" => Kind::Light,
        // One whose words never change is a caption.
        "label" if show["value"]["key"].is_string() || show["look"]["key"].is_string() => Kind::Label,
        _ => return None,
    })
}

/// A control's definition without its many empty fields.
fn definition(element: &Value) -> Value {
    let set = element.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null());
    Value::Object(set.map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// Where a control sits, in percent of what holds it.
struct Place {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn place(placements: &Value, id: &str) -> Place {
    let p = &placements[id];
    let n = |key: &str, blank: f64| as_number(&p[key]).unwrap_or(blank);
    Place { x: n("x", 0.0), y: n("y", 0.0), w: n("w", 100.0), h: n("h", 100.0) }
}

fn page(id: &str, page: &Value, pages: &HashSet<&str>) -> Page {
    let elements: Vec<&Value> = page["elements"].as_array().map(|e| e.iter().collect()).unwrap_or_default();
    let by_id: HashMap<&str, &Value> = elements.iter().filter_map(|e| Some((e["id"].as_str()?, *e))).collect();
    let layouts = page["layouts"].as_array();
    let layout =
        layouts.and_then(|l| l.iter().find(|l| l["primary"] == true).or(l.first())).cloned().unwrap_or(Value::Null);
    let hidden = |id: &str| layout["hidden"].as_array().is_some_and(|h| h.iter().any(|i| i == id));
    let mut controls: Vec<((i64, f64), Control)> = Vec::new();
    for element in elements {
        let Some(id) = element["id"].as_str().filter(|id| !id.is_empty()) else { continue };
        let Some(kind) = kind(element, pages) else { continue };
        let mut at = place(&layout["placements"], id);
        let mut shown_when = Vec::new();
        let (mut held, mut out) = (Some(element), hidden(id));
        while let Some(e) = held {
            let id = e["id"].as_str().unwrap_or("");
            shown_when.push((id.to_string(), e["bindings"]["show"]["visible_when"].clone()));
            held = e["parent"].as_str().and_then(|p| by_id.get(p).copied());
            if let Some(parent) = held.and_then(|e| e["id"].as_str()) {
                let box_ = place(&layout["placements"], parent);
                at.x = box_.x + at.x * box_.w / 100.0;
                at.y = box_.y + at.y * box_.h / 100.0;
                out |= hidden(parent);
            }
            out |= shown_when.len() > DEPTH_MAX;
            if out {
                break;
            }
        }
        if out {
            continue;
        }
        let wakes = element["wake_devices"].as_array();
        let wakes = wakes.map(|w| w.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        let row = (at.y / ROW).round() as i64;
        controls
            .push(((row, at.x), Control { id: id.to_string(), kind, element: definition(element), shown_when, wakes }));
    }
    controls.sort_by(|((r1, x1), _), ((r2, x2), _)| r1.cmp(r2).then(x1.total_cmp(x2)));
    controls.truncate(CONTROLS_MAX);
    let title = page["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(id);
    Page { id: id.to_string(), title: cut(title.to_string()), controls: controls.into_iter().map(|(_, c)| c).collect() }
}

/// The pages for the Nest in a `ui.definition`'s `ui`, in the project's order.
pub fn pages(ui: &Value) -> Vec<Page> {
    let all = ui["pages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let nest: Vec<(&str, &Value)> = all
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .filter(|(id, p)| is_nest(id) && p["render_mode"] != "custom")
        .take(PAGES_MAX)
        .collect();
    let ids: HashSet<&str> = nest.iter().map(|(id, _)| *id).collect();
    nest.iter().map(|(id, p)| page(id, p, &ids)).collect()
}

impl Control {
    /// Whether it shows now: a script's `ui.<id>.visible` when set, else its
    /// `visible_when`, for itself and each container it is in.
    pub fn shown(&self, state: &State) -> bool {
        self.shown_when.iter().all(|(id, when)| match state.get(&format!("ui.{id}.visible")) {
            Some(v) if !v.is_null() => !(*v == Value::Bool(false) || v == "false"),
            _ => when.is_null() || block_holds(when, state),
        })
    }

    fn is_mute(&self, state: &State) -> bool {
        let named = |text: &str| text.to_lowercase().contains("mute");
        self.kind == Kind::Toggle
            && (named(&self.id)
                || named(self.element["label"].as_str().unwrap_or(""))
                || named(&read(self, state).label))
    }
}

impl Page {
    /// The controls shown now, as indexes into `controls`.
    pub fn shown(&self, state: &State) -> Vec<usize> {
        (0..self.controls.len()).filter(|i| self.controls[*i].shown(state)).collect()
    }

    /// The level and its mute, when they are all the page shows: a volume knob.
    pub fn volume(&self, state: &State) -> Option<(usize, Option<usize>)> {
        let shown = self.shown(state);
        let is_level = |i: &usize| matches!(self.controls[*i].kind, Kind::Level(_));
        let level = *shown.iter().find(|i| is_level(i))?;
        match shown.iter().filter(|i| **i != level).collect::<Vec<_>>().as_slice() {
            [] => Some((level, None)),
            [mute] if self.controls[**mute].is_mute(state) => Some((level, Some(**mute))),
            _ => None,
        }
    }
}
