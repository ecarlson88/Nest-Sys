//! The Spotify app (apps/spotify/DESIGN.md). In a browser:
//!
//!     cargo run -p spotify
//!
//! then open http://127.0.0.1:8480. In a browser, the
//! simulator answers every request itself with one made-up track. On a unit,
//! the launcher runs it, and the network thread answers once credentials are
//! saved (credentials.json in the app's folder); without them it shows its
//! setup screen.

use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Event, Input};
use spotify::app::{App, Light};
use spotify::net::{Outcome, Reply, Request, Sent};
use spotify::player::{Device, Playback, Track};
use spotify::worker::Worker;
use spotify::{credentials, draw, screen_off};

/// The ring, the click and time made into events for the app.
struct Front {
    app: App,
    button: Button,
}

impl Front {
    /// One round; true if there was input.
    fn step(&mut self, inputs: Vec<Input>, now_ms: u64) -> bool {
        let mut events = Vec::new();
        for input in inputs {
            match input {
                Input::Turn(n) => events.push(Event::Turn(n)),
                Input::Down => events.extend(self.button.down(now_ms)),
                Input::Up => events.extend(self.button.up(now_ms)),
            }
        }
        // Holds come with time, not with an input.
        events.extend(self.button.tick(now_ms));
        let any = !events.is_empty();
        for ev in events {
            self.app.handle(ev, now_ms);
        }
        self.app.tick(now_ms);
        any
    }
}

/// Answers requests as Spotify would, with one track, after a short delay.
struct Canned {
    playback: Playback,
    /// When `playback` was true.
    at_ms: u64,
    waiting: Vec<(u64, Sent)>,
}

/// The canned track's art: the test image made for this repository.
const CANNED_ART_URL: &str = "canned:art";
const CANNED_ART: &[u8] = include_bytes!("../tests/data/art.jpg");

/// How long a canned reply takes.
const CANNED_MS: u64 = 300;

impl Canned {
    fn new() -> Canned {
        let track = Track {
            id: "canned".into(),
            name: "Time (You and I)".into(),
            artists: "Khruangbin".into(),
            art_url: Some(CANNED_ART_URL.into()),
            duration_ms: 240_000,
        };
        let device = Device { supports_volume: true, volume_percent: Some(40) };
        Canned {
            playback: Playback { track: Some(track), device, is_playing: true, progress_ms: 0 },
            at_ms: 0,
            waiting: Vec::new(),
        }
    }

    fn take(&mut self, sent: impl IntoIterator<Item = Sent>, now_ms: u64) {
        self.waiting.extend(sent.into_iter().map(|s| (now_ms + CANNED_MS, s)));
    }

    /// The replies due by `now_ms`.
    fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
        let (due, later): (Vec<_>, Vec<_>) = self.waiting.drain(..).partition(|(at, _)| *at <= now_ms);
        self.waiting = later;
        due.into_iter().map(|(_, sent)| Reply { id: sent.id, outcome: self.answer(sent.request, now_ms) }).collect()
    }

    fn answer(&mut self, request: Request, now_ms: u64) -> Outcome {
        let p = &mut self.playback;
        p.progress_ms = p.progress_at(self.at_ms, now_ms);
        if p.ends_at(now_ms).is_none() && p.is_playing {
            p.progress_ms = 0;
        }
        self.at_ms = now_ms;
        match request {
            Request::Poll => return Outcome::Player(Some(p.clone())),
            Request::Play => p.is_playing = true,
            Request::Pause => p.is_playing = false,
            Request::Next | Request::Previous => p.progress_ms = 0,
            Request::Volume(v) => p.device.volume_percent = Some(v),
            Request::Art(url) => {
                return Outcome::Art((url == CANNED_ART_URL).then(|| spotify::art::decode(CANNED_ART).ok()).flatten())
            }
        }
        Outcome::Done
    }
}

/// Whatever answers the app's requests: the canned player in a browser, the
/// network thread on a unit.
trait Backend {
    fn send(&mut self, sent: Sent, now_ms: u64);
    /// The replies that are due.
    fn replies(&mut self, now_ms: u64) -> Vec<Reply>;
}

impl Backend for Canned {
    fn send(&mut self, sent: Sent, now_ms: u64) {
        self.take([sent], now_ms);
    }
    fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
        Canned::replies(self, now_ms)
    }
}

impl Backend for Worker {
    fn send(&mut self, sent: Sent, _now_ms: u64) {
        Worker::send(self, sent);
    }
    fn replies(&mut self, _now_ms: u64) -> Vec<Reply> {
        Worker::replies(self)
    }
}

