//! What the panels are laid out and drawn with: the text cursor, the track
//! table, panel frames, and widths measured in terminal columns.

use std::time::Duration;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph},
};

use crate::theme::Theme;

// -- Shared widget helpers --------------------------------------------------

/// Renders `value` with a vi-style block cursor: reverse video *covering* the
/// character at byte offset `cursor`, not an extra glyph wedged between two.
/// `REVERSED` is a plain terminal attribute, so this works on a tty too.
pub fn cursor_spans(value: &str, cursor: usize, theme: &Theme) -> Vec<Span<'static>> {
    let text = Style::default().fg(theme.text);
    let block = Style::default()
        .fg(theme.accent)
        .add_modifier(Modifier::REVERSED);
    let before = &value[..cursor];
    let after = &value[cursor..];
    let (under, rest) = after.chars().next().map_or_else(
        || (" ".to_string(), ""),
        |c| (c.to_string(), &after[c.len_utf8()..]),
    );
    vec![
        Span::styled(before.to_string(), text),
        Span::styled(under, block),
        Span::styled(rest.to_string(), text),
    ]
}

/// Like [`cursor_spans`], but scrolls a `width`-cell window over values too
/// long for the field, the way a shell prompt does. Without it a long name
/// runs past the right edge and you type blind.
pub fn cursor_spans_windowed(
    value: &str,
    cursor: usize,
    width: usize,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let start = h_window_start(value, cursor, width);
    let window = h_window(value, start, width);

    // char index -> byte offset within the window
    let cur = value[..cursor].chars().count();
    let window_cursor = window
        .char_indices()
        .nth(cur.saturating_sub(start))
        .map_or(window.len(), |(i, _)| i);

    cursor_spans(&window, window_cursor, theme)
}

/// First visible character index of a `width`-*column* window holding the
/// cursor.
///
/// Column-based, not char-based: `width` wide characters would be twice
/// `width` cells and clip the cursor off the right edge. Exposed so a
/// multi-line editor can offset every row alike, since scrolling only the
/// cursor's row would knock it out of alignment with its neighbours.
pub fn h_window_start(value: &str, cursor: usize, width: usize) -> usize {
    if width == 0 {
        return 0;
    }
    let chars: Vec<char> = value.chars().collect();
    // plus the one cell the block cursor needs past the end
    let total: usize = chars.iter().map(|c| char_cols(*c)).sum::<usize>() + 1;
    if total <= width {
        return 0;
    }
    let cur = value[..cursor].chars().count();
    // walk back from the cursor until one more character would exceed `width`
    let cursor_cell = chars.get(cur).map_or(1, |c| char_cols(*c));
    let mut used = cursor_cell;
    let mut start = cur;
    while start > 0 {
        let w = char_cols(chars[start - 1]);
        if used + w > width {
            break;
        }
        used += w;
        start -= 1;
    }
    start
}

/// A slice of `line` starting `start` characters in and at most `width`
/// *columns* wide, stopping before a wide character that would straddle the
/// edge.
pub fn h_window(line: &str, start: usize, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in line.chars().skip(start) {
        let w = char_cols(c);
        if used + w > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out
}

/// Display columns of a single character (0 for combining marks, 2 for wide).
fn char_cols(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

/// Centred two-line prompt for an empty panel: what is missing, then the key
/// that fixes it. Shared so every empty panel reads the same way.
pub fn render_empty_state(
    frame: &mut Frame<'_>,
    area: Rect,
    headline: &str,
    key: &str,
    action: &str,
    t: &Theme,
) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(1), // headline
            Constraint::Length(1), // "press <key> to ..."
            Constraint::Min(0),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(Span::styled(
            headline.to_string(),
            Style::default().fg(t.text_dim),
        ))
        .alignment(Alignment::Center),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("press ", Style::default().fg(t.subtle)),
            Span::styled(key.to_string(), Style::default().fg(t.accent)),
            Span::styled(format!(" {action}"), Style::default().fg(t.subtle)),
        ]))
        .alignment(Alignment::Center),
        rows[2],
    );
}

/// Width of the index column, and the gap between every column.
pub const NUM_W: usize = 3;
const GAP: usize = 2;
pub const GAP_S: &str = "  ";

/// Column widths for one tracklist row.
///
/// A library reads as a table, not as `artist - title` run together. Narrow
/// panels drop columns from the right rather than squeezing all three into
/// illegibility, so the title always keeps a usable width.
pub struct Columns {
    title: usize,
    artist: usize,
    album: usize,
    time: usize,
}

