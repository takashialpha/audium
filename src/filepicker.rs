//! Choosing a file to import: a directory browser that lists folders and the
//! audio files audium can decode, nothing else.
//!
//! The browser is the same everywhere. What differs is where it starts and what
//! is in a folder, and in a page it never opens at all: a page may not look at
//! anybody's folders, so there the browser's own dialog is asked for instead.

use std::path::{Path, PathBuf};

use crate::keys::KeyCode;

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(target_family = "wasm"))]
use native::{list, start};
#[cfg(target_family = "wasm")]
use web::{list, start};

/// What a key did to the dialog.
pub enum FilePickerOutcome {
    Continue,
    Selected(PathBuf),
    Dismissed,
}

/// One row of the dialog.
#[derive(Debug, Clone)]
pub struct DirEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// The dialog: the folder it shows, and the cursor in it.
pub struct FilePicker {
    pub current_dir: PathBuf,
    pub entries: Vec<DirEntry>,
    pub cursor: usize,
}

impl FilePicker {
    /// Opens in `last`, the folder of the last import, unless it has since
    /// gone away. `None` when the choosing is left to somebody else, whose
    /// answer arrives by itself.
    pub fn open(last: Option<&Path>) -> Option<Self> {
        let mut picker = Self {
            current_dir: start(last)?,
            entries: Vec::new(),
            cursor: 0,
        };
        picker.refresh();
        Some(picker)
    }

    fn refresh(&mut self) {
        self.entries.clear();
        self.cursor = 0;

        if let Some(parent) = self.current_dir.parent() {
            self.entries.push(DirEntry {
                name: "..".into(),
                path: parent.to_path_buf(),
                is_dir: true,
            });
        }

        let mut found = list(&self.current_dir);
        // folders first
        found.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
        self.entries.extend(found);
    }

    fn selected(&self) -> Option<&DirEntry> {
        self.entries.get(self.cursor)
    }

    fn enter_dir(&mut self) {
        let Some(entry) = self.selected() else {
            return;
        };
        if !entry.is_dir {
            return;
        }
        if entry.name == ".." {
            self.go_up();
        } else {
            self.current_dir = entry.path.clone();
            self.refresh();
        }
    }

    /// Moves to the parent directory with the cursor on the folder just left,
    /// so stepping back out of the wrong album does not lose your place.
    fn go_up(&mut self) {
        let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) else {
            return;
        };
        let left = std::mem::replace(&mut self.current_dir, parent);
        self.refresh();
        if let Some(pos) = self.entries.iter().position(|e| e.is_dir && e.path == left) {
            self.cursor = pos;
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) -> FilePickerOutcome {
        if let Some(new) = crate::nav::list_move(code, self.cursor, self.entries.len()) {
            self.cursor = new;
            return FilePickerOutcome::Continue;
        }
        match code {
            KeyCode::Enter => {
                if let Some(entry) = self.selected().cloned() {
                    if entry.is_dir {
                        self.enter_dir();
                        FilePickerOutcome::Continue
                    } else {
                        FilePickerOutcome::Selected(entry.path)
                    }
                } else {
                    FilePickerOutcome::Continue
                }
            }
            KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                self.go_up();
                FilePickerOutcome::Continue
            }
            KeyCode::Esc | KeyCode::Char('q') => FilePickerOutcome::Dismissed,
            _ => FilePickerOutcome::Continue,
        }
    }
}