/// Not signed in: nothing is sent, and nothing comes back.
impl<B: Backend> Backend for Option<B> {
    fn send(&mut self, sent: Sent, now_ms: u64) {
        if let Some(b) = self {
            b.send(sent, now_ms);
        }
    }
    fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
        self.as_mut().map_or_else(Vec::new, |b| b.replies(now_ms))
    }
}

/// One round of the app with its backend: true if the screen needs showing again.
fn pump(run: &mut Runner, backend: &mut impl Backend, inputs: Vec<Input>, now_ms: u64) -> bool {
    let replies = backend.replies(now_ms);
    let draw = run.round(inputs, replies, now_ms);
    for sent in run.front.app.out.drain(..) {
        backend.send(sent, now_ms);
    }
    draw
}

/// The app run the same way in a browser and on a unit.
struct Runner {
    front: Front,
    canvas: Canvas,
    /// The logo, from the app's folder, when there is one.
    logo: Option<nest_ui::canvas::Image>,
    /// What was last drawn, to draw only when it changes.
    last: Option<draw::Shown>,
}

impl Runner {
    fn new(app: App) -> Runner {
        Runner { front: Front { app, button: Button::default() }, canvas: Canvas::new(FACE), logo: None, last: None }
    }

    /// One round: true if the screen needs showing again.
    fn round(&mut self, inputs: Vec<Input>, replies: Vec<Reply>, now_ms: u64) -> bool {
        for reply in replies {
            self.front.app.reply(reply, now_ms);
        }
        self.front.step(inputs, now_ms);
        let app = &self.front.app;
        if app.light(now_ms) == Light::Off {
            return false;
        }
        let now = draw::shown(app, None, now_ms);
        let draw = self.last.as_ref() != Some(&now) || app.held_ms.is_some();
        if draw {
            draw::draw(app, self.logo.as_ref(), None, &mut self.canvas, now_ms);
        }
        self.last = Some(now);
        draw
    }

    fn wait_ms(&self) -> u64 {
        if self.front.app.held_ms.is_some() {
            8
        } else {
            30
        }
    }
}

/// A logo for the logo screens: a PNG, never one kept in this repository.
fn load_logo(path: &std::path::Path) -> Option<nest_ui::canvas::Image> {
    let bytes = std::fs::read(path).ok()?;
    match nest_ui::canvas::Image::from_png(&bytes) {
        Ok(img) => Some(img),
        Err(e) => {
            eprintln!("spotify: {}: {e}", path.display());
            None
        }
    }
}

/// In a browser, on any computer; `logo` is a PNG to try on the logo screens.
fn simulate(logo: Option<std::path::PathBuf>) -> std::io::Result<()> {
    let mut server = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    println!("open http://127.0.0.1:8480");
    let start = std::time::Instant::now();
    let mut run = Runner::new(App::new(true, Some(screen_off::DEFAULT_MS), 0));
    run.logo = logo.as_deref().and_then(load_logo);
    let mut canned = Canned::new();
    let mut light = None;
    while !run.front.app.quit {
        let now = start.elapsed().as_millis() as u64;
        if pump(&mut run, &mut canned, server.poll(), now) {
            server.show(&run.canvas);
        }
        run.front.app.sounds.clear();
        let l = run.front.app.light(now);
        if light != Some(l) {
            println!("light: {l:?}");
            light = Some(l);
        }
        std::thread::sleep(std::time::Duration::from_millis(run.wait_ms()));
    }
    Ok(())
}

