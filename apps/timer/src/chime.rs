//! The chime when time is up or an alarm rings: a few notes, one after another. The
//! unit's beeper drops a tone sent while another waits, so each is given
//! out only once the one before has had time to sound.

/// A tone for the piezo: its pitch and how long it sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub hz: i32,
    pub ms: u64,
}

/// Three rising notes, longer and higher than Pomodoro's so that an alarm
/// is heard across a room. A piezo is loudest around a few kHz; to be tuned
/// by ear on the unit.
pub const NOTES: [Note; 3] = [Note { hz: 2500, ms: 400 }, Note { hz: 3000, ms: 400 }, Note { hz: 3500, ms: 400 }];
/// The silence between notes.
pub const GAP_MS: u64 = 80;

/// Plays NOTES once per `start`, a note at a time.
#[derive(Default)]
pub struct Chimer {
    /// The note to give out next, while a chime is under way.
    next: Option<usize>,
    /// When it is due.
    at_ms: u64,
}

impl Chimer {
    pub fn start(&mut self, now_ms: u64) {
        self.next = Some(0);
        self.at_ms = now_ms;
    }

    /// The note to play now, if one is due.
    pub fn due(&mut self, now_ms: u64) -> Option<Note> {
        let i = self.next?;
        if now_ms < self.at_ms {
            return None;
        }
        let note = NOTES[i];
        self.at_ms = now_ms + note.ms + GAP_MS;
        self.next = (i + 1 < NOTES.len()).then_some(i + 1);
        Some(note)
    }

    /// Notes are still to come.
    pub fn busy(&self) -> bool {
        self.next.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_each_note_once_the_last_has_sounded() {
        let mut c = Chimer::default();
        assert!(!c.busy() && c.due(0).is_none());
        c.start(0);
        let step = NOTES[0].ms + GAP_MS;
        assert_eq!(c.due(0), Some(NOTES[0]));
        assert_eq!(c.due(step - 1), None);
        assert_eq!(c.due(step), Some(NOTES[1]));
        assert_eq!(c.due(2 * step), Some(NOTES[2]));
        assert_eq!(c.due(10_000), None);
        assert!(!c.busy());
    }
}
