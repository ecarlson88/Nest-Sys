//! The Nest as a small round panel for an OpenAVC server (DESIGN.md).
//!
//! [`page`] reads the server's UI definition into the pages made for the
//! Nest, and [`reading`] works out what each control shows from the
//! server's state, by OpenAVC's own rules ([`rules`], [`level`]).

pub mod app;
pub mod checkin;
pub mod draw;
pub mod fake;
pub mod http;
pub mod level;
pub mod net;
pub mod page;
pub mod qr;
pub mod reading;
pub mod rules;
pub mod saved;
pub mod setup;
pub mod worker;
