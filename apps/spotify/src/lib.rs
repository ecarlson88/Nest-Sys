//! A remote for Spotify (apps/spotify/DESIGN.md): the state machine and its
//! parts, kept apart from the screen, ring, clock and network so that tests
//! can drive them.
pub mod api;
pub mod app;
pub mod art;
pub mod client;
pub mod credentials;
pub mod draw;
pub mod http;
pub mod layout;
pub mod net;
pub mod player;
pub mod poll;
pub mod qr;
pub mod screen_off;
pub mod settings;
pub mod signin;
pub mod volume;
pub mod worker;
