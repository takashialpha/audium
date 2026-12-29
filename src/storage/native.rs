//! Storage on a machine: files, under the XDG base directories.

use anyhow::{Context, Result};
use rustc_hash::FxHashMap;
use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{Import, Tags, aside_name, tags_of};
use crate::library::Track;
use crate::player::is_audio;

/// Basename of the index inside the data directory.
///
/// Must stay unique to this schema. A name shared with an incompatible format
/// could be opened by something that cannot read it and half-loaded.
const INDEX_FILE: &str = "audium.json";

/// Basename of the single-instance lock, beside the index it protects.
const LOCK_FILE: &str = "audium.lock";

// -- Paths --------------------------------------------------------------------

/// `$XDG_DATA_HOME/audium` -- the index and the imported audio files.
fn data_dir() -> Result<PathBuf> {
    xdg()
        .create_data_directory("")
        .context("could not determine data directory")
}

/// The XDG base directories for audium, used for every path we touch.
fn xdg() -> xdg::BaseDirectories {
    xdg::BaseDirectories::with_prefix("audium")
}

/// Highest-priority existing copy of a config file: `$XDG_CONFIG_HOME`
/// first, then each entry of `$XDG_CONFIG_DIRS`, so a distribution or
/// sysadmin can ship defaults under `/etc/xdg/audium/`.
///
/// Returns `None` when no copy exists anywhere; creates nothing.
fn find_config_file(name: &str) -> Option<PathBuf> {
    xdg().find_config_file(name)
}

/// Highest-priority existing copy of a state file, or `None`. Playback
/// position and the queue are losable, so they live under
/// `$XDG_STATE_HOME`, apart from data and preferences.
fn find_state_file(name: &str) -> Option<PathBuf> {
    xdg().find_state_file(name)
}

/// Where a state file is written: `$XDG_STATE_HOME/audium`. Creates the
/// directory if needed.
fn place_state_file(name: &str) -> Result<PathBuf> {
    xdg()
        .place_state_file(name)
        .context("could not determine state directory")
}

/// Where a config file is *written*: always `$XDG_CONFIG_HOME/audium`,
/// never a system directory. Creates the directory if needed.
fn place_config_file(name: &str) -> Result<PathBuf> {
    xdg()
        .place_config_file(name)
        .context("could not determine config directory")
}

fn music_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("music"))
}

fn index_path() -> Result<PathBuf> {
    Ok(data_dir()?.join(INDEX_FILE))
}

/// Claims the library for this process, or fails if another audium holds
/// it. Keep the returned file alive for as long as the library is in use.
///
/// The index, the session state and the settings are each rewritten whole
/// by whoever saves last, so two instances would silently undo each
/// other's playlist edits. One instance at a time is the simple fix. The
/// lock is advisory and the kernel drops it when the process exits, so a
/// crash cannot leave a stale lock behind, and the file's contents are
/// never read.
pub fn lock_instance() -> Result<fs::File> {
    let path = data_dir()?.join(LOCK_FILE);
    let file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("opening the lock file at {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => {
            anyhow::bail!("audium is already running; close it before starting another")
        }
        Err(fs::TryLockError::Error(e)) => {
            Err(anyhow::Error::new(e)).with_context(|| format!("locking {}", path.display()))
        }
    }
}

// -- Documents ----------------------------------------------------------------

