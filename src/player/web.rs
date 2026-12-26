//! What has to be known about a song before the page plays it. The playing is
//! the page's, and [`crate::web`] passes the commands on.

use anyhow::Result;
use std::{path::Path, time::Duration};

use crate::{filepicker::is_audio, library::Track};

/// Goes by the name. Whether this browser can really decode it comes out when
/// it is played, and is reported then.
pub fn validate_decodable(path: &Path) -> Result<()> {
    if !is_audio(path) {
        anyhow::bail!("not an audio file audium knows");
    }
    Ok(())
}

/// The length the file's headers gave when it was imported.
pub fn resolve_duration(track: &Track) -> Option<Duration> {
    track.duration_secs.map(Duration::from_secs)
}
