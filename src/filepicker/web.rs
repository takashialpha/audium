//! No dialog of ours. Opening one asks the page for the browser's, and what
//! the visitor picks arrives by itself; see [`crate::web`].

use ratatui::Frame;
use std::{convert::Infallible, path::PathBuf};

use super::FilePickerOutcome;
use crate::{keys::KeyCode, storage, ui::layout::Theme};

/// Never exists, so neither function below can be called.
pub struct FilePicker(Infallible);

impl FilePicker {
    pub fn open(_last: Option<PathBuf>) -> Option<Self> {
        storage::web::pick_songs();
        None
    }

    pub const fn handle_key(&self, _code: KeyCode) -> FilePickerOutcome {
        match self.0 {}
    }
}

pub const fn render_filepicker(_frame: &mut Frame<'_>, picker: &FilePicker, _theme: &Theme) {
    match picker.0 {}
}
