//! The app's state: what is playing, what has focus, and what is on screen.
//! Rendering reads this; it never mutates it.
//!
//! What changes it is a module each: `input` decides what a key means,
//! `actions` does it, `confirm` does what a dialog was asked to, and `playback`
//! is the music.

mod actions;
mod confirm;
mod input;
mod playback;

pub use playback::PlaybackClock;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::{
    filepicker::FilePicker,
    library::{Library, PlaylistId, Track, TrackId},
    lyrics,
    modal::Modal,
    player::{PlayerEvent, PlayerHandle},
    settings::Settings,
    state::LoopMode,
    theme::{Theme, detect_truecolor, resolve_theme},
};

// -- Focus ------------------------------------------------------------------

/// Which panel owns keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Library,
    Playlists,
    TrackList,
    Queue,
}

impl Focus {
    /// Tab order, one stop per drawn frame.
    pub const fn cycle(self) -> Self {
        match self {
            Self::Library => Self::Playlists,
            Self::Playlists => Self::TrackList,
            Self::TrackList => Self::Queue,
            Self::Queue => Self::Library,
        }
    }

    /// Shift+Tab: the same ring walked backwards.
    pub const fn cycle_back(self) -> Self {
        match self {
            Self::Library => Self::Queue,
            Self::Playlists => Self::Library,
            Self::TrackList => Self::Playlists,
            Self::Queue => Self::TrackList,
        }
    }

    /// Whether this panel selects what the tracklist shows.
    pub const fn is_sidebar(self) -> bool {
        matches!(self, Self::Library | Self::Playlists)
    }
}

// -- AppState ---------------------------------------------------------------

/// What the sidebar cursor can point at. The library is not a playlist, so it
/// gets its own variant instead of a reserved playlist id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarItem {
    Library,
    Playlist(PlaylistId),
}

/// Everything audium knows while it runs.
pub struct AppState {
    pub library: Library,
    pub player: PlayerHandle,

    // -- UI --------------------------------------------------------------
    pub focus: Focus,

    /// What the tracklist panel is showing.
    pub active_view: SidebarItem,

    /// Cursor inside the playlists frame; indexes `library.playlists`.
    pub playlist_cursor: usize,
    /// Cursor inside the tracklist (tracks of `active_view`).
    pub tracklist_cursor: usize,
    /// Cursor inside the queue panel.
    pub queue_cursor: usize,

    // -- Playback queue --------------------------------------------------
    /// Ephemeral ordered list of tracks waiting to be played.
    pub queue: Vec<Track>,
    /// Index of the currently playing track inside `queue`, if any.
    pub now_playing: Option<usize>,

    // -- Progress tracking -----------------------------------------------
    pub track_start: Option<Instant>,
    pub seek_offset: Duration,
    pub track_duration: Option<Duration>,

    // -- Overlay state ---------------------------------------------------
    pub modal: Option<Modal>,
    pub file_picker: Option<FilePicker>,
    pub loop_mode: LoopMode,
    pub theme: Theme,
    pub settings: Settings,
    pub should_quit: bool,

    // -- Tracklist filter -------------------------------------------------
    /// Current filter string applied to the active playlist's track list.
    pub tracklist_filter: String,
    /// Whether the filter bar is receiving keyboard input.
    pub filter_active: bool,

    // -- Lyrics overlay ---------------------------------------------------
    /// Whether the lyrics overlay is visible.
    pub show_lyrics: bool,
    /// Manual scroll offset for plain-text (unsynced) lyrics.
    pub lyrics_scroll: usize,
    /// Pre-parsed lyrics for the current track, updated on open/track-change/save.
    pub lyrics_lines: Vec<lyrics::LyricLine>,
    /// Cached track IDs for the active playlist + filter, rebuilt on every mutation.
    filtered_ids: Vec<TrackId>,
    /// Notices waiting for the open dialog to close. Some arrive on their own
    /// (a track that will not decode), and replacing whatever is on screen
    /// would throw away an editor's unsaved text.
    pending_notices: VecDeque<String>,
    /// Where the last import was picked from, so the next one reopens there:
    /// an album is imported a file at a time. Session-only on purpose.
    last_import_dir: Option<std::path::PathBuf>,
}

impl AppState {
    pub fn new(library: Library, player: PlayerHandle, settings: Settings) -> Self {
        let theme = resolve_theme(
            &settings.theme_name,
            &settings.console_theme_name,
            settings.transparent,
            settings.color_mode.truecolor(detect_truecolor()),
        );
        let mut s = Self {
            library,
            player,
            focus: Focus::Library,
            active_view: SidebarItem::Library,
            playlist_cursor: 0,
            tracklist_cursor: 0,
            queue_cursor: 0,
            queue: Vec::new(),
            now_playing: None,
            track_start: None,
            seek_offset: Duration::ZERO,
            track_duration: None,
            modal: None,
            file_picker: None,
            loop_mode: LoopMode::Off,
            theme,
            settings,
            should_quit: false,
            tracklist_filter: String::new(),
            filter_active: false,
            show_lyrics: false,
            lyrics_scroll: 0,
            lyrics_lines: Vec::new(),
            filtered_ids: Vec::new(),
            pending_notices: VecDeque::new(),
            last_import_dir: None,
        };
        s.rebuild_filter_cache();
        s
    }

    // -- Sidebar / active view helpers ------------------------------------

    /// The playlist under the playlists-frame cursor.
    fn cursor_playlist_id(&self) -> Option<PlaylistId> {
        self.library
            .playlists
            .get(self.playlist_cursor)
            .map(|pl| pl.id)
    }

