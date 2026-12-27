//! Playing things. The UI has a handle, and commands go one way over a channel
//! while events come back the other, so sound never blocks it.
//!
//! What is on the far end depends: a thread of our own on a machine, and in a
//! page the page, which plays songs better than we could.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(target_family = "wasm"))]
pub use native::{resolve_duration, spawn_audio_thread, validate_decodable};
#[cfg(target_family = "wasm")]
pub use web::{resolve_duration, validate_decodable};

// -- Formats ----------------------------------------------------------------

/// Extensions the bundled symphonia decoders can actually play. Anything else
/// is hidden from the picker rather than offered and then rejected at import.
///
/// Deliberately absent: `opus` (Ogg demuxes, but there is no Opus decoder) and
/// `wma` (no ASF demuxer at all).
const AUDIO_EXTS: &[&str] = &[
    "mp3", "mp2", "mp1", "flac", "ogg", "oga", "wav", "wave", "aac", "m4a", "m4b", "aiff", "aif",
    "aifc",
];

/// Whether the name says it is a song audium can play.
pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

// -- Channel types ----------------------------------------------------------

/// Which load of a track an event belongs to. Bumped by every command that
/// replaces what is playing, so an event the audio thread raised for the old
/// track, still in the channel when the UI moved on, can be told apart and
/// ignored instead of skipping or halting the new one.
pub type Generation = u64;

/// Commands sent from the UI thread to the audio thread.
#[derive(Debug)]
pub enum PlayerCommand {
    Play {
        path: PathBuf,
        speed: f32,
        generation: Generation,
    },
    Stop {
        #[cfg_attr(
            target_family = "wasm",
            expect(dead_code, reason = "a page is only told to stop")
        )]
        generation: Generation,
    },
    Pause,
    Resume,
    /// Seek to an absolute position. `paused` says whether to stay paused
    /// afterwards; `speed` is re-applied to the fresh decoder.
    Seek {
        path: PathBuf,
        position: Duration,
        paused: bool,
        speed: f32,
        generation: Generation,
    },
    SetVolume(f32),
    /// Change playback speed without restarting the decoder, so it takes
    /// effect mid-track with no audible gap.
    SetSpeed(f32),
    Quit,
}

/// Events sent from the audio thread back to the UI thread, each tagged with
/// the [`Generation`] of the command whose track raised it.
#[derive(Debug)]
pub enum PlayerEvent {
    /// Playback of the current track finished naturally (not via Stop).
    TrackFinished(Generation),
    /// A file could not be opened / decoded; carries a human-readable reason.
    Error(Generation, String),
}

// -- Volume constants -------------------------------------------------------

const VOLUME_STEP: f32 = 0.01;
const VOLUME_MIN: f32 = 0.0;
const VOLUME_MAX: f32 = 1.0;

// -- Handle (UI-side) -------------------------------------------------------

/// Owned by `AppState`: sends commands to the audio thread and receives its
/// events. Shadows volume and pause state so reads never block on that thread.
pub struct PlayerHandle {
    cmd_tx: Sender<PlayerCommand>,
    event_rx: Receiver<PlayerEvent>,

    /// Shadow of the audio thread's volume, kept in sync via `SetVolume`.
    pub volume: f32,
    /// Shadow of the audio thread's pause state.
    pub is_paused: bool,
    /// Current playback speed multiplier, sent with every Play/Seek command.
    pub playback_speed: f32,
    /// Generation of the last command that replaced the track.
    generation: Generation,
}

impl PlayerHandle {
    pub fn send(&self, cmd: PlayerCommand) {
        // Errors here mean the audio thread has panicked; ignore gracefully.
        let _ = self.cmd_tx.send(cmd);
    }

    /// Whether an event belongs to the track loaded now, rather than to one
    /// replaced since it was raised.
    pub const fn is_current(&self, generation: Generation) -> bool {
        generation == self.generation
    }

    const fn next_generation(&mut self) -> Generation {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    pub fn play(&mut self, path: PathBuf) {
        self.is_paused = false;
        let generation = self.next_generation();
        self.send(PlayerCommand::Play {
            path,
            speed: self.playback_speed,
            generation,
        });
    }

    pub fn stop(&mut self) {
        self.is_paused = false;
        let generation = self.next_generation();
        self.send(PlayerCommand::Stop { generation });
    }

    pub fn pause(&mut self) {
        self.is_paused = true;
        self.send(PlayerCommand::Pause);
    }

    pub fn resume(&mut self) {
        self.is_paused = false;
        self.send(PlayerCommand::Resume);
    }

    /// Seek to `position` in the current track. Takes the path because the
    /// audio thread reopens the file for a fresh decoder. Leaves `is_paused`
    /// to the caller.
    pub fn seek(&mut self, path: PathBuf, position: Duration, paused: bool) {
        // a seek reloads the track, so the old load's end is stale too
        let generation = self.next_generation();
        self.send(PlayerCommand::Seek {
            path,
            position,
            paused,
            speed: self.playback_speed,
            generation,
        });
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(VOLUME_MIN, VOLUME_MAX);
        self.send(PlayerCommand::SetVolume(self.volume));
    }

    /// Changes playback speed in place, with no decoder restart or gap.
    pub fn set_speed(&mut self, speed: f32) {
        self.playback_speed = speed;
        self.send(PlayerCommand::SetSpeed(speed));
    }

    pub fn volume_up(&mut self) {
        self.set_volume(self.volume + VOLUME_STEP);
    }

    pub fn volume_down(&mut self) {
        self.set_volume(self.volume - VOLUME_STEP);
    }

    /// Drains all pending events without blocking.  Returns them in order.
    pub fn drain_events(&self) -> Vec<PlayerEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        self.send(PlayerCommand::Quit);
    }
}

/// The far end of a [`PlayerHandle`]: commands to carry out, and where to
/// report what came of them.
pub struct PlayerEnd {
    pub cmd_rx: Receiver<PlayerCommand>,
    pub event_tx: Sender<PlayerEvent>,
}

/// A handle and the end that answers it, both starting at `volume`.
pub fn channel(volume: f32) -> (PlayerHandle, PlayerEnd) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<PlayerCommand>();
    let (event_tx, event_rx) = mpsc::channel::<PlayerEvent>();
    let handle = PlayerHandle {
        cmd_tx,
        event_rx,
        volume: volume.clamp(VOLUME_MIN, VOLUME_MAX),
        is_paused: false,
        playback_speed: 1.0,
        generation: 0,
    };
    (handle, PlayerEnd { cmd_rx, event_tx })
}
