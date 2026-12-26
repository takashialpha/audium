//! Application state and the event loop: what is playing, what has focus,
//! and how each key changes them. Rendering reads this; it never mutates it.

use anyhow::Result;
use rand::seq::SliceRandom;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::{
    cli::Cli,
    filepicker::{FilePicker, FilePickerOutcome},
    library::{Library, PlaylistId, Track, TrackId},
    lyrics,
    modal::{
        Modal, ModalConfirm, ModalOutcome, PlaybackClock, RemoveTarget, SettingsSave,
        SettingsState, TextInput, make_lyrics_textarea,
    },
    nav, numeric,
    player::{PlayerEvent, PlayerHandle, resolve_duration, spawn_audio_thread},
    settings::Settings,
    ui,
    ui::layout::{Theme, console_theme_by_name, console_themes, theme_by_name, themes},
};

// -- Terminal color detection -----------------------------------------------

/// Best-effort detection of 24-bit truecolor support.
///
/// No portable query exists, so this uses the agreed heuristics: `NO_COLOR`
/// disables color, `TERM=linux`/`dumb` is 16-color, and `COLORTERM` is the
/// opt-in signal. Misdetection is recoverable from the settings menu.
fn detect_truecolor() -> bool {
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    if let Ok("linux" | "dumb") = std::env::var("TERM").as_deref() {
        return false;
    }
    matches!(
        std::env::var("COLORTERM").as_deref(),
        Ok("truecolor" | "24bit")
    )
}

/// Resolves the live theme for the current color state. Each mode keeps its
/// own saved choice, and transparency applies only to the RGB themes, whose
/// backgrounds are real colors rather than the terminal default.
fn resolve_theme(
    theme_name: &str,
    console_theme_name: &str,
    transparent: bool,
    truecolor: bool,
) -> Theme {
    if truecolor {
        let mut t = theme_by_name(theme_name).clone();
        t.transparent = transparent;
        t
    } else {
        console_theme_by_name(console_theme_name).clone()
    }
}

// -- Playback speed ---------------------------------------------------------

const SPEED_STEP: f32 = 0.01;
const SPEED_MIN: f32 = 0.05;
const SPEED_MAX: f32 = 3.0;

/// A speed read from outside the app (the saved session) forced into range:
/// the step keys keep it there, but a hand-edited file need not.
const fn sanitize_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(SPEED_MIN, SPEED_MAX)
    } else {
        1.0
    }
}

// - LoopMode -

/// Playback loop mode, cycled with `l`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoopMode {
    #[default]
    Off,
    /// Restart from the first queue entry when the last track finishes.
    Queue,
    /// Replay the current track indefinitely.
    Track,
}

