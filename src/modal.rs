//! The dialogs: what each one holds, and what a key does to it.
//!
//! A key never reaches the app from here. It comes back as a [`ModalOutcome`]
//! for the app to act on. Drawing them is `ui::modal`'s business.

mod settings;
mod text;

pub use settings::{
    SET_COLOR_MODE, SET_RESUME, SET_SEEK, SET_THEME, SET_TRANSPARENCY, SET_VOLUME, SettingsSave,
    SettingsState,
};
pub use text::{TextArea, TextInput};

use crate::keys::KeyCode;
use crate::library::{PlaylistId, TrackId};
use crate::settings::ColorMode;
use settings::handle_settings_key;

// -- RemoveTarget -----------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub enum RemoveTarget {
    TrackFromQueue {
        queue_idx: usize,
    },
    TrackFromLibrary {
        track_id: TrackId,
    },
    TrackFromPlaylist {
        playlist_id: PlaylistId,
        track_id: TrackId,
    },
    Playlist {
        playlist_id: PlaylistId,
    },
    Queue,
}

// -- Modal variants ---------------------------------------------------------

#[derive(Debug, Clone)]
pub enum Modal {
    Notify {
        message: String,
    },
    ConfirmRemove {
        description: String,
        target: RemoveTarget,
    },
    EditPlaylist {
        id: PlaylistId,
        input: TextInput,
    },
    NewPlaylist {
        input: TextInput,
        /// If set, the track to drop into the playlist right after it's created.
        add_track: Option<TrackId>,
    },
    AddToPlaylist {
        track_id: TrackId,
        track_name: String,
        choices: Vec<(PlaylistId, String)>,
        cursor: usize,
    },
    Help {
        scroll: usize,
    },
    /// Confirms shuffling the active view into the queue; the app resolves
    /// which tracks that is when the confirmation comes back.
    ShuffleView {
        view_name: String,
    },
    /// Top-level menu: Settings / About / Quit.
    Menu {
        cursor: usize,
    },
    About,
    ConfirmQuit,
    Settings(SettingsState),
    /// In-app editor for track metadata.
    EditMetadata {
        track_id: TrackId,
        /// [0]=name [1]=artist [2]=album
        fields: [TextInput; META_FIELDS],
        active_field: usize,
        /// Restored if the name field is cleared, so closing always writes a
        /// valid name (the editor never traps you).
        original_name: String,
    },
    /// Multi-line editor for raw LRC (or plain) lyrics text.
    EditLyrics {
        track_id: TrackId,
        /// Shown in the title, so it is clear whose lyrics these are.
        track_name: String,
        textarea: TextArea,
    },
}

const MENU_ENTRIES: usize = 3;

// -- ModalOutcome -----------------------------------------------------------

/// What a key did to a dialog: nothing outside it, an answer, or closed it.
pub enum ModalOutcome {
    Consumed,
    Confirm(ModalConfirm),
    Dismissed,
}

#[derive(Debug)]
pub enum ModalConfirm {
    Remove(RemoveTarget),
    RenamePlaylist {
        id: PlaylistId,
        new_name: String,
    },
    NewPlaylist {
        name: String,
        add_track: Option<TrackId>,
    },
    AddToPlaylist {
        track_id: TrackId,
        playlist_id: PlaylistId,
    },
    SaveSettings(SettingsSave),
    /// Apply a theme live during settings preview without closing the modal.
    PreviewTheme {
        theme_name: String,
        console_theme_name: String,
        transparent: bool,
        color_mode: ColorMode,
    },
    ShuffleView,
    OpenSettings,
    OpenAbout,
    Quit,
    SaveMetadata {
        track_id: TrackId,
        name: String,
        artist: Option<String>,
        album: Option<String>,
    },
    SaveLyrics {
        track_id: TrackId,
        /// `None` means the user cleared the lyrics field entirely.
        lyrics: Option<String>,
    },
    /// Saves all metadata fields then immediately opens the lyrics editor.
    SaveMetadataAndEditLyrics {
        track_id: TrackId,
        name: String,
        artist: Option<String>,
        album: Option<String>,
    },
}

// -- Shared helpers ---------------------------------------------------------

fn nonempty_opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

// -- Text-input key helper --------------------------------------------------

enum TextInputResult {
    Consumed,
    Dismissed,
    Submitted(String),
}

fn handle_text_key(input: &mut TextInput, code: KeyCode) -> TextInputResult {
    match code {
        KeyCode::Enter => {
            let name = input.value.trim().to_string();
            if name.is_empty() {
                TextInputResult::Consumed
            } else {
                TextInputResult::Submitted(name)
            }
        }
        KeyCode::Esc => TextInputResult::Dismissed,
        KeyCode::Char(c) => {
            input.push(c);
            TextInputResult::Consumed
        }
        KeyCode::Backspace => {
            input.backspace();
            TextInputResult::Consumed
        }
        KeyCode::Left => {
            input.move_left();
            TextInputResult::Consumed
        }
        KeyCode::Right => {
            input.move_right();
            TextInputResult::Consumed
        }
        _ => TextInputResult::Consumed,
    }
}

