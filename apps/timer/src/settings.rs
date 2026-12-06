//! What the app keeps, in `settings.json` in its folder: the last four
//! timer lengths started, and the alarms.

use std::path::Path;

use serde_json::{json, Value};

use crate::timer::{MAX_MS, MIN_MS};

const FILE: &str = "settings.json";
const NEW: &str = "settings.json.new";
/// More than any settings file this app writes; anything longer is not one.
const MAX_BYTES: u64 = 4096;
/// Recent timers kept, and alarms at most.
pub const RECENTS: usize = 4;
pub const ALARMS: usize = 6;

/// An alarm: a time of day, in minutes after midnight, and whether it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alarm {
    pub minute: u16,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Lengths started, in ms, newest first.
    pub recents: Vec<u64>,
    /// By time of day, each time once.
    pub alarms: Vec<Alarm>,
}

impl Settings {
    /// A timer of `length_ms` was started: to the front of the recents.
    pub fn used(&mut self, length_ms: u64) {
        self.recents.retain(|&ms| ms != length_ms);
        self.recents.insert(0, length_ms);
        self.recents.truncate(RECENTS);
    }

    /// Sorted by time, each time once (on wins), at most ALARMS.
    pub fn tidy_alarms(&mut self) {
        let mut alarms: Vec<Alarm> = Vec::new();
        for a in &self.alarms {
            match alarms.iter_mut().find(|b| b.minute == a.minute) {
                Some(b) => b.on |= a.on,
                None => alarms.push(*a),
            }
        }
        alarms.sort_by_key(|a| a.minute);
        alarms.truncate(ALARMS);
        self.alarms = alarms;
    }
}