/// Writes a file whole: to a scratch copy beside it, then renamed over it, so
/// a crash leaves the previous version rather than half of the new one.
fn replace(path: &Path, what: &str, raw: &str) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, raw).with_context(|| format!("writing {what} to {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("replacing {what} at {}", path.display()))
}

/// A config file's contents, or `None` when there is none or it is unreadable.
pub fn load_config(name: &str) -> Option<String> {
    fs::read_to_string(find_config_file(name)?).ok()
}

pub fn save_config(name: &str, raw: &str) -> Result<()> {
    replace(&place_config_file(name)?, "settings", raw)
}

/// A state file's contents, or `None` when there is none or it is unreadable.
pub fn load_state(name: &str) -> Option<String> {
    fs::read_to_string(find_state_file(name)?).ok()
}

pub fn save_state(name: &str, raw: &str) -> Result<()> {
    replace(&place_state_file(name)?, "session", raw)
}

/// Deletes a state file, best effort.
pub fn discard_state(name: &str) {
    if let Some(path) = find_state_file(name) {
        let _ = fs::remove_file(path);
    }
}

/// The library index, or `None` when there is none yet.
pub fn read_index() -> Result<Option<String>> {
    let index = index_path()?;
    if !index.exists() {
        return Ok(None);
    }
    fs::read_to_string(&index)
        .map(Some)
        .with_context(|| format!("reading library index at {}", index.display()))
}

/// Renames an index this build cannot read, so the old copy stays for hand
/// recovery.
pub fn set_index_aside(version: u32) -> Result<()> {
    let index = index_path()?;
    let aside = index.with_file_name(aside_name(version, |name| {
        index.with_file_name(name).exists()
    }));
    fs::rename(&index, &aside)
        .with_context(|| format!("setting aside an unreadable index at {}", aside.display()))
}

pub fn save_index(raw: &str) -> Result<()> {
    replace(&index_path()?, "library index", raw)
}

// -- Songs --------------------------------------------------------------------

/// Every song in the music directory, by filename. Creates the directory if
/// needed.
pub fn songs() -> Result<FxHashMap<String, PathBuf>> {
    let music_dir = music_dir()?;
    fs::create_dir_all(&music_dir)?;

    // lossy filename -> real path. Matching on the lossy name keeps the
    // index valid JSON (a non-UTF-8 name cannot be a JSON string) while the
    // path keeps the real bytes, so such a file round-trips instead of
    // looking missing and being re-imported every launch.
    let mut present: FxHashMap<String, PathBuf> = FxHashMap::default();
    // a folder that cannot be read is not an empty one: taking it for that
    // would drop every track from the index, and the playlists with them
    let entries = fs::read_dir(&music_dir)
        .with_context(|| format!("reading the music directory at {}", music_dir.display()))?;
    for entry in entries {
        let path = entry
            .with_context(|| format!("reading the music directory at {}", music_dir.display()))?
            .path();
        if path.is_file()
            && is_audio(&path)
            && let Some(name) = path.file_name()
        {
            present.insert(name.to_string_lossy().into_owned(), path);
        }
    }

    Ok(present)
}

/// Where a song of this name is, or would be.
pub fn song_path(name: &str) -> Result<PathBuf> {
    Ok(music_dir()?.join(name))
}

/// Copies `source` into the music directory, if it is not already there.
pub fn import(source: &Path, tracks: &[Track]) -> Result<Import> {
    let music_dir = music_dir()?;

    let filename = source.file_name().context("source path has no filename")?;
    let default_dest = music_dir.join(filename);

    // already at the default destination and registered: nothing to do
    if default_dest.exists() {
        let dest_canon = default_dest.canonicalize().ok();
        if let Some(existing) = tracks
            .iter()
            .find(|t| t.path.canonicalize().ok() == dest_canon)
        {
            return Ok(Import::Known(existing.clone()));
        }
    }

    // or registered under a different name inside the music directory
    let source_canon = source.canonicalize().ok();
    if source_canon.is_some()
        && let Some(existing) = tracks
            .iter()
            .find(|t| t.path.canonicalize().ok() == source_canon)
    {
        return Ok(Import::Known(existing.clone()));
    }

    // a *different* file holds the default path: pick a free name
    let dest = if default_dest.exists() {
        let stem = default_dest
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("track");
        let ext = default_dest
            .extension()
            .and_then(|s| s.to_str())
            .map_or_default(|e| format!(".{e}"));
        let mut i = 1u32;
        loop {
            let candidate = music_dir.join(format!("{stem}-{i}{ext}"));
            if !candidate.exists() {
                break candidate;
            }
            i += 1;
        }
    } else {
        default_dest
    };

    // to a scratch copy first, or half a song would be taken for a whole one
    // on the next launch. `.tmp` keeps a leftover out of `is_audio`, and a name
    // of its own cannot make a long one too long.
    let tmp = music_dir.join("audium-import.tmp");
    let copied = fs::copy(source, &tmp).and_then(|_| fs::rename(&tmp, &dest));
    if copied.is_err() {
        // best effort: it is only in the way
        let _ = fs::remove_file(&tmp);
    }
    copied.with_context(|| format!("copying {} -> {}", source.display(), dest.display()))?;
    Ok(Import::New(dest))
}

/// Deletes audium's copy of a song, best effort.
pub fn remove_song(path: &Path) {
    let _ = fs::remove_file(path);
}

// -- Tags ---------------------------------------------------------------------

/// Reads every track's metadata from its file, in parallel: the tracks are
/// disjoint and the reads are pure I/O, so there is no shared state to guard.
pub fn load_metadata(tracks: &mut [Track]) {
    if tracks.is_empty() {
        return;
    }
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let chunk = tracks.len().div_ceil(threads.max(1));
    std::thread::scope(|s| {
        for slice in tracks.chunks_mut(chunk) {
            s.spawn(|| {
                for t in slice {
                    t.reload_metadata();
                }
            });
        }
    });
}

/// Reads a song's tags, or `None` when the file cannot be parsed.
pub fn read_tags(path: &Path) -> Option<Tags> {
    use lofty::config::ParseOptions;
    use lofty::probe::Probe;
    let tagged = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_cover_art(false))
        .read()
        .ok()?;
    Some(tags_of(&tagged))
}

