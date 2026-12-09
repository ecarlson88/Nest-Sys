//! What the launcher keeps between runs, in one JSON file
//! (`/media/data/launcher/state.json` on the unit): the app last started,
//! how many times in a row an app failed soon after starting, the
//! launcher's own Settings, and the time zone found (tools/launcher/TIME.md).
//!
//! At boot the last app starts again, unless apps have failed soon after
//! starting [`FAILS_TO_STOP`] times in a row: then the launcher stays on
//! its list, so a broken app cannot keep the unit in a crash loop.

use std::path::Path;

use serde_json::{json, Value};

use crate::time::{self, Found, From};
use crate::zones;

/// An app that ends this soon after starting, other than by being quit,
/// counts as failing to start.
pub const QUICK_MS: u64 = 10_000;
/// Failures to start in a row after which boot stays on the list.
pub const FAILS_TO_STOP: u32 = 2;

/// How long the launcher's screen stays lit without input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenOff {
    After(u64),
    Never,
}

impl ScreenOff {
    /// The choices, in the order Settings offers them.
    pub const CHOICES: [ScreenOff; 4] =
        [ScreenOff::After(30), ScreenOff::After(60), ScreenOff::After(300), ScreenOff::Never];

    pub fn label(self) -> String {
        match self {
            ScreenOff::After(s) if s < 60 => format!("{s} s"),
            ScreenOff::After(s) => format!("{} min", s / 60),
            ScreenOff::Never => "Never".into(),
        }
    }

    /// Whether the screen is off after `idle_ms` without input.
    pub fn is_off(self, idle_ms: u64) -> bool {
        matches!(self, ScreenOff::After(s) if idle_ms >= s * 1000)
    }
}

/// Brightness choices, in percent: 10 to 100 in tens.
pub const BRIGHTNESS_STEP: u8 = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The id of the app last started.
    pub last: Option<String>,
    /// Apps that failed soon after starting, in a row.
    pub quick_fails: u32,
    /// The launcher's brightness, in percent (10 to 100).
    pub brightness: u8,
    pub screen_off: ScreenOff,
    /// The zone picked in Settings; None for automatic.
    pub tz: Option<String>,
    /// The zone found on the unit or by the network, kept for boots without
    /// a network.
    pub tz_found: Option<Found>,
    /// Get apps offers betas too: of an app's stable and beta, the newer.
    pub beta: bool,
    /// The ring and click make sounds, here and in every app
    /// (`NEST_SOUNDS`); an app's alerts sound either way.
    pub sounds: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            last: None,
            quick_fails: 0,
            brightness: 70,
            screen_off: ScreenOff::After(60),
            tz: None,
            tz_found: None,
            beta: false,
            sounds: true,
        }
    }
}

impl State {
    /// The file's state; anything missing or unreadable takes its default.
    pub fn load(path: &Path) -> State {
        let mut s = State::default();
        let Ok(text) = std::fs::read(path) else { return s };
        let Ok(v) = serde_json::from_slice::<Value>(&text) else { return s };
        s.last = v.get("last").and_then(Value::as_str).map(str::to_owned);
        if let Some(n) = v.get("quick_fails").and_then(Value::as_u64) {
            s.quick_fails = n.min(u32::MAX as u64) as u32;
        }
        if let Some(b) = v.get("brightness").and_then(Value::as_u64) {
            s.brightness = clamp_brightness(b as i64);
        }
        s.screen_off = match v.get("screen_off") {
            Some(Value::String(n)) if n == "never" => ScreenOff::Never,
            Some(Value::Number(n)) => n.as_u64().filter(|&s| s > 0).map_or(s.screen_off, ScreenOff::After),
            _ => s.screen_off,
        };
        s.tz = v.get("tz").and_then(Value::as_str).filter(|n| zones::rule_of(n).is_some()).map(str::to_owned);
        s.tz_found = v.get("tz_found").and_then(found_of);
        s.beta = v.get("beta").and_then(Value::as_bool).unwrap_or(false);
        s.sounds = v.get("sounds").and_then(Value::as_bool).unwrap_or(true);
        s
    }

