//! Key names, media names and US text, as `macros.json` writes them, turned
//! into what the keyboard and consumer reports send.

/// One press: modifiers and at most one key, or one media usage. Sent as
/// the press, then the release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Key { modifiers: u8, key: u8 },
    Media(u16),
}

pub const LEFT_CTRL: u8 = 0x01;
pub const LEFT_SHIFT: u8 = 0x02;
pub const LEFT_ALT: u8 = 0x04;
pub const LEFT_WIN: u8 = 0x08;
pub const RIGHT_CTRL: u8 = 0x10;
pub const RIGHT_SHIFT: u8 = 0x20;
pub const RIGHT_ALT: u8 = 0x40;
pub const RIGHT_WIN: u8 = 0x80;

fn modifier(name: &str) -> Option<u8> {
    Some(match name {
        "ctrl" | "control" | "leftctrl" => LEFT_CTRL,
        "shift" | "leftshift" => LEFT_SHIFT,
        "alt" | "leftalt" => LEFT_ALT,
        "win" | "windows" | "super" | "cmd" | "leftwin" => LEFT_WIN,
        "rightctrl" => RIGHT_CTRL,
        "rightshift" => RIGHT_SHIFT,
        "rightalt" | "altgr" => RIGHT_ALT,
        "rightwin" => RIGHT_WIN,
        _ => return None,
    })
}

/// Keyboard usages (HID Usage Tables, page 7) by name. F13 and up are past
/// what the descriptor allows (report::MAX_KEY), so they are not here.
const NAMED: [(&str, u8); 46] = [
    ("enter", 0x28),
    ("return", 0x28),
    ("esc", 0x29),
    ("escape", 0x29),
    ("backspace", 0x2a),
    ("tab", 0x2b),
    ("space", 0x2c),
    ("minus", 0x2d),
    ("equal", 0x2e),
    ("leftbracket", 0x2f),
    ("rightbracket", 0x30),
    ("backslash", 0x31),
    ("semicolon", 0x33),
    ("quote", 0x34),
    ("grave", 0x35),
    ("comma", 0x36),
    ("period", 0x37),
    ("slash", 0x38),
    ("capslock", 0x39),
    ("printscreen", 0x46),
    ("scrolllock", 0x47),
    ("pause", 0x48),
    ("insert", 0x49),
    ("home", 0x4a),
    ("pageup", 0x4b),
    ("delete", 0x4c),
    ("del", 0x4c),
    ("end", 0x4d),
    ("pagedown", 0x4e),
    ("right", 0x4f),
    ("left", 0x50),
    ("down", 0x51),
    ("up", 0x52),
    ("numlock", 0x53),
    ("menu", 0x65),
    ("application", 0x65),
    ("-", 0x2d),
    ("=", 0x2e),
    ("[", 0x2f),
    ("]", 0x30),
    ("\\", 0x31),
    (";", 0x33),
    ("'", 0x34),
    ("`", 0x35),
    (",", 0x36),
    ("/", 0x38),
];

fn key(name: &str) -> Option<u8> {
    let b = name.as_bytes();
    match b {
        [c @ b'a'..=b'z'] => return Some(0x04 + (c - b'a')),
        [b'0'] => return Some(0x27),
        [c @ b'1'..=b'9'] => return Some(0x1e + (c - b'1')),
        [b'.'] => return Some(0x37),
        _ => {}
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=12).contains(&n).then(|| 0x3a + n - 1);
    }
    NAMED.iter().find(|(n, _)| *n == name).map(|&(_, k)| k)
}

/// `ctrl+shift+m`: modifiers and at most one key, joined by `+`, in any
/// case (the `+` key itself is `shift+equal`). At least one of them.
pub fn chord(text: &str) -> Result<Step, String> {
    let lower = text.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return Err("empty keys".into());
    }
    let (mut modifiers, mut found) = (0u8, None);
    for part in lower.split('+').map(str::trim) {
        if part.is_empty() {
            return Err(format!("\"{text}\" has an empty part"));
        }
        if let Some(m) = modifier(part) {
            modifiers |= m;
        } else if let Some(k) = key(part) {
            if found.is_some() {
                return Err(format!("\"{text}\" has more than one key"));
            }
            found = Some(k);
        } else {
            return Err(format!("unknown key \"{part}\""));
        }
    }
    Ok(Step::Key { modifiers, key: found.unwrap_or(0) })
}

