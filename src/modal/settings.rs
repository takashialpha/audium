//! The settings dialog: the values being edited, and what each key does to
//! them.

use super::{ModalConfirm, ModalOutcome};
use crate::keys::KeyCode;
use crate::settings::ColorMode;
use crate::theme::{console_themes, themes};

// -- Settings modal state ---------------------------------------------------

/// Live state of the settings modal, mutated in place while it is open.
#[derive(Debug, Clone)]
pub struct SettingsState {
    pub cursor: usize,
    pub volume_pct: u32,
    pub seek_secs: u64,
    /// Whether the playback session is remembered across restarts.
    pub resume_playback: bool,
    pub preview_theme_idx: usize,
    pub transparent: bool,
    /// Index into the 16-color console themes, previewed independently of
    /// `preview_theme_idx` so neither choice clobbers the other.
    pub preview_console_idx: usize,
    /// Editable color-mode preference (Auto / Truecolor / 16-color).
    pub color_mode: ColorMode,
    /// What truecolor auto-detection found; drives the banner and whether the
    /// theme / transparency rows are interactive.
    pub detected_truecolor: bool,
}

/// The settings modal's values, applied together when it closes: one struct
/// so the apply path takes a single argument, not a long list.
#[derive(Debug)]
pub struct SettingsSave {
    pub volume_pct: u32,
    pub seek_secs: u64,
    pub resume_playback: bool,
    pub theme_name: String,
    pub console_theme_name: String,
    pub transparent: bool,
    pub color_mode: ColorMode,
}

// Settings rows, in display order.
pub const SET_VOLUME: usize = 0;
pub const SET_SEEK: usize = 1;
pub const SET_RESUME: usize = 2;
pub const SET_COLOR_MODE: usize = 3;
pub const SET_THEME: usize = 4;
pub const SET_TRANSPARENCY: usize = 5;
const SET_ROWS: usize = 6;

/// Which rows accept input. Every mode has themes, so only transparency is
/// locked without truecolor: the console themes already leave the background
/// at whatever the terminal's is.
const fn settings_enabled(color_mode: ColorMode, detected: bool) -> [bool; SET_ROWS] {
    let tc = color_mode.truecolor(detected);
    [true, true, true, true, true, tc]
}

pub fn handle_settings_key(code: KeyCode, s: &mut SettingsState) -> ModalOutcome {
    let enabled = settings_enabled(s.color_mode, s.detected_truecolor);
    let preview = |s: &SettingsState| {
        ModalOutcome::Confirm(ModalConfirm::PreviewTheme {
            theme_name: themes()[s.preview_theme_idx].name.to_string(),
            console_theme_name: console_themes()[s.preview_console_idx].name.to_string(),
            transparent: s.transparent,
            color_mode: s.color_mode,
        })
    };
    match code {
        KeyCode::Char('j') | KeyCode::Down => {
            let mut n = s.cursor;
            while n + 1 < SET_ROWS {
                n += 1;
                if enabled[n] {
                    s.cursor = n;
                    break;
                }
            }
            ModalOutcome::Consumed
        }
        KeyCode::Char('k') | KeyCode::Up => {
            let mut n = s.cursor;
            while n > 0 {
                n -= 1;
                if enabled[n] {
                    s.cursor = n;
                    break;
                }
            }
            ModalOutcome::Consumed
        }
        KeyCode::Char('g') | KeyCode::Home | KeyCode::PageUp => {
            s.cursor = 0; // first row is always enabled
            ModalOutcome::Consumed
        }
        KeyCode::Char('G') | KeyCode::End | KeyCode::PageDown => {
            s.cursor = enabled.iter().rposition(|&e| e).unwrap_or(0);
            ModalOutcome::Consumed
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l') => {
            let left = matches!(code, KeyCode::Left | KeyCode::Char('h'));
            match s.cursor {
                SET_VOLUME => {
                    if left {
                        s.volume_pct = s.volume_pct.saturating_sub(1);
                    } else {
                        s.volume_pct = (s.volume_pct + 1).min(100);
                    }
                    ModalOutcome::Consumed
                }
                SET_SEEK => {
                    if left {
                        s.seek_secs = s.seek_secs.saturating_sub(1).max(1);
                    } else {
                        s.seek_secs = (s.seek_secs + 1).min(120);
                    }
                    ModalOutcome::Consumed
                }
                SET_RESUME => {
                    // a behavior toggle with no visual effect, so no preview
                    s.resume_playback = !s.resume_playback;
                    ModalOutcome::Consumed
                }
                SET_COLOR_MODE => {
                    // two states, so both directions are the same toggle
                    s.color_mode = s.color_mode.toggle(s.detected_truecolor);
                    preview(s)
                }
                SET_THEME => {
                    // cycle whichever palette is on screen
                    let (idx, len) = if s.color_mode.truecolor(s.detected_truecolor) {
                        (&mut s.preview_theme_idx, themes().len())
                    } else {
                        (&mut s.preview_console_idx, console_themes().len())
                    };
                    *idx = if left {
                        idx.checked_sub(1).unwrap_or(len - 1)
                    } else {
                        (*idx + 1) % len
                    };
                    preview(s)
                }
                _ => {
                    s.transparent = !s.transparent;
                    preview(s)
                }
            }
        }
        // Enter, Esc and q all save and close
        KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => {
            ModalOutcome::Confirm(ModalConfirm::SaveSettings(SettingsSave {
                volume_pct: s.volume_pct,
                seek_secs: s.seek_secs,
                resume_playback: s.resume_playback,
                theme_name: themes()[s.preview_theme_idx].name.to_string(),
                console_theme_name: console_themes()[s.preview_console_idx].name.to_string(),
                transparent: s.transparent,
                color_mode: s.color_mode,
            }))
        }
        _ => ModalOutcome::Consumed,
    }
}
