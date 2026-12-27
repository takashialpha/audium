//! One run of audium, a step at a time.
//!
//! What happens between one frame and the next is the same wherever audium
//! runs; who calls the frames is not. A terminal is a loop of our own that
//! waits for keys, and a page is the browser calling in.

use std::time::{Duration, Instant};

use crate::{
    app::AppState,
    keys::{KeyCode, KeyModifiers},
    library::{Library, Track},
    player::PlayerHandle,
    settings::Settings,
    state::PlaybackState,
};

/// Refresh rate while a track is playing, enough for a smooth elapsed time
/// without redrawing on every poll.
const PLAYBACK_REFRESH: Duration = Duration::from_millis(250);
/// How often the playback session is written out, so an unclean exit (a crash,
/// a SIGKILL, a closed terminal) loses at most this much position.
const STATE_SAVE: Duration = Duration::from_secs(5);

/// A running audium.
pub struct Session {
    pub state: AppState,
    // drawing unconditionally would cost a full render 20 times a second
    // forever, whatever the library size
    dirty: bool,
    last_draw: Instant,
    last_state_save: Instant,
    /// The last snapshot actually written, so an idle session is not rewritten
    /// every tick. Seeded with the current one so the first tick is a no-op.
    saved_state: Option<PlaybackState>,
}

impl Session {
    /// Starts from the saved session, or by playing `initial_track`: the track,
    /// and whether it is new to the library.
    pub fn new(
        library: Library,
        player: PlayerHandle,
        settings: Settings,
        initial_track: Option<(Track, bool)>,
    ) -> Self {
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
            PlaybackState::discard();
        } else if let Some(saved) = PlaybackState::load() {
            state.restore_state(&saved);
        }

        let saved_state = Some(state.snapshot_state());
        Self {
            state,
            dirty: true,
            last_draw: Instant::now(),
            last_state_save: Instant::now(),
            saved_state,
        }
    }

    /// Everything that happens without a key: the autosave, and what the
    /// player reports. Returns whether a frame is due.
    pub fn tick(&mut self) -> bool {
        // periodic autosave, but only when it differs from disk. That is what
        // makes it cheap and complete at once: a paused player writes nothing,
        // while a queue edit with nothing playing still counts as a change.
        if self.state.settings.resume_playback && self.last_state_save.elapsed() >= STATE_SAVE {
            let snapshot = self.state.snapshot_state();
            if self.saved_state.as_ref() != Some(&snapshot) && snapshot.save().is_ok() {
                self.saved_state = Some(snapshot);
            }
            self.last_state_save = Instant::now();
        }

        if self.state.tick() {
            self.dirty = true;
        }
        if self.state.is_animating() && self.last_draw.elapsed() >= PLAYBACK_REFRESH {
            self.dirty = true;
        }
        self.dirty
    }

    /// Notes that the frame [`Self::tick`] asked for has been drawn.
    pub fn drawn(&mut self) {
        self.last_draw = Instant::now();
        self.dirty = false;
    }

    pub fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.state.handle_key(code, modifiers);
        self.dirty = true;
    }

    /// Asks for a frame: something it shows has changed.
    pub const fn redraw(&mut self) {
        self.dirty = true;
    }

    /// Writes the session out on the way out. Best effort: a failure here must
    /// not mask why audium is ending.
    pub fn finish(&self) {
        if self.state.settings.resume_playback {
            let _ = self.state.snapshot_state().save();
        }
    }
}
