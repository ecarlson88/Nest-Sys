//! The screens, drawn on the round face.

use nest_ui::canvas::{Canvas, Weight};
use nest_ui::clock::{date_short, hm_12, Local};
use nest_ui::look::{self, Motion, ACCENT, BG, C, DIM, DIM2, EDIT, FG, TRACK};

use crate::app::{AlarmRow, Alert, App, Field, HomeRow, Screen};
use crate::settings::Alarm;
use crate::timer::fmt_len;

/// A time of day in minutes, as the screen shows it: `12:30 PM`.
fn at(minute: u16) -> String {
    hm_12((minute / 60) as u8, (minute % 60) as u8)
}

fn time_of(local: Option<Local>) -> String {
    local.map_or_else(|| "--:--".to_owned(), |l| hm_12(l.hour, l.minute))
}

fn next_alarm(app: &App, local: Option<Local>) -> Option<Alarm> {
    local.and_then(|l| app.next_alarm(&l))
}

/// Draws `app` as it is at `now_ms`, with the local time `local` (None
/// until the clock is set).
pub fn draw(app: &App, local: Option<Local>, c: &mut Canvas, m: &mut Motion, now_ms: u64) {
    m.start(now_ms);
    c.clear(BG);
    if let Some(&(alert, since)) = app.alerts.front() {
        alert_page(app, alert, since, c, now_ms);
    } else if app.face {
        face(app, local, c, now_ms);
    } else {
        screen(app, local, c, m, now_ms);
    }
    match app.held_ms {
        Some(held) => look::exit_arc(c, look::exit_progress(held, now_ms), "Keep holding to exit"),
        None if app.face => {}
        None => c.text_centred(C, 405.0, "Hold to exit", 19.0, Weight::Regular, 300.0, DIM),
    }
    c.mask_round();
}