/// Editable text fields in the metadata dialog.
pub const META_FIELDS: usize = 3;
/// Those fields plus the "Edit Lyrics ->" button, which is the last row.
const META_ROWS: usize = META_FIELDS + 1;

fn handle_edit_metadata_key(
    code: KeyCode,
    track_id: TrackId,
    fields: &mut [TextInput; META_FIELDS],
    active_field: &mut usize,
    original_name: &str,
) -> ModalOutcome {
    match code {
        // Esc/Enter close and write; a cleared name falls back to the
        // original, so the editor always commits and never traps
        KeyCode::Esc | KeyCode::Enter => {
            let typed = fields[0].value.trim();
            let name = if typed.is_empty() {
                original_name.to_string()
            } else {
                typed.to_string()
            };
            let artist = nonempty_opt(&fields[1].value);
            let album = nonempty_opt(&fields[2].value);
            if matches!(code, KeyCode::Enter) && *active_field == META_FIELDS {
                ModalOutcome::Confirm(ModalConfirm::SaveMetadataAndEditLyrics {
                    track_id,
                    name,
                    artist,
                    album,
                })
            } else {
                ModalOutcome::Confirm(ModalConfirm::SaveMetadata {
                    track_id,
                    name,
                    artist,
                    album,
                })
            }
        }
        KeyCode::Tab | KeyCode::Down => {
            *active_field = (*active_field + 1) % META_ROWS;
            ModalOutcome::Consumed
        }
        KeyCode::BackTab | KeyCode::Up => {
            *active_field = (*active_field + META_ROWS - 1) % META_ROWS;
            ModalOutcome::Consumed
        }
        // text-input keys apply to the fields, not the button row
        KeyCode::Char(c) if *active_field < META_FIELDS => {
            fields[*active_field].push(c);
            ModalOutcome::Consumed
        }
        KeyCode::Backspace if *active_field < META_FIELDS => {
            fields[*active_field].backspace();
            ModalOutcome::Consumed
        }
        KeyCode::Left if *active_field < META_FIELDS => {
            fields[*active_field].move_left();
            ModalOutcome::Consumed
        }
        KeyCode::Right if *active_field < META_FIELDS => {
            fields[*active_field].move_right();
            ModalOutcome::Consumed
        }
        _ => ModalOutcome::Consumed,
    }
}

fn handle_edit_lyrics_key(
    code: KeyCode,
    track_id: TrackId,
    textarea: &mut TextArea,
) -> ModalOutcome {
    match code {
        KeyCode::Esc => {
            let s = textarea.as_string();
            let lyrics = if s.trim().is_empty() { None } else { Some(s) };
            return ModalOutcome::Confirm(ModalConfirm::SaveLyrics { track_id, lyrics });
        }
        KeyCode::Enter => textarea.insert_newline(),
        KeyCode::Backspace => textarea.delete_char(),
        KeyCode::Delete => textarea.delete_next_char(),
        KeyCode::Up => textarea.move_up(),
        KeyCode::Down => textarea.move_down(),
        KeyCode::Left => textarea.move_left(),
        KeyCode::Right => textarea.move_right(),
        KeyCode::Home => textarea.move_line_start(),
        KeyCode::End => textarea.move_line_end(),
        KeyCode::PageUp => textarea.move_rows(crate::nav::PAGE, false),
        KeyCode::PageDown => textarea.move_rows(crate::nav::PAGE, true),
        KeyCode::Char(c) => textarea.insert_char(c),
        _ => {}
    }
    ModalOutcome::Consumed
}

fn handle_add_to_playlist_key(
    code: KeyCode,
    choices: &[(PlaylistId, String)],
    cursor: &mut usize,
    track_id: TrackId,
) -> ModalOutcome {
    if let Some(new) = crate::nav::list_move(code, *cursor, choices.len()) {
        *cursor = new;
        return ModalOutcome::Consumed;
    }
    match code {
        KeyCode::Enter => {
            if let Some((playlist_id, _)) = choices.get(*cursor) {
                ModalOutcome::Confirm(ModalConfirm::AddToPlaylist {
                    track_id,
                    playlist_id: *playlist_id,
                })
            } else {
                ModalOutcome::Dismissed
            }
        }
        KeyCode::Esc | KeyCode::Char('q') => ModalOutcome::Dismissed,
        _ => ModalOutcome::Consumed,
    }
}

