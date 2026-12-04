//! The screens, as the approved mockup has them: the playing screen with
//! its round art, progress ring and controls; volume mode; the logo
//! screens with their messages; the menu; and the exit arc over all.

use crate::app::{App, Control, Screen};
use nest_ui::canvas::{Canvas, Image};

use crate::layout::{
    chord, control_at, fit_row, ARTIST_SIZE, ARTIST_Y, ART_CENTRE, ART_R, GREEN, ICON, RING_R, RING_W, ROW_MARGIN,
    SELECT_R, TRACK_SIZE, TRACK_Y,
};
use nest_ui::canvas::{mix, Weight};
use nest_ui::look::{self, BG, C, DIM, DIM2, FG, TRACK};

/// How far the art and progress ring fade in volume mode.
const VOLUME_FADE: f32 = 0.15;
/// Where the logo sits on the logo screens, and how wide.
const LOGO_Y: f32 = 200.0;
const LOGO_PX: f32 = 160.0;
/// The first line of a logo screen's message.
const MESSAGE_Y: f32 = 290.0;

/// What changes the picture: draw again only when this does.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    screen: Screen,
    track: Option<String>,
    playing: bool,
    volume: Option<u8>,
    supports_volume: bool,
    art: bool,
    /// Progress in whole seconds.
    second: Option<u64>,
    held: bool,
}

pub fn shown(app: &App, now_ms: u64) -> Shown {
    let p = app.playback();
    Shown {
        screen: app.screen(),
        track: p.and_then(|p| p.track.as_ref()).map(|t| t.id.clone()),
        playing: p.is_some_and(|p| p.is_playing),
        volume: p.and_then(|p| p.device.volume_percent),
        supports_volume: p.is_some_and(|p| p.device.supports_volume),
        art: app.art().is_some(),
        second: app.progress(now_ms).map(|(at, _)| at / 1000),
        held: app.held_ms.is_some(),
    }
}

/// Draws the screen at `now_ms`, with the logo if there is one.
pub fn draw(app: &App, logo: Option<&Image>, canvas: &mut Canvas, now_ms: u64) {
    canvas.clear(BG);
    match app.screen() {
        Screen::Playing { focus } => playing(app, canvas, now_ms, Some(focus), false),
        Screen::Volume => playing(app, canvas, now_ms, None, true),
        Screen::Setup => logo_screen(canvas, logo, "Set up on your phone"),
        Screen::Starting | Screen::Idle => logo_screen(canvas, logo, ""),
        Screen::Problem(p) => logo_screen(canvas, logo, p.message()),
        Screen::SignInExpired => logo_screen(canvas, logo, "Sign in to Spotify again"),
        Screen::Menu { at } => {
            let rows: Vec<String> = App::MENU.iter().map(|m| m.label().to_string()).collect();
            look::drum(canvas, &rows, at as f32, mix(BG, GREEN, 0.25), FG);
        }
    }
    canvas.mask_round();
    if let Some(held_ms) = app.held_ms {
        look::exit_arc(canvas, look::exit_progress(held_ms, now_ms), "Hold to exit");
    }
}