fn screen(app: &App, local: Option<Local>, c: &mut Canvas, m: &mut Motion, now_ms: u64) {
    match app.screen {
        Screen::Home { at: row } => {
            c.text_centred(C, 78.0, &time_of(local), 40.0, Weight::Bold, 260.0, FG);
            if let Some(a) = next_alarm(app, local) {
                c.text_centred(C, 116.0, &format!("Alarm {}", at(a.minute)), 19.0, Weight::Regular, 240.0, DIM);
            }
            let rows: Vec<String> = app
                .home_rows()
                .iter()
                .map(|r| match r {
                    HomeRow::Recent(ms) => fmt_len(*ms),
                    HomeRow::NewTimer => "New timer".to_owned(),
                    HomeRow::Alarms => "Alarms".to_owned(),
                })
                .collect();
            let pos = m.drum("home", rows.len(), row);
            look::drum(c, &rows, pos, TRACK, FG);
        }
        Screen::Set { ms } => {
            c.text_centred(C, 120.0, "New timer", 26.0, Weight::Bold, 300.0, DIM);
            c.text_centred(C, 225.0, &fmt_len(ms), 100.0, Weight::Bold, 380.0, EDIT);
            c.text_centred(C, 310.0, "Turn to set, click to start", 21.0, Weight::Regular, 320.0, DIM);
        }
        Screen::Running => {
            if let Some(t) = app.timer {
                let paused = t.is_paused();
                // While held, the exit arc takes the edge instead.
                if app.held_ms.is_none() {
                    look::edge(c, t.fraction_left(now_ms), if paused { DIM2 } else { ACCENT }, false);
                }
                let left = fmt_len(t.left_ms(now_ms));
                let size = if left.len() > 5 { 80.0 } else { 110.0 };
                c.text_centred(C, 215.0, &left, size, Weight::Bold, 380.0, FG);
                let label = if paused {
                    "Paused".to_owned()
                } else {
                    format!("of {}", fmt_len(t.length_ms() * 60_000 / app.minute_ms))
                };
                c.text_centred(C, 300.0, &label, 26.0, Weight::Regular, 320.0, DIM);
            }
        }
        Screen::Menu { at: row } => {
            let rows: Vec<String> = App::MENU.iter().map(|i| i.label().to_owned()).collect();
            let pos = m.drum("menu", rows.len(), row);
            look::drum(c, &rows, pos, TRACK, FG);
        }
        Screen::Alarms { at: row } => {
            c.text_centred(C, 80.0, "Alarms", 30.0, Weight::Bold, 300.0, FG);
            let rows: Vec<String> = app
                .alarm_rows()
                .iter()
                .map(|r| match r {
                    AlarmRow::Alarm(i) => {
                        let a = app.settings.alarms[*i];
                        format!("{}  {}", at(a.minute), if a.on { "On" } else { "Off" })
                    }
                    AlarmRow::Add => "Add alarm".to_owned(),
                    AlarmRow::Back => "Back".to_owned(),
                })
                .collect();
            let pos = m.drum("alarms", rows.len(), row);
            look::drum(c, &rows, pos, TRACK, FG);
        }
        Screen::Alarm { index, at: row } => {
            let Some(a) = app.settings.alarms.get(index).copied() else { return };
            let title = format!("{} · {}", at(a.minute), if a.on { "On" } else { "Off" });
            c.text_centred(C, 80.0, &title, 28.0, Weight::Bold, 300.0, FG);
            let rows: Vec<String> = App::ALARM.iter().map(|i| i.label(a.on).to_owned()).collect();
            let pos = m.drum("alarm", rows.len(), row);
            look::drum(c, &rows, pos, TRACK, FG);
        }
        Screen::AlarmTime { index, field, hour, minute, pm } => {
            let title = if index.is_some() { "Alarm time" } else { "New alarm" };
            c.text_centred(C, 120.0, title, 26.0, Weight::Bold, 300.0, DIM);
            let parts = [
                (format!("{hour}"), field == Field::Hour),
                (":".to_owned(), false),
                (format!("{minute:02}"), field == Field::Minute),
                (if pm { " PM" } else { " AM" }.to_owned(), field == Field::AmPm),
            ];
            let size = 80.0;
            let widths: Vec<f32> = parts.iter().map(|(t, _)| c.fonts.width(t, size, Weight::Bold)).collect();
            let mut x = C - widths.iter().sum::<f32>() / 2.0;
            for ((text, editing), w) in parts.iter().zip(widths) {
                c.text_centred(x + w / 2.0, 225.0, text, size, Weight::Bold, w + 2.0, if *editing { EDIT } else { FG });
                x += w;
            }
            let help = match field {
                Field::Hour => "Turn to set the hour",
                Field::Minute => "Turn to set the minutes",
                Field::AmPm => "Turn for AM or PM",
            };
            c.text_centred(C, 310.0, help, 21.0, Weight::Regular, 320.0, DIM);
        }
    }
}

fn alert_page(app: &App, alert: Alert, since: u64, c: &mut Canvas, now_ms: u64) {
    let (title, colour, over) = match alert {
        Alert::TimerUp => {
            let over = app.timer.map_or(0, |t| t.over_ms(now_ms) * 60_000 / app.minute_ms);
            ("Time's up".to_owned(), ACCENT, over)
        }
        Alert::Alarm { minute } => (format!("Alarm {}", at(minute)), EDIT, now_ms.saturating_sub(since)),
    };
    c.text_centred(C, 165.0, &title, 40.0, Weight::Bold, 360.0, colour);
    // Whole seconds over, counting up.
    let over = fmt_len(over / 1000 * 1000);
    c.text_centred(C, 245.0, &format!("over by {over}"), 44.0, Weight::Bold, 380.0, FG);
    c.text_centred(C, 320.0, "Click to dismiss", 24.0, Weight::Regular, 320.0, DIM);
}

