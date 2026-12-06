//! Local time for apps: a POSIX TZ rule (as the launcher hands it in `TZ`)
//! turns seconds since the epoch into the local date and time, daylight
//! saving included. Static musl has no tz database, so the rule is parsed
//! here. Nothing here reads a clock: the time comes in as an argument.

/// The first moment the clock counts as set: 2025-01-01T00:00:00Z. Before
/// nestlocal sets it, the unit's clock can read 1969 or 2000.
pub const SET_AFTER_S: i64 = 1_735_689_600;

/// Whether the clock, at `utc_s`, looks set.
pub fn is_set(utc_s: i64) -> bool {
    utc_s >= SET_AFTER_S
}

/// A day of the year a rule changes on: the `week`th (5 = last) `weekday`
/// (0 = Sunday) of `month`, at `time_s` local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    month: u8,
    week: u8,
    weekday: u8,
    time_s: i32,
}

/// A time zone: its standard offset and, if it keeps one, its daylight
/// saving offset and when that starts and ends. Offsets are seconds east of
/// UTC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    std_s: i32,
    dst: Option<(i32, Change, Change)>,
}

/// A local date and time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    /// 1 to 12.
    pub month: u8,
    pub day: u8,
    /// 0 = Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Zone {
    pub fn utc() -> Zone {
        Zone { std_s: 0, dst: None }
    }

    /// A POSIX TZ rule: `std offset [dst [offset] ,start[/time],end[/time]]`,
    /// with `Mm.w.d` dates. None if it is not one.
    pub fn parse(rule: &str) -> Option<Zone> {
        let mut p = Parser { s: rule.as_bytes(), at: 0 };
        p.name()?;
        let std_s = -p.offset()?;
        if p.done() {
            return Some(Zone { std_s, dst: None });
        }
        p.name()?;
        let dst_s = if p.peek() == Some(b',') { std_s + 3600 } else { -p.offset()? };
        p.eat(b',')?;
        let start = p.change()?;
        p.eat(b',')?;
        let end = p.change()?;
        p.done().then_some(Zone { std_s, dst: Some((dst_s, start, end)) })
    }

    /// The standard (not daylight saving) offset, in seconds east of UTC.
    pub fn std_offset_s(&self) -> i32 {
        self.std_s
    }

    /// The offset from UTC at `utc_s`, in seconds east.
    pub fn offset_s(&self, utc_s: i64) -> i32 {
        let Some((dst_s, start, end)) = self.dst else { return self.std_s };
        let year = civil(days_of(utc_s + self.std_s as i64)).0;
        // The start is in standard time, the end in daylight saving time.
        let starts = at(year, start) - self.std_s as i64;
        let ends = at(year, end) - dst_s as i64;
        let summer = if starts < ends { starts <= utc_s && utc_s < ends } else { utc_s < ends || utc_s >= starts };
        if summer {
            dst_s
        } else {
            self.std_s
        }
    }

    /// The local date and time at `utc_s`.
    pub fn local(&self, utc_s: i64) -> Local {
        let t = utc_s + self.offset_s(utc_s) as i64;
        let days = days_of(t);
        let secs = t.rem_euclid(86_400);
        let (year, month, day) = civil(days);
        Local {
            year,
            month,
            day,
            weekday: (days + 4).rem_euclid(7) as u8,
            hour: (secs / 3600) as u8,
            minute: (secs / 60 % 60) as u8,
            second: (secs % 60) as u8,
        }
    }
}

/// A time of day as the screen shows it: `2:07 PM`.
pub fn hm_12(hour: u8, minute: u8) -> String {
    let h = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{h}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
}

