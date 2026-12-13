//! The MACROPAD drive: a 2 MB FAT12 image the computer sees as a removable
//! drive, made and read here with no `mkfs` or `mount` on the unit, and the
//! app's own copy of the macros it is the way in to (DESIGN.md, "The
//! drive").

use crate::macros::{self, Loaded};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

pub const SIZE: usize = 2 * 1024 * 1024;
pub const LABEL: [u8; 11] = *b"MACROPAD   ";
pub const MACROS: &str = "macros.json";
pub const README: &str = "README.txt";
pub const LAST_LOAD: &str = "LAST-LOAD.txt";

pub const README_TEXT: &str = "Macropad\r\n\
\r\n\
Edit macros.json, then eject this drive (Eject in Explorer, or unplug the\r\n\
Nest). The Nest reads it, says on its screen how many macros it loaded,\r\n\
writes what it found to LAST-LOAD.txt, and the drive comes back.\r\n\
\r\n\
macros.json holds profiles, each a name and a list of macros:\r\n\
\r\n\
  { \"profiles\": [ { \"name\": \"Default\", \"macros\": [\r\n\
      { \"name\": \"Screenshot\", \"keys\": \"win+shift+s\" },\r\n\
      { \"name\": \"Play / pause\", \"media\": \"play_pause\" },\r\n\
      { \"name\": \"Sign-off\", \"text\": \"Thanks,\\n\" } ] } ] }\r\n\
\r\n\
A macro has a name (at most 24 characters) and exactly one of:\r\n\
  keys   ctrl, shift, alt, win (and rightctrl ...) and one key, joined by +:\r\n\
         a-z, 0-9, f1-f12, enter, esc, tab, space, backspace, delete,\r\n\
         insert, home, end, pageup, pagedown, up, down, left, right,\r\n\
         printscreen, menu, and - = [ ] \\ ; ' ` , . /\r\n\
         A list of them, [\"ctrl+k\", \"ctrl+c\"], sends one after another.\r\n\
  media  play_pause, next, previous, stop, mute, volume_up, volume_down\r\n\
  text   typed as on a US keyboard, at most 512 characters\r\n\
\r\n\
At most 16 profiles of 64 macros. A macro that breaks a rule is left off,\r\n\
and LAST-LOAD.txt says why.\r\n";

/// A fresh image holding `files`.
pub fn make(files: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut disk = Cursor::new(vec![0u8; SIZE]);
    let options = fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat12).volume_label(LABEL);
    fatfs::format_volume(&mut disk, options).map_err(|e| format!("formatting the drive: {e}"))?;
    let mut image = disk.into_inner();
    for (name, bytes) in files {
        put(&mut image, name, bytes)?;
    }
    Ok(image)
}

/// Runs `f` on the image's file system; a malformed image is an error, never
/// a crash.
fn with_fs<T>(
    image: &mut Vec<u8>,
    f: impl FnOnce(&fatfs::FileSystem<&mut Cursor<&mut Vec<u8>>>) -> std::io::Result<T>,
) -> Result<T, String> {
    let run = std::panic::AssertUnwindSafe(|| -> std::io::Result<T> {
        let mut disk = Cursor::new(&mut *image);
        let fs = fatfs::FileSystem::new(&mut disk, fatfs::FsOptions::new())?;
        let out = f(&fs)?;
        fs.unmount()?;
        Ok(out)
    });
    match std::panic::catch_unwind(run) {
        Ok(r) => r.map_err(|e| format!("the drive cannot be read: {e}")),
        Err(_) => Err("the drive cannot be read".into()),
    }
}

/// The file `name` in the image's top folder, at most `max` bytes; None if
/// there is no such file.
pub fn get(image: &[u8], name: &str, max: usize) -> Result<Option<Vec<u8>>, String> {
    let mut copy = image.to_vec();
    with_fs(&mut copy, |fs| {
        let found = fs
            .root_dir()
            .iter()
            .filter_map(Result::ok)
            .find(|e| e.is_file() && e.file_name().eq_ignore_ascii_case(name));
        let Some(entry) = found else { return Ok(None) };
        if entry.len() > max as u64 {
            return Err(std::io::Error::other(format!("{name} is larger than {} KB", max / 1024)));
        }
        let mut bytes = Vec::new();
        entry.to_file().take(max as u64 + 1).read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    })
}

