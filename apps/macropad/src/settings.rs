//! `settings.json` in the app's folder: the mode and profile used last
//! (DESIGN.md, "What it keeps").

use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Keys,
    Volume,
    Dial,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Keys, Mode::Volume, Mode::Dial];

    pub fn key(self) -> &'static str {
        match self {
            Mode::Keys => "keys",
            Mode::Volume => "volume",
            Mode::Dial => "dial",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Keys => "Keys",
            Mode::Volume => "Volume",
            Mode::Dial => "Dial",
        }
    }

    pub fn index(self) -> usize {
        Mode::ALL.iter().position(|&m| m == self).unwrap_or(0)
    }

    fn from_key(key: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.key() == key)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    /// The profile chosen last, by name; the first when it is gone.
    pub profile: Option<String>,
}

const FILE: &str = "settings.json";
const MAX_BYTES: u64 = 4096;

/// The settings kept in `dir`, or Keys and the first profile.
pub fn load(dir: &Path) -> Settings {
    use std::io::Read;
    let mut text = Vec::new();
    let read = std::fs::File::open(dir.join(FILE)).and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut text));
    let v: serde_json::Value = match read {
        Ok(_) if text.len() as u64 <= MAX_BYTES => serde_json::from_slice(&text).unwrap_or_default(),
        _ => return Settings::default(),
    };
    Settings {
        mode: v.get("mode").and_then(|m| m.as_str()).and_then(Mode::from_key).unwrap_or_default(),
        profile: v.get("profile").and_then(|p| p.as_str()).map(str::to_owned),
    }
}

pub fn save(dir: &Path, s: &Settings) -> std::io::Result<()> {
    let v = serde_json::json!({ "mode": s.mode.key(), "profile": s.profile });
    crate::drive::write_whole(&dir.join(FILE), format!("{v}\n").as_bytes())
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
                let s = rx.try_iter().last().unwrap_or(first);
                if let Err(e) = save(&dir, &s) {
                    eprintln!("macropad: could not keep the settings: {e}");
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

    #[test]
    fn missing_or_broken_means_keys_and_the_first_profile() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load(d.path()), Settings::default());
        for junk in ["", "{", "[]", r#"{"mode": 7}"#, r#"{"mode": "mouse"}"#] {
            std::fs::write(d.path().join(FILE), junk).unwrap();
            assert_eq!(load(d.path()).mode, Mode::Keys, "{junk:?}");
        }
    }

    #[test]
    fn keeps_the_mode_and_profile() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings { mode: Mode::Dial, profile: Some("Teams".into()) };
        let saver = Saver::spawn(d.path().to_path_buf());
        saver.keep(Settings::default());
        saver.keep(s.clone());
        drop(saver);
        assert_eq!(load(d.path()), s);
    }
}