fn playing(app: &App, canvas: &mut Canvas, now_ms: u64, focus: Option<Control>, volume_mode: bool) {
    let Some(p) = app.playback() else { return };
    let fade = if volume_mode { VOLUME_FADE } else { 1.0 };
    if let Some(t) = &p.track {
        let artist = fit_row(&canvas.fonts, &t.artists, ARTIST_Y, ARTIST_SIZE, Weight::Regular);
        canvas.text_centred(C, ARTIST_Y, &artist, ARTIST_SIZE, Weight::Regular, chord(ARTIST_Y, ROW_MARGIN), DIM);
        let name = fit_row(&canvas.fonts, &t.name, TRACK_Y, TRACK_SIZE, Weight::Bold);
        canvas.text_centred(C, TRACK_Y, &name, TRACK_SIZE, Weight::Bold, chord(TRACK_Y, ROW_MARGIN), FG);
    }
    // The ring first, so the art covers its inner half.
    if let Some((at, of)) = app.progress(now_ms).filter(|&(_, of)| of > 0) {
        let sweep = 360.0 * (at as f32 / of as f32).min(1.0);
        canvas.arc(ART_CENTRE.0, ART_CENTRE.1, RING_R, RING_W, -90.0, sweep, mix(BG, GREEN, fade));
    }
    match app.art() {
        Some(art) => canvas.image_round(art, ART_CENTRE.0, ART_CENTRE.1, 2.0 * ART_R, fade),
        None => canvas.disc(ART_CENTRE.0, ART_CENTRE.1, ART_R, mix(BG, TRACK, fade)),
    }
    // A hold writes "Hold to exit" where the controls are: they make way.
    let controls: &[Control] = if app.held_ms.is_some() {
        &[Control::Volume]
    } else {
        &[Control::Previous, Control::PlayPause, Control::Next, Control::Volume]
    };
    for &c in controls {
        let (x, y) = control_at(c);
        let greyed = c == Control::Volume && !p.device.supports_volume;
        let mut rgb = if greyed { DIM2 } else { FG };
        if focus == Some(c) {
            canvas.disc(x, y, SELECT_R, mix(BG, GREEN, 0.25));
            canvas.ring(x, y, SELECT_R, 3.0, GREEN);
        }
        if volume_mode && c == Control::Volume {
            canvas.disc(x, y, SELECT_R, GREEN);
            rgb = BG;
        }
        icon(canvas, c, p.is_playing, x, y, rgb);
    }
    if volume_mode {
        let level = p.device.volume_percent.unwrap_or(crate::app::VOLUME_UNKNOWN);
        look::edge(canvas, level as f32 / 100.0, GREEN, false);
        let number = level.to_string();
        let wn = canvas.fonts.width(&number, 64.0, Weight::Bold);
        let wp = canvas.fonts.width("%", 32.0, Weight::Bold);
        let left = C - (wn + wp) / 2.0;
        canvas.text_centred(left + wn / 2.0, ART_CENTRE.1, &number, 64.0, Weight::Bold, 200.0, FG);
        // The "%" sits on the number's baseline.
        let baseline = ART_CENTRE.1 + 64.0 * 0.727 / 2.0;
        canvas.text(left + wn + 2.0, baseline, "%", 32.0, Weight::Bold, DIM);
    }
}

/// A control's icon, ICON tall, centred on (x, y).
fn icon(canvas: &mut Canvas, c: Control, is_playing: bool, x: f32, y: f32, rgb: u32) {
    let h = ICON / 2.0;
    match c {
        Control::PlayPause if is_playing => {
            canvas.line(x - 6.0, y - h + 2.0, x - 6.0, y + h - 2.0, 7.0, rgb);
            canvas.line(x + 6.0, y - h + 2.0, x + 6.0, y + h - 2.0, 7.0, rgb);
        }
        Control::PlayPause => canvas.triangle((x - 9.0, y - h), (x + 14.0, y), (x - 9.0, y + h), rgb),
        Control::Previous => {
            canvas.line(x - 12.0, y - h + 1.0, x - 12.0, y + h - 1.0, 4.0, rgb);
            canvas.triangle((x + 12.0, y - h + 1.0), (x - 9.0, y), (x + 12.0, y + h - 1.0), rgb);
        }
        Control::Next => {
            canvas.line(x + 12.0, y - h + 1.0, x + 12.0, y + h - 1.0, 4.0, rgb);
            canvas.triangle((x - 12.0, y - h + 1.0), (x + 9.0, y), (x - 12.0, y + h - 1.0), rgb);
        }
        Control::Volume => {
            canvas.line(x - 13.0, y, x - 7.0, y, 10.0, rgb);
            canvas.triangle((x - 10.0, y), (x + 1.0, y - 12.0), (x + 1.0, y + 12.0), rgb);
            canvas.arc(x + 2.0, y, 9.0, 3.0, -45.0, 90.0, rgb);
        }
    }
}