/// Writes `name` in the image's top folder, replacing what was there.
pub fn put(image: &mut Vec<u8>, name: &str, bytes: &[u8]) -> Result<(), String> {
    with_fs(image, |fs| {
        let root = fs.root_dir();
        let existing =
            root.iter().filter_map(Result::ok).find(|e| e.is_file() && e.file_name().eq_ignore_ascii_case(name));
        let mut file = match existing {
            Some(e) => e.to_file(),
            None => root.create_file(name)?,
        };
        file.truncate()?;
        file.write_all(bytes)?;
        file.flush()
    })
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes `bytes` to `path` whole: to a new file, synced, then renamed over
/// the old, so a power cut leaves one or the other.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    let mut f = std::fs::File::create(&new)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(new, path)
}

fn read_limited(path: &Path, max: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(std::io::Error::other(format!("{} is larger than expected", path.display())));
    }
    Ok(bytes)
}

/// The app's copy of the macros in its folder, the hash of the last copy
/// taken from the drive beside it, and the drive's image.
pub struct Store {
    pub dir: PathBuf,
    pub image: PathBuf,
}

/// What the drive gave when read.
#[derive(Debug, PartialEq)]
pub enum Took {
    /// Usable: now the app's copy.
    Loaded(Loaded),
    /// Not usable, and why; the app's copy is as it was.
    Refused(String),
}

impl Store {
    fn copy(&self) -> PathBuf {
        self.dir.join(MACROS)
    }

    fn hash_file(&self) -> PathBuf {
        self.dir.join("macros.sha256")
    }

    /// The macros in use, from the app's copy; on a first start (or with a
    /// copy that cannot be used) the example, written as the app's copy.
    /// Then the image: made if missing or unreadable, and given the app's
    /// copy if that was edited over SSH since it was last taken from the
    /// drive; left as it is unless `image_free` (the computer does not have
    /// it). Returns the macros and the problem with the app's copy, if any.
    pub fn prepare(&self, image_free: bool) -> (Loaded, Option<String>) {
        let mut problem = None;
        let copy = match read_limited(&self.copy(), macros::MAX_FILE) {
            Ok(bytes) => match macros::parse(&bytes) {
                Ok(_) => Some(bytes),
                Err(e) => {
                    problem = Some(format!("The macros in use could not be read ({e}); the example is in use"));
                    None
                }
            },
            Err(_) => None,
        };
        let copy = copy.unwrap_or_else(|| {
            let bytes = macros::EXAMPLE.as_bytes().to_vec();
            if let Err(e) = write_whole(&self.copy(), &bytes) {
                eprintln!("macropad: could not write {}: {e}", self.copy().display());
            }
            bytes
        });
        let loaded = macros::parse(&copy).expect("checked above, or the example");
        // The computer has the image and would not let go: written at the
        // next start instead.
        if !image_free {
            return (loaded, problem);
        }
        let hash = sha256(&copy);
        let kept = std::fs::read_to_string(self.hash_file()).unwrap_or_default();
        let image =
            std::fs::read(&self.image).ok().filter(|i| i.len() == SIZE && get(i, MACROS, macros::MAX_FILE).is_ok());
        let fresh = |why: &str| {
            eprintln!("macropad: making the drive ({why})");
            make(&[(MACROS, &copy), (README, README_TEXT.as_bytes()), (LAST_LOAD, loaded.report().as_bytes())])
        };
        let made = match image {
            None => Some(fresh("none there, or unreadable")),
            Some(mut image) if kept.trim() != hash => {
                eprintln!("macropad: the macros in use changed since the drive was read; copying them to it");
                Some(put(&mut image, MACROS, &copy).map(|()| image).or_else(|_| fresh("could not copy to it")))
            }
            Some(_) => None,
        };
        match made {
            Some(Ok(image)) => {
                if let Some(parent) = self.image.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match write_whole(&self.image, &image) {
                    Ok(()) => self.keep_hash(&hash),
                    Err(e) => eprintln!("macropad: could not write {}: {e}", self.image.display()),
                }
            }
            Some(Err(e)) => eprintln!("macropad: {e}"),
            None => {}
        }
        (loaded, problem)
    }

    fn keep_hash(&self, hash: &str) {
        if let Err(e) = write_whole(&self.hash_file(), format!("{hash}\n").as_bytes()) {
            eprintln!("macropad: could not keep the macros' hash: {e}");
        }
    }

