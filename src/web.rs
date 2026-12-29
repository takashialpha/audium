//! audium in a page.
//!
//! The page owns the loop: it calls [`Audium::frame`] as often as it likes, and
//! nothing here ever waits. What audium needs from it is [`Host`], a screen of
//! sixteen colours, a player and somewhere to keep things. The songs stay with
//! the page. audium sees each one once, when it is imported, to read its tags.
//!
//! No unsafe here either: turning a page into a [`Host`] takes some, and is for
//! whoever embeds this.

mod screen;

use anyhow::Result;
use ratatui::Terminal;
use std::path::Path;
use std::time::Duration;

pub use crate::keys::{KeyCode, KeyModifiers};
pub use crate::storage::Tags;
use crate::{
    library::Library,
    player::{Generation, PlayerCommand, PlayerEnd, PlayerEvent, channel},
    session::Session,
    settings::Settings,
    storage::web::{self as store, Request},
    ui,
};
use screen::Screen;

/// What a page does for audium.
pub trait Host {
    /// The screen, in columns and rows.
    fn size(&self) -> (u16, u16);
    /// Puts a character on it, in two of the sixteen console colours.
    fn put(&mut self, x: u16, y: u16, ch: char, fg: u8, bg: u8);

    /// The next thing that has happened, or `None` once there is no more.
    fn next(&mut self) -> Option<Event>;

    /// Plays a song from `at`, in place of whatever was playing, or gets it
    /// ready and holds it there when `paused`. `id` comes back in the events
    /// about it.
    fn play(&mut self, song: &str, at: Duration, paused: bool, id: u64);
    fn pause(&mut self);
    fn resume(&mut self);
    fn stop(&mut self);
    /// From 0 to 1.
    fn set_volume(&mut self, volume: f32);
    /// 1 is as recorded.
    fn set_speed(&mut self, speed: f32);
    /// Where the song has really got to, which is behind the clock while it is
    /// still arriving. `None` when nothing is loaded.
    fn position(&self) -> Option<Duration>;

    /// Keeps a document for next time, in place of the last one of that name.
    fn save(&mut self, document: &str, contents: &str);
    /// Forgets a document.
    fn discard(&mut self, document: &str);
    /// Asks the visitor for songs. They come back as [`Event::Song`].
    fn pick_songs(&mut self);
    /// Keeps the song just given in an [`Event::Song`]. One this is not called
    /// for was refused, or was here already.
    fn keep_song(&mut self, song: &str);
    /// Lets go of a song.
    fn remove_song(&mut self, song: &str);
}

/// Something that happened in the page.
#[derive(Debug, Clone)]
pub enum Event {
    Key(KeyCode, KeyModifiers),
    /// The song played with this `id` came to its end.
    Ended(u64),
    /// The song played with this `id` cannot be, and why.
    Failed(u64, String),
    /// A song the visitor picked: its filename, and all of it.
    Song(String, Vec<u8>),
}

/// What the page has from last time.
#[derive(Debug, Clone, Default)]
pub struct Saved {
    /// Every document given to [`Host::save`], by name.
    pub documents: Vec<(String, String)>,
    /// Every song there is, by filename. The tags are for songs the page came
    /// with; an imported one's are in the documents, and need not be given.
    pub songs: Vec<(String, Tags)>,
}

/// How far the song may be from the clock before the clock is put right. Less
/// than this is only the page being asked at a slightly different moment.
const DRIFT: Duration = Duration::from_millis(150);

/// audium, running in a page. One at a time: what it has stored is shared.
pub struct Audium<H: Host> {
    terminal: Terminal<Screen<H>>,
    session: Session,
    player: PlayerEnd,
    size: (u16, u16),
}

impl<H: Host> Audium<H> {
    /// Starts audium, paused where it was left.
    ///
    /// # Errors
    ///
    /// When the library cannot be put together from what was saved.
    pub fn new(host: H, saved: Saved) -> Result<Self> {
        store::open(saved.documents, saved.songs);
        let library = Library::load()?;
        let settings = Settings::load();
        let (handle, player) = channel(settings.default_volume);
        let size = host.size();

        // a frame only draws what differs from a blank screen, so start on one
        let mut terminal = Terminal::new(Screen::new(host))?;
        terminal.clear()?;

        let mut audium = Self {
            terminal,
            session: Session::new(library, handle, settings, None),
            player,
            size,
        };
        let volume = audium.session.state.player.volume;
        audium.host().set_volume(volume);
        Ok(audium)
    }