/// The logo, or the word "Spotify" without one, and a message under it.
fn logo_screen(canvas: &mut Canvas, logo: Option<&Image>, message: &str) {
    match logo {
        Some(img) => canvas.image(img, C, LOGO_Y, LOGO_PX, 1.0),
        None => canvas.text_centred(C, LOGO_Y, "Spotify", 40.0, Weight::Bold, 380.0, FG),
    }
    let lines = canvas.fonts.wrap(message, 22.0, Weight::Regular, 320.0, 3);
    for (i, line) in lines.iter().enumerate() {
        canvas.text_centred(C, MESSAGE_Y + 32.0 * i as f32, line, 22.0, Weight::Regular, 340.0, DIM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{control_at, ART_CENTRE, GREEN};
    use crate::net::{Outcome, Problem, Reply, Request};
    use crate::player::{Device, Playback, Track};
    use nest_ui::canvas::FACE;
    use nest_ui::input::Event;
    use nest_ui::look::{BG, DIM2, EDGE_R, EDGE_START, FG, RED, TRACK};

    fn playback(progress_ms: u64, supports_volume: bool) -> Playback {
        let track = Track {
            id: "t".into(),
            name: "Time (You and I)".into(),
            artists: "Khruangbin".into(),
            art_url: Some("art".into()),
            duration_ms: 200_000,
        };
        let device = Device { supports_volume, volume_percent: Some(40) };
        Playback { track: Some(track), device, is_playing: true, progress_ms }
    }

    fn white() -> Image {
        Image::from_rgba(4, 4, [255; 64].to_vec()).unwrap()
    }

    /// A signed-in app at time 0 whose first poll was answered with `outcome`,
    /// and whose art request, if any, with `art`.
    fn app_with(outcome: Outcome, art: Option<Image>) -> App {
        let mut a = App::new(true, None, 0);
        a.tick(0);
        let poll = a.out.pop().unwrap();
        a.reply(Reply { id: poll.id, outcome }, 0);
        a.tick(0);
        if let Some(sent) = a.out.pop() {
            assert!(matches!(sent.request, Request::Art(_)));
            a.reply(Reply { id: sent.id, outcome: Outcome::Art(art) }, 0);
        }
        a
    }

    fn click(a: &mut App) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, 0);
        }
    }

    fn render(a: &App, logo: Option<&Image>, now_ms: u64) -> Canvas {
        let mut c = Canvas::new(FACE);
        draw(a, logo, &mut c, now_ms);
        c
    }

    fn brightness(rgb: u32) -> u32 {
        (rgb >> 16 & 0xff) + (rgb >> 8 & 0xff) + (rgb & 0xff)
    }

    /// The point `r` from the art's centre, `deg` clockwise from 12 o'clock.
    fn around_art(r: f32, deg: f32) -> (usize, usize) {
        let a = deg.to_radians();
        ((ART_CENTRE.0 + r * a.sin()).round() as usize, (ART_CENTRE.1 - r * a.cos()).round() as usize)
    }

    #[test]
    fn progress_ring_shows_green_at_its_fraction() {
        let a = app_with(Outcome::Player(Some(playback(50_000, true))), None);
        let c = render(&a, None, 0);
        let (x, y) = around_art(96.0, 45.0);
        assert_eq!(c.get(x, y), GREEN);
        let (x, y) = around_art(96.0, 135.0);
        assert_eq!(c.get(x, y), BG);
    }

    #[test]
    fn art_is_drawn_round() {
        let a = app_with(Outcome::Player(Some(playback(0, true))), Some(white()));
        let c = render(&a, None, 0);
        assert_eq!(c.get(ART_CENTRE.0 as usize, ART_CENTRE.1 as usize + 40), 0xffffff);
        assert_eq!(c.get(ART_CENTRE.0 as usize + 80, ART_CENTRE.1 as usize + 80), BG, "outside its circle");
    }

    #[test]
    fn no_art_draws_the_placeholder() {
        let a = app_with(Outcome::Player(Some(playback(0, true))), None);
        let c = render(&a, None, 0);
        assert_eq!(c.get(ART_CENTRE.0 as usize, ART_CENTRE.1 as usize + 40), TRACK);
    }

    #[test]
    fn the_selected_control_is_ringed_in_green() {
        let mut a = app_with(Outcome::Player(Some(playback(0, true))), None);
        a.handle(Event::Turn(2), 0);
        let c = render(&a, None, 0);
        let (nx, ny) = control_at(Control::Next);
        assert_eq!(c.get(nx as usize + 30, ny as usize), GREEN);
        let (px, py) = control_at(Control::Previous);
        assert_ne!(c.get(px as usize + 30, py as usize), GREEN);
    }

    #[test]
    fn volume_mode_fades_the_art_and_rings_the_edge() {
        let mut a = app_with(Outcome::Player(Some(playback(0, true))), Some(white()));
        let (x, y) = (ART_CENTRE.0 as usize, ART_CENTRE.1 as usize + 70);
        let before = brightness(render(&a, None, 0).get(x, y));
        a.handle(Event::Turn(-4), 0);
        click(&mut a);
        assert_eq!(a.screen(), Screen::Volume);
        let c = render(&a, None, 0);
        assert!(brightness(c.get(x, y)) * 5 <= before, "faded to 15%");
        let e = EDGE_START.to_radians();
        let (ex, ey) = ((240.0 + EDGE_R * e.cos()).round() as usize, (240.0 + EDGE_R * e.sin()).round() as usize);
        assert_eq!(c.get(ex, ey), GREEN);
    }

    #[test]
    fn greyed_volume_is_dim() {
        let a = app_with(Outcome::Player(Some(playback(0, false))), None);
        let c = render(&a, None, 0);
        let (vx, vy) = control_at(Control::Volume);
        let brightest = (vy as usize - 16..vy as usize + 16)
            .flat_map(|y| (vx as usize - 16..vx as usize + 16).map(move |x| (x, y)))
            .map(|(x, y)| c.get(x, y))
            .max_by_key(|&p| brightness(p))
            .unwrap();
        assert_eq!(brightest, DIM2);
    }

    #[test]
    fn missing_logo_draws_the_word() {
        let a = App::new(true, None, 0);
        let c = render(&a, None, 0);
        assert!((185..215).any(|y| (0..FACE).any(|x| c.get(x, y) == FG)));
    }

    #[test]
    fn every_screen_draws_the_exit_arc() {
        let mut apps = vec![
            App::new(false, None, 0),
            App::new(true, None, 0),
            app_with(Outcome::Player(Some(playback(0, true))), None),
            app_with(Outcome::Player(None), None),
            app_with(Outcome::Failed(Problem::Offline), None),
            app_with(Outcome::SignInExpired, None),
        ];
        let mut volume = app_with(Outcome::Player(Some(playback(0, true))), None);
        volume.handle(Event::Turn(-4), 0);
        click(&mut volume);
        apps.push(volume);
        let mut menu = app_with(Outcome::Player(Some(playback(0, true))), None);
        menu.handle(Event::Down, 0);
        menu.handle(Event::Hold, 700);
        menu.handle(Event::Up, 900);
        apps.push(menu);
        for mut a in apps {
            let screen = a.screen();
            a.handle(Event::Down, 1_000);
            a.handle(Event::Hold, 1_700);
            let c = render(&a, None, 3_200);
            assert_eq!(c.get(240, (240.0 - EDGE_R - 8.0) as usize), RED, "on {screen:?}");
        }
    }

    #[test]
    fn a_hold_clears_the_controls_for_hold_to_exit() {
        let mut a = app_with(Outcome::Player(Some(playback(0, true))), None);
        let (px, py) = control_at(Control::Previous);
        let bar = (px as usize - 12, py as usize);
        assert_eq!(render(&a, None, 0).get(bar.0, bar.1), FG, "Previous's bar");
        a.handle(Event::Down, 1_000);
        a.handle(Event::Hold, 1_700);
        assert_eq!(render(&a, None, 2_000).get(bar.0, bar.1), BG);
    }

    #[test]
    fn shown_changes_with_the_second_but_not_between() {
        let a = app_with(Outcome::Player(Some(playback(0, true))), None);
        assert_eq!(shown(&a, 100), shown(&a, 900));
        assert_ne!(shown(&a, 100), shown(&a, 1_100));
    }
}