    /// Reads the image the computer let go of: a usable macros.json becomes
    /// the app's copy. Either way the answer goes on the drive as
    /// LAST-LOAD.txt. The image must not be attached while this runs.
    pub fn take(&self) -> Took {
        let mut image = match read_limited(&self.image, SIZE) {
            Ok(i) if i.len() == SIZE => i,
            _ => {
                let (loaded, _) = self.prepare_after_loss();
                return Took::Refused(format!("The drive was lost and made again; {} in use", loaded.count()));
            }
        };
        let read = match get(&image, MACROS, macros::MAX_FILE) {
            Ok(Some(bytes)) => match macros::parse(&bytes) {
                Ok(loaded) => match write_whole(&self.copy(), &bytes) {
                    Ok(()) => {
                        self.keep_hash(&sha256(&bytes));
                        Took::Loaded(loaded)
                    }
                    Err(e) => Took::Refused(format!("Could not keep the macros: {e}")),
                },
                Err(e) => Took::Refused(e),
            },
            Ok(None) => Took::Refused("There is no macros.json on the drive".into()),
            Err(e) => Took::Refused(format!("The drive could not be read: {e}")),
        };
        let note = match &read {
            Took::Loaded(l) => l.report(),
            Took::Refused(why) => format!("Not loaded: {why}.\r\nThe macros in use are as they were.\r\n"),
        };
        match put(&mut image, LAST_LOAD, note.as_bytes()) {
            Ok(()) => {
                if let Err(e) = write_whole(&self.image, &image) {
                    eprintln!("macropad: could not write {}: {e}", self.image.display());
                }
            }
            // An image the file system code cannot write is made again.
            Err(_) => {
                let _ = std::fs::remove_file(&self.image);
                self.prepare(true);
            }
        }
        read
    }