/// A date as the screen shows it: `Sun, Dec 6`.
pub fn date_short(l: &Local) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS[(l.month.clamp(1, 12) - 1) as usize];
    format!("{}, {month} {}", DAYS[l.weekday as usize % 7], l.day)
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at == self.s.len()
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        (self.peek() == Some(c)).then(|| self.at += 1)
    }

    /// A zone's name: three or more letters, or anything sensible in `<>`.
    fn name(&mut self) -> Option<()> {
        let from = self.at;
        if self.eat(b'<').is_some() {
            while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-') {
                self.at += 1;
            }
            (self.at > from + 1).then_some(())?;
            return self.eat(b'>');
        }
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.at += 1;
        }
        (self.at - from >= 3).then_some(())
    }

    fn number(&mut self, max_digits: usize) -> Option<i32> {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) && self.at - from < max_digits {
            self.at += 1;
        }
        std::str::from_utf8(&self.s[from..self.at]).ok()?.parse().ok()
    }

    /// `[+-]h[h[h]][:mm[:ss]]` in seconds, as written (west positive).
    fn time(&mut self, max_hours: i32) -> Option<i32> {
        let sign = if self.eat(b'-').is_some() {
            -1
        } else {
            self.eat(b'+');
            1
        };
        let h = self.number(3)?;
        let mut s = h.checked_mul(3600).filter(|_| h <= max_hours)?;
        for unit in [60, 1] {
            if self.eat(b':').is_none() {
                break;
            }
            let n = self.number(2).filter(|&n| n < 60)?;
            s += n * unit;
        }
        Some(sign * s)
    }

    fn offset(&mut self) -> Option<i32> {
        self.time(24)
    }

    /// `Mm.w.d[/time]`.
    fn change(&mut self) -> Option<Change> {
        self.eat(b'M')?;
        let month = self.number(2).filter(|m| (1..=12).contains(m))? as u8;
        self.eat(b'.')?;
        let week = self.number(1).filter(|w| (1..=5).contains(w))? as u8;
        self.eat(b'.')?;
        let weekday = self.number(1).filter(|d| (0..=6).contains(d))? as u8;
        let time_s = if self.eat(b'/').is_some() { self.time(167)? } else { 7200 };
        Some(Change { month, week, weekday, time_s })
    }
}

fn days_of(t: i64) -> i64 {
    t.div_euclid(86_400)
}

/// Seconds since the epoch, as if local time were UTC, when `c` happens in
/// `year`.
fn at(year: i32, c: Change) -> i64 {
    let first = days_from_civil(year, c.month, 1);
    let first_weekday = (first + 4).rem_euclid(7) as u8;
    let mut day = 1 + (c.weekday + 7 - first_weekday) % 7 + (c.week - 1) * 7;
    if day > days_in_month(year, c.month) {
        day -= 7;
    }
    days_from_civil(year, c.month, day) * 86_400 + c.time_s as i64
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a date (Howard Hinnant's algorithm).
fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64 - (month <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a day since 1970-01-01.
fn civil(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + (month <= 2) as i64) as i32;
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHI: &str = "CST6CDT,M3.2.0,M11.1.0";

    #[test]
    fn utc_and_plain_offsets() {
        assert_eq!(Zone::utc().offset_s(0), 0);
        assert_eq!(Zone::parse("UTC0").unwrap().offset_s(0), 0);
        assert_eq!(Zone::parse("JST-9").unwrap().offset_s(0), 9 * 3600);
    }

    #[test]
    fn chicago_switches_at_2am_local() {
        let z = Zone::parse(CHI).unwrap();
        // 2026-03-08 07:59:59Z is 01:59:59 CST; one second later is 03:00 CDT.
        assert_eq!(z.offset_s(1_772_956_799), -6 * 3600);
        assert_eq!(z.offset_s(1_772_956_800), -5 * 3600);
        // 2026-11-01 06:59:59Z is 01:59:59 CDT; then 01:00 CST.
        assert_eq!(z.offset_s(1_793_516_399), -5 * 3600);
        assert_eq!(z.offset_s(1_793_516_400), -6 * 3600);
    }

    #[test]
    fn parses_quoted_names_and_minutes() {
        assert_eq!(Zone::parse("<+0530>-5:30").unwrap().offset_s(0), 5 * 3600 + 1800);
        assert_eq!(Zone::parse("<-03>3").unwrap().offset_s(0), -3 * 3600);
        assert_eq!(Zone::parse("IST-5:30").unwrap().offset_s(0), 19_800);
    }

    #[test]
    fn southern_summer_wraps_the_year() {
        let z = Zone::parse("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
        assert_eq!(z.offset_s(1_767_225_600), 11 * 3600); // 2026-01-01Z: summer
        assert_eq!(z.offset_s(1_782_864_000), 10 * 3600); // 2026-07-01Z: winter
    }

    #[test]
    fn rejects_malformed_rules() {
        for bad in ["", "CST", "CST6CDT,M13.1.0,M11.1.0", "C6", "<+05", "CST6CDT,M3.2.0"] {
            assert_eq!(Zone::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn local_fields_and_formats() {
        let l = Zone::parse(CHI).unwrap().local(1_796_588_820); // 2026-12-06 20:27Z
        assert_eq!((l.year, l.month, l.day, l.weekday, l.hour, l.minute), (2026, 12, 6, 0, 14, 27));
        assert_eq!(hm_12(14, 7), "2:07 PM");
        assert_eq!(hm_12(0, 0), "12:00 AM");
        assert_eq!(hm_12(12, 30), "12:30 PM");
        assert_eq!(date_short(&l), "Sun, Dec 6");
    }

    #[test]
    fn clock_set_only_after_2025() {
        assert!(!is_set(0));
        assert!(!is_set(946_684_800)); // 2000
        assert!(is_set(SET_AFTER_S));
    }
}
