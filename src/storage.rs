//! Where things are kept: the index, the settings, the session, the songs and
//! their tags.
//!
//! On a machine that is files under the XDG directories. In a page it is
//! whatever the page keeps for us. Both halves have the same functions, so
//! nothing above this knows which one it is talking to. Only the web one has
//! more, for [`crate::web`] to feed it by.

use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::prelude::{Accessor, ItemKey};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::library::Track;

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(target_family = "wasm")]
pub mod web;

#[cfg(not(target_family = "wasm"))]
pub use native::{
    discard_state, import, load_config, load_metadata, load_state, lock_instance, read_index,
    read_tags, remove_song, save_config, save_index, save_state, set_index_aside, song_path, songs,
    write_tags,
};
#[cfg(target_family = "wasm")]
pub use web::{
    discard_state, import, load_config, load_metadata, load_state, read_index, read_tags,
    remove_song, save_config, save_index, save_state, set_index_aside, song_path, songs,
    write_tags,
};

/// What to call an index of this version that is being set aside: a name not
/// `taken`, since the last one may be the only record of somebody's playlists.
fn aside_name(version: u32, taken: impl Fn(&str) -> bool) -> String {
    let mut name = format!("audium.v{version}.json");
    let mut i = 1u32;
    while taken(&name) {
        name = format!("audium.v{version}-{i}.json");
        i += 1;
    }
    name
}

/// What importing a file came to.
pub enum Import {
    /// It was in the library already, as this track.
    Known(Track),
    /// It is stored now, at this path.
    New(PathBuf),
}

/// What a song says about itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub lyrics: Option<String>,
    pub duration_secs: Option<u64>,
}

/// Picks the fields audium shows out of a parsed file.
fn tags_of(tagged: &TaggedFile) -> Tags {
    // from the container headers this probe already parsed: no decoding needed
    let duration_secs = Some(tagged.properties().duration().as_secs()).filter(|&d| d > 0);

    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        // no tags at all, but the length is still worth keeping
        return Tags {
            title: None,
            artist: None,
            album: None,
            lyrics: None,
            duration_secs,
        };
    };
    let nonempty = |s: String| if s.is_empty() { None } else { Some(s) };
    Tags {
        title: tag
            .title()
            .map(std::borrow::Cow::into_owned)
            .and_then(nonempty),
        artist: tag
            .artist()
            .map(std::borrow::Cow::into_owned)
            .and_then(nonempty),
        album: tag
            .album()
            .map(std::borrow::Cow::into_owned)
            .and_then(nonempty),
        // Either key may hold them depending on the container; ID3v2 uses
        // USLT, everything else the plain lyrics field.
        lyrics: tag
            .get_string(ItemKey::Lyrics)
            .or_else(|| tag.get_string(ItemKey::UnsyncLyrics))
            .map(ToString::to_string)
            .and_then(nonempty),
        duration_secs,
    }
}
