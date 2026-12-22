//! A jukebox for Music Assistant (apps/musicassistant/DESIGN.md): the state
//! machine and its parts, kept apart from the screen, ring, clock and
//! network so that tests can drive them.
pub mod api;
pub mod credentials;
pub mod http;
pub mod settings;
