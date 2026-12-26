//! Lyrics parsing: LRC synced lyrics or plain text, and which line is current
//! at a given playback position.

use std::time::Duration;

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub time_ms: Option<u64>,
    pub text: String,
}

/// Parses raw LRC or plain text into lyric lines.
///
/// Any `[mm:ss.xx]` lines are extracted and sorted by time, skipping metadata
/// tags like `[ti:...]`. A line may carry several stamps
/// (`[00:12.00][01:30.00]chorus`), the compressed form LRC uses for a repeated
/// line, and yields one entry per stamp. An `[offset:+500]` tag shifts every
/// stamp, positive meaning sooner, as LRC defines it. With no timed lines,
/// every line that is not a tag comes back with `time_ms: None`, blank ones
/// included, since those are the stanza breaks.
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut timed: Vec<LyricLine> = Vec::new();
    let mut plain: Vec<LyricLine> = Vec::new();
    let mut offset_ms: i64 = 0;

    for line in raw.lines() {
        let line = line.trim();
        if let Some(ms) = offset_tag(line) {
            offset_ms = ms;
            continue;
        }
        let (stamps, text) = leading_stamps(line);
        if !stamps.is_empty() {
            timed.extend(stamps.into_iter().map(|ms| LyricLine {
                time_ms: Some(ms),
                text: text.to_string(),
            }));
        } else if !line.starts_with('[') {
            plain.push(LyricLine {
                time_ms: None,
                text: line.to_string(),
            });
        }
    }

    if timed.is_empty() {
        return plain;
    }
    if offset_ms != 0 {
        for l in &mut timed {
            l.time_ms = l.time_ms.map(|t| shift(t, offset_ms));
        }
    }
    // stable, so lines sharing a stamp keep their order in the file
    timed.sort_by_key(|l| l.time_ms);
    timed
}

/// The value of an `[offset:N]` tag, in milliseconds. A sign is optional.
fn offset_tag(line: &str) -> Option<i64> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    let (key, value) = inner.split_once(':')?;
    if !key.trim().eq_ignore_ascii_case("offset") {
        return None;
    }
    let value = value.trim();
    value.strip_prefix('+').unwrap_or(value).parse().ok()
}

/// Applies an LRC offset to a stamp: positive shows the line sooner. Clamped
/// at zero rather than wrapping, so an early line simply opens the song.
const fn shift(time_ms: u64, offset_ms: i64) -> u64 {
    if offset_ms >= 0 {
        time_ms.saturating_sub(offset_ms.unsigned_abs())
    } else {
        time_ms.saturating_add(offset_ms.unsigned_abs())
    }
}

/// Splits every leading `[mm:ss.xx]` stamp off `line`, returning them in
/// milliseconds with the text that follows. Stops at the first bracket that
/// is not a time, so `[ti:Title]` yields no stamps.
fn leading_stamps(line: &str) -> (Vec<u64>, &str) {
    let mut stamps = Vec::new();
    let mut rest = line;
    while let Some(inner) = rest.strip_prefix('[')
        && let Some(close) = inner.find(']')
        && let Some(ms) = parse_stamp(&inner[..close])
    {
        stamps.push(ms);
        rest = &inner[close + 1..];
    }
    (stamps, rest.trim())
}

/// `mm:ss`, `mm:ss.x`, `mm:ss.xx` or `mm:ss.xxx` in milliseconds. `None` for
/// anything else, including a value too large to represent, so a mangled tag
/// is skipped rather than wrapped into a nonsense time.
fn parse_stamp(tag: &str) -> Option<u64> {
    // a metadata tag does not start with a digit, e.g. [ti:Title]
    if !tag.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let (mm, frac) = tag.split_once(':')?;
    let mm: u64 = mm.parse().ok()?;
    let (ss, sub_ms) = match frac.split_once('.') {
        Some((ss, sub)) => {
            // scaled by digit count: `.5` is half a second, not 5 ms
            let scale = match sub.len() {
                1 => 100,
                2 => 10,
                3 => 1,
                _ => return None,
            };
            (ss, sub.parse::<u64>().ok()? * scale)
        }
        None => (frac, 0),
    };
    let ss: u64 = ss.parse().ok()?;
    mm.checked_mul(60_000)?
        .checked_add(ss.checked_mul(1_000)?)?
        .checked_add(sub_ms)
}

/// `line` with any leading `[mm:ss.xx]` stamps removed, so a line can be
/// re-stamped without piling a second stamp in front of the first.
pub fn without_stamps(line: &str) -> &str {
    leading_stamps(line.trim_start()).1
}

/// Formats a position as an LRC stamp, `[mm:ss.xx]`, to the hundredth: the
/// precision LRC files conventionally carry.
pub fn format_stamp(position: Duration) -> String {
    let cs = position.as_millis() / 10;
    format!("[{:02}:{:02}.{:02}]", cs / 6_000, (cs / 100) % 60, cs % 100)
}

/// Returns the index of the last timed line whose timestamp <= `elapsed`.
pub fn active_idx(lines: &[LyricLine], elapsed: Duration) -> Option<usize> {
    let elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| l.time_ms.map(|t| (i, t)))
        .rfind(|(_, t)| *t <= elapsed_ms)
        .map(|(i, _)| i)
}
