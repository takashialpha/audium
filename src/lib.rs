//! audium, a terminal music app.
//!
//! What audium does is the same everywhere, and what it runs on is not. The
//! modules that touch the machine (`keys`, `storage`, `player`, `filepicker`)
//! each have a `native` half and a `web` half with the same functions in them,
//! picked by target, and nothing outside them can tell which it got. The
//! `native` and `web` modules here are the two ways in.
//!
//! On a machine that is `run`, which is the whole command. For a browser, build
//! for `wasm32-wasip1`: a page implements `Host`, starts an `Audium` with what
//! it `Saved` last time, and calls `frame` for as long as that says to. See
//! `examples/web.rs` for the least that takes, and README.md for the WASI calls
//! the page has to answer.

mod app;
#[cfg(not(target_family = "wasm"))]
mod cli;
mod filepicker;
mod keys;
mod library;
mod lyrics;
mod modal;
mod nav;
mod numeric;
mod player;
mod session;
mod settings;
mod state;
mod storage;
mod theme;
mod ui;

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(target_family = "wasm"))]
pub use native::run;
#[cfg(target_family = "wasm")]
pub use web::{Audium, Event, Host, KeyCode, KeyModifiers, Saved, Tags};