impl LoopMode {
    pub const fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Queue,
            Self::Queue => Self::Track,
            Self::Track => Self::Off,
        }
    }
}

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

    // -- Progress ---------------------------------------------------------

    pub fn elapsed(&self) -> Duration {
        if self.now_playing.is_none() {
            return Duration::ZERO;
        }
        if self.player.is_paused {
            return self.seek_offset;
        }
        let wall = self.track_start.map_or(Duration::ZERO, |s| s.elapsed());
        self.seek_offset + wall.mul_f32(self.player.playback_speed)
    }

    /// The loaded track and the position in it, or `None` when idle.
    pub fn playback_clock(&self) -> Option<PlaybackClock> {
        let track = self.now_playing.and_then(|i| self.queue.get(i))?;
        Some(PlaybackClock {
            track_id: track.id,
            elapsed: self.elapsed(),
        })
    }

    pub fn progress_ratio(&self) -> f64 {
        let elapsed = self.elapsed().as_secs_f64();
        match self.track_duration {
            Some(d) if d.as_secs_f64() > 0.0 => (elapsed / d.as_secs_f64()).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    // -- Queue helpers -----------------------------------------------------

    pub fn enqueue(&mut self, track: Track) {
        self.queue.push(track);
    }

    /// Captures the current playback session for `$XDG_STATE_HOME`.
    pub fn snapshot_state(&self) -> crate::state::PlaybackState {
        crate::state::PlaybackState::new(
            self.queue.iter().map(Track::filename).collect(),
            self.now_playing,
            self.elapsed().as_secs(),
            self.loop_mode,
            self.player.playback_speed,
            self.player.volume,
        )
    }

    /// Restores a saved session, with the current track loaded but *paused* at
    /// its position: launching audium never suddenly makes sound. Entries
    /// whose file is gone are dropped, and `now_playing` follows its track.
    pub fn restore_state(&mut self, saved: &crate::state::PlaybackState) {
        let mut queue = Vec::with_capacity(saved.queue.len());
        let mut now_playing = None;
        for (i, name) in saved.queue.iter().enumerate() {
            if let Some(track) = self.library.track_by_filename(name) {
                if saved.now_playing == Some(i) {
                    now_playing = Some(queue.len());
                }
                queue.push(track.clone());
            }
        }
        self.queue = queue;
        self.queue_cursor = now_playing.unwrap_or(0);
        self.loop_mode = saved.loop_mode;
        self.player.set_speed(sanitize_speed(saved.speed));
        self.player.set_volume(saved.volume);

        if let Some(idx) = now_playing {
            let track = &self.queue[idx];
            let path = track.path.clone();
            self.now_playing = Some(idx);
            self.track_duration = resolve_duration(&path);
            // past the end (the file was replaced by a shorter one) the seek
            // would fail and play from 0:00 while the bar claimed otherwise
            let mut pos = Duration::from_secs(saved.position_secs);
            if let Some(d) = self.track_duration {
                pos = pos.min(d.saturating_sub(Duration::from_secs(1)));
            }
            self.seek_offset = pos;
            self.track_start = None; // paused
            self.player.is_paused = true;
            // held paused so Space resumes from here instantly
            self.player.seek(path, pos, true);
        }
    }

    /// Starts playing `queue[idx]`. The duration is resolved on the UI thread,
    /// which is fine: it reads a few header bytes.
    pub fn play_queue_index(&mut self, idx: usize) {
        if idx >= self.queue.len() {
            return;
        }
        let path = self.queue[idx].path.clone();
        self.player.play(path.clone());
        self.now_playing = Some(idx);
        self.track_start = Some(Instant::now());
        self.seek_offset = Duration::ZERO;
        self.track_duration = resolve_duration(&path);
        if self.show_lyrics {
            self.lyrics_scroll = 0;
            self.refresh_lyrics_cache();
        }
    }

    pub fn play_next(&mut self) {
        match self.loop_mode {
            LoopMode::Track => {
                let idx = self.now_playing.unwrap_or(0);
                self.play_queue_index(idx);
            }
            LoopMode::Queue => {
                let next = self.now_playing.map_or(0, |i| i + 1);
                // wrap instead of halting
                let idx = if next < self.queue.len() { next } else { 0 };
                if !self.queue.is_empty() {
                    self.play_queue_index(idx);
                }
            }
            LoopMode::Off => {
                let next = self.now_playing.map_or(0, |i| i + 1);
                if next < self.queue.len() {
                    self.play_queue_index(next);
                } else {
                    self.halt_playback();
                }
            }
        }
    }

    pub fn play_prev(&mut self) {
        match self.loop_mode {
            LoopMode::Track => {
                let idx = self.now_playing.unwrap_or(0);
                self.play_queue_index(idx);
            }
            LoopMode::Queue => {
                if !self.queue.is_empty() {
                    let idx = match self.now_playing {
                        None | Some(0) => self.queue.len() - 1,
                        Some(i) => i - 1,
                    };
                    self.play_queue_index(idx);
                }
            }
            LoopMode::Off => {
                if let Some(cur) = self.now_playing
                    && cur > 0
                {
                    self.play_queue_index(cur - 1);
                }
            }
        }
    }

    /// Stops playback and resets progress to idle. Use wherever a track is
    /// interrupted, so the player bar always shows a clean 0:00 / -:--.
    fn halt_playback(&mut self) {
        self.now_playing = None;
        self.track_start = None;
        self.seek_offset = Duration::ZERO;
        self.track_duration = None;
        self.player.stop();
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
    fn notify(&mut self, message: impl Into<String>) {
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

    /// Whether the UI changes on its own right now -- the player bar's elapsed
    /// time and the synced-lyrics overlay both advance without any input.
    const fn is_animating(&self) -> bool {
        self.now_playing.is_some() && !self.player.is_paused
    }

    // -- Input -------------------------------------------------------------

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
        if self.handle_modal_key(code, modifiers) {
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

    // -- Ctrl-C: same as 'q' (ask to quit, confirm on a second press) ------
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

    // -- File picker takes priority over everything else -------------------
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

    // -- Modal intercepts next ----------------------------------------------
    fn handle_modal_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> bool {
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
        match modal.handle_key(code, modifiers) {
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

    // -- Lyrics overlay intercepts when visible, no modal open -------------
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

    // -- Filter input (captures printable chars when active) ---------------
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

    // -- Global keybindings -------------------------------------------------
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

    // -- Cursor movement ---------------------------------------------------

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
        self.tracklist_cursor = 0;
        self.tracklist_filter.clear();
        self.filter_active = false;
        self.rebuild_filter_cache();
    }

    // -- Actions -----------------------------------------------------------

    fn action_toggle_play(&mut self) {
        if self.now_playing.is_none() {
            if !self.queue.is_empty() {
                self.play_queue_index(0);
            }
        } else if self.player.is_paused {
            // paused -> resume
            self.track_start = Some(Instant::now());
            self.player.resume();
        } else {
            // playing -> pause. Snapshot elapsed before setting is_paused, so
            // elapsed() still accumulates track_start during this call.
            self.seek_offset = self.elapsed();
            self.track_start = None;
            self.player.pause();
        }
    }

    /// Seek by `delta_secs` seconds (negative = rewind, positive = forward).
    /// No-op if nothing is playing or the track path is unavailable.
    fn action_seek(&mut self, delta_secs: i64) {
        let Some(idx) = self.now_playing else {
            return;
        };
        let Some(track) = self.queue.get(idx) else {
            return;
        };
        let path = track.path.clone();

        // clamped to [0, duration]
        let current = self.elapsed().as_secs().cast_signed();
        let max_secs = self
            .track_duration
            .map_or(i64::MAX, |d| d.as_secs().saturating_sub(1).cast_signed());
        let target_secs = (current + delta_secs).clamp(0, max_secs).cast_unsigned();
        let target = Duration::from_secs(target_secs);

        // updated UI-side at once, so the bar moves on the next frame
        self.seek_offset = target;
        self.track_start = if self.player.is_paused {
            None
        } else {
            Some(Instant::now())
        };

        // the audio thread reopens, seeks, and continues or stays paused
        self.player.seek(path, target, self.player.is_paused);
    }

    /// Enter on tracklist  ->  play immediately (inserts after current).
    /// Enter on queue      ->  play that queue entry immediately.
    fn action_enter(&mut self) {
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
    fn action_add_to_queue(&mut self) {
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
    fn action_move_selection(&mut self, down: bool) {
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

    fn action_add_to_playlist(&mut self) {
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

    fn action_remove(&mut self) {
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

    fn action_clear_queue(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        self.modal = Some(Modal::ConfirmRemove {
            description: "Clear the entire queue?".into(),
            target: RemoveTarget::Queue,
        });
    }

    fn action_new_playlist(&mut self) {
        self.modal = Some(Modal::NewPlaylist {
            input: TextInput::default(),
            add_track: None,
        });
    }

    fn action_open_filepicker(&mut self) {
        // the last import's folder, unless it has since gone away
        let start = self
            .last_import_dir
            .clone()
            .filter(|d| d.is_dir())
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))
            .unwrap_or_else(|| "/".into());
        self.file_picker = Some(FilePicker::new(start));
    }

    fn action_open_menu(&mut self) {
        self.modal = Some(Modal::Menu { cursor: 0 });
    }

    fn open_settings(&mut self) {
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

    fn open_about(&mut self) {
        self.modal = Some(Modal::About);
    }

    /// `z`: prompt to shuffle the active view -- a playlist or the whole
    /// library -- into the queue.
    fn action_shuffle_playlist(&mut self) {
        if self.view_tracks().is_empty() {
            return;
        }
        self.modal = Some(Modal::ShuffleView {
            view_name: self.active_view_name().to_string(),
        });
    }

    // -- Playback speed ----------------------------------------------------

    fn action_speed_up(&mut self) {
        let new = ((self.player.playback_speed + SPEED_STEP) * 100.0).round() / 100.0;
        self.change_speed(new.min(SPEED_MAX));
    }

    fn action_speed_down(&mut self) {
        let new = ((self.player.playback_speed - SPEED_STEP) * 100.0).round() / 100.0;
        self.change_speed(new.max(SPEED_MIN));
    }

    fn change_speed(&mut self, new_speed: f32) {
        if (new_speed - self.player.playback_speed).abs() < 0.001 {
            return;
        }
        // snapshot the position at the OLD speed first
        let current_pos = if self.now_playing.is_some() {
            Some(self.elapsed())
        } else {
            None
        };
        // rebase on the old speed, then switch: the sink changes in place, so
        // there is no reopen and no gap
        if let Some(pos) = current_pos {
            self.seek_offset = pos;
            self.track_start = if self.player.is_paused {
                None
            } else {
                Some(Instant::now())
            };
        }
        self.player.set_speed(new_speed);
    }

    // -- Metadata / lyrics actions -----------------------------------------

    /// The track under the cursor in the focused panel. The sidebar selects
    /// playlists, not tracks, so it has none.
    fn focused_track(&self) -> Option<Track> {
        match self.focus {
            Focus::TrackList => self.selected_track(),
            Focus::Queue => self.queue.get(self.queue_cursor).cloned(),
            Focus::Library | Focus::Playlists => None,
        }
    }

    /// The one editor key: opens whatever the focused panel has selected.
    /// A playlist's only editable attribute is its name, so the sidebar gets a
    /// single-field dialog; tracks get the full metadata form.
    fn action_edit(&mut self) {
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

    fn refresh_lyrics_cache(&mut self) {
        self.lyrics_lines = self
            .now_playing
            .and_then(|i| self.queue.get(i))
            .and_then(|t| self.library.track(t.id))
            .and_then(|t| t.lyrics.as_ref())
            .map_or_default(|raw| lyrics::parse_lrc(raw));
    }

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

    fn action_edit_lyrics(&mut self, track_id: TrackId) {
        let Some(track) = self.library.track(track_id) else {
            return;
        };
        let raw = track.lyrics.as_deref().unwrap_or("");
        self.modal = Some(Modal::EditLyrics {
            track_id,
            track_name: track.display(),
            textarea: make_lyrics_textarea(raw),
        });
    }

    fn action_toggle_lyrics(&mut self) {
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

    // -- Modal confirm handler ---------------------------------------------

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

    fn apply_modal_confirm(&mut self, confirm: ModalConfirm) {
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

    // -- File import -------------------------------------------------------

    fn import_file(&mut self, path: &std::path::Path) {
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

    fn apply_save_settings(&mut self, save: &SettingsSave) {
        self.settings
            .set_default_volume(numeric::whole_percent_to_ratio(save.volume_pct));
        self.settings.set_seek_step_secs(save.seek_secs);
        // forget the session at once, rather than leave a stale file behind
        if !save.resume_playback && self.settings.resume_playback {
            crate::state::PlaybackState::discard();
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
// -- Entry point ------------------------------------------------------------

pub fn run(cli: Cli) -> Result<()> {
    // before anything is loaded, let alone written: a second instance has to
    // be turned away while it still has nothing to save
    let _instance = Library::lock_instance()?;
    let mut library = Library::load()?;
    let settings = Settings::load();

    let initial_track: Option<(Track, bool)> = if let Some(file) = cli.file {
        let result = library.add_file(&file)?;
        Some(result)
    } else {
        None
    };

    let player = spawn_audio_thread(settings.default_volume)?;

    let mut state = AppState::new(library, player, settings);

    if let Some((track, is_new)) = initial_track {
        // a file argument is an explicit "play this", so it beats the session
        let msg = if is_new {
            format!("\"{}\" added to library.", track.name)
        } else {
            format!("\"{}\" is already in the library.", track.name)
        };
        state.enqueue(track);
        state.play_queue_index(0);
        state.notify(msg);
    } else if !state.settings.resume_playback {
        // resume is off: forget whatever a previous run left behind
        crate::state::PlaybackState::discard();
    } else if let Some(saved) = crate::state::PlaybackState::load() {
        state.restore_state(&saved);
    }

    let terminal = ratatui::init();
    let result = event_loop(terminal, &mut state);
    ratatui::restore();

    // best effort on the way out: a failure here must not mask the loop's result
    if state.settings.resume_playback {
        let _ = state.snapshot_state().save();
    }
    result
}

fn event_loop(mut terminal: DefaultTerminal, state: &mut AppState) -> Result<()> {
    /// How long to wait for input before looping again.
    const POLL: Duration = Duration::from_millis(50);
    /// Refresh rate while a track is playing, enough for a smooth elapsed
    /// time without redrawing on every poll.
    const PLAYBACK_REFRESH: Duration = Duration::from_millis(250);
    /// How often the playback session is written out, so an unclean exit (a
    /// crash, a SIGKILL, a closed terminal) loses at most this much position.
    const STATE_SAVE: Duration = Duration::from_secs(5);

    // drawing unconditionally would cost a full render 20 times a second
    // forever, whatever the library size
    let mut dirty = true;
    let mut last_draw = Instant::now();
    let mut last_state_save = Instant::now();
    // the last snapshot actually written, so an idle session is not rewritten
    // every tick. Seeded with the current one so the first tick is a no-op.
    let mut saved_state = Some(state.snapshot_state());

    loop {
        // periodic autosave, but only when it differs from disk. That is what
        // makes it cheap and complete at once: a paused player writes nothing,
        // while a queue edit with nothing playing still counts as a change.
        if state.settings.resume_playback && last_state_save.elapsed() >= STATE_SAVE {
            let snapshot = state.snapshot_state();
            if saved_state.as_ref() != Some(&snapshot) && snapshot.save().is_ok() {
                saved_state = Some(snapshot);
            }
            last_state_save = Instant::now();
        }

        if state.tick() {
            dirty = true;
        }
        if state.is_animating() && last_draw.elapsed() >= PLAYBACK_REFRESH {
            dirty = true;
        }

        if dirty {
            terminal.draw(|frame| ui::render(frame, state))?;
            last_draw = Instant::now();
            dirty = false;
        }

        if event::poll(POLL)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    state.handle_key(key.code, key.modifiers);
                    dirty = true;
                }
                // a resize invalidates the whole frame
                Event::Resize(..) => dirty = true,
                _ => {}
            }
        }

        if state.should_quit {
            break;
        }
    }
    Ok(())
}
