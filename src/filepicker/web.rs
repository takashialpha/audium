//! No folders of ours. Asking where to start asks the page for the browser's own
//! dialog, and what the visitor picks arrives by itself; see [`crate::web`].

use std::path::{Path, PathBuf};

use super::DirEntry;
use crate::storage;

pub fn start(_last: Option<&Path>) -> Option<PathBuf> {
    storage::web::pick_songs();
    None
}

pub const fn list(_dir: &Path) -> Vec<DirEntry> {
    Vec::new()
}
