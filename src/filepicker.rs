//! Choosing a file to import: our own dialog on a machine, and in a page the
//! browser's, since a page may not look at anybody's folders.

use std::path::{Path, PathBuf};

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(target_family = "wasm"))]
pub use native::{FilePicker, render_filepicker};
#[cfg(target_family = "wasm")]
pub use web::{FilePicker, render_filepicker};

/// Extensions the bundled symphonia decoders can actually play. Anything else
/// is hidden from the picker rather than offered and then rejected at import.
///
/// Deliberately absent: `opus` (Ogg demuxes, but there is no Opus decoder) and
/// `wma` (no ASF demuxer at all).
const AUDIO_EXTS: &[&str] = &[
    "mp3", "mp2", "mp1", "flac", "ogg", "oga", "wav", "wave", "aac", "m4a", "m4b", "aiff", "aif",
    "aifc",
];

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// What a key did to the dialog.
#[cfg_attr(
    target_family = "wasm",
    expect(dead_code, reason = "the browser's dialog answers for itself")
)]
pub enum FilePickerOutcome {
    Continue,
    Selected(PathBuf),
    Dismissed,
}
