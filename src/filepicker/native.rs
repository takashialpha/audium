//! The folders on this machine.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::DirEntry;
use crate::player::is_audio;

/// The folder to open in: `last` if it is still there, or else home.
#[expect(clippy::unnecessary_wraps, reason = "a page has no folder to open in")]
pub fn start(last: Option<&Path>) -> Option<PathBuf> {
    Some(
        last.filter(|d| d.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| "/".into()),
    )
}

/// The folders and audio files in `dir`, in no order. None when it cannot be
/// read.
pub fn list(dir: &Path) -> Vec<DirEntry> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    read.flatten()
        .map(|entry| {
            let path = entry.path();
            DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                is_dir: path.is_dir(),
                path,
            }
        })
        .filter(|e| e.is_dir || is_audio(&e.path))
        .collect()
}
