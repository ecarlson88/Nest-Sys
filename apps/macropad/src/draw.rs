//! The screens, drawn on the round face.

use crate::app::{App, Flash, Screen, Usb};
use crate::settings::Mode;
use nest_ui::canvas::{Canvas, Weight};
use nest_ui::look::{self, Motion, ACCENT, BG, C, DIM, DIM2, FG, RED, TRACK};

/// Draws `app` as it is at `now_ms`.
pub fn draw(app: &App, c: &mut Canvas, m: &mut Motion, now_ms: u64) {
    m.start(now_ms);
    c.clear(BG);
    if let Usb::Failed(why) = &app.usb {
        c.text_centred(C, 150.0, "USB not set up", 34.0, Weight::Bold, 340.0, RED);
        let lines = c.fonts.wrap(why, 21.0, Weight::Regular, 330.0, 5);
        for (i, line) in lines.iter().enumerate() {
            c.text_centred(C, 205.0 + 30.0 * i as f32, line, 21.0, Weight::Regular, 360.0, FG);
        }
        exit(app, c, now_ms);
        return;
    }
    match app.screen {
        Screen::Pick { at } => {
            c.text_centred(C, 80.0, "Macropad", 26.0, Weight::Bold, 300.0, DIM);
            let rows: Vec<String> = Mode::ALL.iter().map(|m| m.label().to_owned()).collect();
            let pos = m.slide("modes", rows.len(), at);
            look::drum_ends(c, &rows, pos, TRACK, FG);
        }
        Screen::Keys { at } => match app.current() {
            Some(p) => {
                c.text_centred(C, 80.0, &p.name, 24.0, Weight::Bold, 280.0, DIM);
                let rows: Vec<String> = p.macros.iter().map(|m| m.name.clone()).collect();
                let pos = m.drum(&format!("keys-{}", p.name), rows.len(), at);
                let sent = matches!(app.flash, Some((Flash::Sent(_), _)));
                look::drum(c, &rows, pos, if sent { ACCENT } else { TRACK }, FG);
            }
            None => {
                c.text_centred(C, 200.0, "No macros", 36.0, Weight::Bold, 340.0, FG);
                let lines = c.fonts.wrap("Edit macros.json on the MACROPAD drive", 21.0, Weight::Regular, 300.0, 2);
                for (i, line) in lines.iter().enumerate() {
                    c.text_centred(C, 255.0 + 30.0 * i as f32, line, 21.0, Weight::Regular, 320.0, DIM);
                }
            }
        },
        Screen::Menu { at } => {
            c.text_centred(C, 80.0, "Keys", 24.0, Weight::Bold, 280.0, DIM);
            let rows: Vec<String> = app.menu().iter().map(|i| app.menu_label(i)).collect();
            let pos = m.drum("menu", rows.len(), at);
            look::drum(c, &rows, pos, TRACK, FG);
        }
        Screen::Volume => {
            let lit = app.can_send();
            speaker(c, C - 22.0, C, if lit { FG } else { DIM2 });
            match app.flash {
                Some((Flash::Louder, _)) => waves(c, 3, ACCENT),
                Some((Flash::Quieter, _)) => waves(c, 1, ACCENT),
                Some((Flash::Mute, _)) => {
                    c.line(C + 30.0, C - 30.0, C + 80.0, C + 30.0, 9.0, RED);
                    c.line(C + 30.0, C + 30.0, C + 80.0, C - 30.0, 9.0, RED);
                }
                _ => waves(c, 2, if lit { DIM } else { DIM2 }),
            }
            c.text_centred(C, 110.0, "Volume", 24.0, Weight::Bold, 280.0, DIM);
        }
        Screen::Dial => {
            let lit = app.can_send();
            c.ring(C, C, 110.0, 14.0, if lit { TRACK } else { DIM2 });
            let a = (app.dial_tenths as f32 / 10.0 - 90.0).to_radians();
            c.disc(C + 110.0 * a.cos(), C + 110.0 * a.sin(), 16.0, if lit { ACCENT } else { DIM });
            if app.button_down {
                c.disc(C, C, 60.0, ACCENT);
            } else {
                c.ring(C, C, 60.0, 4.0, DIM);
            }
            c.text_centred(C, 80.0, "Dial", 24.0, Weight::Bold, 280.0, DIM);
        }
    }
    let line = match (&app.message, &app.flash) {
        (Some((text, _)), _) => Some((text.as_str(), ACCENT)),
        (_, Some((Flash::Sent(name), _))) => Some((name.as_str(), ACCENT)),
        _ if app.usb == Usb::Starting => Some(("Setting up USB…", DIM)),
        _ if !app.connected && !matches!(app.screen, Screen::Pick { .. }) => Some(("Not connected to a computer", DIM)),
        _ => None,
    };
    if let Some((text, rgb)) = line {
        let lines = c.fonts.wrap(text, 19.0, Weight::Regular, 300.0, 2);
        let top = if lines.len() > 1 { 352.0 } else { 364.0 };
        for (i, l) in lines.iter().enumerate() {
            c.text_centred(C, top + 24.0 * i as f32, l, 19.0, Weight::Regular, 320.0, rgb);
        }
    }
    exit(app, c, now_ms);
}

