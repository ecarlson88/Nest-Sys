//! The one setting kept: the preset used last, in `settings.json` in the
//! app's folder.

use crate::timer::Preset;
use std::path::Path;

const FILE: &str = "settings.json";
const NEW: &str = "settings.json.new";
/// More than any settings file this app writes; anything longer is not one.
const MAX_BYTES: u64 = 4096;

/// The preset kept in `dir`, or 25/5 when there is none to be read.
pub fn load(dir: &Path) -> Preset {
    read(dir).unwrap_or(Preset::Short)
}

fn read(dir: &Path) -> Option<Preset> {
    use std::io::Read;
    let mut text = Vec::new();
    std::fs::File::open(dir.join(FILE)).ok()?.take(MAX_BYTES + 1).read_to_end(&mut text).ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&text).ok()?;
    Preset::from_key(v.get("preset")?.as_str()?)
}

/// Keeps `preset` in `dir`, whole: written to a new file, synced, then
/// renamed over the old, so a power cut leaves one or the other.
pub fn save(dir: &Path, preset: Preset) -> std::io::Result<()> {
    use std::io::Write;
    let new = dir.join(NEW);
    let mut f = std::fs::File::create(&new)?;
    f.write_all(format!("{}\n", serde_json::json!({ "preset": preset.key() })).as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(new, dir.join(FILE))
}

/// Saves on a thread of its own, so a slow flash never holds up the loop
/// that reads the ring. Dropping it waits for what it was handed.
pub struct Saver {
    tx: Option<std::sync::mpsc::Sender<Preset>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Saver {
    pub fn spawn(dir: std::path::PathBuf) -> Saver {
        let (tx, rx) = std::sync::mpsc::channel::<Preset>();
        let thread = std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                // Only the latest of those waiting matters.
                let preset = rx.try_iter().last().unwrap_or(first);
                match save(&dir, preset) {
                    Ok(()) => eprintln!("pomodoro: kept {}", preset.key()),
                    Err(e) => eprintln!("pomodoro: could not keep the preset: {e}"),
                }
            }
        });
        Saver { tx: Some(tx), thread: Some(thread) }
    }

    pub fn keep(&self, preset: Preset) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(preset);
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
    fn missing_or_broken_means_25_5() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load(d.path()), Preset::Short);
        for junk in ["", "{", "[]", r#"{"preset": 7}"#, r#"{"preset": "90/30"}"#] {
            std::fs::write(d.path().join("settings.json"), junk).unwrap();
            assert_eq!(load(d.path()), Preset::Short, "{junk:?}");
        }
    }

    #[test]
    fn keeps_the_last_preset() {
        let d = tempfile::tempdir().unwrap();
        save(d.path(), Preset::Long).unwrap();
        assert_eq!(load(d.path()), Preset::Long);
        assert!(!d.path().join("settings.json.new").exists());
    }

    #[test]
    fn a_half_written_new_file_is_ignored_and_replaced() {
        let d = tempfile::tempdir().unwrap();
        save(d.path(), Preset::Long).unwrap();
        std::fs::write(d.path().join("settings.json.new"), "{\"pre").unwrap();
        assert_eq!(load(d.path()), Preset::Long);
        save(d.path(), Preset::Short).unwrap();
        assert_eq!(load(d.path()), Preset::Short);
    }

    #[test]
    fn the_saver_keeps_the_last_preset_off_the_callers_thread() {
        let d = tempfile::tempdir().unwrap();
        let saver = Saver::spawn(d.path().to_path_buf());
        saver.keep(Preset::Short);
        saver.keep(Preset::Long);
        drop(saver); // waits for what was handed to it
        assert_eq!(load(d.path()), Preset::Long);
    }
}
