//! The Nest as a small round panel for an OpenAVC server (DESIGN.md).
//!
//! [`page`] reads the server's UI definition into the pages made for the
//! Nest, and [`reading`] works out what each control shows from the
//! server's state, by OpenAVC's own rules ([`rules`], [`level`]). [`app`]
//! is what the ring and click do, and [`draw`] the screens. [`worker`]
//! follows the server on a thread of its own, let in by [`checkin`];
//! [`setup`] is the phone's page that chooses it, and [`saved`] what is kept.
//! [`fake`] is a made-up server for the simulator and the tests.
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