impl Columns {
    const MIN_TITLE: usize = 16;
    const MIN_META: usize = 10;
    /// Enough for `mm:ss` up to 99 minutes; longer runs simply widen the cell.
    const TIME_W: usize = 5;

    pub const fn for_width(width: usize) -> Self {
        let body = width.saturating_sub(NUM_W + GAP);
        let meta2 = (GAP + Self::MIN_META) * 2;
        let time = GAP + Self::TIME_W;

        if body >= Self::MIN_TITLE + meta2 + time {
            // roughly 4:3:3. Giving the title every spare column would leave
            // it sprawling on a wide terminal, the metadata stranded off to
            // the right; a proportional split holds them together.
            let rest = body - time - GAP * 2;
            let artist = rest * 3 / 10;
            let album = rest * 3 / 10;
            Self {
                title: rest - artist - album,
                artist,
                album,
                time: Self::TIME_W,
            }
        } else if body >= Self::MIN_TITLE + GAP + Self::MIN_META + time {
            let rest = body - time;
            let title = rest * 3 / 5;
            Self {
                title,
                artist: rest - title - GAP,
                album: 0,
                time: Self::TIME_W,
            }
        } else if body >= Self::MIN_TITLE + GAP + Self::MIN_META {
            let title = body * 3 / 5;
            Self {
                title,
                artist: body - title - GAP,
                album: 0,
                time: 0,
            }
        } else {
            Self {
                title: body,
                artist: 0,
                album: 0,
                time: 0,
            }
        }
    }

    /// One span per visible column, each padded to its width so the columns
    /// line up whatever the contents are.
    pub fn cells(&self, title: &str, artist: &str, album: &str, time: &str) -> Vec<Span<'static>> {
        let mut out = vec![Span::raw(pad(title, self.title))];
        if self.artist > 0 {
            out.push(Span::raw(format!("{GAP_S}{}", pad(artist, self.artist))));
        }
        if self.album > 0 {
            out.push(Span::raw(format!("{GAP_S}{}", pad(album, self.album))));
        }
        if self.time > 0 {
            // Right-aligned: durations line up on the colon.
            out.push(Span::raw(format!(
                "{GAP_S}{time:>w$}",
                w = self.time.max(str_width(time))
            )));
        }
        out
    }
}

/// Truncates to `width` columns and pads back out to it, so a short value
/// still occupies its whole column and the next one starts where expected.
fn pad(s: &str, width: usize) -> String {
    let s = truncate(s, width);
    let fill = width.saturating_sub(str_width(&s));
    format!("{s}{blank:fill$}", blank = "")
}

/// The gutter cell for a track row: a live equaliser on the playing track,
/// blank on every other.  Shared so the library and the queue mark the current
/// track the same way.
pub fn row_marker(is_playing: bool, paused: bool, elapsed: Duration, t: &Theme) -> String {
    if !is_playing {
        return String::new();
    }
    let g = t.glyphs();
    if paused {
        return g.eq_idle.to_string();
    }
    let frame = (elapsed.as_millis() / 250) as usize % g.eq.len();
    g.eq[frame].to_string()
}

/// Builds a consistently styled panel block.
pub fn styled_block<'a>(title: &'a str, focused: bool, theme: &Theme) -> Block<'a> {
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_style(Style::default().fg(if focused { theme.accent } else { theme.subtle }))
        .title_style(
            Style::default()
                .fg(if focused {
                    theme.accent
                } else {
                    theme.text_dim
                })
                .add_modifier(Modifier::BOLD),
        )
}

/// Display width of `s` in terminal columns.
///
/// A CJK ideograph or a wide emoji occupies two cells but one `char`, so every
/// layout measurement uses this rather than `chars().count()`; counting chars
/// makes those rows overflow and push later columns off the edge.
pub fn str_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Truncates a string to `max` display columns, appending `~` if it had to cut.
///
/// Width-aware on both ends: it stops before a wide character that would
/// straddle the limit, and never returns more than `max` columns even when the
/// final kept character is two cells wide.
pub fn truncate(s: &str, max: usize) -> String {
    if str_width(s) <= max {
        return s.to_string();
    }
    // At max == 0 there is not even room for the ellipsis, and returning "~"
    // would overflow the caller's field by one cell.
    if max == 0 {
        return String::new();
    }
    // Keep whole characters until one more would leave no room for the `~`.
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = UnicodeWidthChar::width(c).unwrap_or(0);
        if used + w > max - 1 {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('~');
    out
}

pub fn format_duration(secs: u64) -> String {
    let m = secs / 60;
    let s = secs % 60;
    format!("{m}:{s:02}")
}
