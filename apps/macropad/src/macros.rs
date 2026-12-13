//! `macros.json`: profiles of named macros, read with limits, a macro that
//! breaks a rule left off with the reason (DESIGN.md, "Macros").

use crate::keys::{self, Step};
use serde_json::Value;

pub const MAX_FILE: usize = 64 * 1024;
pub const MAX_PROFILES: usize = 16;
pub const MAX_MACROS: usize = 64;
pub const MAX_NAME: usize = 24;
pub const MAX_TEXT: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub macros: Vec<Macro>,
}

/// What a file gave: at least one profile of at least one macro, and why
/// anything was left off.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub profiles: Vec<Profile>,
    pub left_off: Vec<String>,
}

impl Loaded {
    pub fn count(&self) -> usize {
        self.profiles.iter().map(|p| p.macros.len()).sum()
    }

    /// One line for the screen: "Macros loaded: 12", and how many were
    /// left off.
    pub fn summary(&self) -> String {
        match self.left_off.len() {
            0 => format!("Macros loaded: {}", self.count()),
            n => format!("Macros loaded: {}; {n} left off (see LAST-LOAD.txt)", self.count()),
        }
    }

    /// LAST-LOAD.txt's text when this was taken into use.
    pub fn report(&self) -> String {
        let mut out = format!("Loaded {} macros in {} profiles.\r\n", self.count(), self.profiles.len());
        for p in &self.profiles {
            out += &format!("  {}: {}\r\n", p.name, p.macros.len());
        }
        if !self.left_off.is_empty() {
            out += "\r\nLeft off:\r\n";
            for why in &self.left_off {
                out += &format!("  {why}\r\n");
            }
        }
        out
    }
}

/// The macros on a first start, and what is put on the drive.
pub const EXAMPLE: &str = r#"{
  "profiles": [
    {
      "name": "Default",
      "macros": [
        { "name": "Screenshot", "keys": "win+shift+s" },
        { "name": "Play / pause", "media": "play_pause" },
        { "name": "Next track", "media": "next" },
        { "name": "Lock", "keys": "win+l" },
        { "name": "Sign-off", "text": "Thanks,\n" }
      ]
    },
    {
      "name": "Teams",
      "macros": [
        { "name": "Mute", "keys": "ctrl+shift+m" },
        { "name": "Camera", "keys": "ctrl+shift+o" },
        { "name": "Raise hand", "keys": "ctrl+shift+k" }
      ]
    }
  ]
}
"#;

/// Reads `macros.json`; an error says why none of it can be used.
pub fn parse(bytes: &[u8]) -> Result<Loaded, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("macros.json is larger than {} KB", MAX_FILE / 1024));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("macros.json is not JSON: {e}"))?;
    let mut left_off = Vec::new();
    let profiles: Vec<(String, &Vec<Value>)> = if let Some(list) = v.get("profiles").and_then(Value::as_array) {
        let mut out = Vec::new();
        for (i, p) in list.iter().enumerate() {
            if out.len() == MAX_PROFILES {
                left_off.push(format!("profiles after the first {MAX_PROFILES}"));
                break;
            }
            let Some(macros) = p.get("macros").and_then(Value::as_array) else {
                left_off.push(format!("profile {}: no \"macros\" list", i + 1));
                continue;
            };
            match name(p, &format!("profile {}", i + 1)) {
                Ok(n) => out.push((n, macros)),
                Err(why) => left_off.push(why),
            }
        }
        out
    } else if let Some(macros) = v.get("macros").and_then(Value::as_array) {
        vec![("Default".to_owned(), macros)]
    } else {
        return Err("macros.json has no \"profiles\" or \"macros\" list".into());
    };
    let mut out = Vec::new();
    for (pname, list) in profiles {
        let mut macros = Vec::new();
        for (i, m) in list.iter().enumerate() {
            if macros.len() == MAX_MACROS {
                left_off.push(format!("{pname}: macros after the first {MAX_MACROS}"));
                break;
            }
            let at = format!("{pname}, macro {}", i + 1);
            match one(m, &at) {
                Ok(m) => macros.push(m),
                Err(why) => left_off.push(why),
            }
        }
        if macros.is_empty() {
            left_off.push(format!("{pname}: no usable macros"));
        } else {
            out.push(Profile { name: pname, macros });
        }
    }
    if out.is_empty() {
        let first = left_off.first().cloned().unwrap_or_else(|| "no macros".into());
        return Err(format!("No usable macros: {first}"));
    }
    Ok(Loaded { profiles: out, left_off })
}

