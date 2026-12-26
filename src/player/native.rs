//! The audio thread: decodes with symphonia and plays through the system's
//! default output.

use anyhow::{Context, Result};
use rodio::Source;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use std::{
    fs::File,
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use super::{
    Generation, PlayerCommand, PlayerEvent, PlayerHandle, VOLUME_MAX, VOLUME_MIN, channel,
};
use crate::library::Track;

// -- Audio thread -----------------------------------------------------------

/// Spawns the audio thread and returns its `PlayerHandle`. `default_volume`
/// comes from `Settings`, so both sides start at the saved value with no
/// post-init correction.
pub fn spawn_audio_thread(default_volume: f32) -> Result<PlayerHandle> {
    let (handle, end) = channel(default_volume);
    let volume = handle.volume;

    // opened on the *spawning* thread so errors propagate before the handoff
    let mut sink = DeviceSinkBuilder::open_default_sink()
        .context("could not open default audio output sink")?;
    sink.log_on_drop(false);

    thread::Builder::new()
        .name("audium-audio".into())
        .spawn(move || audio_thread_main(&sink, &end.cmd_rx, &end.event_tx, volume))?;

    Ok(handle)
}

/// Entry point for the audio thread.
fn audio_thread_main(
    sink: &MixerDeviceSink,
    cmd_rx: &Receiver<PlayerCommand>,
    event_tx: &Sender<PlayerEvent>,
    default_volume: f32,
) {
    let player = Player::connect_new(sink.mixer());
    player.set_volume(default_volume);
    // speed lives on the Player, so a change applies in place: reopening the
    // file to alter it would stutter
    player.set_speed(1.0);

    let mut track = TrackState {
        stopped: true,
        generation: 0,
    };

    loop {
        // Blocks for the next command, but only briefly: completion is polled,
        // since rodio has no end-of-track callback. A command still lands the
        // moment it is sent, unlike sleeping between non-blocking reads.
        match cmd_rx.recv_timeout(COMPLETION_POLL) {
            Ok(cmd) => handle_command(&player, cmd, &mut track, event_tx),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }

        // natural track completion
        if !track.stopped && player.empty() {
            track.stopped = true;
            let _ = event_tx.send(PlayerEvent::TrackFinished(track.generation));
        }
    }
}

/// How often the audio thread checks whether the track has run out.
const COMPLETION_POLL: Duration = Duration::from_millis(20);

/// What the audio thread knows about the loaded track.
struct TrackState {
    /// Set when nothing should raise `TrackFinished`: stopped on purpose, or
    /// never started because the file would not open.
    stopped: bool,
    /// Generation of the command that loaded it, echoed in its events.
    generation: Generation,
}

// Opens and decodes an audio file; returns the source or a human-readable error.
fn open_source(path: &Path) -> Result<Decoder<std::io::BufReader<File>>> {
    let file =
        File::open(path).with_context(|| format!("could not open \"{}\"", path.display()))?;
    Decoder::try_from(file)
        .map_err(|e| anyhow::Error::msg(format!("could not decode \"{}\": {e}", path.display())))
}

fn handle_command(
    player: &Player,
    cmd: PlayerCommand,
    track: &mut TrackState,
    event_tx: &Sender<PlayerEvent>,
) {
    match cmd {
        PlayerCommand::Play {
            path,
            speed,
            generation,
        } => {
            player.stop();
            track.generation = generation;
            match open_source(&path) {
                Ok(source) => {
                    track.stopped = false;
                    player.set_speed(speed);
                    player.append(source);
                    player.play();
                }
                Err(e) => {
                    // stopped=true suppresses a spurious TrackFinished, which
                    // would auto-advance forever if every track were broken
                    track.stopped = true;
                    let _ = event_tx.send(PlayerEvent::Error(generation, e.to_string()));
                }
            }
        }

        PlayerCommand::Seek {
            path,
            position,
            paused,
            speed,
            generation,
        } => {
            player.stop();
            track.generation = generation;
            match open_source(&path) {
                Ok(mut source) => {
                    track.stopped = false;
                    // passed straight through: the Player applies speed to the
                    // rate, not to the seek target
                    let _ = source.try_seek(position);
                    player.set_speed(speed);
                    player.append(source);
                    if paused {
                        player.pause();
                    } else {
                        player.play();
                    }
                }
                Err(e) => {
                    track.stopped = true;
                    let _ =
                        event_tx.send(PlayerEvent::Error(generation, format!("Seek failed: {e}")));
                }
            }
        }

        PlayerCommand::Stop { generation } => {
            track.stopped = true;
            track.generation = generation;
            player.stop();
        }

        PlayerCommand::Pause => {
            player.pause();
        }

        PlayerCommand::Resume => {
            player.play();
        }

        PlayerCommand::SetVolume(v) => {
            player.set_volume(v.clamp(VOLUME_MIN, VOLUME_MAX));
        }

        PlayerCommand::SetSpeed(s) => {
            player.set_speed(s);
        }

        PlayerCommand::Quit => {
            player.stop();
        }
    }
}

// -- Duration resolution ----------------------------------------------------

/// Checks that `path` opens and decodes, to reject a file (a CLI argument,
/// say) before playback starts.
pub fn validate_decodable(path: &Path) -> Result<()> {
    open_source(path).map(|_| ())
}

/// Opens a track's file only to ask the decoder its total duration, for the progress
/// bar. `None` when it cannot be determined, as for an MP3 with no Xing
/// header.
pub fn resolve_duration(track: &Track) -> Option<Duration> {
    let file = File::open(&track.path).ok()?;
    let source = Decoder::try_from(file).ok()?;
    source.total_duration()
}
