//! The screens, as the approved mockup has them: the playing screen with
//! its round art, progress ring and controls; volume mode; the logo
//! screens with their messages; the menu; and the exit arc over all.

use crate::app::{App, Control, OverlayKind, Screen};
use crate::qr::Qr;
use crate::settings::Controls;
use nest_ui::canvas::{Canvas, Image, FACE};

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

/// Pixels a QR module takes on the face: a whole number, so its edges are exact.
pub const QR_MODULE_PX: usize = 5;
/// The QR card's centre line, and the row of the line under it.
const QR_Y: usize = 215;
const QR_MESSAGE_Y: f32 = 360.0;

/// What the setup screens show in place of a plain message.
#[derive(Clone, Debug, PartialEq)]
pub enum SetupView {
    /// The setup page's QR code.
    Qr(Qr),
    /// Why there is none: no Wi-Fi, the port taken.
    Message(&'static str),
}

/// Where the QR card's top left goes, so that it is centred on whole pixels.
pub fn qr_origin(side_px: usize) -> (f32, f32) {
    (((FACE - side_px) / 2) as f32, (QR_Y - side_px / 2) as f32)
}

/// What changes the picture: draw again only when this does.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    screen: Screen,
    setup: Option<SetupView>,
    track: Option<String>,
    playing: bool,
    volume: Option<u8>,
    supports_volume: bool,
    art: bool,
    /// Progress in whole seconds.
    second: Option<u64>,
    held: bool,
    controls: Controls,
    /// The simple layout's overlay and its strength in twentieths.
    overlay: Option<(OverlayKind, u8)>,
}

pub fn shown(app: &App, setup: Option<&SetupView>, now_ms: u64) -> Shown {
    let p = app.playback();
    Shown {
        screen: app.screen(),
        setup: setup.cloned(),
        track: p.and_then(|p| p.track.as_ref()).map(|t| t.id.clone()),
        playing: p.is_some_and(|p| p.is_playing),
        volume: p.and_then(|p| p.device.volume_percent),
        supports_volume: p.is_some_and(|p| p.device.supports_volume),
        art: app.art().is_some(),
        second: app.progress(now_ms).map(|(at, _)| at / 1000),
        held: app.held_ms.is_some(),
        controls: app.controls(),
        overlay: app.overlay(now_ms).map(|o| (o.kind, (o.strength * 20.0).round() as u8)),
    }
}