    /// Writes the state, through a new file renamed over the old so that a
    /// power cut leaves one or the other whole.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let screen_off = match self.screen_off {
            ScreenOff::After(s) => json!(s),
            ScreenOff::Never => json!("never"),
        };
        let v = json!({
            "last": self.last,
            "quick_fails": self.quick_fails,
            "brightness": self.brightness,
            "screen_off": screen_off,
        });
        let mut v = v;
        if let Some(tz) = &self.tz {
            v["tz"] = json!(tz);
        }
        if self.beta {
            v["beta"] = json!(true);
        }
        if !self.sounds {
            v["sounds"] = json!(false);
        }
        if let Some(f) = &self.tz_found {
            v["tz_found"] = json!({ "name": f.name, "rule": f.rule, "from": f.from.key() });
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let new = path.with_extension("json.new");
        std::fs::write(&new, format!("{v:#}\n"))?;
        std::fs::rename(new, path)
    }

    /// The zone in use, and where it came from; None for UTC.
    pub fn zone(&self) -> Option<Found> {
        time::resolve(self.tz.as_deref(), self.tz_found.as_ref())
    }

    /// What every app is started with: the zone, the screen-off and the
    /// sounds.
    pub fn app_env(&self) -> Vec<(&'static str, String)> {
        let zone = self.zone();
        let screen_off = match self.screen_off {
            ScreenOff::After(s) => s.to_string(),
            ScreenOff::Never => "never".into(),
        };
        let mut env = vec![
            ("TZ", zone.as_ref().map_or_else(|| "UTC0".to_owned(), |z| z.rule.clone())),
            ("NEST_SCREEN_OFF", screen_off),
            ("NEST_SOUNDS", if self.sounds { "on" } else { "off" }.to_owned()),
        ];
        if let Some(name) = zone.and_then(|z| z.name) {
            env.push(("NEST_TZ_NAME", name));
        }
        env
    }

    /// The app to start at boot, if any: the last one, while it is still
    /// installed and apps are not failing as they start.
    pub fn boot_app<'a>(&self, installed: impl IntoIterator<Item = &'a str>) -> Option<String> {
        let last = self.last.as_deref()?;
        if self.quick_fails >= FAILS_TO_STOP {
            return None;
        }
        installed.into_iter().any(|id| id == last).then(|| last.to_owned())
    }

    /// An app is starting.
    pub fn started(&mut self, id: &str) {
        self.last = Some(id.to_owned());
    }

    /// An app ended after `ran_ms`: quit (exit status 0) or otherwise.
    pub fn ended(&mut self, ran_ms: u64, quit: bool) {
        if quit || ran_ms >= QUICK_MS {
            self.quick_fails = 0;
        } else {
            self.quick_fails = self.quick_fails.saturating_add(1);
        }
    }
}

/// A zone found, as state.json keeps it; None unless its rule is good and
/// it came from the unit or the network.
fn found_of(v: &Value) -> Option<Found> {
    let rule = v.get("rule")?.as_str().filter(|r| nest_ui::clock::Zone::parse(r).is_some())?;
    let from = From::parse(v.get("from")?.as_str()?).filter(|&f| f != From::Manual)?;
    let name = v.get("name").and_then(Value::as_str).filter(|n| zones::rule_of(n).is_some()).map(str::to_owned);
    Some(Found { name, rule: rule.to_owned(), from })
}