/// Writes the editable fields back into the file's own tags.
///
/// The file is the record and `audium.json` only caches it, so anything typed
/// in the app has to reach the tags or the next rescan would restore the old
/// values. Written into whichever tag the container treats as primary; for
/// every format audium accepts that one holds all four fields.
pub fn write_tags(
    path: &Path,
    name: &str,
    artist: Option<&str>,
    album: Option<&str>,
    lyrics: Option<&str>,
) -> Result<()> {
    use lofty::config::{ParseOptions, WriteOptions};
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::prelude::{Accessor, ItemKey};
    use lofty::probe::Probe;
    use lofty::tag::Tag;

    // errors reach a dialog, so they name the file rather than its whole path
    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );

    let mut tagged = Probe::open(path)
        .with_context(|| format!("opening {file}"))?
        .options(ParseOptions::new().read_cover_art(false))
        .read()
        .with_context(|| format!("reading tags from {file}"))?;

    // a file with no tag still needs one to write into
    if tagged.primary_tag_mut().is_none() {
        let kind = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(kind));
    }
    let Some(tag) = tagged.primary_tag_mut() else {
        anyhow::bail!("{file} cannot hold tags");
    };

    tag.set_title(name.to_string());
    set_or_clear(tag, ItemKey::TrackArtist, artist);
    set_or_clear(tag, ItemKey::AlbumTitle, album);

    // ID3v2 wants USLT, a separate lofty key; the wrong one is dropped silently
    let lyrics_key = if tag.tag_type() == lofty::tag::TagType::Id3v2 {
        ItemKey::UnsyncLyrics
    } else {
        ItemKey::Lyrics
    };
    set_or_clear(tag, lyrics_key, lyrics);

    // Written to a copy and renamed, never edited in place. Growing a tag
    // shifts everything after it, and the decoder may be streaming this very
    // file: a rename leaves it reading the old inode, so playback survives. It
    // is also what makes this crash-safe, since an interrupted copy leaves the
    // original untouched. The `.tmp` suffix keeps the scratch file out of
    // `is_audio`, so a leftover one is never imported.
    let tmp = path.with_extension("audium-tag.tmp");
    let write_via_tmp = || -> Result<()> {
        fs::copy(path, &tmp).with_context(|| format!("copying {file} to write its tags"))?;
        tagged
            .save_to_path(&tmp, WriteOptions::default())
            .with_context(|| format!("writing tags to {file}"))?;
        fs::rename(&tmp, path).with_context(|| format!("replacing {file}"))?;
        Ok(())
    };

    let result = write_via_tmp();
    if result.is_err() {
        // best effort: the original is already intact, this only tidies up
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Sets a tag item, or removes it when the value is empty: leaving the old
/// text in place would make clearing a field in the app look like it worked
/// until the next rescan put it back.
fn set_or_clear(tag: &mut lofty::tag::Tag, key: lofty::prelude::ItemKey, value: Option<&str>) {
    use lofty::tag::{ItemValue, TagItem};
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => {
            tag.insert(TagItem::new(key, ItemValue::Text(v.to_string())));
        }
        None => {
            tag.remove_key(key);
        }
    }
}