/// Draws the screen at `now_ms`, with the logo if there is one.
pub fn draw(app: &App, logo: Option<&Image>, setup: Option<&SetupView>, canvas: &mut Canvas, now_ms: u64) {
    canvas.clear(BG);
    match app.screen() {
        Screen::Playing { focus } => playing(app, canvas, now_ms, Some(focus), false),
        Screen::Volume => playing(app, canvas, now_ms, None, true),
        Screen::Simple => simple::draw(app, canvas, now_ms),
        Screen::Setup => setup_screen(canvas, logo, setup, "Scan with your phone", "Set up on your phone"),
        Screen::Starting | Screen::Idle => logo_screen(canvas, logo, ""),
        Screen::Problem(p) => logo_screen(canvas, logo, p.message()),
        Screen::SignInExpired => {
            setup_screen(canvas, logo, setup, "Sign in to Spotify again", "Sign in to Spotify again")
        }
        Screen::Menu { at } => {
            look::drum_ends(canvas, &app.menu_rows(), at as f32, mix(BG, GREEN, 0.25), FG);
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
        level_label(canvas, level, 1.0);
    }
}

/// The volume level over the art, as large figures with a "%", at
/// `strength` (1.0 in full, fading to the background at 0.0).
fn level_label(canvas: &mut Canvas, level: u8, strength: f32) {
    let number = level.to_string();
    let wn = canvas.fonts.width(&number, 64.0, Weight::Bold);
    let wp = canvas.fonts.width("%", 32.0, Weight::Bold);
    let left = C - (wn + wp) / 2.0;
    canvas.text_centred(left + wn / 2.0, ART_CENTRE.1, &number, 64.0, Weight::Bold, 200.0, mix(BG, FG, strength));
    // The "%" sits on the number's baseline.
    let baseline = ART_CENTRE.1 + 64.0 * 0.727 / 2.0;
    canvas.text(left + wn + 2.0, baseline, "%", 32.0, Weight::Bold, mix(BG, DIM, strength));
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
/// A setup screen: the QR code on a white card with `qr_message` under it; or,
/// when there is none, the logo with the reason, or with `plain_message`.
fn setup_screen(
    canvas: &mut Canvas,
    logo: Option<&Image>,
    setup: Option<&SetupView>,
    qr_message: &str,
    plain_message: &str,
) {
    match setup {
        Some(SetupView::Qr(qr)) => {
            match logo {
                Some(img) => canvas.image(img, C, 62.0, 90.0, 1.0),
                None => canvas.text_centred(C, 62.0, "Spotify", 30.0, Weight::Bold, 300.0, FG),
            }
            let card = qr.image(QR_MODULE_PX);
            let side = card.width();
            let (x0, y0) = qr_origin(side);
            canvas.image(&card, x0 + side as f32 / 2.0, y0 + side as f32 / 2.0, side as f32, 1.0);
            canvas.text_centred(C, QR_MESSAGE_Y, qr_message, 22.0, Weight::Regular, 340.0, DIM);
        }
        Some(SetupView::Message(message)) => logo_screen(canvas, logo, message),
        None => logo_screen(canvas, logo, plain_message),
    }
}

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

mod simple;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{control_at, ART_CENTRE, GREEN};
    use crate::net::{Outcome, Problem, Reply, Request};
    use crate::player::{Device, Playback, Track};
    use crate::qr::Qr;
    use nest_ui::canvas::FACE;
    use nest_ui::input::Event;
    use nest_ui::look::{BG, DIM2, EDGE_R, EDGE_START, FG, RED, TRACK};

    pub(super) fn playback(progress_ms: u64, supports_volume: bool) -> Playback {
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

    pub(super) fn white() -> Image {
        Image::from_rgba(4, 4, [255; 64].to_vec()).unwrap()
    }

    /// A signed-in app at time 0 whose first poll was answered with `outcome`,
    /// and whose art request, if any, with `art`.
    pub(super) fn app_with(outcome: Outcome, art: Option<Image>) -> App {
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

    pub(super) fn click(a: &mut App) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, 0);
        }
    }

    pub(super) fn render(a: &App, logo: Option<&Image>, now_ms: u64) -> Canvas {
        render_setup(a, logo, None, now_ms)
    }

    fn render_setup(a: &App, logo: Option<&Image>, setup: Option<&SetupView>, now_ms: u64) -> Canvas {
        let mut c = Canvas::new(FACE);
        draw(a, logo, setup, &mut c, now_ms);
        c
    }

    const SETUP_URL: &str = "http://192.168.0.3:8480/setup?k=0123456789abcdef01234567";

    fn qr_view() -> (SetupView, Qr) {
        let qr = Qr::new(SETUP_URL).unwrap();
        (SetupView::Qr(qr.clone()), qr)
    }

    pub(super) fn brightness(rgb: u32) -> u32 {
        (rgb >> 16 & 0xff) + (rgb >> 8 & 0xff) + (rgb & 0xff)
    }

    /// The point `r` from the art's centre, `deg` clockwise from 12 o'clock.
    pub(super) fn around_art(r: f32, deg: f32) -> (usize, usize) {
        let a = deg.to_radians();
        ((ART_CENTRE.0 + r * a.sin()).round() as usize, (ART_CENTRE.1 - r * a.cos()).round() as usize)
    }

    #[test]
    fn progress_ring_shows_green_at_its_fraction() {
        let a = app_with(Outcome::Player(Some(playback(50_000, true))), None);
        let c = render(&a, None, 0);
        let (x, y) = around_art(109.0, 45.0);
        assert_eq!(c.get(x, y), GREEN);
        let (x, y) = around_art(109.0, 135.0);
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
    fn the_menu_shows_nothing_above_its_first_row() {
        let mut a = app_with(Outcome::Player(Some(playback(0, true))), None);
        a.handle(Event::Down, 0);
        a.handle(Event::Hold, 700);
        a.handle(Event::Up, 900);
        assert_eq!(a.screen(), Screen::Menu { at: 0 });
        let c = render(&a, None, 900);
        let above: u32 =
            (130..185).flat_map(|y| (120..360).map(move |x| (x, y))).map(|(x, y)| brightness(c.get(x, y))).sum();
        assert_eq!(above, 0, "the ring stops at the first row, so no row is drawn above it");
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
        assert_eq!(shown(&a, None, 100), shown(&a, None, 900));
        assert_ne!(shown(&a, None, 100), shown(&a, None, 1_100));
    }

    fn setup_app() -> App {
        App::new(false, Some(60_000), 0)
    }

    #[test]
    fn setup_draws_a_white_card_with_the_qr() {
        let (view, qr) = qr_view();
        let c = render_setup(&setup_app(), None, Some(&view), 0);
        let side = (qr.side() + 8) * QR_MODULE_PX;
        let (x0, y0) = qr_origin(side);
        let (x0, y0) = (x0 as usize, y0 as usize);
        // The quiet zone is white, and the code's edges are whole pixels: no blending.
        assert_eq!(c.get(x0 + 2, y0 + 2), 0xffffff);
        let first = x0 + 4 * QR_MODULE_PX;
        let row = y0 + 4 * QR_MODULE_PX + QR_MODULE_PX / 2;
        assert_eq!(c.get(first - 1, row), 0xffffff);
        assert_eq!(c.get(first, row), 0x000000, "the finder's first module, edge exact");
        assert_eq!(c.get(first + 7 * QR_MODULE_PX - 1, row), 0x000000, "its last");
        assert_eq!(c.get(first + 7 * QR_MODULE_PX, row), 0xffffff, "the separator after it");
        // Every module is where the code says it is.
        for my in 0..qr.side() {
            for mx in 0..qr.side() {
                let (px, py) = (first + mx * QR_MODULE_PX + 2, y0 + 4 * QR_MODULE_PX + my * QR_MODULE_PX + 2);
                assert_eq!(c.get(px, py) == 0x000000, qr.dark(mx, my), "module ({mx}, {my})");
            }
        }
        // The card is wholly inside the round face.
        for (x, y) in [(x0, y0), (x0 + side - 1, y0), (x0, y0 + side - 1), (x0 + side - 1, y0 + side - 1)] {
            let (dx, dy) = (x as f32 - 239.5, y as f32 - 239.5);
            assert!((dx * dx + dy * dy).sqrt() < 235.0, "corner ({x}, {y})");
            assert_eq!(c.get(x, y), 0xffffff);
        }
    }

    #[test]
    fn setup_without_a_qr_shows_its_message() {
        let message = SetupView::Message("Connect to Wi-Fi to set up");
        let with = render_setup(&setup_app(), None, Some(&message), 0);
        let without = render_setup(&setup_app(), None, None, 0);
        assert!(with.to_png() != without.to_png(), "the message is drawn");
        let (_, qr) = qr_view();
        let (x0, y0) = qr_origin((qr.side() + 8) * QR_MODULE_PX);
        assert_ne!(with.get(x0 as usize + 2, y0 as usize + 2), 0xffffff, "no card without a code");
    }

    #[test]
    fn sign_in_expired_draws_the_qr_too() {
        let (view, qr) = qr_view();
        let expired = app_with(Outcome::SignInExpired, None);
        assert_eq!(expired.screen(), Screen::SignInExpired);
        let c = render_setup(&expired, None, Some(&view), 0);
        let (x0, y0) = qr_origin((qr.side() + 8) * QR_MODULE_PX);
        assert_eq!(c.get(x0 as usize + 2, y0 as usize + 2), 0xffffff);
        let plain = render_setup(&expired, None, None, 0);
        assert_ne!(plain.get(x0 as usize + 2, y0 as usize + 2), 0xffffff);
    }

    #[test]
    fn the_qr_changes_what_is_shown() {
        let (view, _) = qr_view();
        let a = setup_app();
        assert_ne!(shown(&a, None, 0), shown(&a, Some(&view), 0));
        assert_eq!(shown(&a, Some(&view), 0), shown(&a, Some(&view), 500));
        let message = SetupView::Message("x");
        assert_ne!(shown(&a, Some(&message), 0), shown(&a, Some(&view), 0));
    }
}
