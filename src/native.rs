//! audium in a terminal: the command line, the audio thread, and the loop that
//! waits for keys.

use anyhow::Result;
use clap::Parser;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use std::time::Duration;

use crate::{
    cli::Cli,
    library::{Library, Track},
    player::spawn_audio_thread,
    session::Session,
    settings::Settings,
    storage, ui,
};

/// Runs audium in this terminal until it is quit.
///
/// # Errors
///
/// When audium is already running, its files or the audio output cannot be
/// opened, or the terminal fails.
pub fn run() -> Result<()> {
    let cli = Cli::parse();

    // before anything is loaded, let alone written: a second instance has to
    // be turned away while it still has nothing to save
    let _instance = storage::lock_instance()?;
    let mut library = Library::load()?;
    let settings = Settings::load();

    let initial_track: Option<(Track, bool)> = if let Some(file) = cli.file {
        let result = library.add_file(&file)?;
        Some(result)
    } else {
        None
    };

    let player = spawn_audio_thread(settings.default_volume)?;
    let mut session = Session::new(library, player, settings, initial_track);

    let terminal = ratatui::init();
    let result = event_loop(terminal, &mut session);
    ratatui::restore();

    session.finish();
    result
}

fn event_loop(mut terminal: DefaultTerminal, session: &mut Session) -> Result<()> {
    /// How long to wait for input before looping again.
    const POLL: Duration = Duration::from_millis(50);

    loop {
        if session.tick() {
            terminal.draw(|frame| ui::render(frame, &session.state))?;
            session.drawn();
        }

        if event::poll(POLL)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    session.key(key.code, key.modifiers);
                }
                // a resize invalidates the whole frame
                Event::Resize(..) => session.redraw(),
                _ => {}
            }
        }

        if session.state.should_quit {
            break;
        }
    }
    Ok(())
}