fn face(app: &App, local: Option<Local>, c: &mut Canvas, now_ms: u64) {
    c.text_centred(C, 215.0, &time_of(local), 96.0, Weight::Bold, 400.0, FG);
    if let Some(l) = local {
        c.text_centred(C, 290.0, &date_short(&l), 28.0, Weight::Regular, 320.0, DIM);
    }
    let line = match (app.timer, next_alarm(app, local)) {
        (Some(t), _) => Some(format!("Paused · {} left", fmt_len(t.left_ms(now_ms)))),
        (None, Some(a)) => Some(format!("Alarm {}", at(a.minute))),
        (None, None) => None,
    };
    if let Some(line) = line {
        c.text_centred(C, 335.0, &line, 22.0, Weight::Regular, 300.0, DIM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Field, Screen};
    use crate::settings::{Alarm, Settings};
    use nest_ui::canvas::FACE;
    use nest_ui::input::Event;

    fn local() -> Option<Local> {
        Some(Local { year: 2026, month: 12, day: 6, weekday: 0, hour: 14, minute: 7, second: 0 })
    }

    fn drawn(app: &App, local: Option<Local>, now_ms: u64) -> Canvas {
        let mut c = Canvas::new(FACE);
        draw(app, local, &mut c, &mut Motion::new(), now_ms);
        c
    }

    fn lit(c: &Canvas) -> usize {
        (0..FACE).flat_map(|y| (0..FACE).map(move |x| (x, y))).filter(|&(x, y)| c.get(x, y) != BG).count()
    }

    fn app() -> App {
        let settings = Settings { recents: vec![600_000, 90_000], alarms: vec![Alarm { minute: 750, on: true }] };
        App::new(settings, 60_000, 0)
    }

    fn click(a: &mut App, t: u64) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, t);
        }
    }

    #[test]
    fn draws_every_screen() {
        let screens = [
            Screen::Home { at: 0 },
            Screen::Set { ms: 300_000 },
            Screen::Menu { at: 0 },
            Screen::Alarms { at: 0 },
            Screen::Alarm { index: 0, at: 0 },
            Screen::AlarmTime { index: None, field: Field::Minute, hour: 7, minute: 5, pm: true },
        ];
        for s in screens {
            for l in [local(), None] {
                let mut a = app();
                a.screen = s;
                let c = drawn(&a, l, 1_000);
                assert!(lit(&c) > 1_000, "{s:?} {l:?} drew little");
                assert_eq!(c.get(0, 0), BG, "{s:?}: not masked round");
            }
        }
        let mut running = app();
        click(&mut running, 0);
        assert!(lit(&drawn(&running, local(), 2_000)) > 1_000, "running");
        click(&mut running, 3_000);
        assert!(lit(&drawn(&running, local(), 4_000)) > 1_000, "paused");
    }

    #[test]
    fn draws_alerts_and_the_face() {
        let mut up = app();
        up.settings.recents = vec![5_000];
        click(&mut up, 0);
        up.tick(5_000, local());
        assert!(lit(&drawn(&up, local(), 47_000)) > 1_000, "time's up");
        let mut ring = app();
        ring.alerts.push_back((Alert::Alarm { minute: 750 }, 0));
        assert!(lit(&drawn(&ring, local(), 120_000)) > 1_000, "alarm");
        let mut face = app();
        face.tick(60_000, local());
        assert!(face.face);
        let c = drawn(&face, local(), 60_000);
        assert!(lit(&c) > 1_000, "face");
        assert!(lit(&drawn(&face, None, 60_000)) > 500, "face before the clock is set");
    }

    #[test]
    fn a_hold_draws_the_exit_arc() {
        let mut a = app();
        a.handle(Event::Down, 0);
        a.handle(Event::Hold, 0);
        let c = drawn(&a, local(), 1_000);
        // 10 degrees clockwise of the top, on the exit arc's radius.
        assert_eq!(c.get(278, 23), look::RED);
    }
}