/// `HH:MM`, 24-hour, as the file keeps a time of day.
fn hhmm(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn minute_of(at: &str) -> Option<u16> {
    let (h, m) = at.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// What `dir` keeps, or nothing when there is nothing to be read.
pub fn load(dir: &Path) -> Settings {
    read(dir).unwrap_or_default()
}

fn read(dir: &Path) -> Option<Settings> {
    use std::io::Read;
    let mut text = Vec::new();
    std::fs::File::open(dir.join(FILE)).ok()?.take(MAX_BYTES + 1).read_to_end(&mut text).ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    let v: Value = serde_json::from_slice(&text).ok()?;
    let mut s = Settings::default();
    for ms in v.get("recents").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) {
        let ms = ms.saturating_mul(1000);
        if (MIN_MS..=MAX_MS).contains(&ms) && !s.recents.contains(&ms) && s.recents.len() < RECENTS {
            s.recents.push(ms);
        }
    }
    for a in v.get("alarms").and_then(Value::as_array).into_iter().flatten() {
        let minute = a.get("at").and_then(Value::as_str).and_then(minute_of);
        let on = a.get("on").and_then(Value::as_bool);
        if let (Some(minute), Some(on)) = (minute, on) {
            s.alarms.push(Alarm { minute, on });
        }
    }
    s.tidy_alarms();
    Some(s)
}

/// Keeps `s` in `dir`, whole: written to a new file, synced, then renamed
/// over the old, so a power cut leaves one or the other.
pub fn save(dir: &Path, s: &Settings) -> std::io::Result<()> {
    use std::io::Write;
    let recents: Vec<u64> = s.recents.iter().map(|ms| ms / 1000).collect();
    let alarms: Vec<Value> = s.alarms.iter().map(|a| json!({ "at": hhmm(a.minute), "on": a.on })).collect();
    let new = dir.join(NEW);
    let mut f = std::fs::File::create(&new)?;
    f.write_all(format!("{}\n", json!({ "recents": recents, "alarms": alarms })).as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(new, dir.join(FILE))
}

/// Saves on a thread of its own, so a slow flash never holds up the loop
/// that reads the ring. Dropping it waits for what it was handed.
pub struct Saver {
    tx: Option<std::sync::mpsc::Sender<Settings>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Saver {
    pub fn spawn(dir: std::path::PathBuf) -> Saver {
        let (tx, rx) = std::sync::mpsc::channel::<Settings>();
        let thread = std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                // Only the latest of those waiting matters.
                let s = rx.try_iter().last().unwrap_or(first);
                if let Err(e) = save(&dir, &s) {
                    eprintln!("timer: could not keep the settings: {e}");
                }
            }
        });
        Saver { tx: Some(tx), thread: Some(thread) }
    }

    pub fn keep(&self, s: Settings) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(s);
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alarm(h: u16, m: u16, on: bool) -> Alarm {
        Alarm { minute: h * 60 + m, on }
    }

    #[test]
    fn used_moves_to_the_front_and_keeps_four() {
        let mut s = Settings::default();
        for ms in [60_000, 120_000, 180_000, 240_000, 120_000, 300_000] {
            s.used(ms);
        }
        assert_eq!(s.recents, [300_000, 120_000, 240_000, 180_000]);
    }

    #[test]
    fn round_trips_whole() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings { recents: vec![600_000, 180_000], alarms: vec![alarm(7, 45, false), alarm(12, 30, true)] };
        save(dir.path(), &s).unwrap();
        assert_eq!(load(dir.path()), s);
        let text = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(text.contains("\"07:45\"") && text.contains("600"), "{text}");
        assert!(!dir.path().join("settings.json.new").exists());
    }

    #[test]
    fn missing_or_broken_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load(d.path()), Settings::default());
        for junk in ["", "{", "[]", r#"{"recents": "x", "alarms": 7}"#] {
            std::fs::write(d.path().join("settings.json"), junk).unwrap();
            assert_eq!(load(d.path()), Settings::default(), "{junk:?}");
        }
        let big = format!(r#"{{"recents": [60], "pad": "{}"}}"#, "x".repeat(5000));
        std::fs::write(d.path().join("settings.json"), big).unwrap();
        assert_eq!(load(d.path()), Settings::default(), "over 4096 bytes");
    }

    #[test]
    fn settings_are_cleaned_on_load() {
        let d = tempfile::tempdir().unwrap();
        let alarms: Vec<String> = (0..10).map(|i| format!("\"{:02}:00\"", 23 - i)).collect();
        let alarms: Vec<String> = alarms.iter().map(|at| format!(r#"{{"at": {at}, "on": true}}"#)).collect();
        let text = format!(
            r#"{{"recents": [60, 120, 60, 0, 172800, 1.5, 180, 240, 300, 360],
                "alarms": [{{"at": "25:99", "on": true}}, {{"at": "7:5", "on": true}}, {{"at": "12:30", "on": false}},
                           {{"at": "12:30", "on": true}}, {{"at": "06:15"}}, {}]}}"#,
            alarms.join(", ")
        );
        std::fs::write(d.path().join("settings.json"), text).unwrap();
        let s = load(d.path());
        assert_eq!(s.recents, [60_000, 120_000, 180_000, 240_000]);
        assert_eq!(s.alarms.len(), ALARMS);
        assert_eq!(s.alarms[0], alarm(12, 30, true), "one 12:30, on wins");
        assert!(s.alarms.windows(2).all(|w| w[0].minute < w[1].minute), "{:?}", s.alarms);
        assert!(!s.alarms.iter().any(|a| a.minute == 6 * 60 + 15), "an alarm without on is dropped");
    }

    #[test]
    fn the_saver_keeps_the_last_off_the_callers_thread() {
        let d = tempfile::tempdir().unwrap();
        let saver = Saver::spawn(d.path().to_path_buf());
        saver.keep(Settings { recents: vec![60_000], alarms: vec![] });
        saver.keep(Settings { recents: vec![120_000], alarms: vec![] });
        drop(saver);
        assert_eq!(load(d.path()).recents, [120_000]);
    }
}
