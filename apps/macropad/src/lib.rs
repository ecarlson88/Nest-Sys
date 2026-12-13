//! A USB keyboard of macros, a volume knob and a Windows wheel for the
//! computer the unit is plugged into (apps/macropad/DESIGN.md): the state
//! machine, its drawing, the macros, the drive and the reports, kept apart
//! from the screen, ring, clock and USB so that tests can drive them.

pub mod app;
pub mod draw;
pub mod drive;
pub mod gadget;
pub mod hid;
pub mod keys;
pub mod macros;
pub mod report;
pub mod settings;
pub mod usb;
