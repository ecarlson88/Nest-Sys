//! A timer, alarms and a desk clock for the launcher
//! (apps/timer/DESIGN.md): the state machine, its drawing and its settings,
//! kept apart from the screen, ring and clock so that tests can drive them.

pub mod app;
pub mod chime;
pub mod draw;
pub mod settings;
pub mod timer;
