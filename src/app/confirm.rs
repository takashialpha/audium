//! Carrying out what a dialog came back with.

use anyhow::Result;
use rand::seq::SliceRandom;

use super::{AppState, SidebarItem};
use crate::{
    library::{Track, TrackId},
    modal::{ModalConfirm, RemoveTarget, SettingsSave},
    numeric,
    state::PlaybackState,
    theme::{detect_truecolor, resolve_theme},
};

impl AppState {
    fn sync_queue_metadata(
        &mut self,
        track_id: TrackId,
        name: &str,
        artist: Option<&String>,
        album: Option<&String>,
    ) {
        for t in &mut self.queue {
            if t.id == track_id {
                t.name = name.to_string();
                t.artist = artist.cloned();
                t.album = album.cloned();
            }
        }
    }

    fn apply_remove(&mut self, target: RemoveTarget) {
        match target {
            RemoveTarget::TrackFromQueue { queue_idx } => {
                if queue_idx < self.queue.len() {
                    self.queue.remove(queue_idx);
                    if let Some(np) = self.now_playing {
                        if queue_idx < np {
                            self.now_playing = Some(np - 1);
                        } else if queue_idx == np {
                            self.halt_playback();
                        }
                    }

                    self.queue_cursor = self.queue_cursor.min(self.queue.len().saturating_sub(1));
                }
            }

            RemoveTarget::TrackFromLibrary { track_id } => {
                let _ = self.library.remove_track(track_id);

                let playing_removed = self
                    .now_playing
                    .and_then(|np| self.queue.get(np))
                    .is_some_and(|t| t.id == track_id);
                let removed_before_np = self.now_playing.map_or(0, |np| {
                    self.queue[..np].iter().filter(|t| t.id == track_id).count()
                });

                self.queue.retain(|t| t.id != track_id);

                if playing_removed {
                    self.halt_playback();
                } else if removed_before_np > 0
                    && let Some(np) = self.now_playing.as_mut()
                {
                    *np -= removed_before_np;
                }

                self.queue_cursor = self.queue_cursor.min(self.queue.len().saturating_sub(1));
                self.rebuild_filter_cache();
                self.tracklist_cursor = self
                    .tracklist_cursor
                    .min(self.active_tracks().len().saturating_sub(1));
            }

            RemoveTarget::TrackFromPlaylist {
                playlist_id,
                track_id,
            } => {
                let _ = self.library.playlist_remove_track(playlist_id, track_id);
                self.rebuild_filter_cache();
                self.tracklist_cursor = self
                    .tracklist_cursor
                    .min(self.active_tracks().len().saturating_sub(1));
            }

            RemoveTarget::Playlist { playlist_id } => {
                let _ = self.library.delete_playlist(playlist_id);
                self.playlist_cursor = self
                    .playlist_cursor
                    .min(self.library.playlists.len().saturating_sub(1));
                // with no playlist left the sync below has nothing to point
                // at, and the tracklist would keep listing the deleted one
                if self.active_view == SidebarItem::Playlist(playlist_id) {
                    self.active_view = SidebarItem::Library;
                    self.tracklist_cursor = 0;
                    self.rebuild_filter_cache();
                }
                self.sync_active_view();
            }

            RemoveTarget::Queue => {
                self.queue.clear();
                self.queue_cursor = 0;
                self.halt_playback();
            }
        }
    }

    /// Tells the user when an edit reached the library but not the file.
    ///
    /// The edit is not lost, being in `audium.json` and on screen, but the
    /// file is the record, so a rescan would revert it. Better to say so now
    /// than let the value quietly change back later.
    fn report_tag_failure(&mut self, result: &Result<()>) {
        if let Err(e) = result {
            self.notify(format!(
                "Saved in audium, but could not write the file's tags: {e}"
            ));
        }
    }

