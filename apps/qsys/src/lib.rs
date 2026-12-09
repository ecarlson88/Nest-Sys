//! The Nest's round screen as a Q-SYS control surface: one screen per
//! NEST_ component, driven by the ring and its click.
//!
//! [`qrc`] talks to the Core. [`app`] holds what is shown and what the
//! ring and click do, [`render`] draws it on a [`canvas::Canvas`], and
//! [`input`] turns the ring's counts and the click's presses into events.
//! [`runner`] runs it all against a Core for a front end: `src/main.rs`
//! shows it on the unit's framebuffer, or in a browser as the simulator.

pub mod app;
pub mod link;
pub mod qrc;
pub mod render;
pub mod runner;

// The screen, ring and look shared with the launcher and other apps.
#[cfg(target_os = "linux")]
pub use nest_ui::device;
pub use nest_ui::{canvas, diag, input};
