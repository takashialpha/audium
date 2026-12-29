//! Storage in a page: whatever the page keeps for us.
//!
//! A page answers later and a guest cannot wait, so nothing here asks it for
//! anything. It hands over everything it has kept before we start, reads are
//! answered from that, and what we want done goes in a list that
//! [`crate::web`] passes on after every frame.
//!
//! There is one difference from files: a song's tags are not written back
//! into it. The page would have to hand over the whole song for a corrected
//! title, so they are kept beside the index instead, in [`TAGS_FILE`].

use anyhow::{Context, Result};
use lofty::config::ParseOptions;
use lofty::file::FileType;
use lofty::probe::Probe;
use rustc_hash::FxHashMap;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::Cursor,
    path::{Path, PathBuf},
};

use super::{Import, Tags, aside_name, tags_of};
use crate::library::Track;

const INDEX_FILE: &str = "audium.json";
const TAGS_FILE: &str = "tags.json";

/// Something for the page to do.
pub enum Request {
    /// Keep this document, in place of the last one of that name.
    Save { name: String, raw: String },
    /// Forget this document.
    Discard { name: String },
    /// Let go of this song.
    RemoveSong { name: String },
    /// Ask the visitor for songs to import.
    PickSongs,
}

#[derive(Default)]
struct Store {
    documents: FxHashMap<String, String>,
    /// Every song the page has, by filename. Ordered, so the document this
    /// becomes does not shuffle itself on every save.
    songs: BTreeMap<String, Tags>,
    /// The file being imported: read for its tags, then let go. The page has
    /// the song itself.
    incoming: Option<Vec<u8>>,
    requests: Vec<Request>,
}

impl Store {
    fn save(&mut self, name: &str, raw: String) {
        self.documents.insert(name.to_string(), raw.clone());
        self.requests.push(Request::Save {
            name: name.to_string(),
            raw,
        });
    }

    fn save_tags(&mut self) -> Result<()> {
        let raw = serde_json::to_string(&self.songs)?;
        self.save(TAGS_FILE, raw);
        Ok(())
    }
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::default();
}

fn with<T>(work: impl FnOnce(&mut Store) -> T) -> T {
    STORE.with_borrow_mut(work)
}

/// A song's name: here a path is never more than that.
fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

// -- For the page -------------------------------------------------------------

/// Starts from what the page has kept. The tags that come with a song are what
/// the page knows of it, and give way to any edited here.
pub fn open(
    documents: impl IntoIterator<Item = (String, String)>,
    songs: impl IntoIterator<Item = (String, Tags)>,
) {
    let documents: FxHashMap<String, String> = documents.into_iter().collect();
    let mut edited: BTreeMap<String, Tags> = documents
        .get(TAGS_FILE)
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    let songs = songs
        .into_iter()
        .map(|(name, tags)| {
            let tags = edited.remove(&name).unwrap_or(tags);
            (name, tags)
        })
        .collect();
    with(|store| {
        *store = Store {
            documents,
            songs,
            ..Store::default()
        };
    });
}

/// Holds a file's bytes for the import that follows.
pub fn receive(bytes: Vec<u8>) {
    with(|store| store.incoming = Some(bytes));
}

/// Lets go of a file that turned out not to be imported.
pub fn forget() {
    with(|store| store.incoming = None);
}

/// Whether a song of this name is stored.
pub fn holds(name: &str) -> bool {
    with(|store| store.songs.contains_key(name))
}

/// Asks the visitor for songs.
pub fn pick_songs() {
    with(|store| store.requests.push(Request::PickSongs));
}

/// What there is to do since the last time this was asked.
pub fn requests() -> Vec<Request> {
    with(|store| std::mem::take(&mut store.requests))
}

// -- Documents ----------------------------------------------------------------

pub fn load_config(name: &str) -> Option<String> {
    with(|store| store.documents.get(name).cloned())
}

#[expect(clippy::unnecessary_wraps, reason = "a file can fail to be written")]
pub fn save_config(name: &str, raw: &str) -> Result<()> {
    with(|store| store.save(name, raw.to_string()));
    Ok(())
}

pub fn load_state(name: &str) -> Option<String> {
    load_config(name)
}

pub fn save_state(name: &str, raw: &str) -> Result<()> {
    save_config(name, raw)
}

pub fn discard_state(name: &str) {
    with(|store| {
        if store.documents.remove(name).is_some() {
            store.requests.push(Request::Discard {
                name: name.to_string(),
            });
        }
    });
}

#[expect(clippy::unnecessary_wraps, reason = "a file can fail to be read")]
pub fn read_index() -> Result<Option<String>> {
    Ok(load_config(INDEX_FILE))
}

/// Keeps an index this build cannot read under another name.
pub fn set_index_aside(version: u32) -> Result<()> {
    load_config(INDEX_FILE).map_or(Ok(()), |raw| {
        let name = aside_name(version, |name| load_config(name).is_some());
        save_config(&name, &raw)
    })
}

pub fn save_index(raw: &str) -> Result<()> {
    save_config(INDEX_FILE, raw)
}

// -- Songs --------------------------------------------------------------------

#[expect(clippy::unnecessary_wraps, reason = "a directory can fail to be read")]
pub fn songs() -> Result<FxHashMap<String, PathBuf>> {
    Ok(with(|store| {
        store
            .songs
            .keys()
            .map(|name| (name.clone(), PathBuf::from(name)))
            .collect()
    }))
}

#[expect(clippy::unnecessary_wraps, reason = "a directory can fail to be found")]
pub fn song_path(name: &str) -> Result<PathBuf> {
    Ok(PathBuf::from(name))
}

/// Reads the tags of the file just received and registers it.
pub fn import(source: &Path, tracks: &[Track]) -> Result<Import> {
    let bytes = with(|store| store.incoming.take()).context("the file did not arrive")?;
    let name = name_of(source);
    if let Some(known) = tracks.iter().find(|t| t.filename() == name) {
        return Ok(Import::Known(known.clone()));
    }
    // no tags is no reason to refuse it: the name will do for a title
    let tags = parse(source, bytes).unwrap_or_default();
    with(|store| {
        store.songs.insert(name.clone(), tags);
        store.save_tags()
    })?;
    Ok(Import::New(PathBuf::from(name)))
}

pub fn remove_song(path: &Path) {
    let name = name_of(path);
    with(|store| {
        store.songs.remove(&name);
        let _ = store.save_tags();
        store.requests.push(Request::RemoveSong { name });
    });
}

// -- Tags ---------------------------------------------------------------------

fn parse(path: &Path, bytes: Vec<u8>) -> Option<Tags> {
    let tagged = Probe::with_file_type(Cursor::new(bytes), FileType::from_path(path)?)
        .options(ParseOptions::new().read_cover_art(false))
        .read()
        .ok()?;
    Some(tags_of(&tagged))
}

/// One at a time: there is one thread, and nothing to wait for.
pub fn load_metadata(tracks: &mut [Track]) {
    for track in tracks {
        track.reload_metadata();
    }
}

pub fn read_tags(path: &Path) -> Option<Tags> {
    with(|store| store.songs.get(&name_of(path)).cloned())
}

pub fn write_tags(
    path: &Path,
    name: &str,
    artist: Option<&str>,
    album: Option<&str>,
    lyrics: Option<&str>,
) -> Result<()> {
    with(|store| {
        let tags = store.songs.entry(name_of(path)).or_default();
        tags.title = Some(name.to_string());
        tags.artist = artist.map(ToString::to_string);
        tags.album = album.map(ToString::to_string);
        tags.lyrics = lyrics.map(ToString::to_string);
        store.save_tags()
    })
}