fn name(v: &Value, at: &str) -> Result<String, String> {
    let Some(n) = v.get("name").and_then(Value::as_str).map(str::trim) else {
        return Err(format!("{at}: no \"name\""));
    };
    if n.is_empty() {
        return Err(format!("{at}: an empty name"));
    }
    if n.chars().count() > MAX_NAME {
        return Err(format!("{at}: name longer than {MAX_NAME} characters"));
    }
    if n.chars().any(char::is_control) {
        return Err(format!("{at}: a name with a line break or tab"));
    }
    Ok(n.to_owned())
}

fn one(v: &Value, at: &str) -> Result<Macro, String> {
    let name = name(v, at)?;
    let at = format!("{at} (\"{name}\")");
    let kinds: Vec<&str> = ["keys", "media", "text"].into_iter().filter(|k| v.get(k).is_some()).collect();
    let steps = match kinds.as_slice() {
        ["keys"] => match &v["keys"] {
            Value::String(s) => vec![keys::chord(s).map_err(|e| format!("{at}: {e}"))?],
            Value::Array(list) if !list.is_empty() && list.len() <= MAX_TEXT => list
                .iter()
                .map(|k| match k.as_str() {
                    Some(s) => keys::chord(s).map_err(|e| format!("{at}: {e}")),
                    None => Err(format!("{at}: \"keys\" lists something that is not text")),
                })
                .collect::<Result<_, _>>()?,
            _ => return Err(format!("{at}: \"keys\" is not text or a list of text")),
        },
        ["media"] => {
            let s = v["media"].as_str().ok_or_else(|| format!("{at}: \"media\" is not text"))?;
            vec![keys::media(s).map_err(|e| format!("{at}: {e}"))?]
        }
        ["text"] => {
            let s = v["text"].as_str().ok_or_else(|| format!("{at}: \"text\" is not text"))?;
            if s.is_empty() {
                return Err(format!("{at}: empty text"));
            }
            if s.chars().count() > MAX_TEXT {
                return Err(format!("{at}: text longer than {MAX_TEXT} characters"));
            }
            keys::text(s).map_err(|e| format!("{at}: {e}"))?
        }
        [] => return Err(format!("{at}: none of \"keys\", \"media\" or \"text\"")),
        _ => return Err(format!("{at}: more than one of \"keys\", \"media\" and \"text\"")),
    };
    Ok(Macro { name, steps })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{LEFT_CTRL, LEFT_SHIFT};

    fn json(v: Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn the_example_loads_whole() {
        let l = parse(EXAMPLE.as_bytes()).unwrap();
        assert_eq!(l.profiles.len(), 2);
        assert_eq!(l.count(), 8);
        assert!(l.left_off.is_empty());
        assert_eq!(l.summary(), "Macros loaded: 8");
        assert_eq!(l.profiles[1].macros[0].steps, [Step::Key { modifiers: LEFT_CTRL | LEFT_SHIFT, key: 0x10 }]);
    }

    #[test]
    fn a_bare_macros_list_is_one_default_profile() {
        let l = parse(&json(serde_json::json!({"macros": [{"name": "Copy", "keys": "ctrl+c"}]}))).unwrap();
        assert_eq!(l.profiles[0].name, "Default");
        assert_eq!(l.count(), 1);
    }

    #[test]
    fn a_list_of_keys_sends_each_in_turn() {
        let l = parse(&json(serde_json::json!({"macros": [{"name": "Chord", "keys": ["ctrl+k", "ctrl+c"]}]})));
        assert_eq!(l.unwrap().profiles[0].macros[0].steps.len(), 2);
    }

    #[test]
    fn broken_files_say_why() {
        for (bytes, says) in [
            (b"".to_vec(), "not JSON"),
            (b"{".to_vec(), "not JSON"),
            (b"[]".to_vec(), "no \"profiles\""),
            (json(serde_json::json!({"macros": []})), "No usable macros"),
            (json(serde_json::json!({"macros": [{"name": "x"}]})), "none of"),
            (vec![b' '; MAX_FILE + 1], "larger than 64 KB"),
        ] {
            let e = parse(&bytes).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
    }

    #[test]
    fn a_byte_order_mark_is_allowed() {
        let mut b = b"\xef\xbb\xbf".to_vec();
        b.extend(json(serde_json::json!({"macros": [{"name": "Copy", "keys": "ctrl+c"}]})));
        assert!(parse(&b).is_ok());
    }

    #[test]
    fn bad_macros_are_left_off_with_the_reason() {
        let v = serde_json::json!({"profiles": [
            {"name": "Work", "macros": [
                {"name": "Good", "keys": "ctrl+c"},
                {"name": "Typo", "keys": "ctl+c"},
                {"name": "Both", "keys": "a", "media": "mute"},
                {"name": "Accent", "text": "café"},
                {"name": "A name far longer than allowed", "keys": "a"},
                {"keys": "a"},
                {"name": "Loud", "media": "louder"},
                {"name": "Future", "keys": "a", "apps": ["x"]},
            ]},
            {"name": "Empty", "macros": [{"name": "Nope", "keys": "nope"}]},
            {"macros": []},
        ]});
        let l = parse(&json(v)).unwrap();
        assert_eq!(l.profiles.len(), 1);
        assert_eq!(l.profiles[0].macros.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Good", "Future"]);
        let why = l.left_off.join("\n");
        for says in [
            "Work, macro 2 (\"Typo\"): unknown key \"ctl\"",
            "more than one of",
            "cannot type 'é'",
            "longer than 24",
            "Work, macro 6: no \"name\"",
            "unknown media key",
            "Empty: no usable macros",
            "profile 3: no \"name\"",
        ] {
            assert!(why.contains(says), "{says} not in\n{why}");
        }
        assert_eq!(l.summary(), "Macros loaded: 2; 9 left off (see LAST-LOAD.txt)");
        assert!(l.report().contains("Left off:"));
    }

    #[test]
    fn limits_on_profiles_macros_and_text() {
        let m = serde_json::json!({"name": "A", "keys": "a"});
        let p = serde_json::json!({"name": "P", "macros": vec![m.clone(); MAX_MACROS + 1]});
        let l = parse(&json(serde_json::json!({"profiles": vec![p; MAX_PROFILES + 1]}))).unwrap();
        assert_eq!(l.profiles.len(), MAX_PROFILES);
        assert!(l.profiles.iter().all(|p| p.macros.len() == MAX_MACROS));
        assert!(l.left_off.iter().any(|w| w.contains("after the first 16")));
        assert!(l.left_off.iter().any(|w| w.contains("after the first 64")));
        let long = "x".repeat(MAX_TEXT);
        let ok = parse(&json(serde_json::json!({"macros": [{"name": "T", "text": long}]}))).unwrap();
        assert_eq!(ok.profiles[0].macros[0].steps.len(), MAX_TEXT);
        let e = parse(&json(serde_json::json!({"macros": [{"name": "T", "text": long + "x"}]}))).unwrap_err();
        assert!(e.contains("longer than 512"), "{e}");
        let shift_a = Step::Key { modifiers: LEFT_SHIFT, key: 0x04 };
        let l = parse(&json(serde_json::json!({"macros": [{"name": "T", "text": "A"}]}))).unwrap();
        assert_eq!(l.profiles[0].macros[0].steps, [shift_a]);
    }
}