    /// Takes in what has happened, and draws if anything changed. Returns
    /// whether audium is still running.
    ///
    /// # Errors
    ///
    /// When the screen cannot be drawn.
    pub fn frame(&mut self) -> Result<bool> {
        while let Some(event) = self.host().next() {
            self.take(event);
        }
        let size = self.host().size();
        if size != self.size {
            self.size = size;
            self.session.redraw();
        }

        let due = self.session.tick();
        if self.session.state.should_quit {
            self.session.finish();
            self.host().stop();
        }
        // after the tick, which may have started the next song
        self.pass_on_commands();
        self.pass_on_requests();
        if self.session.state.should_quit {
            return Ok(false);
        }
        self.follow();

        if due {
            let state = &self.session.state;
            self.terminal.draw(|frame| ui::render(frame, state))?;
            self.session.drawn();
        }
        Ok(true)
    }

    const fn host(&mut self) -> &mut H {
        &mut self.terminal.backend_mut().host
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Key(code, modifiers) => self.session.key(code, modifiers),
            Event::Ended(id) => self.report(PlayerEvent::TrackFinished(id)),
            Event::Failed(id, why) => self.report(PlayerEvent::Error(id, why)),
            Event::Song(name, bytes) => self.import(&name, bytes),
        }
    }

    fn report(&self, event: PlayerEvent) {
        // the handle is the session's, and lives as long as this does
        let _ = self.player.event_tx.send(event);
    }

    fn import(&mut self, name: &str, bytes: Vec<u8>) {
        let known = store::holds(name);
        store::receive(bytes);
        self.session.state.import_file(Path::new(name));
        // still there when it was refused by its name alone
        store::forget();
        self.session.redraw();
        if !known && store::holds(name) {
            self.host().keep_song(name);
        }
    }

    /// Hands the player's commands to the page.
    fn pass_on_commands(&mut self) {
        while let Ok(command) = self.player.cmd_rx.try_recv() {
            let host = self.host();
            match command {
                PlayerCommand::Play {
                    path,
                    speed,
                    generation,
                } => start(host, &path, Duration::ZERO, false, speed, generation),
                PlayerCommand::Seek {
                    path,
                    position,
                    paused,
                    speed,
                    generation,
                } => start(host, &path, position, paused, speed, generation),
                PlayerCommand::Stop { .. } | PlayerCommand::Quit => host.stop(),
                PlayerCommand::Pause => host.pause(),
                PlayerCommand::Resume => host.resume(),
                PlayerCommand::SetVolume(volume) => host.set_volume(volume),
                PlayerCommand::SetSpeed(speed) => host.set_speed(speed),
            }
        }
    }

    /// Hands what the storage wants done to the page.
    fn pass_on_requests(&mut self) {
        for request in store::requests() {
            let host = self.host();
            match request {
                Request::Save { name, raw } => host.save(&name, &raw),
                Request::Discard { name } => host.discard(&name),
                Request::RemoveSong { name } => host.remove_song(&name),
                Request::PickSongs => host.pick_songs(),
            }
        }
    }

    /// Puts the clock right by the song. On a machine a song starts when it is
    /// told to, and here it may have to be fetched first.
    fn follow(&mut self) {
        if !self.session.state.is_animating() {
            return;
        }
        let Some(position) = self.host().position() else {
            return;
        };
        let state = &mut self.session.state;
        if state.elapsed().abs_diff(position) > DRIFT {
            state.correct_clock(position);
        }
    }
}

fn start<H: Host>(
    host: &mut H,
    path: &Path,
    at: Duration,
    paused: bool,
    speed: f32,
    generation: Generation,
) {
    host.set_speed(speed);
    host.play(&path.to_string_lossy(), at, paused, generation);
}
