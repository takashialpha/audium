//! The names of the keys. A terminal's are crossterm's, which does not build
//! for the web, so there the few audium uses are spelled out.

#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(target_family = "wasm"))]
pub use ratatui::crossterm::event::{KeyCode, KeyModifiers};
#[cfg(target_family = "wasm")]
pub use web::{KeyCode, KeyModifiers};
