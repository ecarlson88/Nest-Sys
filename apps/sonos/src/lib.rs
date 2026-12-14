//! A remote for Sonos (apps/sonos/DESIGN.md): the state machine and its
//! parts, kept apart from the screen, ring, clock and network so that tests
//! can drive them.
pub mod app;
pub mod art;
pub mod discover;
pub mod draw;
pub mod fake;
pub mod http;
pub mod net;
pub mod poll;
pub mod settings;
pub mod sonos;
pub mod volume;
pub mod worker;
pub mod xml;