/// Consumer usages (page 12) by name.
pub fn media(name: &str) -> Result<Step, String> {
    let usage = match name.trim().to_ascii_lowercase().as_str() {
        "play_pause" => 0xcd,
        "next" => 0xb5,
        "previous" => 0xb6,
        "stop" => 0xb7,
        "mute" => 0xe2,
        "volume_up" => 0xe9,
        "volume_down" => 0xea,
        _ => return Err(format!("unknown media key \"{name}\"")),
    };
    Ok(Step::Media(usage))
}

pub const VOLUME_UP: Step = Step::Media(0xe9);
pub const VOLUME_DOWN: Step = Step::Media(0xea);
pub const MUTE: Step = Step::Media(0xe2);

/// The keys `c` is on a US keyboard, shifted or not.
const SHIFTED: [(char, char); 21] = [
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('~', '`'),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
];

/// How a US keyboard types `c`, or None if it has no key for it.
pub fn typed(c: char) -> Option<Step> {
    let plain = |k: char| key(&k.to_string()).map(|key| Step::Key { modifiers: 0, key });
    let shifted = |k: char| key(&k.to_string()).map(|key| Step::Key { modifiers: LEFT_SHIFT, key });
    match c {
        'a'..='z' | '0'..='9' | '-' | '=' | '[' | ']' | '\\' | ';' | '\'' | '`' | ',' | '.' | '/' => plain(c),
        'A'..='Z' => shifted(c.to_ascii_lowercase()),
        ' ' => Some(Step::Key { modifiers: 0, key: 0x2c }),
        '\n' => Some(Step::Key { modifiers: 0, key: 0x28 }),
        '\t' => Some(Step::Key { modifiers: 0, key: 0x2b }),
        _ => SHIFTED.iter().find(|(s, _)| *s == c).and_then(|&(_, k)| shifted(k)),
    }
}

/// `text` as presses, or the first character a US keyboard cannot type.
pub fn text(text: &str) -> Result<Vec<Step>, String> {
    text.chars()
        .filter(|&c| c != '\r')
        .map(|c| typed(c).ok_or_else(|| format!("cannot type {c:?} on a US keyboard")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_read_modifiers_and_one_key() {
        assert_eq!(chord("ctrl+shift+m"), Ok(Step::Key { modifiers: LEFT_CTRL | LEFT_SHIFT, key: 0x10 }));
        assert_eq!(chord(" Win + Shift + S "), Ok(Step::Key { modifiers: LEFT_WIN | LEFT_SHIFT, key: 0x16 }));
        assert_eq!(chord("rightalt+f4"), Ok(Step::Key { modifiers: RIGHT_ALT, key: 0x3d }));
        assert_eq!(chord("win"), Ok(Step::Key { modifiers: LEFT_WIN, key: 0 }));
        assert_eq!(chord("f12"), Ok(Step::Key { modifiers: 0, key: 0x45 }));
        assert_eq!(chord("0"), Ok(Step::Key { modifiers: 0, key: 0x27 }));
    }

    #[test]
    fn chords_refuse_what_they_cannot_send() {
        for bad in ["", "ctrl+", "ctrl++a", "a+b", "f13", "f0", "hyper+a", "ctl+c"] {
            assert!(chord(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn every_named_key_is_within_the_descriptor() {
        for (name, k) in NAMED {
            assert!(k <= crate::report::MAX_KEY, "{name}");
            assert_eq!(chord(name), Ok(Step::Key { modifiers: 0, key: k }), "{name}");
        }
        for n in 1..=12 {
            assert!(chord(&format!("f{n}")).is_ok());
        }
    }

    #[test]
    fn media_names() {
        assert_eq!(media("play_pause"), Ok(Step::Media(0xcd)));
        assert_eq!(media("volume_down"), Ok(VOLUME_DOWN));
        assert!(media("louder").is_err());
    }

    #[test]
    fn every_printable_ascii_character_types() {
        for c in ' '..='~' {
            let step = typed(c).unwrap_or_else(|| panic!("{c:?}"));
            let Step::Key { modifiers, key } = step else { panic!("{c:?}") };
            assert!(key != 0 && key <= crate::report::MAX_KEY, "{c:?}");
            let upper_or_symbol = c.is_ascii_uppercase() || SHIFTED.iter().any(|(s, _)| *s == c);
            assert_eq!(modifiers == LEFT_SHIFT, upper_or_symbol, "{c:?}");
        }
    }

    #[test]
    fn text_types_lines_and_refuses_what_it_cannot() {
        let thanks = text("Hi,\r\nyou").unwrap();
        assert_eq!(thanks.len(), 7);
        assert_eq!(thanks[0], Step::Key { modifiers: LEFT_SHIFT, key: 0x0b });
        assert_eq!(thanks[3], Step::Key { modifiers: 0, key: 0x28 });
        assert!(text("café").unwrap_err().contains("'é'"));
    }
}
