//! The launcher: the program the unit runs at boot in place of the
//! thermostat. It lists the installed control surface apps ([`catalog`]),
//! runs one at a time ([`run`]), handing it the screen, ring and click,
//! and comes back to the list when it ends. At boot it starts the app last
//! used ([`state`]).
//!
//! [`home`] holds what the launcher shows and what the ring and click do,
//! [`render`] draws it, and [`Launcher`] runs both for a front end: the
//! unit's (`src/bin/nest-launcher.rs`) or the browser simulator's
//! (`src/bin/launcher-sim.rs`).

pub mod catalog;
pub mod getapps;
pub mod home;
pub mod keyboard;
pub mod package;
pub mod render;
#[cfg(unix)]
pub mod run;
pub mod shelf;
pub mod state;
pub mod time;
pub mod wifi;
pub mod zones;

use std::time::Instant;

use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Event, Input};
use nest_ui::Sound;

use home::{Action, Home};
use render::Renderer;

/// The launcher's screen driven by a front end: inputs in, frames and
/// actions out.
pub struct Launcher {
    pub home: Home,
    pub canvas: Canvas,
    renderer: Renderer,
    button: Button,
    start: Instant,
    /// Something changed and wants drawing.
    dirty: bool,
    /// Whether the last frame was still moving.
    moving: bool,
    action: Option<Action>,
}

impl Launcher {
    pub fn new(home: Home) -> Launcher {
        Launcher {
            home,
            canvas: Canvas::new(FACE),
            renderer: Renderer::new(),
            button: Button::default(),
            start: Instant::now(),
            dirty: true,
            moving: false,
            action: None,
        }
    }

    /// Milliseconds since the launcher started: the clock the screen runs on.
    pub fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub fn input(&mut self, input: Input) {
        let t = self.now_ms();
        let events = match input {
            Input::Turn(n) => vec![Event::Turn(n)],
            Input::Down => self.button.down(t),
            Input::Up => self.button.up(t),
        };
        for ev in events {
            self.event(ev, t);
        }
    }

    fn event(&mut self, ev: Event, t: u64) {
        if let Some(action) = self.home.handle(ev, t) {
            self.action = Some(action);
        }
        self.dirty = true;
    }

    /// What the front end is to do, once.
    pub fn take_action(&mut self) -> Option<Action> {
        self.action.take()
    }

    /// The apps changed: the list is `catalog` now, drawn afresh. A launch
    /// not yet taken is dropped, for it names a place in the old list; work
    /// for Get apps is kept.
    pub fn reload(&mut self, catalog: catalog::Catalog) {
        self.home.reload(catalog);
        if matches!(self.action, Some(Action::Launch(_))) {
            self.action = None;
        }
        self.redraw();
    }

    /// What the Get apps worker said, drawn at the next step.
    pub fn report(&mut self, report: getapps::Report) {
        self.home.shelf.report(report);
        self.dirty = true;
    }

    pub fn wifi_report(&mut self, report: wifi::Report) {
        self.home.wifi_report(report);
        self.dirty = true;
    }

    /// The worker's command if a Get apps fetch is due on its schedule.
    pub fn due_fetch(&mut self) -> Option<getapps::Command> {
        let t = self.now_ms();
        self.home.shelf.due(t).then_some(getapps::Command::Refresh).inspect(|_| self.dirty = true)
    }

    pub fn take_sounds(&mut self) -> Vec<Sound> {
        self.home.take_sounds()
    }

    /// Draw afresh at the next step (after an app has had the screen).
    pub fn redraw(&mut self) {
        self.button = Button::default();
        self.dirty = true;
    }

    /// Whether something is moving, so step is wanted again soon.
    pub fn animating(&self) -> bool {
        self.moving || self.home.animating()
    }

    /// Time passing, then drawing if anything changed. Returns whether
    /// `canvas` holds a new frame to show.
    pub fn step(&mut self) -> bool {
        let t = self.now_ms();
        if let Some(ev) = self.button.tick(t) {
            self.event(ev, t);
        }
        if self.home.tick(t) {
            self.dirty = true;
        }
        if !(self.dirty || self.moving) {
            return false;
        }
        self.dirty = false;
        self.moving = self.renderer.frame(&self.home, &mut self.canvas, t);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::state::State;

    #[test]
    fn reloading_drops_a_launch_not_yet_taken() {
        let mut launcher = Launcher::new(Home::new(Catalog::default(), State::default(), 0));
        launcher.action = Some(Action::Launch(3));
        launcher.reload(Catalog::default());
        assert_eq!(launcher.take_action(), None);
    }
}
