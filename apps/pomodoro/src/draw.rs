//! The screens, drawn on the round face.

use crate::app::{App, MenuItem, Screen};
use crate::timer::{mmss, Phase};
use nest_ui::canvas::{Canvas, Weight};
use nest_ui::look::{self, Motion, BG, C, DIM, DIM2, FG, TRACK};

/// The edge arc's colour while focusing: the tomato's red.
pub const FOCUS: u32 = 0xe8452c;
/// And during a break: its leaf's green.
pub const BREAK: u32 = 0x3fa34d;

fn phase_colour(phase: Phase) -> u32 {
    match phase {
        Phase::Focus => FOCUS,
        Phase::Break => BREAK,
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Focus => "Focus",
        Phase::Break => "Break",
    }
}

/// Draws `app` as it is at `now_ms`.
pub fn draw(app: &App, c: &mut Canvas, m: &mut Motion, now_ms: u64) {
    m.start(now_ms);
    c.clear(BG);
    match app.screen {
        Screen::Pick { at } => {
            let rows: Vec<String> = crate::timer::Preset::ALL.iter().map(|p| p.label().to_owned()).collect();
            let pos = m.drum("presets", rows.len(), at);
            look::drum(c, &rows, pos, TRACK, FG);
        }
        Screen::Menu { at } => {
            let rows: Vec<String> = App::MENU.iter().map(|i: &MenuItem| i.label(app.phase).to_owned()).collect();
            let pos = m.drum("menu", rows.len(), at);
            look::drum(c, &rows, pos, TRACK, FG);
        }
        Screen::Running => {
            if let Some(cd) = app.countdown {
                let paused = cd.is_paused();
                let colour = if paused { DIM2 } else { phase_colour(app.phase) };
                // While held, the exit arc takes the edge instead.
                if app.held_ms.is_none() {
                    look::edge(c, cd.fraction_left(now_ms), colour, false);
                }
                c.text_centred(C, 215.0, &mmss(cd.left_ms(now_ms)), 110.0, Weight::Bold, 360.0, FG);
                let label = match (paused, app.phase) {
                    (true, _) => "Paused".to_owned(),
                    (false, Phase::Focus) => format!("Focus · round {}", app.round()),
                    (false, Phase::Break) => "Break".to_owned(),
                };
                c.text_centred(C, 300.0, &label, 26.0, Weight::Regular, 320.0, DIM);
            }
        }
        Screen::Over => {
            let length = app.preset.minutes(app.phase) * app.minute_ms;
            c.text_centred(C, 160.0, phase_name(app.phase), 34.0, Weight::Bold, 320.0, phase_colour(app.phase));
            c.text_centred(C, 240.0, &mmss(length), 90.0, Weight::Bold, 360.0, FG);
            c.text_centred(C, 320.0, "Click to start", 26.0, Weight::Regular, 320.0, DIM);
        }
    }
    match app.held_ms {
        Some(at) => look::exit_arc(c, look::exit_progress(at, now_ms), "Keep holding to exit"),
        None => c.text_centred(C, 405.0, "Hold to exit", 19.0, Weight::Regular, 300.0, DIM),
    }
    c.mask_round();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::Preset;
    use nest_ui::canvas::FACE;
    use nest_ui::input::Event;

    fn drawn(app: &App, now_ms: u64) -> Canvas {
        let mut c = Canvas::new(FACE);
        draw(app, &mut c, &mut Motion::new(), now_ms);
        c
    }

    fn something_in_the_middle(c: &Canvas) -> bool {
        (140..340).any(|x| (200..280).any(|y| c.get(x, y) != BG))
    }

    fn click(a: &mut App, t: u64) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, t);
        }
    }

    #[test]
    fn every_screen_draws_with_hold_to_exit() {
        let pick = App::new(Preset::Short, 0);
        let mut running = App::new(Preset::Short, 0);
        click(&mut running, 0);
        let mut paused = App::new(Preset::Short, 0);
        click(&mut paused, 0);
        click(&mut paused, 1_000);
        let mut menu = App::new(Preset::Short, 0);
        click(&mut menu, 0);
        menu.handle(Event::Down, 1_000);
        menu.handle(Event::Hold, 1_700);
        menu.handle(Event::Up, 1_800);
        assert_eq!(menu.screen, Screen::Menu { at: 0 });
        let mut over = App::new(Preset::Short, 0);
        click(&mut over, 0);
        over.tick(25 * 60_000);
        assert_eq!(over.screen, Screen::Over);
        for (name, app, t) in [
            ("pick", &pick, 0),
            ("running", &running, 2_000),
            ("paused", &paused, 2_000),
            ("menu", &menu, 2_000),
            ("over", &over, 25 * 60_000),
        ] {
            let c = drawn(app, t);
            assert!(something_in_the_middle(&c), "{name}: nothing in the middle");
            assert_eq!(c.get(0, 0), BG, "{name}: not masked round");
            // "Hold to exit" sits low on every screen.
            assert!((160..320).any(|x| (390..420).any(|y| c.get(x, y) != BG)), "{name}: no hold to exit");
        }
    }

    #[test]
    fn a_hold_draws_the_exit_arc() {
        let mut a = App::new(Preset::Short, 0);
        a.handle(Event::Down, 0);
        a.handle(Event::Hold, 0);
        let c = drawn(&a, 1_000);
        // 10 degrees clockwise of the top, on the exit arc's radius.
        assert_eq!(c.get(278, 23), look::RED);
    }

    #[test]
    fn a_hold_replaces_the_timer_arc_with_the_exit_arc() {
        let mut a = App::new(Preset::Short, 0);
        click(&mut a, 0);
        a.handle(Event::Down, 1_000);
        a.handle(Event::Hold, 1_700);
        let (x, y) =
            ((C + 212.0 * 140f32.to_radians().cos()) as usize, (C + 212.0 * 140f32.to_radians().sin()) as usize);
        assert_eq!(drawn(&a, 2_000).get(x, y), BG, "the edge arc gives way to the exit arc");
    }

    #[test]
    fn focus_and_break_arcs_differ() {
        let mut a = App::new(Preset::Short, 0);
        click(&mut a, 0);
        // The edge arc starts at the lower left: 140 degrees is just past it.
        let (x, y) =
            ((C + 212.0 * 140f32.to_radians().cos()) as usize, (C + 212.0 * 140f32.to_radians().sin()) as usize);
        assert_eq!(drawn(&a, 1_000).get(x, y), FOCUS);
        a.tick(25 * 60_000);
        click(&mut a, 25 * 60_000);
        assert_eq!(a.phase, Phase::Break);
        assert_eq!(drawn(&a, 25 * 60_000 + 1_000).get(x, y), BREAK);
    }
}
