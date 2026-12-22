//! The ring keyboard for search, as state: the keys sit round the edge, the
//! ring moves one key a detent, a click types the key at the top. Cut down
//! from the launcher's Wi-Fi keyboard (branch `ccr-d7dff9da-b93u6y`): one
//! set of lower-case letters, digits and space, as Music Assistant's search
//! ignores case; the text is shown as typed.

/// A key of the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    /// Deletes the last character.
    Delete,
    /// Searches for what is typed.
    Done,
    /// Leaves without searching.
    Back,
}

/// The longest search typed.
pub const MAX_TEXT: usize = 40;

/// What a click did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Typed,
    Deleted,
    Done,
    Back,
    /// Nothing: Done with nothing typed, a character past the limit, Delete
    /// with nothing typed.
    Refused,
}

use Key::{Back, Char, Delete, Done};

#[rustfmt::skip]
pub const KEYS: &[Key] = &[Char('a'), Char('b'), Char('c'), Char('d'), Char('e'), Char('f'), Char('g'), Char('h'), Char('i'), Char('j'), Char('k'), Char('l'), Char('m'), Char('n'), Char('o'), Char('p'), Char('q'), Char('r'), Char('s'), Char('t'), Char('u'), Char('v'), Char('w'), Char('x'), Char('y'), Char('z'), Char('0'), Char('1'), Char('2'), Char('3'), Char('4'), Char('5'), Char('6'), Char('7'), Char('8'), Char('9'), Char(' '), Delete, Done, Back];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyboard {
    /// The key at the top, in [`KEYS`].
    pub at: usize,
    pub text: String,
}

impl Default for Keyboard {
    fn default() -> Keyboard {
        Keyboard::new()
    }
}

impl Keyboard {
    pub fn new() -> Keyboard {
        Keyboard { at: 0, text: String::new() }
    }

    /// Moves `detents` keys, round the keyboard.
    pub fn turn(&mut self, detents: i32) {
        let n = KEYS.len() as i64;
        self.at = (self.at as i64 + detents as i64).rem_euclid(n) as usize;
    }

    pub fn key(&self) -> Key {
        KEYS[self.at]
    }

    /// Types the key at the top.
    pub fn click(&mut self) -> Typed {
        match self.key() {
            Char(_) if self.text.chars().count() >= MAX_TEXT => Typed::Refused,
            Char(c) => {
                self.text.push(c);
                Typed::Typed
            }
            Delete => match self.text.pop() {
                Some(_) => Typed::Deleted,
                None => Typed::Refused,
            },
            Done if self.text.trim().is_empty() => Typed::Refused,
            Done => Typed::Done,
            Back => Typed::Back,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(k: &mut Keyboard, key: Key) {
        k.at = KEYS.iter().position(|&x| x == key).unwrap_or_else(|| panic!("no key {key:?}"));
    }

    fn type_text(k: &mut Keyboard, text: &str) {
        for c in text.chars() {
            to(k, Key::Char(c));
            assert_eq!(k.click(), Typed::Typed);
        }
    }

    #[test]
    fn keyboard_types_deletes_and_backs_out() {
        let mut k = Keyboard::new();
        type_text(&mut k, "bl");
        to(&mut k, Key::Delete);
        assert_eq!(k.click(), Typed::Deleted);
        to(&mut k, Key::Done);
        assert_eq!(k.click(), Typed::Done);
        assert_eq!(k.text, "b");
        to(&mut k, Key::Back);
        assert_eq!(k.click(), Typed::Back);
    }

    #[test]
    fn done_needs_something_besides_spaces() {
        let mut k = Keyboard::new();
        to(&mut k, Key::Done);
        assert_eq!(k.click(), Typed::Refused);
        type_text(&mut k, "  ");
        to(&mut k, Key::Done);
        assert_eq!(k.click(), Typed::Refused);
    }

    #[test]
    fn the_keys_are_letters_digits_and_space_and_the_ring_goes_round() {
        let chars: String = KEYS.iter().filter_map(|k| if let Key::Char(c) = k { Some(*c) } else { None }).collect();
        assert_eq!(chars, "abcdefghijklmnopqrstuvwxyz0123456789 ");
        let mut k = Keyboard::new();
        assert_eq!(k.key(), Key::Char('a'));
        k.turn(-1);
        assert_eq!(k.key(), Key::Back);
        k.turn(1);
        assert_eq!(k.key(), Key::Char('a'));
    }

    #[test]
    fn text_stops_at_the_limit_and_shows_in_debug() {
        let mut k = Keyboard::new();
        type_text(&mut k, &"a".repeat(MAX_TEXT));
        to(&mut k, Key::Char('b'));
        assert_eq!(k.click(), Typed::Refused);
        assert!(format!("{k:?}").contains("aaa"));
    }
}
