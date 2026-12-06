//! What the launcher hands every app it starts, in the environment: its
//! time zone (`TZ`, `NEST_TZ_NAME`) and how soon its screen goes off
//! (`NEST_SCREEN_OFF`). Apps follow these unless their purpose calls for
//! something else (tools/launcher/APPS.md).

use crate::clock::Zone;

/// The launcher's default screen-off, in seconds.
pub const SCREEN_OFF_DEFAULT_S: u64 = 60;

/// Seconds until the screen goes off, from `NEST_SCREEN_OFF`'s value;
/// None for never. Unset or malformed gives the launcher's default.
pub fn screen_off_s(value: Option<&str>) -> Option<u64> {
    match value {
        Some("never") => None,
        Some(v) => Some(v.parse().ok().filter(|&s| s > 0).unwrap_or(SCREEN_OFF_DEFAULT_S)),
        None => Some(SCREEN_OFF_DEFAULT_S),
    }
}

/// The zone from `TZ`'s value: UTC when unset or malformed.
pub fn zone(value: Option<&str>) -> Zone {
    value.and_then(Zone::parse).unwrap_or_else(Zone::utc)
}

pub fn screen_off_from_env() -> Option<u64> {
    screen_off_s(std::env::var("NEST_SCREEN_OFF").ok().as_deref())
}

pub fn zone_from_env() -> Zone {
    zone(std::env::var("TZ").ok().as_deref())
}

/// The zone's name (`America/Chicago`), when the launcher knows one.
pub fn zone_name_from_env() -> Option<String> {
    std::env::var("NEST_TZ_NAME").ok().filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_off_values() {
        assert_eq!(screen_off_s(Some("30")), Some(30));
        assert_eq!(screen_off_s(Some("never")), None);
        for v in [None, Some(""), Some("0"), Some("-5"), Some("soon")] {
            assert_eq!(screen_off_s(v), Some(60), "{v:?}");
        }
    }

    #[test]
    fn zone_values() {
        assert_eq!(zone(Some("JST-9")).offset_s(0), 9 * 3600);
        assert_eq!(zone(None), Zone::utc());
        assert_eq!(zone(Some("garbage")), Zone::utc());
    }
}