fn exit(app: &App, c: &mut Canvas, now_ms: u64) {
    match app.held_ms {
        Some(at) => look::exit_arc(c, look::exit_progress(at, now_ms), "Keep holding to exit"),
        None => c.text_centred(C, 405.0, "Hold to exit", 19.0, Weight::Regular, 300.0, DIM),
    }
    c.mask_round();
}

/// A speaker facing right, its middle at (x, y).
fn speaker(c: &mut Canvas, x: f32, y: f32, rgb: u32) {
    c.line(x - 44.0, y, x - 16.0, y, 40.0, rgb);
    c.triangle((x - 22.0, y), (x + 20.0, y - 46.0), (x + 20.0, y + 46.0), rgb);
}

/// Sound waves beside the speaker: `n` of three.
fn waves(c: &mut Canvas, n: usize, rgb: u32) {
    for k in 0..n {
        let r = 34.0 + 22.0 * k as f32;
        c.arc(C + 6.0, C, r, 8.0, -45.0, 90.0, rgb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros::{parse, EXAMPLE};
    use crate::settings::Settings;
    use nest_ui::canvas::FACE;
    use nest_ui::input::Event;

    fn drawn(app: &App, now_ms: u64) -> Canvas {
        let mut c = Canvas::new(FACE);
        draw(app, &mut c, &mut Motion::new(), now_ms);
        c
    }

    fn app_on(turn: i32, more: &[Event]) -> App {
        let mut a = App::new(Settings::default(), None, 0);
        a.set_macros(parse(EXAMPLE.as_bytes()).unwrap());
        a.set_usb(Usb::Up);
        a.set_connected(true);
        a.handle(Event::Turn(turn), 0);
        for ev in [Event::Down, Event::Up, Event::Click].iter().chain(more) {
            a.handle(*ev, 0);
        }
        a
    }

    fn something_in_the_middle(c: &Canvas) -> bool {
        (140..340).any(|x| (200..280).any(|y| c.get(x, y) != BG))
    }

    #[test]
    fn every_screen_draws_with_hold_to_exit() {
        let pick = {
            let mut a = App::new(Settings::default(), None, 0);
            a.set_usb(Usb::Up);
            a
        };
        let keys = app_on(0, &[]);
        let menu = app_on(0, &[Event::Down, Event::Hold, Event::Up]);
        assert!(matches!(menu.screen, Screen::Menu { .. }));
        let volume = app_on(2, &[]);
        let dial = app_on(4, &[]);
        let mut empty = app_on(0, &[]);
        empty.profiles.clear();
        let mut failed = app_on(0, &[]);
        failed.set_usb(Usb::Failed("The HID module would not load".into()));
        for (name, app) in [
            ("pick", &pick),
            ("keys", &keys),
            ("menu", &menu),
            ("volume", &volume),
            ("dial", &dial),
            ("empty", &empty),
            ("failed", &failed),
        ] {
            let c = drawn(app, 0);
            assert!(something_in_the_middle(&c), "{name}: nothing in the middle");
            assert_eq!(c.get(0, 0), BG, "{name}: not masked round");
            assert!((160..320).any(|x| (390..420).any(|y| c.get(x, y) != BG)), "{name}: no hold to exit");
        }
    }

    #[test]
    fn a_hold_draws_the_exit_arc() {
        let mut a = app_on(4, &[]);
        a.handle(Event::Down, 0);
        a.handle(Event::Hold, 0);
        assert_eq!(drawn(&a, 1_000).get(278, 23), RED);
    }

    #[test]
    fn the_dial_lights_its_button_while_pressed() {
        let mut a = app_on(4, &[]);
        assert_eq!(drawn(&a, 0).get(C as usize, C as usize), BG);
        a.handle(Event::Down, 0);
        assert_eq!(drawn(&a, 0).get(C as usize, C as usize), ACCENT);
    }
}
