//! The screens as text, until M2 draws the real ones: each screen's name
//! and one line about it, and the exit arc while a hold builds.

use crate::app::{App, Control, Screen};
use nest_ui::canvas::Canvas;
use nest_ui::look;

/// Draws the screen at `now_ms`.
pub fn draw(app: &App, canvas: &mut Canvas, now_ms: u64) {
    let (title, detail) = words(app, now_ms);
    look::status(canvas, &title, &detail);
    if let Some(held_ms) = app.held_ms {
        look::exit_arc(canvas, look::exit_progress(held_ms, now_ms), "Hold to exit");
    }
}

/// The screen's title and its line of detail.
pub fn words(app: &App, now_ms: u64) -> (String, String) {
    let playback = app.playback();
    let volume = playback.and_then(|p| p.device.volume_percent).unwrap_or(0);
    let (title, detail) = match app.screen() {
        Screen::Setup => ("Set up Spotify", "The QR code goes here".to_string()),
        Screen::Starting | Screen::Idle => ("Spotify", String::new()),
        Screen::Playing { focus } => {
            let track = playback.and_then(|p| p.track.as_ref());
            let (artists, name) = track.map_or(("", ""), |t| (t.artists.as_str(), t.name.as_str()));
            let time = app.progress(now_ms).map_or(String::new(), |(at, of)| format!("{} / {}", clock(at), clock(of)));
            ("Playing", format!("{artists} · {name} · {time} · {}", control_name(focus)))
        }
        Screen::Volume => ("Volume", format!("{volume}%")),
        Screen::Problem(p) => ("Spotify", p.message().to_string()),
        Screen::SignInExpired => ("Spotify", "Sign in to Spotify again".to_string()),
        Screen::Menu { at } => ("Menu", App::MENU[at].label().to_string()),
    };
    (title.to_string(), detail)
}

fn control_name(c: Control) -> &'static str {
    match c {
        Control::Volume => "Volume",
        Control::Previous => "Previous",
        Control::PlayPause => "Play/Pause",
        Control::Next => "Next",
    }
}

/// Milliseconds as m:ss.
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Outcome, Problem, Reply};
    use crate::player::{Device, Playback, Track};

    fn playing_app() -> App {
        let mut a = App::new(true, Some(60_000), 0);
        a.tick(0);
        let id = a.out.pop().unwrap().id;
        let track = Track {
            id: "t".into(),
            name: "Time (You and I)".into(),
            artists: "Khruangbin".into(),
            art_url: None,
            duration_ms: 200_000,
        };
        let device = Device { supports_volume: true, volume_percent: Some(40) };
        let p = Playback { track: Some(track), device, is_playing: true, progress_ms: 83_000 };
        a.reply(Reply { id, outcome: Outcome::Player(Some(p)) }, 0);
        a
    }

    #[test]
    fn playing_names_the_track_the_focus_and_the_time() {
        let (title, detail) = words(&playing_app(), 1_000);
        assert_eq!(title, "Playing");
        assert_eq!(detail, "Khruangbin · Time (You and I) · 1:24 / 3:20 · Play/Pause");
    }

    #[test]
    fn a_problem_shows_its_message() {
        let mut a = playing_app();
        a.tick(5_000);
        let id = a.out.pop().unwrap().id;
        a.reply(Reply { id, outcome: Outcome::Failed(Problem::Offline) }, 5_000);
        assert_eq!(words(&a, 5_000), ("Spotify".into(), "Can't reach Spotify. Check Wi-Fi.".into()));
    }

    #[test]
    fn setup_and_menu_say_what_they_are() {
        assert_eq!(words(&App::new(false, None, 0), 0).0, "Set up Spotify");
    }

    #[test]
    fn control_names() {
        assert_eq!(control_name(Control::Volume), "Volume");
    }
}
