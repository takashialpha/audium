//! audium on the web: the least a page has to do to run it, which is a `Host`
//! that is a blank screen and never plays anything.
//!
//! A real one passes each call on to the page, which takes imports and so some
//! unsafe, and calls `frame` from an animation frame rather than once. This is
//! also what `just web` links, since a library on its own never is, and what it
//! looks through for calls a page cannot answer.

/// Nothing to see on a machine: audium has a terminal there.
#[cfg(not(target_family = "wasm"))]
fn main() {}

#[cfg(target_family = "wasm")]
fn main() -> anyhow::Result<()> {
    let mut audium = audium::Audium::new(page::Blank, audium::Saved::default())?;
    audium.frame()?;
    Ok(())
}

#[cfg(target_family = "wasm")]
mod page {
    use audium::{Event, Host};
    use std::time::Duration;

    pub struct Blank;

    impl Host for Blank {
        fn size(&self) -> (u16, u16) {
            (80, 24)
        }
        fn put(&mut self, _x: u16, _y: u16, _ch: char, _fg: u8, _bg: u8) {}

        fn next(&mut self) -> Option<Event> {
            // Nothing ever happens here. Not saying so keeps the compiler from
            // leaving out everything audium does when something has.
            std::hint::black_box(None)
        }

        fn play(&mut self, _song: &str, _at: Duration, _paused: bool, _id: u64) {}
        fn pause(&mut self) {}
        fn resume(&mut self) {}
        fn stop(&mut self) {}
        fn set_volume(&mut self, _volume: f32) {}
        fn set_speed(&mut self, _speed: f32) {}
        fn position(&self) -> Option<Duration> {
            None
        }

        fn save(&mut self, _document: &str, _contents: &str) {}
        fn discard(&mut self, _document: &str) {}
        fn pick_songs(&mut self) {}
        fn keep_song(&mut self, _song: &str) {}
        fn remove_song(&mut self, _song: &str) {}
    }
}