    fn save_metadata(
        &mut self,
        track_id: TrackId,
        name: &str,
        artist: Option<&String>,
        album: Option<&String>,
    ) {
        let written = self.library.update_track_metadata(
            track_id,
            name.to_string(),
            artist.cloned(),
            album.cloned(),
        );
        self.report_tag_failure(&written);
        self.sync_queue_metadata(track_id, name, artist, album);
        self.rebuild_filter_cache();
    }

    pub(super) fn apply_modal_confirm(&mut self, confirm: ModalConfirm) {
        match confirm {
            ModalConfirm::Remove(target) => self.apply_remove(target),

            ModalConfirm::RenamePlaylist { id, new_name } => {
                let _ = self.library.rename_playlist(id, new_name);
            }

            ModalConfirm::NewPlaylist { name, add_track } => {
                if let Ok(playlist_id) = self.library.create_playlist(name)
                    && let Some(track_id) = add_track
                {
                    let _ = self.library.playlist_add_track(playlist_id, track_id);
                    self.rebuild_filter_cache();
                }
            }

            ModalConfirm::AddToPlaylist {
                track_id,
                playlist_id,
            } => {
                let _ = self.library.playlist_add_track(playlist_id, track_id);
                self.rebuild_filter_cache();
            }

            ModalConfirm::OpenSettings => {
                self.open_settings();
            }

            ModalConfirm::OpenAbout => {
                self.open_about();
            }

            ModalConfirm::Quit => {
                self.should_quit = true;
            }

            ModalConfirm::SaveSettings(save) => self.apply_save_settings(&save),

            ModalConfirm::PreviewTheme {
                theme_name,
                console_theme_name,
                transparent,
                color_mode,
            } => {
                let truecolor = color_mode.truecolor(detect_truecolor());
                self.theme =
                    resolve_theme(&theme_name, &console_theme_name, transparent, truecolor);
            }

            ModalConfirm::ShuffleView => {
                self.apply_shuffle_view();
            }

            ModalConfirm::SaveMetadata {
                track_id,
                name,
                artist,
                album,
            } => {
                self.save_metadata(track_id, &name, artist.as_ref(), album.as_ref());
            }

            ModalConfirm::SaveLyrics { track_id, lyrics } => {
                let written = self.library.set_track_lyrics(track_id, lyrics);
                self.report_tag_failure(&written);
                if self.show_lyrics {
                    self.refresh_lyrics_cache();
                }
            }

            ModalConfirm::SaveMetadataAndEditLyrics {
                track_id,
                name,
                artist,
                album,
            } => {
                // editor first, so a tag-write failure queues behind it
                // instead of being drawn over and never seen
                self.action_edit_lyrics(track_id);
                self.save_metadata(track_id, &name, artist.as_ref(), album.as_ref());
            }
        }
    }

    fn apply_save_settings(&mut self, save: &SettingsSave) {
        self.settings
            .set_default_volume(numeric::whole_percent_to_ratio(save.volume_pct));
        self.settings.set_seek_step_secs(save.seek_secs);
        // forget the session at once, rather than leave a stale file behind
        if !save.resume_playback && self.settings.resume_playback {
            PlaybackState::discard();
        }
        self.settings.resume_playback = save.resume_playback;
        self.settings.set_theme(&save.theme_name);
        self.settings.set_console_theme(&save.console_theme_name);
        self.settings.transparent = save.transparent;
        self.settings.color_mode = save.color_mode;
        // applied live, console fallback included
        self.theme = resolve_theme(
            &save.theme_name,
            &save.console_theme_name,
            save.transparent,
            save.color_mode.truecolor(detect_truecolor()),
        );
        let _ = self.settings.save();
    }

    fn apply_shuffle_view(&mut self) {
        // resolve, shuffle in place, replace the queue, start playing
        let mut tracks: Vec<Track> = self.view_tracks().into_iter().cloned().collect();

        if tracks.is_empty() {
            return;
        }

        tracks.shuffle(&mut rand::rng());

        self.halt_playback();
        self.queue = tracks;
        self.queue_cursor = 0;
        self.play_queue_index(0);
    }
}
