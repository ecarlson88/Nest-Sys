//! A jukebox for Music Assistant (apps/musicassistant/DESIGN.md): the state
//! machine and its parts, kept apart from the screen, ring, clock and
//! network so that tests can drive them.
pub mod api;
pub mod app;
pub mod art;
pub mod browse;
pub mod credentials;
pub mod discover;
pub mod draw;
pub mod fake;
pub mod http;
pub mod keyboard;
pub mod net;
pub mod poll;
pub mod qr;
pub mod settings;
pub mod setup;
pub mod volume;
pub mod worker;