/// On the unit's own display, ring, backlight and piezo.
#[cfg(target_os = "linux")]
fn unit(dir: std::path::PathBuf) -> std::io::Result<()> {
    use nest_ui::device::{stop_flag, Backlight, Beeper, Console, Framebuffer, Inputs, Tones};
    use std::path::Path;
    use std::sync::atomic::Ordering;

    // SIGTERM: the launcher is stopping; it waits 3 s.
    let stop = stop_flag();
    let mut backlight = Backlight::open();
    let normal = launcher_level().unwrap_or(0.7);
    let mut fb = Framebuffer::open(Path::new("/dev/fb0"))?;
    let _console = Console::graphics();
    let mut inputs = Inputs::open(Path::new("/dev/input"))?;
    let (beeper, tones) = (Beeper::open(), Tones::default());
    let start = std::time::Instant::now();
    // Signed in when the credentials are saved; M4's setup page will save them.
    let saved = credentials::load(&dir);
    let mut run = Runner::new(App::new(saved.is_some(), screen_off::load(&screen_off::path(&dir)), 0));
    let mut backend = saved
        .map(|c| Worker::spawn(spotify::client::Client::new(spotify::client::Endpoints::spotify()), c, dir.clone()));
    // Spotify's logo is put on the unit by hand, never kept in this repository.
    run.logo = load_logo(&dir.join("logo.png"));
    eprintln!("spotify: started");
    let mut light = None;
    while !run.front.app.quit && !stop.load(Ordering::SeqCst) {
        let got = inputs.wait(run.wait_ms() as i32);
        let now = start.elapsed().as_millis() as u64;
        if pump(&mut run, &mut backend, got, now) {
            fb.show(&run.canvas);
        }
        let l = run.front.app.light(now);
        if light != Some(l) {
            if let Some(b) = &mut backlight {
                b.set(if l == Light::On { normal } else { 0.0 });
            }
            light = Some(l);
        }
        if let Some(b) = &beeper {
            for sound in run.front.app.sounds.drain(..) {
                if let Some(tone) = tones.of(sound) {
                    b.play(tone);
                }
            }
        }
    }
    eprintln!("spotify: stopping");
    // What is shown stays until the launcher draws over it.
    fb.keep_shown();
    Ok(())
}

/// The backlight's level as the launcher left it, as a fraction of full.
#[cfg(target_os = "linux")]
fn launcher_level() -> Option<f32> {
    let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().map(|e| e.path()).min()?;
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok()?.trim().parse::<f32>().ok();
    let (now, max) = (read("brightness")?, read("max_brightness")?);
    (max > 0.0 && now > 0.0).then(|| (now / max).min(1.0))
}

fn main() -> std::io::Result<()> {
    // The launcher says where the app's folder is; only it does.
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("NEST_APP_DIR") {
        return unit(std::path::PathBuf::from(dir));
    }
    let args: Vec<String> = std::env::args().collect();
    let logo = args.iter().position(|a| a == "--logo").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);
    simulate(logo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spotify::app::Screen;

    /// Runs the app against the canned answers from `from_ms` to `to_ms`.
    fn run_canned(run: &mut Runner, canned: &mut Canned, inputs: &[(u64, Input)], to_ms: u64) {
        for now in (0..=to_ms).step_by(10) {
            let got: Vec<Input> = inputs.iter().filter(|(at, _)| *at == now).map(|(_, i)| *i).collect();
            let replies = canned.replies(now);
            run.round(got, replies, now);
            canned.take(run.front.app.out.drain(..), now);
        }
    }

    #[test]
    fn the_simulator_reaches_playing_and_a_click_pauses() {
        let mut run = Runner::new(App::new(true, Some(60_000), 0));
        let mut canned = Canned::new();
        run_canned(&mut run, &mut canned, &[(1_000, Input::Down), (1_050, Input::Up)], 2_000);
        assert!(matches!(run.front.app.screen(), Screen::Playing { .. }));
        assert!(!run.front.app.playback().unwrap().is_playing);
        assert!(!canned.playback.is_playing, "the pause reached the canned player");
    }

    /// Answers every request at once with the canned player: a stand-in for the
    /// worker, which the loop reaches through the same trait.
    struct Instant(Canned, Vec<Sent>);

    impl Backend for Instant {
        fn send(&mut self, sent: Sent, _now_ms: u64) {
            self.1.push(sent);
        }
        fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
            std::mem::take(&mut self.1)
                .into_iter()
                .map(|s| Reply { id: s.id, outcome: self.0.answer(s.request, now_ms) })
                .collect()
        }
    }

    #[test]
    fn a_backends_reply_reaches_the_screen() {
        let mut run = Runner::new(App::new(true, Some(60_000), 0));
        let mut backend = Instant(Canned::new(), Vec::new());
        for now in (0..=200).step_by(10) {
            pump(&mut run, &mut backend, Vec::new(), now);
        }
        assert!(matches!(run.front.app.screen(), Screen::Playing { .. }));
    }

    #[test]
    fn no_backend_means_nothing_is_sent_and_nothing_comes_back() {
        let mut none: Option<spotify::worker::Worker> = None;
        none.send(Sent { id: 1, request: Request::Poll }, 0);
        assert!(none.replies(0).is_empty());
    }

    #[test]
    fn a_long_hold_quits() {
        let mut run = Runner::new(App::new(false, Some(60_000), 0));
        let mut canned = Canned::new();
        run_canned(&mut run, &mut canned, &[(0, Input::Down)], 3_100);
        assert!(run.front.app.quit);
    }
}