    /// The playlist the tracklist is showing, or `None` when it shows the
    /// whole library.
    pub const fn active_playlist_id(&self) -> Option<PlaylistId> {
        match self.active_view {
            SidebarItem::Library => None,
            SidebarItem::Playlist(id) => Some(id),
        }
    }

    /// Name for the tracklist panel. The library view says "All tracks"
    /// rather than "Library", already the sidebar frame's title.
    pub fn active_view_name(&self) -> &str {
        match self.active_view {
            SidebarItem::Library => "All tracks",
            SidebarItem::Playlist(id) => self
                .library
                .playlist(id)
                .map_or("Tracks", |pl| pl.name.as_str()),
        }
    }

    /// Tracks backing the active view, in display order.
    fn view_tracks(&self) -> Vec<&Track> {
        match self.active_view {
            SidebarItem::Library => self.library.tracks.iter().collect(),
            SidebarItem::Playlist(id) => self.library.playlist_tracks(id),
        }
    }

    /// Rebuilds the filtered track ID cache. Call after any change to the
    /// active view, filter string, or library track list.
    pub fn rebuild_filter_cache(&mut self) {
        let all = self.view_tracks();
        if self.tracklist_filter.is_empty() {
            self.filtered_ids = all.iter().map(|t| t.id).collect();
            return;
        }
        let q = self.tracklist_filter.to_lowercase();
        self.filtered_ids = all
            .iter()
            .filter(|t| {
                t.name.to_lowercase().contains(&q)
                    || t.artist
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(&q))
                    || t.album
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(&q))
            })
            .map(|t| t.id)
            .collect();
    }

    /// Returns the filtered tracks for the active playlist from the cached ID list.
    pub fn active_tracks(&self) -> Vec<&Track> {
        self.filtered_ids
            .iter()
            .filter_map(|&id| self.library.track(id))
            .collect()
    }

    fn selected_track(&self) -> Option<Track> {
        self.active_tracks()
            .get(self.tracklist_cursor)
            .map(|t| (*t).clone())
    }

    // -- Tick -------------------------------------------------------------

    /// Processes player events and auto-advances on natural track end.
    /// Returns whether anything changed, so the caller can skip a redraw.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        for event in self.player.drain_events() {
            changed = true;
            match event {
                // a stale one ended a track already replaced: advancing on it
                // would skip the track the user just picked
                PlayerEvent::TrackFinished(g) => {
                    if self.player.is_current(g) {
                        self.play_next();
                    }
                }
                PlayerEvent::Error(g, msg) => {
                    // nothing is coming out, so stop claiming otherwise: left
                    // alone the clock would run on over silence and the queue
                    // would never advance
                    if self.player.is_current(g) {
                        self.halt_playback();
                    }
                    self.notify(msg);
                }
            }
        }
        changed | self.show_pending_notice()
    }

    /// Shows `message` now, or once the dialog on screen is dismissed.
    pub fn notify(&mut self, message: impl Into<String>) {
        self.pending_notices.push_back(message.into());
        self.show_pending_notice();
    }

    /// Opens the oldest waiting notice if nothing else is on screen. Returns
    /// whether it did, so the caller knows to redraw.
    fn show_pending_notice(&mut self) -> bool {
        if self.modal.is_some() || self.file_picker.is_some() {
            return false;
        }
        let Some(message) = self.pending_notices.pop_front() else {
            return false;
        };
        self.modal = Some(Modal::Notify { message });
        true
    }

    /// Whether the lyrics overlay is actually drawn. `show_lyrics` is only
    /// the wish: it outlives a track change, so the overlay comes back on the
    /// next track that has lyrics, but while there is nothing to show it must
    /// not keep swallowing the list keys.
    pub const fn lyrics_overlay_visible(&self) -> bool {
        self.show_lyrics
            && self.now_playing.is_some()
            && !self.lyrics_lines.is_empty()
            && self.modal.is_none()
            && self.file_picker.is_none()
    }

    /// Points the tracklist at whichever sidebar frame has focus.
    /// A no-op from the tracklist or queue, which do not choose the view.
    fn sync_active_view(&mut self) {
        let item = match self.focus {
            Focus::Library => SidebarItem::Library,
            Focus::Playlists => match self.cursor_playlist_id() {
                Some(id) => SidebarItem::Playlist(id),
                None => return,
            },
            Focus::TrackList | Focus::Queue => return,
        };

        self.active_view = item;
        self.clear_filter();
    }

    /// Drops the filter and shows the active view whole, from the top.
    fn clear_filter(&mut self) {
        self.tracklist_filter.clear();
        self.filter_active = false;
        self.tracklist_cursor = 0;
        self.rebuild_filter_cache();
    }

    /// The track under the cursor in the focused panel. The sidebar selects
    /// playlists, not tracks, so it has none.
    fn focused_track(&self) -> Option<Track> {
        match self.focus {
            Focus::TrackList => self.selected_track(),
            Focus::Queue => self.queue.get(self.queue_cursor).cloned(),
            Focus::Library | Focus::Playlists => None,
        }
    }

    fn refresh_lyrics_cache(&mut self) {
        self.lyrics_lines = self
            .now_playing
            .and_then(|i| self.queue.get(i))
            .and_then(|t| self.library.track(t.id))
            .and_then(|t| t.lyrics.as_ref())
            .map_or_default(|raw| lyrics::parse_lrc(raw));
    }

    // -- File import -------------------------------------------------------

    pub fn import_file(&mut self, path: &std::path::Path) {
        match self.library.add_file(path) {
            Ok((track, is_new)) => {
                self.rebuild_filter_cache();
                self.notify(if is_new {
                    format!("\"{}\" added to library.", track.name)
                } else {
                    format!("\"{}\" is already in the library.", track.name)
                });
            }
            Err(e) => {
                self.notify(format!("Error importing file: {e}"));
            }
        }
    }
}