    fn prepare_after_loss(&self) -> (Loaded, Option<String>) {
        let _ = std::fs::remove_file(&self.image);
        self.prepare(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store { dir: d.path().join("app"), image: d.path().join("scratch/drive.img") };
        std::fs::create_dir_all(&s.dir).unwrap();
        (d, s)
    }

    fn on_drive(s: &Store, name: &str) -> Option<Vec<u8>> {
        get(&std::fs::read(&s.image).unwrap(), name, SIZE).unwrap()
    }

    #[test]
    fn an_image_is_fat12_labelled_macropad() {
        let image = make(&[("a.txt", b"hello")]).unwrap();
        assert_eq!(image.len(), SIZE);
        // The boot sector's file system type and volume label.
        assert_eq!(&image[54..62], b"FAT12   ");
        assert_eq!(&image[43..54], &LABEL);
        assert_eq!(get(&image, "A.TXT", 100).unwrap().as_deref(), Some(&b"hello"[..]));
        assert_eq!(get(&image, "b.txt", 100).unwrap(), None);
    }

    #[test]
    fn put_replaces_a_file_whole() {
        let mut image = make(&[("macros.json", b"a much longer first version")]).unwrap();
        put(&mut image, "macros.json", b"short").unwrap();
        assert_eq!(get(&image, "macros.json", 100).unwrap().as_deref(), Some(&b"short"[..]));
        assert!(get(&image, "macros.json", 3).is_err(), "over the limit");
    }

    #[test]
    fn rubbish_is_an_error_not_a_crash() {
        for junk in [vec![0u8; SIZE], vec![0xffu8; SIZE], vec![7u8; 100]] {
            assert!(get(&junk, MACROS, 100).is_err());
        }
        let mut half = make(&[(MACROS, macros::EXAMPLE.as_bytes())]).unwrap();
        half[512..8192].fill(0xff);
        let _ = get(&half, MACROS, macros::MAX_FILE); // either answer, no panic
    }

    #[test]
    fn a_first_start_makes_the_drive_from_the_example() {
        let (_d, s) = store();
        let (loaded, problem) = s.prepare(true);
        assert_eq!(problem, None);
        assert_eq!(loaded, macros::parse(macros::EXAMPLE.as_bytes()).unwrap());
        assert_eq!(std::fs::read(s.dir.join(MACROS)).unwrap(), macros::EXAMPLE.as_bytes());
        assert_eq!(on_drive(&s, MACROS).unwrap(), macros::EXAMPLE.as_bytes());
        assert!(on_drive(&s, README).is_some());
        assert!(String::from_utf8(on_drive(&s, LAST_LOAD).unwrap()).unwrap().contains("Loaded 8 macros"));
    }

    #[test]
    fn a_usable_file_taken_from_the_drive_becomes_the_copy() {
        let (_d, s) = store();
        s.prepare(true);
        let mine = br#"{"macros": [{"name": "Copy", "keys": "ctrl+c"}, {"name": "Bad", "keys": "nope"}]}"#;
        let mut image = std::fs::read(&s.image).unwrap();
        put(&mut image, MACROS, mine).unwrap();
        std::fs::write(&s.image, &image).unwrap();
        let Took::Loaded(l) = s.take() else { panic!() };
        assert_eq!((l.count(), l.left_off.len()), (1, 1));
        assert_eq!(std::fs::read(s.dir.join(MACROS)).unwrap(), mine);
        let note = String::from_utf8(on_drive(&s, LAST_LOAD).unwrap()).unwrap();
        assert!(note.contains("Loaded 1 macros") && note.contains("unknown key"), "{note}");
        // Started again, nothing is copied back: the drive has what is in use.
        let before = std::fs::read(&s.image).unwrap();
        assert_eq!(s.prepare(true).0.count(), 1);
        assert_eq!(std::fs::read(&s.image).unwrap(), before);
    }

    #[test]
    fn an_unusable_file_leaves_the_copy_and_says_why_on_the_drive() {
        let (_d, s) = store();
        s.prepare(true);
        let mut image = std::fs::read(&s.image).unwrap();
        put(&mut image, MACROS, b"{ \"macros\": [ ").unwrap();
        std::fs::write(&s.image, &image).unwrap();
        let Took::Refused(why) = s.take() else { panic!() };
        assert!(why.contains("not JSON"), "{why}");
        assert_eq!(std::fs::read(s.dir.join(MACROS)).unwrap(), macros::EXAMPLE.as_bytes());
        let note = String::from_utf8(on_drive(&s, LAST_LOAD).unwrap()).unwrap();
        assert!(note.starts_with("Not loaded: macros.json is not JSON"), "{note}");
        // The broken file stays on the drive, to be put right there.
        assert_eq!(on_drive(&s, MACROS).unwrap(), b"{ \"macros\": [ ");
    }

    #[test]
    fn a_missing_macros_file_on_the_drive_is_refused() {
        let (_d, s) = store();
        std::fs::create_dir_all(s.image.parent().unwrap()).unwrap();
        std::fs::write(&s.image, make(&[]).unwrap()).unwrap();
        std::fs::write(s.dir.join("macros.sha256"), sha256(macros::EXAMPLE.as_bytes())).unwrap();
        assert_eq!(s.take(), Took::Refused("There is no macros.json on the drive".into()));
    }

    #[test]
    fn a_malformed_image_is_made_again() {
        let (_d, s) = store();
        s.prepare(true);
        std::fs::write(&s.image, vec![0xffu8; SIZE]).unwrap();
        assert!(matches!(s.take(), Took::Refused(_)));
        assert_eq!(on_drive(&s, MACROS).unwrap(), macros::EXAMPLE.as_bytes());
        std::fs::write(&s.image, b"short").unwrap();
        assert!(matches!(s.take(), Took::Refused(_)));
        assert!(on_drive(&s, MACROS).is_some());
    }

    #[test]
    fn an_edit_over_ssh_is_copied_to_the_drive_at_the_next_start() {
        let (_d, s) = store();
        s.prepare(true);
        let edited = br#"{"macros": [{"name": "Paste", "keys": "ctrl+v"}]}"#;
        std::fs::write(s.dir.join(MACROS), edited).unwrap();
        let (loaded, _) = s.prepare(true);
        assert_eq!(loaded.profiles[0].macros[0].name, "Paste");
        assert_eq!(on_drive(&s, MACROS).unwrap(), edited);
        assert!(on_drive(&s, README).is_some(), "the rest of the drive stays");
    }

    #[test]
    fn a_broken_copy_means_the_example_and_says_so() {
        let (_d, s) = store();
        std::fs::write(s.dir.join(MACROS), b"nonsense").unwrap();
        let (loaded, problem) = s.prepare(true);
        assert_eq!(loaded.count(), 8);
        assert!(problem.unwrap().contains("could not be read"));
    }
}
