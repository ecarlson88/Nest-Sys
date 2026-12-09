//! The ring keyboard, as state (tools/launcher/WIFI.md): the keys of a set
//! sit round the edge, the ring moves one key a detent, a click types the
//! key at the top.

/// A key of the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    /// Deletes the last character.
    Delete,
    /// Joins with what is typed.
    Done,
    /// Goes to the next set.
    NextSet,
}

/// The longest password typed (WPA's limit).
pub const MAX_PASSWORD: usize = 63;

/// What a click did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Typed,
    Deleted,
    NextSet,
    Done,
    /// Nothing: Done too soon, a character past the limit, Delete with
    /// nothing typed.
    Refused,
}

use Key::{Char, Delete, Done, NextSet};

#[rustfmt::skip]
const LOWER: &[Key] = &[Char('a'), Char('b'), Char('c'), Char('d'), Char('e'), Char('f'), Char('g'), Char('h'), Char('i'), Char('j'), Char('k'), Char('l'), Char('m'), Char('n'), Char('o'), Char('p'), Char('q'), Char('r'), Char('s'), Char('t'), Char('u'), Char('v'), Char('w'), Char('x'), Char('y'), Char('z'), Delete, Done, NextSet];
#[rustfmt::skip]
const UPPER: &[Key] = &[Char('A'), Char('B'), Char('C'), Char('D'), Char('E'), Char('F'), Char('G'), Char('H'), Char('I'), Char('J'), Char('K'), Char('L'), Char('M'), Char('N'), Char('O'), Char('P'), Char('Q'), Char('R'), Char('S'), Char('T'), Char('U'), Char('V'), Char('W'), Char('X'), Char('Y'), Char('Z'), Delete, Done, NextSet];
#[rustfmt::skip]
const DIGITS: &[Key] = &[Char('0'), Char('1'), Char('2'), Char('3'), Char('4'), Char('5'), Char('6'), Char('7'), Char('8'), Char('9'), Char(' '), Char('.'), Char('-'), Char('_'), Char('@'), Char('!'), Char('#'), Char('$'), Char('%'), Char('&'), Char('*'), Char('+'), Char('='), Char('?'), Delete, Done, NextSet];
#[rustfmt::skip]
const SYMBOLS: &[Key] = &[Char('"'), Char('\''), Char('('), Char(')'), Char(','), Char('/'), Char(':'), Char(';'), Char('<'), Char('>'), Char('['), Char('\\'), Char(']'), Char('^'), Char('`'), Char('{'), Char('|'), Char('}'), Char('~'), Delete, Done, NextSet];

/// The sets, in the order NextSet goes through them: lower case, upper
/// case, digits with space and the common symbols, the other symbols. Each
/// fits in half a turn of the ring (60 detents).
pub const SETS: [&[Key]; 4] = [LOWER, UPPER, DIGITS, SYMBOLS];

#[derive(Clone, PartialEq, Eq)]
pub struct Keyboard {
    /// Which of [`SETS`].
    pub set: usize,
    /// The key at the top.
    pub at: usize,
    pub text: String,
    /// The shortest text Done takes.
    pub min: usize,
}

/// Without the text, which is a password.
impl std::fmt::Debug for Keyboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyboard")
            .field("set", &self.set)
            .field("at", &self.at)
            .field("typed", &self.text.len())
            .field("min", &self.min)
            .finish()
    }
}

impl Keyboard {
    pub fn new(min: usize, text: String) -> Keyboard {
        Keyboard { set: 0, at: 0, text, min }
    }

    /// Moves `detents` keys, round the set.
    pub fn turn(&mut self, detents: i32) {
        let n = SETS[self.set].len() as i64;
        self.at = (self.at as i64 + detents as i64).rem_euclid(n) as usize;
    }

    pub fn key(&self) -> Key {
        SETS[self.set][self.at]
    }

