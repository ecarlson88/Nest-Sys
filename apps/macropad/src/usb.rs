//! The thread beside the ring loop that does everything slow: makes the
//! drive, sets up the gadget, then every second reads whether the computer
//! is connected and whether it let go of the drive (DESIGN.md, "The drive"
//! and "Writing to the computer").

use crate::drive::{Store, Took};
use crate::macros::Loaded;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// What the thread tells the app.
#[derive(Debug, PartialEq)]
pub enum Note {
    /// The macros in use at the start, and a problem with them, if any.
    Macros(Loaded, Option<String>),
    /// The gadget is up, or why not.
    Gadget(Result<(), String>),
    Connected(bool),
    /// New macros taken from the drive.
    Loaded(Loaded),
    /// Something to show for a while.
    Problem(String),
}

/// What the app asks of the thread.
#[derive(Debug, PartialEq)]
pub enum Ask {
    /// Take the drive back from the computer and read it.
    Reload,
}

/// Sets the gadget up, with the drive's image; on the unit, gadget::set_up.
pub type Setup = Box<dyn FnOnce(&Path) -> Result<(), String> + Send>;

pub struct Paths {
    pub store: Store,
    /// The drive's `lun.0/file`: the image while the computer has it.
    pub lun: PathBuf,
    /// The UDC's `state`: `configured` while a computer uses the gadget.
    pub udc_state: PathBuf,
}

/// Unplugged this long without an eject, the drive is taken back and read.
pub const UNPLUGGED: Duration = Duration::from_secs(5);
pub const EVERY: Duration = Duration::from_secs(1);
/// How long the drive stays away when taken from a computer that did not
/// eject it: long enough for the computer to see it go (Windows looks once
/// a second), so that it reads it again rather than trusting what it kept.
/// Given back sooner, Windows went on showing the old files.
pub const GONE: Duration = Duration::from_secs(4);

pub fn spawn(paths: Paths, setup: Option<Setup>, notes: Sender<Note>) -> Sender<Ask> {
    let (tx, asks) = channel();
    std::thread::spawn(move || run(paths, setup, notes, asks));
    tx
}

