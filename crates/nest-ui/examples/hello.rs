//! The smallest whole app for the launcher, to start another from
//! (tools/launcher/APPS.md): the ring counts, a click sets it back to 0, a
//! long hold quits back to the list. In a browser:
//!
//!     cargo run -p nest-ui --example hello
//!
//! then open http://127.0.0.1:8480. On a unit, the launcher runs it.

use nest_ui::canvas::{Canvas, Weight, FACE};
use nest_ui::input::{Button, Event, Input};
use nest_ui::look::{edge, exit_arc, exit_progress, ACCENT, BG, C, DIM, FG};
use nest_ui::Sound;

/// What the app is: no display, no ring and no clock of its own, so that
/// tests can drive it.
#[derive(Default)]
struct App {
    count: i32,
    /// When the click, still down, became a hold.
    held_ms: Option<u64>,
    quit: bool,
    sounds: Vec<Sound>,
}

impl App {
    fn handle(&mut self, ev: Event, now_ms: u64) {
        match ev {
            Event::Turn(n) => {
                let to = (self.count + n).clamp(0, 100);
                self.sounds.push(if to == self.count { Sound::End } else { Sound::Tick });
                self.count = to;
            }
            Event::Click => self.count = 0,
            Event::Hold => self.held_ms = Some(now_ms),
            Event::Up => self.held_ms = None,
            Event::LongHold => self.quit = true,
            Event::Down => {}
        }
    }

    fn draw(&self, c: &mut Canvas, now_ms: u64) {
        c.clear(BG);
        match self.held_ms {
            // Every app leaves the same way.
            Some(at) => exit_arc(c, exit_progress(at, now_ms), "Keep holding to exit"),
            None => edge(c, self.count as f32 / 100.0, ACCENT, true),
        }
        c.text_centred(C, 220.0, &self.count.to_string(), 120.0, Weight::Bold, 360.0, FG);
        c.text_centred(C, 320.0, "Hold to exit", 22.0, Weight::Regular, 300.0, DIM);
        c.mask_round();
    }
}

/// The ring, the click and time made into events for the app.
#[derive(Default)]
struct Front {
    app: App,
    button: Button,
}

impl Front {
    /// One round; true if there is something new to draw.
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
        let moving = self.app.held_ms.is_some();
        let any = !events.is_empty();
        for ev in events {
            self.app.handle(ev, now_ms);
        }
        any || moving
    }
}

/// In a browser, on any computer.
fn simulate() -> std::io::Result<()> {
    let mut server = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    println!("open http://127.0.0.1:8480");
    let (start, mut front, mut canvas) = (std::time::Instant::now(), Front::default(), Canvas::new(FACE));
    let mut first = true;
    while !front.app.quit {
        let now = start.elapsed().as_millis() as u64;
        if front.step(server.poll(), now) || first {
            first = false;
            front.app.draw(&mut canvas, now);
            server.show(&canvas);
        }
        front.app.sounds.clear();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    Ok(())
}

/// On the unit's own display and ring.
#[cfg(target_os = "linux")]
fn unit() -> std::io::Result<()> {
    use nest_ui::device::{stop_flag, Beeper, Console, Framebuffer, Inputs, Tones};
    use std::path::Path;
    use std::sync::atomic::Ordering;

    // SIGTERM: the launcher is stopping; it waits 3 s.
    let stop = stop_flag();
    let mut fb = Framebuffer::open(Path::new("/dev/fb0"))?;
    let _console = Console::graphics();
    let mut inputs = Inputs::open(Path::new("/dev/input"))?;
    let (beeper, tones) = (Beeper::open(), Tones::default());
    let (start, mut front, mut canvas) = (std::time::Instant::now(), Front::default(), Canvas::new(FACE));
    let mut first = true;
    while !front.app.quit && !stop.load(Ordering::SeqCst) {
        // Waits for the ring or click, this long at most.
        let got = inputs.wait(if front.app.held_ms.is_some() { 8 } else { 30 });
        let now = start.elapsed().as_millis() as u64;
        if front.step(got, now) || first {
            first = false;
            front.app.draw(&mut canvas, now);
            fb.show(&canvas);
        }
        for sound in front.app.sounds.drain(..) {
            if let (Some(b), Some(tone)) = (&beeper, tones.of(sound)) {
                b.play(tone);
            }
        }
    }
    // What is shown stays until the launcher draws over it.
    fb.keep_shown();
    Ok(())
}

fn main() -> std::io::Result<()> {
    // The launcher says where the app's folder is; only it does.
    #[cfg(target_os = "linux")]
    if std::env::var_os("NEST_APP_DIR").is_some() {
        return unit();
    }
    simulate()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_resets_and_quits_after_a_long_hold_only() {
        let mut f = Front::default();
        assert!(f.step(vec![Input::Turn(7)], 0));
        assert_eq!(f.app.count, 7);
        f.step(vec![Input::Turn(-9)], 0);
        assert_eq!(f.app.count, 0, "it stops at the end");
        f.step(vec![Input::Turn(5), Input::Down, Input::Up], 100);
        assert_eq!(f.app.count, 0, "a click sets it back");
        f.step(vec![Input::Turn(5), Input::Down], 1_000);
        f.step(vec![], 2_000);
        f.step(vec![Input::Up], 2_500);
        assert!(!f.app.quit && f.app.count == 5, "a hold alone does nothing");
        f.step(vec![Input::Down], 3_000);
        f.step(vec![], 3_800);
        f.step(vec![], 6_100);
        assert!(f.app.quit);
    }
}
