//! The Nest's round screen, ring and click, shared by the launcher and the
//! control surface apps it runs, so that they all look and feel the same.
//!
//! [`canvas`] draws the round face, [`input`] turns the ring's counts and
//! the click's presses into events, [`look`] holds the shared colours,
//! wheels, arcs and the exit arc, [`device`] drives the unit's framebuffer,
//! ring, backlight and piezo, [`sim`] shows a face in a browser instead,
//! [`diag`] is the test pattern and ring count to run first on a unit, and
//! [`clock`] gives local time from the launcher's time zone, which [`env`]
//! reads with the launcher's other settings.

pub mod canvas;
pub mod clock;
#[cfg(target_os = "linux")]
pub mod device;
pub mod diag;
pub mod env;
pub mod input;
pub mod look;
pub mod sim;

/// A sound for the ring and click (the unit's piezo), as feedback: what
/// the front end plays is its own (device::Beeper).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// A turn moved something a step.
    Tick,
    /// A click.
    Click,
    /// A turn met an end (the Controls list's, a level's) and moved nothing.
    End,
}
