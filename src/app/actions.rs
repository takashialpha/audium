//! What the panels' keys do. Anything that destroys or needs typing opens a
//! dialog, and `confirm` carries out its answer.

use super::{AppState, Focus, SidebarItem};
use crate::{
    filepicker::FilePicker,
    library::{Track, TrackId},
    modal::{Modal, RemoveTarget, SettingsState, TextArea, TextInput},
    numeric,
    theme::{console_themes, detect_truecolor, themes},
};

impl AppState {
    /// Enter on tracklist  ->  play immediately (inserts after current).
    /// Enter on queue      ->  play that queue entry immediately.
    pub(super) fn action_enter(&mut self) {
        match self.focus {
            Focus::Library | Focus::Playlists => {
                self.sync_active_view();
                self.focus = Focus::TrackList;
            }
            Focus::TrackList => {
                if let Some(track) = self.selected_track() {
                    let insert_at = self.now_playing.map_or(0, |i| i + 1);
                    self.queue.insert(insert_at, track);
                    self.play_queue_index(insert_at);
                }
            }
            Focus::Queue => {
                let idx = self.queue_cursor;
                self.play_queue_index(idx);
            }
        }
    }

    /// Appends to the queue, scoped to the focused panel: a whole playlist from
    /// the sidebar, the cursor's track from the tracklist. Queue entries are
    /// already queued, so there is nothing to add.
    pub(super) fn action_add_to_queue(&mut self) {
        match self.focus {
            Focus::Library => {
                let tracks = self.library.tracks.clone();
                self.queue.extend(tracks);
            }
            Focus::Playlists => {
                let Some(id) = self.cursor_playlist_id() else {
                    return;
                };
                let tracks: Vec<Track> = self
                    .library
                    .playlist_tracks(id)
                    .into_iter()
                    .cloned()
                    .collect();
                self.queue.extend(tracks);
            }
            Focus::TrackList => {
                if let Some(track) = self.selected_track() {
                    self.queue.push(track);
                }
            }
            Focus::Queue => {}
        }
    }

    /// `J` / `K`: moves the selected track one place through a playlist or the
    /// queue, carrying the cursor with it.
    ///
    /// A filtered tracklist has no unambiguous order: the row above on screen
    /// may be many places away in the real list, so a swap would fling the
    /// track out of sight. Filtered views are left alone.
    pub(super) fn action_move_selection(&mut self, down: bool) {
        match self.focus {
            Focus::TrackList => self.move_in_tracklist(down),
            Focus::Playlists => {
                if let Some(new) = self.library.move_playlist(self.playlist_cursor, down) {
                    self.playlist_cursor = new;
                    self.sync_active_view();
                }
            }
            Focus::Queue => self.move_in_queue(down),
            // a single row; nothing to reorder
            Focus::Library => {}
        }
    }

    /// Reorders the focused track list: a playlist's contents, or the whole
    /// library. Filtered views are skipped, see [`Self::action_move_selection`].
    fn move_in_tracklist(&mut self, down: bool) {
        if !self.tracklist_filter.is_empty() {
            return;
        }
        let moved = match self.active_view {
            SidebarItem::Library => self.library.move_track(self.tracklist_cursor, down),
            SidebarItem::Playlist(id) => {
                self.library
                    .playlist_move_track(id, self.tracklist_cursor, down)
            }
        };
        if let Some(new) = moved {
            self.tracklist_cursor = new;
            self.rebuild_filter_cache();
        }
    }

    /// Reorders the queue, keeping `now_playing` pointed at the same track:
    /// it is an index, so any swap that touches it has to move with it or the
    /// bar would start describing a different song.
    fn move_in_queue(&mut self, down: bool) {
        let from = self.queue_cursor;
        let Some(to) = (if down {
            from.checked_add(1).filter(|&i| i < self.queue.len())
        } else {
            from.checked_sub(1)
        }) else {
            return;
        };

        self.queue.swap(from, to);
        self.queue_cursor = to;
        if let Some(np) = self.now_playing {
            if np == from {
                self.now_playing = Some(to);
            } else if np == to {
                self.now_playing = Some(from);
            }
        }
    }

    pub(super) fn action_add_to_playlist(&mut self) {
        if let Some(track) = self.focused_track() {
            let choices: Vec<(u64, String)> = self
                .library
                .playlists
                .iter()
                .map(|p| (p.id, p.name.clone()))
                .collect();

            // no playlists yet: skip the empty picker, create one, drop the
            // track into it
            self.modal = Some(if choices.is_empty() {
                Modal::NewPlaylist {
                    input: TextInput::default(),
                    add_track: Some(track.id),
                }
            } else {
                Modal::AddToPlaylist {
                    track_id: track.id,
                    track_name: track.name,
                    choices,
                    cursor: 0,
                }
            });
        }
    }

