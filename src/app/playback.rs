//! Playing: the queue's position, the clock, and the speed.

use std::time::{Duration, Instant};

use super::AppState;
use crate::{
    library::{Track, TrackId},
    player::resolve_duration,
    state::{LoopMode, PlaybackState},
};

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

/// The track that is loaded and how far into it playback is, for the dialogs
/// that follow the music: the lyrics editor stamps lines with it.
#[derive(Debug, Clone, Copy)]
pub struct PlaybackClock {
    pub track_id: TrackId,
    pub elapsed: Duration,
}

impl AppState {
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

    pub fn enqueue(&mut self, track: Track) {
        self.queue.push(track);
    }

    /// Captures the current playback session for `$XDG_STATE_HOME`.
    pub fn snapshot_state(&self) -> PlaybackState {
        PlaybackState::new(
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
    pub fn restore_state(&mut self, saved: &PlaybackState) {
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
            self.track_duration = resolve_duration(track);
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
        self.player.play(path);
        self.now_playing = Some(idx);
        self.track_start = Some(Instant::now());
        self.seek_offset = Duration::ZERO;
        self.track_duration = resolve_duration(&self.queue[idx]);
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
    pub(super) fn halt_playback(&mut self) {
        self.now_playing = None;
        self.track_start = None;
        self.seek_offset = Duration::ZERO;
        self.track_duration = None;
        self.player.stop();
    }

    /// Puts the clock where the song has really got to.
    #[cfg_attr(
        not(target_family = "wasm"),
        expect(dead_code, reason = "a song on a machine starts when it is told to")
    )]
    pub fn correct_clock(&mut self, position: Duration) {
        self.seek_offset = position;
        self.track_start = Some(Instant::now());
    }

    /// Whether the UI changes on its own right now -- the player bar's elapsed
    /// time and the synced-lyrics overlay both advance without any input.
    pub const fn is_animating(&self) -> bool {
        self.now_playing.is_some() && !self.player.is_paused
    }

    pub(super) fn action_toggle_play(&mut self) {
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
    pub(super) fn action_seek(&mut self, delta_secs: i64) {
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

    pub(super) fn action_speed_up(&mut self) {
        let new = ((self.player.playback_speed + SPEED_STEP) * 100.0).round() / 100.0;
        self.change_speed(new.min(SPEED_MAX));
    }

    pub(super) fn action_speed_down(&mut self) {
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
}