    /// Types the key at the top.
    pub fn click(&mut self) -> Typed {
        match self.key() {
            Key::Char(_) if self.text.len() >= MAX_PASSWORD => Typed::Refused,
            Key::Char(c) => {
                self.text.push(c);
                Typed::Typed
            }
            Key::Delete => match self.text.pop() {
                Some(_) => Typed::Deleted,
                None => Typed::Refused,
            },
            Key::Done if self.done_ready() => Typed::Done,
            Key::Done => Typed::Refused,
            Key::NextSet => {
                self.set = (self.set + 1) % SETS.len();
                self.at = 0;
                Typed::NextSet
            }
        }
    }

    pub fn done_ready(&self) -> bool {
        self.text.len() >= self.min
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(k: &mut Keyboard, key: Key) {
        for (set, keys) in SETS.iter().enumerate() {
            if let Some(i) = keys.iter().position(|&x| x == key) {
                k.set = set;
                k.at = i;
                return;
            }
        }
        panic!("no key {key:?}");
    }

    #[test]
    fn every_printable_ascii_character_is_in_one_set() {
        let mut chars: Vec<char> = SETS
            .iter()
            .flat_map(|s| s.iter())
            .filter_map(|k| match k {
                Key::Char(c) => Some(*c),
                _ => None,
            })
            .collect();
        let n = chars.len();
        chars.sort();
        chars.dedup();
        assert_eq!(chars.len(), n, "a character twice");
        assert_eq!(chars, (0x20u8..=0x7e).map(char::from).collect::<Vec<_>>());
    }

    #[test]
    fn every_set_ends_with_delete_done_and_next() {
        for set in SETS {
            assert_eq!(set[set.len() - 3..], [Key::Delete, Key::Done, Key::NextSet]);
        }
        assert_eq!(SETS[0][0], Key::Char('a'));
    }

    #[test]
    fn each_set_fits_in_half_a_turn() {
        for set in SETS {
            assert!(set.len() <= 30, "{}", set.len());
        }
    }

    #[test]
    fn a_click_types_and_delete_removes() {
        let mut k = Keyboard::new(0, String::new());
        assert_eq!(k.click(), Typed::Typed);
        to(&mut k, Key::Char('Z'));
        assert_eq!(k.click(), Typed::Typed);
        assert_eq!(k.text, "aZ");
        to(&mut k, Key::Delete);
        assert_eq!(k.click(), Typed::Deleted);
        assert_eq!(k.text, "a");
        k.click();
        assert_eq!(k.click(), Typed::Refused);
        assert_eq!(k.text, "");
    }

    #[test]
    fn turning_wraps_round_the_set() {
        let mut k = Keyboard::new(0, String::new());
        k.turn(-1);
        assert_eq!(k.key(), Key::NextSet);
        k.turn(2);
        assert_eq!(k.key(), Key::Char('b'));
        k.turn(SETS[0].len() as i32 * 3);
        assert_eq!(k.key(), Key::Char('b'));
    }

    #[test]
    fn next_set_keeps_the_text_and_starts_at_the_first_key() {
        let mut k = Keyboard::new(0, "ab".into());
        to(&mut k, Key::NextSet);
        assert_eq!(k.click(), Typed::NextSet);
        assert_eq!((k.set, k.at, k.key(), k.text.as_str()), (1, 0, Key::Char('A'), "ab"));
        k.set = SETS.len() - 1;
        k.at = SETS[k.set].len() - 1;
        k.click();
        assert_eq!((k.set, k.at), (0, 0));
    }

    #[test]
    fn done_is_refused_until_min_and_typing_stops_at_63() {
        let mut k = Keyboard::new(8, "1234567".into());
        assert!(!k.done_ready());
        to(&mut k, Key::Done);
        assert_eq!(k.click(), Typed::Refused);
        to(&mut k, Key::Char('8'));
        k.click();
        assert!(k.done_ready());
        to(&mut k, Key::Done);
        assert_eq!(k.click(), Typed::Done);
        let mut k = Keyboard::new(8, "x".repeat(MAX_PASSWORD));
        assert_eq!(k.click(), Typed::Refused);
        assert_eq!(k.text.len(), MAX_PASSWORD);
    }
}