/// Uniform yes/no decision shared by every confirmation dialog.
enum Confirm {
    Yes,
    No,
    Ignore,
}

const fn confirm_key(code: KeyCode) -> Confirm {
    match code {
        KeyCode::Char('y' | 'Y') | KeyCode::Enter => Confirm::Yes,
        KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => Confirm::No,
        _ => Confirm::Ignore,
    }
}

impl Modal {
    /// What `code` does to this dialog.
    pub fn handle_key(&mut self, code: KeyCode) -> ModalOutcome {
        match self {
            Self::Notify { .. } | Self::About => ModalOutcome::Dismissed,

            Self::Help { scroll } => handle_help_key(code, scroll),

            Self::ConfirmQuit => match confirm_key(code) {
                Confirm::Yes => ModalOutcome::Confirm(ModalConfirm::Quit),
                Confirm::No => ModalOutcome::Dismissed,
                Confirm::Ignore => ModalOutcome::Consumed,
            },

            Self::Menu { cursor } => {
                if let Some(new) = crate::nav::list_move(code, *cursor, MENU_ENTRIES) {
                    *cursor = new;
                    return ModalOutcome::Consumed;
                }
                match code {
                    KeyCode::Enter => match *cursor {
                        0 => ModalOutcome::Confirm(ModalConfirm::OpenSettings),
                        1 => ModalOutcome::Confirm(ModalConfirm::OpenAbout),
                        _ => ModalOutcome::Confirm(ModalConfirm::Quit),
                    },
                    KeyCode::Esc | KeyCode::Char('q') => ModalOutcome::Dismissed,
                    _ => ModalOutcome::Consumed,
                }
            }

            Self::ShuffleView { .. } => match confirm_key(code) {
                Confirm::Yes => ModalOutcome::Confirm(ModalConfirm::ShuffleView),
                Confirm::No => ModalOutcome::Dismissed,
                Confirm::Ignore => ModalOutcome::Consumed,
            },

            Self::Settings(state) => handle_settings_key(code, state),

            Self::ConfirmRemove { target, .. } => match confirm_key(code) {
                Confirm::Yes => ModalOutcome::Confirm(ModalConfirm::Remove(*target)),
                Confirm::No => ModalOutcome::Dismissed,
                Confirm::Ignore => ModalOutcome::Consumed,
            },

            // editing existing data, so Enter and Esc both write; a blank
            // name keeps the original
            Self::EditPlaylist { id, input } => match handle_text_key(input, code) {
                TextInputResult::Submitted(name) => {
                    ModalOutcome::Confirm(ModalConfirm::RenamePlaylist {
                        id: *id,
                        new_name: name,
                    })
                }
                TextInputResult::Dismissed => {
                    let name = input.value.trim();
                    if name.is_empty() {
                        ModalOutcome::Dismissed
                    } else {
                        ModalOutcome::Confirm(ModalConfirm::RenamePlaylist {
                            id: *id,
                            new_name: name.to_string(),
                        })
                    }
                }
                TextInputResult::Consumed => ModalOutcome::Consumed,
            },

            Self::NewPlaylist { input, add_track } => match handle_text_key(input, code) {
                TextInputResult::Submitted(name) => {
                    ModalOutcome::Confirm(ModalConfirm::NewPlaylist {
                        name,
                        add_track: *add_track,
                    })
                }
                TextInputResult::Dismissed => ModalOutcome::Dismissed,
                TextInputResult::Consumed => ModalOutcome::Consumed,
            },

            Self::AddToPlaylist {
                choices,
                cursor,
                track_id,
                ..
            } => handle_add_to_playlist_key(code, choices, cursor, *track_id),

            Self::EditMetadata {
                track_id,
                fields,
                active_field,
                original_name,
            } => handle_edit_metadata_key(code, *track_id, fields, active_field, original_name),

            Self::EditLyrics {
                track_id, textarea, ..
            } => handle_edit_lyrics_key(code, *track_id, textarea),
        }
    }
}

/// Rows a page key moves the help list.
const HELP_PAGE: usize = 10;

/// Scrolling keys move the list; anything else closes, so the dialog still
/// dismisses on a stray keypress.
const fn handle_help_key(code: KeyCode, scroll: &mut usize) -> ModalOutcome {
    let moved = match code {
        KeyCode::Char('j') | KeyCode::Down => scroll.saturating_add(1),
        KeyCode::Char('k') | KeyCode::Up => scroll.saturating_sub(1),
        KeyCode::PageDown => scroll.saturating_add(HELP_PAGE),
        KeyCode::PageUp => scroll.saturating_sub(HELP_PAGE),
        KeyCode::Char('g') | KeyCode::Home => 0,
        _ => return ModalOutcome::Dismissed,
    };
    *scroll = moved;
    ModalOutcome::Consumed
}