fn run(paths: Paths, setup: Option<Setup>, notes: Sender<Note>, asks: Receiver<Ask>) {
    let mut w = Watch::new(paths);
    let (loaded, problem) = w.start();
    let _ = notes.send(Note::Macros(loaded, problem));
    if let Some(setup) = setup {
        let up = setup(&w.paths.store.image);
        let failed = up.is_err();
        let _ = notes.send(Note::Gadget(up));
        if failed {
            return;
        }
    } else {
        let _ = notes.send(Note::Gadget(Ok(())));
    }
    loop {
        let out = match asks.recv_timeout(EVERY) {
            Ok(Ask::Reload) => w.reload(),
            Err(RecvTimeoutError::Timeout) => w.poll(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        for n in out {
            if notes.send(n).is_err() {
                return;
            }
        }
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

/// One configfs attribute, in one write.
fn put(path: &Path, value: &str) -> std::io::Result<()> {
    std::fs::write(path, format!("{value}\n"))
}

pub struct Watch {
    pub paths: Paths,
    connected: Option<bool>,
    unplugged_since: Option<Instant>,
    /// The drive was taken back during this unplug, not to be again.
    taken: bool,
    /// The computer has the drive, as far as this knows.
    attached: bool,
    /// GONE, or nothing in tests.
    pub gone: Duration,
}

impl Watch {
    pub fn new(paths: Paths) -> Watch {
        Watch { paths, connected: None, unplugged_since: None, taken: false, attached: true, gone: GONE }
    }

    /// The macros in use and the drive, ready before the gadget is set up.
    /// With the gadget up already (the app started again since the boot),
    /// the drive is taken from the computer while it is written, if the
    /// computer allows it.
    pub fn start(&mut self) -> (Loaded, Option<String>) {
        let attached = read_trimmed(&self.paths.lun).is_some_and(|f| !f.is_empty());
        let free = !attached || self.take_away();
        let out = self.paths.store.prepare(free);
        if attached && free {
            self.give_back();
        }
        out
    }

    pub fn poll(&mut self, now: Instant) -> Vec<Note> {
        let mut out = Vec::new();
        let connected = read_trimmed(&self.paths.udc_state).as_deref() == Some("configured");
        if self.connected != Some(connected) {
            self.connected = Some(connected);
            out.push(Note::Connected(connected));
        }
        if connected {
            self.unplugged_since = None;
            self.taken = false;
        } else if self.unplugged_since.is_none() {
            self.unplugged_since = Some(now);
        }
        let Some(file) = read_trimmed(&self.paths.lun) else { return out };
        if file.is_empty() {
            if self.attached {
                // Ejected on the computer.
                out.extend(self.take());
            }
        } else if self.unplugged_since.is_some_and(|t| now.duration_since(t) >= UNPLUGGED) && !self.taken {
            self.taken = true;
            if put(&self.paths.lun, "").is_ok() {
                out.extend(self.take());
            }
        }
        out
    }

    pub fn reload(&mut self) -> Vec<Note> {
        if read_trimmed(&self.paths.lun).is_some_and(|f| !f.is_empty()) && !self.take_away() {
            return vec![Note::Problem("Eject the MACROPAD drive on the computer first".into())];
        }
        self.take()
    }

    /// Takes the drive from a computer that has it, and waits for the
    /// computer to see it gone; false if the computer refuses.
    fn take_away(&mut self) -> bool {
        if put(&self.paths.lun, "").is_err() {
            return false;
        }
        std::thread::sleep(self.gone);
        true
    }

    fn take(&mut self) -> Vec<Note> {
        self.attached = false;
        let mut out = vec![match self.paths.store.take() {
            Took::Loaded(l) => Note::Loaded(l),
            Took::Refused(why) => Note::Problem(why),
        }];
        if let Some(problem) = self.give_back() {
            out.push(Note::Problem(problem));
        }
        out
    }

    fn give_back(&mut self) -> Option<String> {
        match put(&self.paths.lun, &self.paths.store.image.to_string_lossy()) {
            Ok(()) => {
                self.attached = true;
                None
            }
            Err(e) => Some(format!("Could not give the drive back to the computer: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::{self, MACROS};

    /// A unit's two files stood in by plain files: `lun` holds what the
    /// kernel would show.
    fn watch() -> (tempfile::TempDir, Watch) {
        let d = tempfile::tempdir().unwrap();
        let store = Store { dir: d.path().join("app"), image: d.path().join("drive.img") };
        std::fs::create_dir_all(&store.dir).unwrap();
        let paths = Paths { store, lun: d.path().join("lun"), udc_state: d.path().join("state") };
        std::fs::write(&paths.udc_state, "configured\n").unwrap();
        let mut w = Watch::new(paths);
        w.gone = Duration::ZERO;
        w.start();
        std::fs::write(&w.paths.lun, format!("{}\n", w.paths.store.image.display())).unwrap();
        (d, w)
    }

    fn edit_drive(w: &Watch, macros: &[u8]) {
        let mut image = std::fs::read(&w.paths.store.image).unwrap();
        drive::put(&mut image, MACROS, macros).unwrap();
        std::fs::write(&w.paths.store.image, image).unwrap();
    }

    fn lun(w: &Watch) -> String {
        std::fs::read_to_string(&w.paths.lun).unwrap().trim().to_owned()
    }

    const ONE: &[u8] = br#"{"macros": [{"name": "Copy", "keys": "ctrl+c"}]}"#;

    #[test]
    fn says_when_the_computer_comes_and_goes() {
        let (_d, mut w) = watch();
        let t = Instant::now();
        assert_eq!(w.poll(t), [Note::Connected(true)]);
        assert_eq!(w.poll(t), []);
        std::fs::write(&w.paths.udc_state, "not attached\n").unwrap();
        assert_eq!(w.poll(t), [Note::Connected(false)]);
    }

    #[test]
    fn an_eject_reads_the_drive_and_gives_it_back() {
        let (_d, mut w) = watch();
        let t = Instant::now();
        w.poll(t);
        edit_drive(&w, ONE);
        std::fs::write(&w.paths.lun, "\n").unwrap();
        let out = w.poll(t);
        assert!(matches!(&out[..], [Note::Loaded(l)] if l.count() == 1), "{out:?}");
        assert_eq!(lun(&w), w.paths.store.image.to_string_lossy());
        assert_eq!(w.poll(t), [], "once");
    }

    #[test]
    fn unplugged_for_five_seconds_the_drive_is_taken_back_once() {
        let (_d, mut w) = watch();
        let t = Instant::now();
        w.poll(t);
        edit_drive(&w, ONE);
        std::fs::write(&w.paths.udc_state, "not attached\n").unwrap();
        assert_eq!(w.poll(t), [Note::Connected(false)]);
        assert_eq!(w.poll(t + Duration::from_secs(4)), []);
        let out = w.poll(t + UNPLUGGED);
        assert!(matches!(&out[..], [Note::Loaded(_)]), "{out:?}");
        assert_eq!(w.poll(t + Duration::from_secs(30)), [], "once per unplug");
        std::fs::write(&w.paths.udc_state, "configured\n").unwrap();
        assert_eq!(w.poll(t + Duration::from_secs(31)), [Note::Connected(true)]);
    }

    #[test]
    fn a_reload_reads_the_drive() {
        let (_d, mut w) = watch();
        edit_drive(&w, b"not json");
        let out = w.reload();
        assert!(matches!(&out[..], [Note::Problem(p)] if p.contains("not JSON")), "{out:?}");
        assert_eq!(lun(&w), w.paths.store.image.to_string_lossy());
    }
}