pub fn clamp_brightness(percent: i64) -> u8 {
    let step = BRIGHTNESS_STEP as i64;
    ((percent + step / 2) / step * step).clamp(step, 100) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{Found, From};

    fn file(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("launcher-state-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("launcher").join("state.json")
    }

    #[test]
    fn keeps_what_it_saved() {
        let path = file("roundtrip");
        let s = State {
            last: Some("qsys".into()),
            quick_fails: 1,
            brightness: 40,
            screen_off: ScreenOff::Never,
            ..State::default()
        };
        s.save(&path).unwrap();
        assert_eq!(State::load(&path), s);
        let s = State { screen_off: ScreenOff::After(300), ..s };
        s.save(&path).unwrap();
        assert_eq!(State::load(&path), s);
    }

    fn chicago() -> Found {
        Found { name: Some("America/Chicago".into()), rule: "CST6CDT,M3.2.0,M11.1.0".into(), from: From::Network }
    }

    #[test]
    fn zone_round_trips_and_feeds_the_env() {
        let path = file("zone");
        let s = State { tz_found: Some(chicago()), screen_off: ScreenOff::After(300), ..State::default() };
        s.save(&path).unwrap();
        assert_eq!(State::load(&path), s);
        let s = State { tz: Some("Asia/Tokyo".into()), ..s };
        s.save(&path).unwrap();
        assert_eq!(State::load(&path), s);
        let env = State { tz: None, ..s }.app_env();
        assert!(env.contains(&("TZ", "CST6CDT,M3.2.0,M11.1.0".into())));
        assert!(env.contains(&("NEST_TZ_NAME", "America/Chicago".into())));
        assert!(env.contains(&("NEST_SCREEN_OFF", "300".into())));
        let plain = State::default().app_env();
        assert!(plain.contains(&("TZ", "UTC0".into())));
        assert!(!plain.iter().any(|(k, _)| *k == "NEST_TZ_NAME"));
        let never = State { screen_off: ScreenOff::Never, ..State::default() };
        assert!(never.app_env().contains(&("NEST_SCREEN_OFF", "never".into())));
    }

    #[test]
    fn sounds_round_trip_and_feed_the_env() {
        let path = file("sounds");
        assert!(State::default().app_env().contains(&("NEST_SOUNDS", "on".into())));
        let quiet = State { sounds: false, ..State::default() };
        quiet.save(&path).unwrap();
        assert_eq!(State::load(&path), quiet);
        assert!(quiet.app_env().contains(&("NEST_SOUNDS", "off".into())));
    }

    #[test]
    fn unknown_zones_in_state_are_ignored() {
        let path = file("zones");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"tz": 5, "tz_found": {"name": "Mars/Base", "rule": "nope", "from": "network"}}"#)
            .unwrap();
        let s = State::load(&path);
        assert_eq!((s.tz, s.tz_found), (None, None));
        std::fs::write(&path, r#"{"tz": "Mars/Base", "tz_found": {"rule": "JST-9", "from": "manual"}}"#).unwrap();
        let s = State::load(&path);
        assert_eq!((s.tz, s.tz_found), (None, None));
        std::fs::write(&path, r#"{"tz_found": {"name": "Mars/Base", "rule": "JST-9", "from": "unit"}}"#).unwrap();
        let found = State::load(&path).tz_found.unwrap();
        assert_eq!((found.name, found.rule.as_str(), found.from), (None, "JST-9", From::Unit));
    }

    #[test]
    fn beta_is_off_by_default_and_saved_when_on() {
        let path = file("beta");
        assert!(!State::load(&path).beta);
        State::default().save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("beta"));
        let s = State { beta: true, ..State::default() };
        s.save(&path).unwrap();
        assert!(State::load(&path).beta);
        std::fs::write(&path, r#"{"beta": "yes"}"#).unwrap();
        assert!(!State::load(&path).beta);
    }

    #[test]
    fn a_missing_or_broken_file_is_the_defaults() {
        let path = file("broken");
        assert_eq!(State::load(&path), State::default());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(State::load(&path), State::default());
        std::fs::write(&path, r#"{"brightness": 3, "screen_off": 0, "last": 5}"#).unwrap();
        let s = State::load(&path);
        assert_eq!((s.brightness, s.screen_off, s.last), (10, ScreenOff::After(60), None));
    }

    #[test]
    fn boot_starts_the_last_app_while_it_is_installed() {
        let mut s = State::default();
        assert_eq!(s.boot_app(["qsys"]), None, "nothing started yet");
        s.started("qsys");
        assert_eq!(s.boot_app(["avc", "qsys"]).as_deref(), Some("qsys"));
        assert_eq!(s.boot_app(["avc"]), None, "uninstalled since");
    }

    #[test]
    fn boot_stays_on_the_list_after_apps_fail_as_they_start() {
        let mut s = State::default();
        s.started("qsys");
        s.ended(2_000, false);
        assert_eq!(s.boot_app(["qsys"]).as_deref(), Some("qsys"), "one failure is retried");
        s.ended(2_000, false);
        assert_eq!(s.boot_app(["qsys"]), None, "two in a row stay on the list");
        // Running a while, or quitting it, clears the count.
        s.ended(QUICK_MS, false);
        assert_eq!(s.quick_fails, 0);
        s.ended(1_000, false);
        s.ended(1_000, true);
        assert_eq!(s.quick_fails, 0);
    }

    #[test]
    fn screen_off_and_brightness_choices() {
        assert!(!ScreenOff::After(30).is_off(29_999));
        assert!(ScreenOff::After(30).is_off(30_000));
        assert!(!ScreenOff::Never.is_off(u64::MAX));
        let labels: Vec<String> = ScreenOff::CHOICES.iter().map(|c| c.label()).collect();
        assert_eq!(labels, ["30 s", "1 min", "5 min", "Never"]);
        assert_eq!(
            [clamp_brightness(0), clamp_brightness(44), clamp_brightness(45), clamp_brightness(300)],
            [10, 40, 50, 100]
        );
    }
}