    pub(super) fn action_remove(&mut self) {
        match self.focus {
            // only playlists are deletable
            Focus::Library => {}
            Focus::Playlists => {
                if let Some(pl) = self.library.playlists.get(self.playlist_cursor) {
                    self.modal = Some(Modal::ConfirmRemove {
                        description: format!("Delete playlist \"{}\"?", pl.name),
                        target: RemoveTarget::Playlist { playlist_id: pl.id },
                    });
                }
            }
            Focus::TrackList => {
                if let Some(track) = self.selected_track() {
                    // inside a playlist `d` scopes to that playlist
                    let (description, target) = match self.active_playlist_id() {
                        None => (
                            // deletes audium's copy: it has to stick, or the
                            // file re-imports on the next launch
                            format!("Delete \"{}\" from the library?", track.name),
                            RemoveTarget::TrackFromLibrary { track_id: track.id },
                        ),
                        Some(playlist_id) => {
                            let name = self
                                .library
                                .playlist(playlist_id)
                                .map_or_else(String::new, |pl| pl.name.clone());
                            (
                                format!("Remove \"{}\" from \"{name}\"?", track.name),
                                RemoveTarget::TrackFromPlaylist {
                                    playlist_id,
                                    track_id: track.id,
                                },
                            )
                        }
                    };
                    self.modal = Some(Modal::ConfirmRemove {
                        description,
                        target,
                    });
                }
            }
            Focus::Queue => {
                if self.queue_cursor < self.queue.len() {
                    self.modal = Some(Modal::ConfirmRemove {
                        description: "Remove this track from the queue?".into(),
                        target: RemoveTarget::TrackFromQueue {
                            queue_idx: self.queue_cursor,
                        },
                    });
                }
            }
        }
    }

    pub(super) fn action_clear_queue(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        self.modal = Some(Modal::ConfirmRemove {
            description: "Clear the entire queue?".into(),
            target: RemoveTarget::Queue,
        });
    }

    pub(super) fn action_new_playlist(&mut self) {
        self.modal = Some(Modal::NewPlaylist {
            input: TextInput::default(),
            add_track: None,
        });
    }

    pub(super) fn action_open_filepicker(&mut self) {
        self.file_picker = FilePicker::open(self.last_import_dir.as_deref());
    }

    pub(super) fn action_open_menu(&mut self) {
        self.modal = Some(Modal::Menu { cursor: 0 });
    }

    pub(super) fn open_settings(&mut self) {
        let vol_pct = numeric::ratio_to_whole_percent(self.settings.default_volume);
        let preview_theme_idx = themes()
            .iter()
            .position(|t| t.name == self.settings.theme_name.as_str())
            .unwrap_or(0);
        let preview_console_idx = console_themes()
            .iter()
            .position(|t| t.name == self.settings.console_theme_name.as_str())
            .unwrap_or(0);
        self.modal = Some(Modal::Settings(SettingsState {
            cursor: 0,
            volume_pct: vol_pct,
            seek_secs: self.settings.seek_step_secs,
            resume_playback: self.settings.resume_playback,
            preview_theme_idx,
            preview_console_idx,
            transparent: self.settings.transparent,
            color_mode: self.settings.color_mode,
            detected_truecolor: detect_truecolor(),
        }));
    }

    pub(super) fn open_about(&mut self) {
        self.modal = Some(Modal::About);
    }

    /// `z`: prompt to shuffle the active view -- a playlist or the whole
    /// library -- into the queue.
    pub(super) fn action_shuffle_playlist(&mut self) {
        if self.view_tracks().is_empty() {
            return;
        }
        self.modal = Some(Modal::ShuffleView {
            view_name: self.active_view_name().to_string(),
        });
    }

    /// The one editor key: opens whatever the focused panel has selected.
    /// A playlist's only editable attribute is its name, so the sidebar gets a
    /// single-field dialog; tracks get the full metadata form.
    pub(super) fn action_edit(&mut self) {
        if self.focus.is_sidebar() {
            self.action_edit_playlist();
            return;
        }
        self.action_edit_metadata();
    }

    /// The library has no editable attributes, so `e` only opens on a playlist.
    fn action_edit_playlist(&mut self) {
        if self.focus == Focus::Playlists
            && let Some(pl) = self.library.playlists.get(self.playlist_cursor)
        {
            self.modal = Some(Modal::EditPlaylist {
                id: pl.id,
                input: TextInput::with_value(&pl.name),
            });
        }
    }

    fn action_edit_metadata(&mut self) {
        if let Some(t) = self.focused_track() {
            self.modal = Some(Modal::EditMetadata {
                track_id: t.id,
                fields: [
                    TextInput::with_value(&t.name),
                    TextInput::with_value(t.artist.as_deref().unwrap_or("")),
                    TextInput::with_value(t.album.as_deref().unwrap_or("")),
                ],
                active_field: 0,
                original_name: t.name,
            });
        }
    }

    pub(super) fn action_edit_lyrics(&mut self, track_id: TrackId) {
        let Some(track) = self.library.track(track_id) else {
            return;
        };
        let raw = track.lyrics.as_deref().unwrap_or("");
        self.modal = Some(Modal::EditLyrics {
            track_id,
            track_name: track.display(),
            textarea: TextArea::from_text(raw),
        });
    }

    pub(super) fn action_toggle_lyrics(&mut self) {
        if let Some(np) = self.now_playing.and_then(|i| self.queue.get(i)) {
            let has_lyrics = self
                .library
                .track(np.id)
                .and_then(|t| t.lyrics.as_ref())
                .is_some();
            if has_lyrics {
                self.show_lyrics = !self.show_lyrics;
                if self.show_lyrics {
                    self.lyrics_scroll = 0;
                    self.refresh_lyrics_cache();
                }
            } else {
                self.show_lyrics = false;
                self.notify("No lyrics for this track. Press e to edit metadata and add them.");
            }
        } else {
            self.show_lyrics = false;
            self.notify("Nothing is playing.");
        }
    }
}
