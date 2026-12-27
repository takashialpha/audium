//! Which part of the app a key goes to. Whatever is on top gets it first: the
//! import dialog, a dialog, the lyrics, the filter, and then the panels.

use super::{AppState, Focus};
use crate::{
    filepicker::FilePickerOutcome,
    keys::{KeyCode, KeyModifiers},
    lyrics,
    modal::{Modal, ModalConfirm, ModalOutcome},
    nav,
};

impl AppState {
    fn handle_key_inner(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if self.handle_quit_shortcut(code, modifiers) {
            return;
        }
        // Ctrl+C is the only chord audium binds, and every other handler
        // matches the key alone, so without this a chord would land on the
        // same arm as the bare key -- including on destructive actions.
        if modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
            return;
        }
        if self.handle_file_picker_key(code) {
            return;
        }
        if self.handle_modal_key(code) {
            return;
        }
        if self.handle_lyrics_overlay_key(code) {
            return;
        }
        if self.handle_filter_key(code) {
            return;
        }
        self.handle_global_key(code);
    }

    /// Like [`Self::handle_key_inner`], then surfaces any notice that was
    /// waiting for the dialog this key closed.
    pub fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.handle_key_inner(code, modifiers);
        self.show_pending_notice();
    }

    /// Ctrl-C: same as 'q' (ask to quit, confirm on a second press).
    fn handle_quit_shortcut(&mut self, code: KeyCode, modifiers: KeyModifiers) -> bool {
        if code != KeyCode::Char('c') || !modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        if matches!(self.modal, Some(Modal::ConfirmQuit)) {
            self.modal = None;
            self.apply_modal_confirm(ModalConfirm::Quit);
        } else {
            self.file_picker = None;
            self.modal = Some(Modal::ConfirmQuit);
        }
        true
    }

    /// File picker takes priority over everything else.
    fn handle_file_picker_key(&mut self, code: KeyCode) -> bool {
        let Some(picker) = &mut self.file_picker else {
            return false;
        };
        match picker.handle_key(code) {
            FilePickerOutcome::Continue => {}
            FilePickerOutcome::Dismissed => self.file_picker = None,
            FilePickerOutcome::Selected(path) => {
                self.file_picker = None;
                self.last_import_dir = path.parent().map(std::path::Path::to_path_buf);
                self.import_file(&path);
            }
        }
        true
    }

    /// Modal intercepts next.
    fn handle_modal_key(&mut self, code: KeyCode) -> bool {
        // Tab in the lyrics editor needs the playback clock, which only the
        // app has; anywhere else in that dialog it would do nothing
        if code == KeyCode::Tab && matches!(self.modal, Some(Modal::EditLyrics { .. })) {
            let clock = self.playback_clock();
            if let Some(Modal::EditLyrics {
                track_id, textarea, ..
            }) = &mut self.modal
                && let Some(clock) = clock.filter(|c| c.track_id == *track_id)
            {
                textarea.stamp_line(&lyrics::format_stamp(clock.elapsed));
            }
            return true;
        }
        let Some(modal) = &mut self.modal else {
            return false;
        };
        match modal.handle_key(code) {
            ModalOutcome::Consumed => {}
            ModalOutcome::Dismissed => self.modal = None,
            ModalOutcome::Confirm(c) => {
                if !matches!(c, ModalConfirm::PreviewTheme { .. }) {
                    self.modal = None;
                }
                self.apply_modal_confirm(c);
            }
        }
        true
    }

    /// Lyrics overlay intercepts when visible, no modal open.
    fn handle_lyrics_overlay_key(&mut self, code: KeyCode) -> bool {
        if !self.lyrics_overlay_visible() {
            return false;
        }
        if let Some(new) = nav::list_move(code, self.lyrics_scroll, self.lyrics_lines.len()) {
            self.lyrics_scroll = new;
            return true;
        }
        match code {
            KeyCode::Esc | KeyCode::Char('y') => {
                self.show_lyrics = false;
                true
            }
            // straight to the editor: through the metadata form it takes
            // four keys to reach lyrics you are already looking at
            KeyCode::Char('e') => {
                if let Some(id) = self.playback_clock().map(|c| c.track_id) {
                    self.action_edit_lyrics(id);
                }
                true
            }
            _ => false,
        }
    }

    /// Filter input (captures printable chars when active).
    fn handle_filter_key(&mut self, code: KeyCode) -> bool {
        if !self.filter_active {
            return false;
        }
        match code {
            KeyCode::Esc => {
                self.tracklist_filter.clear();
                self.filter_active = false;
                self.tracklist_cursor = 0;
                self.rebuild_filter_cache();
                true
            }
            KeyCode::Backspace => {
                self.tracklist_filter.pop();
                self.tracklist_cursor = 0;
                self.rebuild_filter_cache();
                true
            }
            KeyCode::Char(c) => {
                self.tracklist_filter.push(c);
                self.tracklist_cursor = 0;
                self.rebuild_filter_cache();
                true
            }
            // exits typing mode, then falls through to action_enter
            KeyCode::Enter => {
                self.filter_active = false;
                false
            }
            // navigation and playback shortcuts fall through
            _ => false,
        }
    }

    /// Global keybindings.
    fn handle_global_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('q') => self.modal = Some(Modal::ConfirmQuit),
            KeyCode::Char('?') => self.modal = Some(Modal::Help { scroll: 0 }),

            // Playback
            KeyCode::Char(' ') => self.action_toggle_play(),
            KeyCode::Char('n') => self.play_next(),
            KeyCode::Char('N') => self.play_prev(),
            KeyCode::Left => self.action_seek(-self.settings.seek_step_secs.cast_signed()),
            KeyCode::Right => self.action_seek(self.settings.seek_step_secs.cast_signed()),
            KeyCode::Char('+' | '=') => self.player.volume_up(),
            KeyCode::Char('-') => self.player.volume_down(),

            // Navigation
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = if code == KeyCode::BackTab {
                    self.focus.cycle_back()
                } else {
                    self.focus.cycle()
                };
                self.filter_active = false;
                self.tracklist_filter.clear();
                self.tracklist_cursor = 0;
                self.rebuild_filter_cache();
                // landing on a sidebar frame points the tracklist at it
                self.sync_active_view();
            }
            KeyCode::Char('j' | 'k' | 'g' | 'G')
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::PageUp
            | KeyCode::PageDown => {
                self.move_cursor(code);
            }

            // Context actions
            KeyCode::Enter => self.action_enter(),
            KeyCode::Char('J') => self.action_move_selection(true),
            KeyCode::Char('K') => self.action_move_selection(false),
            KeyCode::Char('a') => self.action_add_to_queue(),
            KeyCode::Char('p') => self.action_add_to_playlist(),
            KeyCode::Char('d') => self.action_remove(),
            KeyCode::Char('D') => self.action_clear_queue(),
            KeyCode::Char('c') => self.action_new_playlist(),
            KeyCode::Char('f') => self.action_open_filepicker(),
            KeyCode::Char('m') => self.action_open_menu(),
            KeyCode::Char('l') => self.loop_mode = self.loop_mode.cycle(),
            KeyCode::Char('z') => self.action_shuffle_playlist(),
            KeyCode::Char('[') => self.action_speed_down(),
            KeyCode::Char(']') => self.action_speed_up(),
            KeyCode::Char('e') => self.action_edit(),
            KeyCode::Char('y') => self.action_toggle_lyrics(),
            KeyCode::Char('/') if self.focus == Focus::TrackList => {
                self.filter_active = true;
            }

            _ => {}
        }
    }

    /// Moves the focused panel's cursor per the shared list keymap.
    /// Returns `true` if `code` was a navigation key.
    fn move_cursor(&mut self, code: KeyCode) -> bool {
        let (cursor, len) = match self.focus {
            // a single row: nothing to move between
            Focus::Library => (0, 1),
            Focus::Playlists => (self.playlist_cursor, self.library.playlists.len()),
            Focus::TrackList => (self.tracklist_cursor, self.active_tracks().len()),
            Focus::Queue => (self.queue_cursor, self.queue.len()),
        };
        let Some(new) = nav::list_move(code, cursor, len) else {
            return false;
        };
        match self.focus {
            Focus::Library => {}
            Focus::Playlists => {
                self.playlist_cursor = new;
                self.sync_active_view();
            }
            Focus::TrackList => self.tracklist_cursor = new,
            Focus::Queue => self.queue_cursor = new,
        }
        true
    }
}
